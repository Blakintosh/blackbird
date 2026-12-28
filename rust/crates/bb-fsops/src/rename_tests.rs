use super::*;
use crate::workshop::{WorkshopItem, read_profiles, read_workshop_json};

const ZONE: &[u8] = b"\xEF\xBB\xBF>mode,zm\r\nscriptparsetree,scripts/zm/zm_test.gsc\r\nscriptparsetree,scripts/zm/zm_testing_util.gsc\r\n";
const SCRIPT_ANSI: &[u8] = b"// caf\xE9 zm_test\r\n#define ZM_TEST_MAX 4\r\n#using scripts\\zm\\zm_testing_util;\r\nfunction zm_test_main() { level.zm_test = \"Zm_Test\"; }\r\n";
const UTIL: &[u8] = b"function zm_testing_util() {}\n";
const BINARY: &[u8] = b"RIFF zm_test \x00\xFF";
const MAP: &[u8] = b"iwmap 4\r\n\"script\" \"zm_test\"\r\n";

struct Fixture {
    _dir: tempfile::TempDir,
    game: PathBuf,
}

fn put(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("game");
    let p = game.join(r"usermaps\zm_test");
    put(&p.join(r"zone_source\zm_test.zone"), ZONE);
    put(&p.join(r"scripts\zm\zm_test.gsc"), SCRIPT_ANSI);
    put(&p.join(r"scripts\zm\zm_testing_util.gsc"), UTIL);
    put(&p.join(r"sound\zm_test\a.wav"), BINARY);
    put(&p.join(r"zone\zm_test.xpak"), b"xpak");
    put(&p.join("build.log"), b"log zm_test");
    put(&p.join(r"workshop_media\thumb.png"), b"png");
    put(
        &p.join(r"zone\workshop.json"),
        br#"{"PublisherID":"555","Title":"Test","Type":"map","FolderName":"zm_test","Tags":"Zombies","Visibility":"Public"}"#,
    );
    put(
        &p.join("workshop.profiles.json"),
        br#"{"activeProfileId":"beta","profiles":[{"id":"stable","name":"Stable","workshopJson":{"PublisherID":"555","Title":"Test","FolderName":"zm_test","Type":"map"}},{"id":"beta","name":"Beta","workshopJson":{"PublisherID":"777","Title":"Test beta","FolderName":"zm_test","Type":"map"}}]}"#,
    );
    // Older than the versions file, which is what says what the active version is.
    let older = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    fs::File::options().write(true).open(p.join(r"zone\workshop.json")).unwrap().set_modified(older).unwrap();
    put(&game.join(r"map_source\zm\zm_test.map"), MAP);
    Fixture { _dir: dir, game }
}

fn tree(root: &Path) -> Vec<String> {
    let (files, _) = crate::walk::entries_recursive(root).unwrap();
    let mut out: Vec<String> = files.iter().map(|f| f.strip_prefix(root).unwrap().display().to_string()).collect();
    out.sort();
    out
}

fn change<'a>(f: &'a Fixture, folder: &'a Path, old: &'a str, new: &'a str, display: &'a str) -> ProjectChange<'a> {
    ProjectChange { game: &f.game, kind: ProjectKind::Map, folder, old_name: old, new_name: new, display_name: display }
}

#[test]
fn bb_ops_04_rename_replaces_tokens_in_files_and_names() {
    let f = fixture();
    let folder = f.game.join(r"usermaps\zm_test");

    let renamed = rename_project(&change(&f, &folder, "zm_test", " zm_castle ", "Castle")).unwrap().renamed().unwrap();

    let target = f.game.join(r"usermaps\zm_castle");
    assert!(renamed.partial.is_none(), "{:?}", renamed.partial);
    assert_eq!(renamed.folder, target);
    assert_eq!(renamed.old_key.as_str(), "map:zm_test");
    assert_eq!(renamed.new_key.as_str(), "map:zm_castle");
    assert_eq!(renamed.quick_launch_map, Some(("zm_test".to_owned(), "zm_castle".to_owned())));
    assert!(!folder.exists());
    assert_eq!(
        tree(&target),
        [
            "build.log",
            r"scripts\zm\zm_castle.gsc",
            r"scripts\zm\zm_testing_util.gsc",
            r"sound\zm_castle\a.wav",
            "workshop.profiles.json",
            r"workshop_media\thumb.png",
            "zone\\workshop.json",
            r"zone\zm_castle.xpak",
            r"zone_source\zm_castle.zone",
        ]
    );
    let read = |p: &str| fs::read(target.join(p)).unwrap();
    assert_eq!(
        read(r"zone_source\zm_castle.zone"),
        b"\xEF\xBB\xBF>mode,zm\r\nscriptparsetree,scripts/zm/zm_castle.gsc\r\nscriptparsetree,scripts/zm/zm_testing_util.gsc\r\n"
    );
    assert_eq!(
        read(r"scripts\zm\zm_castle.gsc"),
        b"// caf\xE9 zm_castle\r\n#define ZM_CASTLE_MAX 4\r\n#using scripts\\zm\\zm_testing_util;\r\nfunction zm_castle_main() { level.zm_castle = \"zm_castle\"; }\r\n"
    );
    assert_eq!(read(r"scripts\zm\zm_testing_util.gsc"), UTIL);
    assert_eq!(read(r"sound\zm_castle\a.wav"), BINARY);
    assert_eq!(read("build.log"), b"log zm_test", "a .log isn't text-like");

    // The map source follows, renamed inside too.
    assert!(!f.game.join(r"map_source\zm\zm_test.map").exists());
    assert_eq!(
        fs::read(f.game.join(r"map_source\zm\zm_castle.map")).unwrap(),
        b"iwmap 4\r\n\"script\" \"zm_castle\"\r\n"
    );

    // Workshop identity stays; folder name, type and title follow.
    let zone = target.join("zone");
    let json = read_workshop_json(&zone).unwrap();
    assert_eq!(
        json,
        WorkshopItem {
            publisher_id: "777".into(),
            title: "Castle".into(),
            kind: "map".into(),
            folder_name: "zm_castle".into(),
            ..WorkshopItem::default()
        },
        "workshop.json becomes the active version"
    );
    let profiles = read_profiles(&zone);
    let ids: Vec<(&str, &str, &str)> = profiles
        .profiles
        .iter()
        .map(|p| {
            let w = p.workshop_json.as_ref().unwrap();
            (w.publisher_id.as_str(), w.folder_name.as_str(), w.title.as_str())
        })
        .collect();
    assert_eq!(ids, [("555", "zm_castle", "Castle"), ("777", "zm_castle", "Castle")]);
}

#[test]
fn bb_ops_04_case_only_rename_goes_through_a_temporary_name() {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("game");
    let folder = game.join(r"usermaps\zm_Test");
    put(&folder.join(r"zone_source\zm_Test.zone"), b"scriptparsetree,scripts/zm_Test.gsc\n");
    let f = Fixture { _dir: dir, game };

    let outcome = rename_project(&change(&f, &folder, "zm_Test", "zm_test", "")).unwrap();

    let renamed = outcome.renamed().unwrap();
    assert!(renamed.partial.is_none());
    let names: Vec<String> = fs::read_dir(f.game.join("usermaps"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["zm_test"]);
    let zone_source = f.game.join(r"usermaps\zm_test\zone_source");
    let names: Vec<String> =
        fs::read_dir(&zone_source).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["zm_test.zone"]);
    assert_eq!(fs::read(zone_source.join("zm_test.zone")).unwrap(), b"scriptparsetree,scripts/zm_test.gsc\n");

    assert!(matches!(rename_project(&change(&f, &zone_source, "x", "x", "")), Ok(RenameOutcome::SameName)));
}

#[test]
fn bb_ops_04_rename_is_refused_before_anything_moves() {
    let f = fixture();
    let folder = f.game.join(r"usermaps\zm_test");
    put(&f.game.join(r"map_source\zm\zm_other.map"), b"other");
    let error = rename_project(&change(&f, &folder, "zm_test", "zm_other", "")).unwrap_err();
    assert_eq!(error.to_string(), "map_source\\zm\\zm_other.map already exists. Move or rename that file first.");
    assert!(folder.is_dir());

    fs::create_dir_all(f.game.join(r"usermaps\zm_taken")).unwrap();
    let error = rename_project(&change(&f, &folder, "zm_test", "zm_taken", "")).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!("A project folder already exists at {}.", f.game.join(r"usermaps\zm_taken").display())
    );

    let missing = f.game.join(r"usermaps\zm_gone");
    assert!(matches!(rename_project(&change(&f, &missing, "zm_gone", "zm_x", "")), Err(ChangeError::FolderMissing(_))));
}

#[test]
fn bb_ops_04_a_file_that_cant_be_changed_puts_everything_back() {
    let f = fixture();
    let folder = f.game.join(r"usermaps\zm_test");
    let read = |root: &Path| tree(root).into_iter().map(|p| (fs::read(root.join(&p)).unwrap(), p)).collect::<Vec<_>>();
    let before = read(&f.game);
    // The last file touched is the read-only one: the folder, its files and their names have all changed by then.
    let locked = f.game.join(r"map_source\zm\zm_test.map");
    let mut permissions = fs::metadata(&locked).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&locked, permissions.clone()).unwrap();

    let error = rename_project(&change(&f, &folder, "zm_test", "zm_castle", "")).unwrap_err();

    #[allow(clippy::permissions_set_readonly_false, reason = "Windows: clears the read-only attribute only")]
    permissions.set_readonly(false);
    fs::set_permissions(&locked, permissions).unwrap();
    assert!(matches!(&error, ChangeError::Io { path, .. } if path == &locked), "{error:?}");
    assert!(error.to_string().ends_with("(zm_test.map)"), "{error}");
    assert_eq!(read(&f.game), before);
}

#[test]
fn bb_ops_05_duplicate_skips_generated_files_and_resets_workshop_identity() {
    let f = fixture();
    let folder = f.game.join(r"usermaps\zm_test");
    let before = tree(&folder);

    let duplicated = duplicate_project(&change(&f, &folder, "zm_test", "zm_copy", "")).unwrap();

    let target = f.game.join(r"usermaps\zm_copy");
    assert_eq!(duplicated.folder, target);
    assert_eq!(duplicated.new_key.as_str(), "map:zm_copy");
    assert_eq!(duplicated.map_source, Some(f.game.join(r"map_source\zm\zm_copy.map")));
    assert_eq!(tree(&folder), before, "the original is untouched");
    assert_eq!(
        tree(&target),
        [
            r"scripts\zm\zm_copy.gsc",
            r"scripts\zm\zm_testing_util.gsc",
            r"sound\zm_copy\a.wav",
            "zone\\workshop.json",
            r"zone_source\zm_copy.zone",
        ]
    );
    assert_eq!(
        fs::read(target.join(r"scripts\zm\zm_copy.gsc")).unwrap(),
        b"// caf\xE9 zm_copy\r\n#define ZM_COPY_MAX 4\r\n#using scripts\\zm\\zm_testing_util;\r\nfunction zm_copy_main() { level.zm_copy = \"zm_copy\"; }\r\n"
    );
    assert_eq!(fs::read(f.game.join(r"map_source\zm\zm_copy.map")).unwrap(), b"iwmap 4\r\n\"script\" \"zm_copy\"\r\n");
    assert!(f.game.join(r"map_source\zm\zm_test.map").is_file());
    assert_eq!(
        read_workshop_json(&target.join("zone")).unwrap(),
        WorkshopItem {
            publisher_id: String::new(),
            title: "zm_copy".into(),
            kind: "map".into(),
            folder_name: "zm_copy".into(),
            tags: "Zombies".into(),
            visibility: "Public".into(),
            ..WorkshopItem::default()
        }
    );

    let error = duplicate_project(&change(&f, &folder, "zm_test", "zm_copy", "")).unwrap_err();
    assert!(matches!(error, ChangeError::TargetExists(_)));
}

#[test]
fn what_dragon_deployed_follows_a_renamed_or_copied_project() {
    let f = fixture();
    let folder = f.game.join(r"usermaps\zm_test");
    put(&folder.join(r"zone\livewire.dll"), b"MZ");
    let file = serde_json::json!({
        "module": "Livewire", "file": "livewire.dll", "zone": folder.join("zone"), "dev_only": true
    });
    put(&folder.join("linker.lock"), serde_json::json!({"deployed": {"files": [file]}}).to_string().as_bytes());
    let zone = |project: &Path| {
        let lock: serde_json::Value = serde_json::from_slice(&fs::read(project.join("linker.lock")).unwrap()).unwrap();
        PathBuf::from(lock["deployed"]["files"][0]["zone"].as_str().unwrap())
    };

    let copy = duplicate_project(&change(&f, &folder, "zm_test", "zm_copy", "")).unwrap().folder;
    let renamed = rename_project(&change(&f, &folder, "zm_test", "zm_castle", "")).unwrap().renamed().unwrap().folder;
    for project in [copy, renamed] {
        assert_eq!(zone(&project), project.join("zone"));
        assert_eq!(linker_lock::deployed(&project).dev_only, ["livewire.dll"]);
    }
}

#[test]
fn bb_ops_05_a_failed_duplicate_removes_its_copy() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let f = fixture();
    let folder = f.game.join(r"usermaps\zm_test");

    // A file open elsewhere without sharing: the copy fails part-way and is removed again.
    let held = fs::OpenOptions::new().read(true).share_mode(0).open(folder.join(r"sound\zm_test\a.wav")).unwrap();
    let error = duplicate_project(&change(&f, &folder, "zm_test", "zm_copy", "")).unwrap_err();
    drop(held);
    assert!(matches!(error, ChangeError::Io { .. }));
    assert!(!f.game.join(r"usermaps\zm_copy").exists());
    assert!(!f.game.join(r"map_source\zm\zm_copy.map").exists());

    // Two files that would become one: neither is lost to the other.
    put(&folder.join(r"sound\zm_test.wav"), b"A");
    put(&folder.join(r"sound\zm_copy.wav"), b"B");
    let error = duplicate_project(&change(&f, &folder, "zm_test", "zm_copy", "")).unwrap_err();
    assert!(matches!(error, ChangeError::Io { source, .. } if source.kind() == io::ErrorKind::AlreadyExists));
    assert!(!f.game.join(r"usermaps\zm_copy").exists());
    fs::remove_file(folder.join(r"sound\zm_copy.wav")).unwrap();

    // An unreadable workshop.json in the original: the copy's is deleted, not kept with the original's ID.
    put(&folder.join(r"zone\workshop.json"), b"{ broken");
    let duplicated = duplicate_project(&change(&f, &folder, "zm_test", "zm_copy", "")).unwrap();
    assert!(!duplicated.folder.join(r"zone\workshop.json").exists());

    // A map source already where the copy's would go stops it before anything is copied.
    put(&f.game.join(r"map_source\zm\zm_two.map"), b"theirs");
    let error = duplicate_project(&change(&f, &folder, "zm_test", "zm_two", "")).unwrap_err();
    assert!(matches!(error, ChangeError::MapSourceConflict(_)));
    assert!(!f.game.join(r"usermaps\zm_two").exists());
}
