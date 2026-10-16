use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bb_settings::{Settings, parse, to_json};

use super::clock::local_stamp;
use super::*;

/// A fixed clock that counts its pauses and never waits.
#[derive(Default)]
struct TestClock {
    pauses: AtomicUsize,
}

impl Clock for TestClock {
    fn now(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_780_000_000)
    }

    fn pause(&self, _duration: Duration) {
        self.pauses.fetch_add(1, Ordering::SeqCst);
    }
}

fn with_game_path(game_path: &str) -> Settings {
    Settings { game_path: game_path.into(), ..Settings::default() }
}

fn read_settings(path: &Path) -> Settings {
    parse(&fs::read_to_string(path).unwrap()).unwrap()
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> =
        fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

#[test]
fn bb_set_03_atomic_write_keeps_bak() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let backup = dir.path().join("settings.json.bak");

    write_atomic(&path, b"first", Some(&backup)).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"first");
    assert!(!backup.exists(), "nothing to back up on the first write");

    write_atomic(&path, b"second", Some(&backup)).unwrap();
    write_atomic(&path, b"third", Some(&backup)).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"third");
    assert_eq!(fs::read(&backup).unwrap(), b"second", ".bak holds the previous good save");
    assert_eq!(files_in(dir.path()), ["settings.json", "settings.json.bak"], "no temp files left");
}

#[test]
fn bb_set_03_failed_write_leaves_the_file_and_no_temp() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    write_atomic(&path, b"good", None).unwrap();
    // A directory where the file should be can't be replaced by a rename.
    let blocked = dir.path().join("folder");
    fs::create_dir(&blocked).unwrap();
    fs::write(blocked.join("inside"), b"x").unwrap();
    assert!(write_atomic(&blocked, b"new", None).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"good");
    assert_eq!(files_in(dir.path()), ["folder", "settings.json"]);
}

#[test]
fn bb_set_05_missing_file_reads_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let loaded = load(&dir.path().join("settings.json"), &TestClock::default());
    assert_eq!(loaded, Loaded { settings: Settings::default(), outcome: LoadOutcome::Missing });
    assert_eq!(loaded.outcome.message(), None);
}

#[test]
fn bb_set_05_corrupt_file_is_quarantined_and_bak_restored() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    fs::write(&path, b"{\"GamePath\": \"C:\\\\Ga").unwrap();
    fs::write(dir.path().join("settings.json.bak"), to_json(&with_game_path("from backup"))).unwrap();
    let clock = TestClock::default();

    let loaded = load(&path, &clock);
    assert_eq!(loaded.settings.game_path, "from backup");
    let damaged = dir.path().join(format!("settings.json.corrupt-{}", local_stamp(clock.now())));
    assert!(
        matches!(&loaded.outcome, LoadOutcome::RestoredBackup { damaged: kept, backup_saved: Some(_) } if *kept == damaged)
    );
    assert_eq!(fs::read(&damaged).unwrap(), b"{\"GamePath\": \"C:\\\\Ga", "the damaged file is kept as it was");
    assert!(!path.exists(), "moved aside, not copied");
    assert!(loaded.outcome.message().unwrap().contains("restored the backup"));
    assert!(loaded.outcome.writes_blocked().is_none());
}

#[test]
fn bb_set_05_corrupt_file_without_backup_reads_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    fs::write(&path, b"").unwrap();
    fs::write(dir.path().join("settings.json.bak"), b"also damaged").unwrap();

    let loaded = load(&path, &TestClock::default());
    assert_eq!(loaded.settings, Settings::default());
    assert!(matches!(loaded.outcome, LoadOutcome::Damaged { .. }));
    assert!(loaded.outcome.message().unwrap().contains("defaults are in use"));
}

#[cfg(windows)]
#[test]
fn bb_set_05_locked_file_blocks_writes_for_the_session() {
    use std::os::windows::fs::OpenOptionsExt;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    fs::write(&path, to_json(&with_game_path("the user's"))).unwrap();
    let clock = TestClock::default();

    let lock = fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
    let loaded = load(&path, &clock);
    assert_eq!(clock.pauses.load(Ordering::SeqCst), 1, "retried once");
    assert_eq!(loaded.settings, Settings::default());
    let blocked = loaded.outcome.writes_blocked().cloned().unwrap();
    assert!(matches!(blocked.reason, BlockReason::Locked { .. }));
    assert!(loaded.outcome.message().unwrap().contains("Another program has Blackbird's settings file open"));

    let writer = SettingsWriter::spawn(path.clone(), Some(blocked.clone()), DEBOUNCE, None).unwrap();
    assert_eq!(writer.writes_blocked(), Some(&blocked));
    drop(lock);
    writer.submit(Arc::new(with_game_path("defaults")));
    assert_eq!(writer.flush(), Err(SaveError::Blocked(blocked)));
    drop(writer);
    assert_eq!(read_settings(&path).game_path, "the user's", "never saved over");
}

#[test]
fn bb_set_04_debounce_coalesces_many_updates_into_one_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let (events, heard) = mpsc::channel();
    let writer = SettingsWriter::spawn(path.clone(), None, DEBOUNCE, Some(events)).unwrap();

    let mut last = 0;
    for change in 0..50 {
        last = writer.submit(Arc::new(with_game_path(&format!("change {change}"))));
    }
    assert_eq!(heard.recv_timeout(Duration::from_secs(5)), Ok(WriteEvent::Written { seq: last }));
    assert!(heard.recv_timeout(DEBOUNCE * 2).is_err(), "one write for fifty changes");
    assert_eq!(read_settings(&path).game_path, "change 49");
    assert!(!dir.path().join("settings.json.bak").exists());
}

#[test]
fn bb_set_04_writes_happen_in_sequence_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let (events, heard) = mpsc::channel();
    let writer = Arc::new(SettingsWriter::spawn(path.clone(), None, Duration::ZERO, Some(events)).unwrap());

    #[allow(clippy::needless_collect, reason = "every thread starts before any is joined")]
    let submitters: Vec<_> = (0..4)
        .map(|thread| {
            let writer = Arc::clone(&writer);
            std::thread::spawn(move || {
                (0..25)
                    .map(|change| {
                        let game_path = format!("thread {thread} change {change}");
                        (writer.submit(Arc::new(with_game_path(&game_path))), game_path)
                    })
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let submitted: HashMap<u64, String> = submitters.into_iter().flat_map(|handle| handle.join().unwrap()).collect();
    writer.flush().unwrap();

    let newest = submitted.keys().max().copied().unwrap();
    assert_eq!(newest, 100);
    assert_eq!(read_settings(&path).game_path, submitted[&newest], "the newest snapshot is the one on disk");
    let written: Vec<u64> = heard
        .try_iter()
        .map(|event| match event {
            WriteEvent::Written { seq } => seq,
            WriteEvent::Failed { error, .. } => unreachable!("write failed: {error}"),
        })
        .collect();
    assert!(written.windows(2).all(|pair| pair[0] < pair[1]), "out of order: {written:?}");
    assert_eq!(written.last(), Some(&newest));
}

#[test]
fn bb_boot_09_flush_writes_at_once_and_drop_writes_whats_pending() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let hour = Duration::from_secs(3600);

    let writer = SettingsWriter::spawn(path.clone(), None, hour, None).unwrap();
    writer.submit(Arc::new(with_game_path("flushed")));
    writer.flush().unwrap();
    assert_eq!(read_settings(&path).game_path, "flushed");
    writer.flush().unwrap();

    writer.submit(Arc::new(with_game_path("on exit")));
    drop(writer);
    assert_eq!(read_settings(&path).game_path, "on exit");
    assert_eq!(read_settings(&dir.path().join("settings.json.bak")).game_path, "flushed");
}

#[test]
fn bb_set_03_failed_write_is_reported_and_retried_by_the_next_flush() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    fs::create_dir(&path).unwrap();
    fs::write(path.join("inside"), b"x").unwrap();
    let (events, heard) = mpsc::channel();
    let writer = SettingsWriter::spawn(path.clone(), None, Duration::from_secs(3600), Some(events)).unwrap();

    let seq = writer.submit(Arc::new(with_game_path("pending")));
    assert!(matches!(writer.flush(), Err(SaveError::Io(_))));
    assert!(matches!(heard.try_recv(), Ok(WriteEvent::Failed { seq: failed, .. }) if failed == seq));

    fs::remove_dir_all(&path).unwrap();
    writer.flush().unwrap();
    assert_eq!(read_settings(&path).game_path, "pending");
}

#[test]
fn bb_set_08_data_dir_and_its_files() {
    let appdata = Path::new(r"C:\Users\me\AppData\Roaming");
    let data = DataDir::resolve(Some(appdata.into()), None).unwrap();
    assert_eq!(data.root(), appdata.join("Blackbird"));
    assert!(!data.is_overridden());
    assert_eq!(data.settings_file(), appdata.join("Blackbird").join("settings.json"));
    assert_eq!(data.build_log("map:zm_a"), appdata.join("Blackbird").join("logs").join("map_zm_a_last.log"));
    assert_eq!(data.gdtdb_state(), appdata.join("Blackbird").join("gdtdb-state.txt"));

    let overridden = DataDir::resolve(Some(appdata.into()), Some(r"D:\harness".into())).unwrap();
    assert_eq!(overridden.root(), Path::new(r"D:\harness"));
    assert!(overridden.is_overridden());
    let empty_override = DataDir::resolve(Some(appdata.into()), Some("".into())).unwrap();
    assert!(!empty_override.is_overridden(), "an empty BLACKBIRD_DATA_DIR counts as unset");
    assert_eq!(DataDir::resolve(None, None), None);
}

#[test]
fn bb_boot_05_typhoon_data_moves_without_overwriting() {
    let appdata = tempfile::tempdir().unwrap();
    let typhoon = appdata.path().join("Typhoon");
    let blackbird = appdata.path().join("Blackbird");
    fs::create_dir_all(typhoon.join("logs")).unwrap();
    fs::create_dir_all(typhoon.join("icons")).unwrap();
    fs::create_dir_all(&blackbird).unwrap();
    fs::write(typhoon.join("settings.json"), b"typhoon's").unwrap();
    fs::write(typhoon.join("logs").join("map_zm_a_last.log"), b"log").unwrap();
    fs::write(blackbird.join("settings.json"), b"blackbird's").unwrap();

    let data = DataDir::resolve(Some(appdata.path().into()), None).unwrap();
    data.migrate_legacy().unwrap();
    assert_eq!(fs::read(blackbird.join("settings.json")).unwrap(), b"blackbird's", "never overwritten");
    assert_eq!(fs::read(typhoon.join("settings.json")).unwrap(), b"typhoon's", "left where it was");
    assert_eq!(fs::read(blackbird.join("logs").join("map_zm_a_last.log")).unwrap(), b"log");
    assert!(blackbird.join("icons").is_dir());
    assert_eq!(files_in(&typhoon), ["settings.json"], "emptied folders are removed");

    // With nothing left in the way, the next start finishes the move and removes the folder.
    fs::remove_file(blackbird.join("settings.json")).unwrap();
    data.migrate_legacy().unwrap();
    assert!(!typhoon.exists());
    assert_eq!(fs::read(blackbird.join("settings.json")).unwrap(), b"typhoon's");
}

#[test]
fn bb_boot_05_overridden_data_dir_never_pulls_in_typhoon() {
    let appdata = tempfile::tempdir().unwrap();
    let typhoon = appdata.path().join("Typhoon");
    fs::create_dir_all(&typhoon).unwrap();
    fs::write(typhoon.join("settings.json"), b"real").unwrap();
    let harness = appdata.path().join("harness");

    let data = DataDir::resolve(Some(appdata.path().into()), Some(harness.clone().into())).unwrap();
    data.migrate_legacy().unwrap();
    assert!(!harness.exists());
    assert!(typhoon.join("settings.json").exists());
}

#[test]
fn bb_set_06_build_log_follows_the_new_key_unless_one_exists() {
    let dir = tempfile::tempdir().unwrap();
    let data = DataDir::at(dir.path());
    data.ensure().unwrap();
    fs::write(data.build_log("zm_old"), b"old log").unwrap();
    move_build_log(&data, "zm_old", "map:zm_old").unwrap();
    assert_eq!(fs::read(data.build_log("map:zm_old")).unwrap(), b"old log");
    assert!(!data.build_log("zm_old").exists());

    fs::write(data.build_log("zm_other"), b"older").unwrap();
    fs::write(data.build_log("map:zm_other"), b"newer").unwrap();
    move_build_log(&data, "zm_other", "map:zm_other").unwrap();
    assert_eq!(fs::read(data.build_log("map:zm_other")).unwrap(), b"newer");
}
