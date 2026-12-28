use std::io::Write;
use std::sync::Mutex;

use super::*;
use crate::components::contract::CheckInfo;
use crate::components::spec::{DRAGON, STOCK_LIBRARY};
use crate::components::watch::ItemState;
use crate::runner::CliResult;

type Answer = Box<dyn Fn(&Path, &[String]) -> CliResult + Send + Sync>;

/// A runner that answers from a closure and records what it ran.
struct FakeRunner {
    answer: Answer,
    calls: Mutex<Vec<String>>,
}

impl ToolRunner for FakeRunner {
    fn run(&self, exe: &Path, args: &[String], env: &[(String, String)], _timeout: Duration) -> CliResult {
        let feed = env.iter().find(|(k, _)| k == "GSCODE_UPDATE_FEED").map(|(_, v)| v.clone()).unwrap_or_default();
        self.calls.lock().unwrap().push(format!(
            "{} {} [{feed}]",
            exe.file_name().unwrap().to_string_lossy(),
            args.join(" ")
        ));
        (self.answer)(exe, args)
    }
}

pub(crate) fn said(stdout: &str) -> CliResult {
    CliResult { started: true, exit_code: 0, stdout: stdout.into(), stderr: String::new() }
}

pub(crate) fn make_zip(path: &Path, entries: &[(&str, &[u8])]) -> String {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, bytes) in entries {
        zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
    feed::sha256_hex(path).unwrap()
}

pub(crate) fn file_url(path: &Path) -> String {
    format!("file:///{}", path.display().to_string().replace('\\', "/"))
}

/// Nothing has the components' files open.
struct Free;

impl InUseProbe for Free {
    fn in_use_reason(&self, _: &Path, _: &[&'static ComponentSpec]) -> Option<String> {
        None
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    io: ComponentIo,
    runner: Arc<FakeRunner>,
}

fn fixture(answer: Answer) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let canonical = std::fs::canonicalize(dir.path()).unwrap();
    let root = PathBuf::from(canonical.to_string_lossy().trim_start_matches("\\\\?\\"));
    let bo3 = root.join("BO3");
    std::fs::create_dir_all(bo3.join("bin")).unwrap();
    let runner = Arc::new(FakeRunner { answer, calls: Mutex::new(Vec::new()) });
    let io = ComponentIo {
        game_path: bo3.to_string_lossy().into(),
        tools_path: bo3.to_string_lossy().into(),
        registry: RegistryPaths { root: root.join("BO3ModTools") },
        download_folder: root.join("downloads"),
        log_file: Some(root.join("updates.log")),
        feed_override: None,
        dragon_override: None,
        user_agent: "blackbird/0.4.4".into(),
        runner: runner.clone(),
        busy: Arc::new(|| None),
        in_use: Arc::new(Free),
        waiter: Arc::new(ChannelWait),
    };
    Fixture { _dir: dir, root, io, runner }
}

impl Fixture {
    fn bo3(&self) -> PathBuf {
        self.root.join("BO3")
    }

    fn put(&self, relative: &str, text: &str) -> PathBuf {
        let path = self.bo3().join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    fn read(&self, relative: &str) -> Option<String> {
        std::fs::read_to_string(self.bo3().join(relative)).ok()
    }

    fn install(&self, item: &UpdateItem) -> Option<String> {
        self.io.install(item, ComponentIo::open_bundle(item).unwrap())
    }

    /// Runs the install effect on `item`, found by a check of the program that's there now.
    fn install_effect(&self, item: UpdateItem) -> Vec<ComponentEvent> {
        let replaces = feed::sha256_hex(&self.io.exe_of(item.spec)).unwrap();
        self.run(ComponentEffect::Install(UpdateItem { replaces, ..item }))
    }

    fn run(&self, effect: ComponentEffect) -> Vec<ComponentEvent> {
        let mut events = Vec::new();
        self.io.run(effect, &mut |e| events.push(e));
        events
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.root.join("updates.log")).unwrap_or_default()
    }
}

fn dragon_item(zip: &Path, digest: &str) -> UpdateItem {
    UpdateItem {
        spec: &DRAGON,
        current: Some("1.0.0".into()),
        latest: "1.0.1".into(),
        notes: None,
        page_url: None,
        bundle_url: file_url(zip),
        bundle_size: 0,
        digest: digest.into(),
        replaces: String::new(),
        bundle_path: None,
        state: ItemState::Ready,
        progress: 0.0,
        error: String::new(),
    }
}

#[test]
fn bb_comp_07_check_through_the_cli_then_download() {
    let source = tempfile::tempdir().unwrap();
    let zip = source.path().join("dragon-1.0.1-win-x64.zip");
    let digest = make_zip(&zip, &[("bin/dragon.exe", b"new dragon")]);
    let answer = format!(
        "{{\"current\":\"1.0.0\",\"latest\":\"1.0.1\",\"update_available\":true,\"bundle_url\":\"{}\",\"digest\":\"sha256:{digest}\",\"notes\":\"- Faster\"}}",
        file_url(&zip)
    );
    let fx = fixture(Box::new(
        move |_, args| if args[0] == "-check-update" { said(&answer) } else { CliResult::not_started() },
    ));
    fx.put("bin/dragon.exe", "old dragon");
    let (updates, summary) = fx.io.check_all(true);
    assert_eq!(summary, "Dragon 1.0.1 is available.");
    let update = &updates[0];
    assert_eq!((update.current.as_deref(), update.notes.as_deref()), (Some("1.0.0"), Some("• Faster")));
    assert_eq!(update.page_url.as_deref(), Some("https://github.com/Blakintosh/dragon-releases/releases/tag/v1.0.1"));
    assert_eq!(fx.runner.calls.lock().unwrap()[0], "dragon.exe -check-update -json []");

    let mut seen = Vec::new();
    let path = fx.io.download(update, &mut |p| seen.push(p)).unwrap();
    assert_eq!(path, fx.io.downloads(&DRAGON).join("dragon-1.0.1-win-x64.zip"));
    assert_eq!(seen.last(), Some(&1.0));
    // A cached download with the right digest is reused.
    std::fs::remove_file(&zip).unwrap();
    assert_eq!(fx.io.download(update, &mut |_| {}).unwrap(), path);
}

#[test]
fn bb_upd_04_component_feed_fallback_from_a_file_feed() {
    let source = tempfile::tempdir().unwrap();
    let zip = source.path().join("dragon-1.0.2-win-x64.zip");
    let digest = make_zip(&zip, &[("bin/dragon.exe", b"new")]);
    let release = format!(
        r###"{{"tag_name":"v1.0.2","body":"## 1.0.2\n- One","assets":[{{"name":"dragon-1.0.2-win-x64.zip","browser_download_url":"{}","size":3,"digest":"sha256:{digest}"}}]}}"###,
        file_url(&zip)
    );
    std::fs::write(source.path().join("dragon.json"), release).unwrap();
    let mut fx = fixture(Box::new(|_, args| match args[0].as_str() {
        "-capabilities" => said("{\"version\":\"1.0.0\",\"capabilities\":[]}"),
        _ => said("usage: dragon [options]"),
    }));
    fx.io.feed_override = Some(format!("{}/{{id}}.json", file_url(source.path())));
    fx.put("bin/dragon.exe", "old");
    let (updates, summary) = fx.io.check_all(false);
    assert_eq!(summary, "Dragon 1.0.2 is available.");
    assert_eq!(
        (updates[0].latest.as_str(), updates[0].digest.as_str(), updates[0].bundle_size),
        ("1.0.2", digest.as_str(), 3)
    );
    assert_eq!(updates[0].notes.as_deref(), Some("• One"));
    let calls = fx.runner.calls.lock().unwrap().clone();
    assert!(calls[0].ends_with(&format!("[{}/dragon.json]", file_url(source.path()))), "{calls:?}");
    assert!(
        fx.log().contains("] Components: Dragon has no update check (exit 0); reading the release feed."),
        "{}",
        fx.log()
    );
}

#[test]
fn bb_comp_07_failed_checks_are_summarised_and_logged() {
    let fx = fixture(Box::new(|_, _| said("{\"current\":\"1.0.0\",\"latest\":null,\"error\":\"feed unreachable\"}")));
    fx.put("bin/dragon.exe", "x");
    fx.put("bin/stocklib/stocklib.exe", "x");
    let (updates, summary) = fx.io.check_all(false);
    assert!(updates.is_empty());
    assert_eq!(summary, "Couldn't check for Dragon and Stock Library updates. Try again in a while.");
    assert!(fx.log().contains("Components: Automatic check of Dragon failed: feed unreachable"));

    let none = fixture(Box::new(|_, _| CliResult::not_started()));
    assert_eq!(none.io.check_all(true).1, "No updatable components are installed.");
}

#[test]
fn bb_comp_07_summaries() {
    let item = |latest: &str| UpdateItem {
        spec: &DRAGON,
        current: None,
        latest: latest.into(),
        notes: None,
        page_url: None,
        bundle_url: String::new(),
        bundle_size: 0,
        digest: String::new(),
        replaces: String::new(),
        bundle_path: None,
        state: ItemState::Available,
        progress: 0.0,
        error: String::new(),
    };
    assert_eq!(check_summary(&["Dragon", "Stock Library"], &[], &[]), "Dragon and Stock Library are up to date.");
    assert_eq!(check_summary(&["Dragon"], &[], &[]), "Dragon is up to date.");
    assert_eq!(
        check_summary(&["Dragon", "Stock Library"], &["Dragon"], &[]),
        "Stock Library is up to date. Couldn't check Dragon."
    );
    assert_eq!(
        check_summary(&["Dragon"], &[], &[item("1.0.1"), item("1.0.2")]),
        "Dragon 1.0.1 and Dragon 1.0.2 are available."
    );
}

#[test]
fn bb_comp_07_decisions() {
    let info = |latest: Option<&str>, bundle: bool, error: Option<&str>| CheckInfo {
        current: Some("1.0.0".into()),
        latest: latest.map(String::from),
        bundle_url: bundle.then(|| "https://x/b.zip".to_string()),
        digest: bundle.then(|| "ab".repeat(32)),
        error: error.map(String::from),
        ..CheckInfo::default()
    };
    let no_feed = || -> Result<FeedRelease, String> { Err("the feed isn't asked".into()) };
    assert_eq!(
        decide_update(&DRAGON, "1.0.0", Some(info(None, false, Some("offline"))), no_feed),
        Err("offline".into())
    );
    assert_eq!(decide_update(&DRAGON, "1.0.0", Some(info(None, false, None)), no_feed), Ok(None));
    assert_eq!(decide_update(&DRAGON, "1.0.0", Some(info(Some("1.0.0"), true, None)), no_feed), Ok(None));
    let found = decide_update(&DRAGON, "1.0.0", Some(info(Some("1.0.1"), true, None)), no_feed).unwrap().unwrap();
    assert_eq!((found.latest.as_str(), found.bundle_url.as_str()), ("1.0.1", "https://x/b.zip"));

    let feed = |version: &str, url: &str, digest: Option<String>| {
        let release = FeedRelease {
            version: version.into(),
            page_url: "https://p".into(),
            notes: None,
            bundle_url: url.into(),
            bundle_size: 5,
            digest,
        };
        move || Ok(release)
    };
    assert_eq!(
        decide_update(&DRAGON, "1.0.0", Some(info(Some("1.0.1"), false, None)), feed("1.0.2", "u", None)),
        Err("the feed offers 1.0.2, not 1.0.1".into())
    );
    assert_eq!(
        decide_update(&DRAGON, "1.0.0", None, feed("1.0.2", "", None)),
        Err("release 1.0.2 has no dragon-1.0.2-win-x64.zip".into())
    );
    assert_eq!(
        decide_update(&DRAGON, "1.0.0", None, feed("1.0.2", "u", None)),
        Err("release 1.0.2 has no checksum, so it can't be installed".into())
    );
    assert_eq!(decide_update(&DRAGON, "1.0.2", None, feed("1.0.2", "u", None)), Ok(None));
    let from_feed = decide_update(&DRAGON, "1.0.0", None, feed("1.0.2", "u", Some("cd".repeat(32)))).unwrap().unwrap();
    assert_eq!((from_feed.page_url.as_deref(), from_feed.bundle_size), (Some("https://p"), 5));
}

#[test]
fn bb_comp_08_download_rules() {
    let source = tempfile::tempdir().unwrap();
    let fx = fixture(Box::new(|_, _| CliResult::not_started()));
    let good = source.path().join("good.zip");
    let digest = make_zip(&good, &[("bin/dragon.exe", b"x")]);

    let mut http = dragon_item(&good, &digest);
    http.bundle_url = "http://example.com/dragon.zip".into();
    assert_eq!(fx.io.download(&http, &mut |_| {}), Err("the download isn't offered over https".into()));

    let wrong = dragon_item(&good, &"00".repeat(32));
    assert_eq!(
        fx.io.download(&wrong, &mut |_| {}),
        Err("the download didn't match its checksum, so it wasn't kept".into())
    );
    assert_eq!(std::fs::read_dir(fx.io.downloads(&DRAGON)).unwrap().count(), 0, "nothing kept, not even the .part");

    let outside = source.path().join("outside.zip");
    let d = make_zip(&outside, &[("bin/dragon.exe", b"x"), ("../evil.dll", b"x")]);
    assert_eq!(
        fx.io.download(&dragon_item(&outside, &d), &mut |_| {}),
        Err("the download has files outside the Black Ops III folder".into())
    );
    let missing = source.path().join("missing.zip");
    let d = make_zip(&missing, &[("bin/other.exe", b"x")]);
    let mut item = dragon_item(&missing, &d);
    item.latest = "1.0.3".into();
    assert_eq!(fx.io.download(&item, &mut |_| {}), Err("the download doesn't contain bin/dragon.exe".into()));
    let not_zip = source.path().join("not.zip");
    std::fs::write(&not_zip, "nope").unwrap();
    let mut item = dragon_item(&not_zip, &feed::sha256_hex(&not_zip).unwrap());
    item.latest = "1.0.4".into();
    assert_eq!(fx.io.download(&item, &mut |_| {}), Err("the download isn't a readable zip".into()));
}

fn installable(fx: &Fixture, entries: &[(&str, &[u8])]) -> UpdateItem {
    let zip = fx.root.join("bundle.zip");
    let digest = make_zip(&zip, entries);
    let mut item = dragon_item(&zip, &digest);
    item.bundle_path = Some(zip);
    item
}

#[test]
fn bb_comp_09_install_swaps_verifies_and_cleans_up() {
    let fx = fixture(Box::new(|_, args| match args[0].as_str() {
        "-capabilities" => said("{\"version\":\"1.0.1+abc\"}"),
        _ => CliResult::not_started(),
    }));
    fx.put("bin/dragon.exe", "old");
    let cache = fx.io.registry.update_cache("dragon");
    std::fs::create_dir_all(cache.parent().unwrap()).unwrap();
    std::fs::write(&cache, "{}").unwrap();
    let item = installable(&fx, &[("bin/dragon.exe", b"new"), ("readme.txt", b"ignored")]);

    assert_eq!(fx.install(&item), None);
    assert_eq!(fx.read("bin/dragon.exe").as_deref(), Some("new"));
    assert_eq!(fx.read("bin/dragon.exe.old"), None);
    assert_eq!(fx.read("readme.txt"), None);
    assert!(!cache.exists(), "the component's own cache said the old version");
    assert!(!fx.io.backups(&DRAGON).exists());
    assert!(fx.log().contains("Components: Dragon 1.0.1: ignoring readme.txt, which Dragon doesn't install."));
}

#[test]
fn bb_comp_09_an_install_that_worked_is_never_undone_later() {
    type Seen = (PathBuf, bool, Vec<std::fs::File>);
    // While the new exe is verified, another program reads the journal, so it can't be deleted.
    let seen: Arc<Mutex<Seen>> = Arc::default();
    let reader = seen.clone();
    let fx = fixture(Box::new(move |_, _| {
        use std::os::windows::fs::OpenOptionsExt as _;
        let mut seen = reader.lock().unwrap();
        let open = std::fs::OpenOptions::new().read(true).share_mode(3).open(seen.0.join("journal.json")).unwrap();
        seen.2.push(open);
        if seen.1 {
            std::fs::create_dir(seen.0.join("over")).unwrap();
        }
        said("{\"version\":\"1.0.1\"}")
    }));
    let backups = fx.io.backups(&DRAGON);
    seen.lock().unwrap().0.clone_from(&backups);
    fx.put("bin/dragon.exe", "old");
    let item = installable(&fx, &[("bin/dragon.exe", b"new")]);
    assert_eq!(fx.install(&item), None);
    fx.io.clean_leftovers().unwrap();
    assert_eq!(fx.read("bin/dragon.exe").as_deref(), Some("new"));
    seen.lock().unwrap().2.clear();
    fx.io.clean_leftovers().unwrap();
    assert_eq!(fx.read("bin/dragon.exe").as_deref(), Some("new"));
    assert!(!backups.exists());

    // When that can't be noted either, the install didn't work.
    seen.lock().unwrap().1 = true;
    fx.put("bin/dragon.exe", "old");
    let error = fx.install(&item).unwrap();
    assert!(error.starts_with("The new Dragon couldn't be kept, because its backup is in use"), "{error}");
    assert_eq!(fx.read("bin/dragon.exe").as_deref(), Some("old"));
    assert_eq!(std::fs::read_to_string(backups.join("bin/dragon.exe")).unwrap(), "old");
}

#[test]
fn a_component_that_isnt_the_one_checked_is_left_alone() {
    let fx = fixture(Box::new(|_, _| said("{\"version\":\"1.0.1\"}")));
    fx.put("sound/snd_convert.exe", "ultrasound");
    let zip = fx.root.join("u.zip");
    let digest = make_zip(&zip, &[("sound/snd_convert.exe", b"updated")]);
    let replaces = feed::sha256_hex(&fx.io.exe_of(&ULTRASOUND)).unwrap();
    let item = UpdateItem { spec: &ULTRASOUND, bundle_path: Some(zip.clone()), replaces, ..dragon_item(&zip, &digest) };
    // Steam's verify puts Treyarch's converter back while the update waits.
    fx.put("sound/snd_convert.exe", "stock");
    assert_eq!(fx.run(ComponentEffect::Install(item)), [ComponentEvent::Changed { id: "ultrasound".into() }]);
    assert_eq!(fx.read("sound/snd_convert.exe").as_deref(), Some("stock"));
}

#[test]
fn a_download_that_changed_or_is_gone_is_downloaded_again() {
    let fx = fixture(Box::new(|_, _| said("{\"version\":\"1.0.1\"}")));
    fx.put("bin/dragon.exe", "old");
    let mut item = installable(&fx, &[("bin/dragon.exe", b"reviewed")]);
    let cached = fx.io.download(&item, &mut |_| {}).unwrap();
    item.bundle_path = Some(cached.clone());
    let lost = [ComponentEvent::BundleLost { id: "dragon".into() }];

    make_zip(&cached, &[("bin/dragon.exe", b"something else")]);
    assert_eq!(fx.install_effect(item.clone()), lost);
    std::fs::remove_file(&cached).unwrap();
    assert_eq!(fx.install_effect(item.clone()), lost);
    assert_eq!(fx.read("bin/dragon.exe").as_deref(), Some("old"));
    assert!(fx.runner.calls.lock().unwrap().is_empty(), "nothing was started");

    fx.io.download(&item, &mut |_| {}).unwrap();
    assert_eq!(fx.install_effect(item), [ComponentEvent::Installed { id: "dragon".into(), error: None }]);
    assert_eq!(fx.read("bin/dragon.exe").as_deref(), Some("reviewed"));
}

#[test]
fn bb_comp_09_failed_verify_puts_the_old_files_back() {
    // The new exe deletes its own .old when it starts, as the components do: the private backup still has it.
    let fx = fixture(Box::new(|exe, _| {
        drop(std::fs::remove_file(crate::app::io::with_suffix(exe, ".old")));
        said("{\"version\":\"1.0.0\"}")
    }));
    fx.put("bin/dragon.exe", "old");
    let item = installable(&fx, &[("bin/dragon.exe", b"new")]);
    assert_eq!(
        fx.install(&item).as_deref(),
        Some("The new Dragon reports 1.0.0, not 1.0.1. The old version was put back.")
    );
    assert_eq!(fx.read("bin/dragon.exe").as_deref(), Some("old"));
    assert!(fx.log().contains(
        "Dragon 1.0.1 didn't verify after install: the new Dragon reports 1.0.0, not 1.0.1; the old files were put back"
    ));

    // Neither one that can't start nor one that hangs or crashes has proved it works.
    let hung = || CliResult { started: true, exit_code: -1, ..CliResult::default() };
    let crashed = CliResult { exit_code: 37, ..said("{\"version\":\"1.0.1\"}") };
    for (answer, problem) in [
        (CliResult::not_started(), "didn't start"),
        (hung(), "ended with an error (exit -1)"),
        (crashed, "ended with an error (exit 37)"),
    ] {
        let fx = fixture(Box::new(move |_, _| answer.clone()));
        fx.put("bin/dragon.exe", "old");
        let item = installable(&fx, &[("bin/dragon.exe", b"new")]);
        assert_eq!(fx.install(&item), Some(format!("The new Dragon {problem}. The old version was put back.")));
        assert_eq!(fx.read("bin/dragon.exe").as_deref(), Some("old"));
        assert_eq!(fx.read("bin/dragon.exe.new"), None);
    }
}

#[test]
fn bb_comp_09_an_install_that_cant_start_changes_nothing() {
    let fx = fixture(Box::new(|_, _| said("{}")));
    fx.put("bin/dragon.exe", "old");
    let item = installable(&fx, &[("bin/other.exe", b"x")]);
    assert_eq!(fx.install(&item).as_deref(), Some("The update doesn't contain bin/dragon.exe. Nothing was changed."));
    assert_eq!(fx.read("bin/dragon.exe").as_deref(), Some("old"));

    // A folder where the .new file should go makes the staging fail.
    std::fs::create_dir_all(fx.bo3().join("bin/dragon.exe.new")).unwrap();
    let error = fx.install(&installable(&fx, &[("bin/dragon.exe", b"new")])).unwrap();
    assert!(error.ends_with("Nothing was changed."), "{error}");
    assert_eq!(fx.read("bin/dragon.exe").as_deref(), Some("old"));
}

/// Opens `path` as a program that shares it for reading only: it can be neither renamed nor replaced.
fn hold(path: &Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt as _;
    std::fs::OpenOptions::new().read(true).share_mode(1).open(path).unwrap()
}

fn ultrasound_item(fx: &Fixture) -> UpdateItem {
    let zip = fx.root.join("u.zip");
    let digest = make_zip(&zip, &[("sound/snd_convert.exe", b"new"), ("sound/libFLAC.dll", b"new library")]);
    UpdateItem { spec: &ULTRASOUND, bundle_path: Some(zip.clone()), ..dragon_item(&zip, &digest) }
}

#[test]
fn bb_comp_09_a_locked_file_rolls_everything_back() {
    let fx = fixture(Box::new(|_, _| CliResult::not_started()));
    let exe = fx.put("sound/snd_convert.exe", "old");
    let library = fx.put("sound/libFLAC.dll", "old library");
    // The exe goes in first, then the library can't. Only a file that was replaced and put back loses its date.
    let date = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    std::fs::OpenOptions::new().write(true).open(&exe).unwrap().set_modified(date).unwrap();
    let held = hold(&library);
    let error = fx.install(&ultrasound_item(&fx)).unwrap();
    assert!(error.ends_with("Nothing was changed."), "{error}");
    drop(held);
    assert_ne!(std::fs::metadata(&exe).unwrap().modified().unwrap(), date, "the exe was never replaced");
    assert_eq!(fx.read("sound/snd_convert.exe").as_deref(), Some("old"));
    assert_eq!(fx.read("sound/libFLAC.dll").as_deref(), Some("old library"));
    assert_eq!(std::fs::read_dir(fx.bo3().join("sound")).unwrap().count(), 2, "no .new or .old left");
    assert!(!fx.io.backups(&ULTRASOUND).exists());
}

#[test]
fn an_update_that_couldnt_be_undone_is_undone_later() {
    let fx = fixture(Box::new(|exe, _| {
        // As the components do when they start.
        std::fs::remove_file(crate::app::io::with_suffix(exe, ".old")).ok();
        said("{\"version\":\"1.0.0\"}")
    }));
    let library = fx.put("sound/libFLAC.dll", "old library");
    fx.put("sound/snd_convert.exe", "old");

    // An install cut off with a replaced file still open in another program, and a file it added.
    let backups = fx.io.backups(&ULTRASOUND);
    let mut journal = super::super::journal::Journal::default();
    let digest = |text: &str| feed::sha256_of(&mut text.as_bytes()).unwrap();
    journal.keep(&backups, "sound/libFLAC.dll", &library, digest("new library")).unwrap();
    let added = fx.bo3().join("bin/added.dll");
    journal.keep(&backups, "bin/added.dll", &added, digest("new")).unwrap();
    journal.write(&backups).unwrap();
    std::fs::write(&library, "new library").unwrap();
    std::fs::write(&added, "new").unwrap();
    let held = hold(&library);
    fx.io.clean_leftovers().unwrap();
    let error = Some("An earlier update of Ultrasound couldn't be undone yet. Close it, then try again.".into());
    assert_eq!(fx.install_effect(ultrasound_item(&fx)), [ComponentEvent::Installed { id: "ultrasound".into(), error }]);
    assert_eq!(std::fs::read_to_string(backups.join("sound/libFLAC.dll")).unwrap(), "old library");
    drop(held);

    // A build started, or the component runs: nothing is put back under them, and the check waits for the build.
    let mut busy = fx.io.clone();
    busy.busy = Arc::new(|| Some("a build is running".to_string()));
    let mut events = Vec::new();
    busy.run(ComponentEffect::RunChecks { user_asked: false }, &mut |e| events.push(e));
    assert_eq!(events, [ComponentEvent::BusyProbed(Some("a build is running".into()))]);
    let mut open = fx.io.clone();
    open.in_use = Arc::new(Open("ultrasound"));
    open.clean_leftovers().unwrap();
    // Another install has nothing to undo.
    let mut other = fx.io.clone();
    other.game_path = fx.root.join("Other").to_string_lossy().into();
    other.tools_path.clone_from(&other.game_path);
    std::fs::create_dir_all(&other.game_path).unwrap();
    other.clean_leftovers().unwrap();
    assert_eq!(fx.read("sound/libFLAC.dll").as_deref(), Some("new library"));

    fx.io.clean_leftovers().unwrap();
    assert_eq!(fx.read("sound/libFLAC.dll").as_deref(), Some("old library"));
    assert!(!added.exists() && !backups.exists());
}

#[test]
fn undoing_an_update_leaves_a_repaired_file_alone() {
    let held = Arc::new(Mutex::new(None));
    let holder = held.clone();
    let fx = fixture(Box::new(move |exe, _| {
        *holder.lock().unwrap() = Some(hold(exe));
        said("{\"version\":\"1.0.0\"}")
    }));
    fx.put("sound/snd_convert.exe", "old Ultrasound");
    let events = fx.install_effect(ultrasound_item(&fx));
    assert!(
        matches!(&events[..], [ComponentEvent::Installed { error: Some(why), .. }] if why.contains("couldn't be put back")),
        "{events:?}"
    );
    drop(held.lock().unwrap().take());

    // Steam's verify puts Treyarch's converter back. The library the update added is still the update's.
    fx.put("sound/snd_convert.exe", "stock");
    let check = || fx.run(ComponentEffect::RunChecks { user_asked: false });
    let kept = fx.io.backups(&ULTRASOUND).with_file_name("kept-1");
    let none = "No updatable components are installed.";
    let summary = format!(
        "{none} Some of Ultrasound's files were changed after an update that didn't finish, so Blackbird left them \
         alone and kept the old versions in {}.",
        kept.display()
    );
    assert_eq!(check(), [ComponentEvent::Checked { updates: vec![], summary }]);
    assert_eq!(fx.read("sound/snd_convert.exe").as_deref(), Some("stock"));
    assert_eq!(fx.read("sound/libFLAC.dll"), None);
    assert_eq!(std::fs::read_to_string(kept.join("sound/snd_convert.exe")).unwrap(), "old Ultrasound");

    // It is over: the next check has nothing to undo or say.
    assert_eq!(check(), [ComponentEvent::Checked { updates: vec![], summary: none.into() }]);
    assert_eq!(fx.read("sound/snd_convert.exe").as_deref(), Some("stock"));
}

/// This component runs.
struct Open(&'static str);

impl InUseProbe for Open {
    fn in_use_reason(&self, _: &Path, specs: &[&'static ComponentSpec]) -> Option<String> {
        specs.iter().any(|s| s.id == self.0).then(|| "Dragon is linking right now.".into())
    }
}

#[test]
fn each_install_looks_at_what_is_open_first() {
    let mut fx = fixture(Box::new(|_, _| said("{\"version\":\"1.0.1\"}")));
    fx.io.in_use = Arc::new(Open("dragon"));
    fx.put("bin/dragon.exe", "old");
    let item = installable(&fx, &[("bin/dragon.exe", b"new")]);
    let events = fx.install_effect(item);
    let error = Some("Dragon is linking right now.".to_string());
    assert_eq!(events, [ComponentEvent::Installed { id: "dragon".into(), error }]);
    assert_eq!(fx.read("bin/dragon.exe").as_deref(), Some("old"));
}

#[test]
fn bb_comp_06_stock_library_plugin_rules() {
    let zip_entries: &[(&str, &[u8])] = &[
        ("bin/stocklib/stocklib.exe", b"new"),
        ("bin/plugins/StockLibrary/StockLibrary.dll", b"plugin"),
        ("bin/plugins/StockLibrary/StockLibrary.ini", b"defaults"),
    ];
    let make = |fx: &Fixture| {
        let zip = fx.root.join("s.zip");
        let digest = make_zip(&zip, zip_entries);
        UpdateItem {
            spec: &STOCK_LIBRARY,
            current: Some("1.0.0".into()),
            latest: "1.0.1".into(),
            notes: None,
            page_url: None,
            bundle_url: file_url(&zip),
            bundle_size: 0,
            digest,
            replaces: String::new(),
            bundle_path: Some(zip),
            state: ItemState::Ready,
            progress: 0.0,
            error: String::new(),
        }
    };
    // Without MTPlugins the plugin isn't installed.
    let fx = fixture(Box::new(|_, _| said("{\"current\":\"1.0.1\"}")));
    fx.put("bin/stocklib/stocklib.exe", "old");
    assert_eq!(fx.install(&make(&fx)), None);
    assert_eq!(fx.read("bin/stocklib/stocklib.exe").as_deref(), Some("new"));
    assert_eq!(fx.read("bin/plugins/StockLibrary/StockLibrary.dll"), None);

    // With it, the plugin goes in and a user's .ini is kept.
    let fx = fixture(Box::new(|_, _| said("{\"current\":\"1.0.1\"}")));
    fx.put("bin/stocklib/stocklib.exe", "old");
    fx.put("bin/plugins/RadiantPlugins.dll", "host");
    fx.put("bin/plugins/StockLibrary/StockLibrary.ini", "mine");
    assert_eq!(fx.install(&make(&fx)), None);
    assert_eq!(fx.read("bin/plugins/StockLibrary/StockLibrary.dll").as_deref(), Some("plugin"));
    assert_eq!(fx.read("bin/plugins/StockLibrary/StockLibrary.ini").as_deref(), Some("mine"));
}

#[test]
fn bb_comp_09_cleans_leftovers_before_a_check() {
    let fx = fixture(Box::new(|_, _| CliResult::not_started()));
    fx.put("bin/dragon.exe", "new");
    fx.put("sound/libFLAC.dll", "new");
    fx.put("bin/dragon.exe.old", "x");
    fx.put("bin/stocklib/stocklib.exe.new", "x");
    fx.put("sound/libFLAC.dll.old", "x");
    fx.put("bin/keep.old", "x");
    fx.run(ComponentEffect::RunChecks { user_asked: false });
    assert_eq!(
        (fx.read("bin/dragon.exe.old"), fx.read("bin/stocklib/stocklib.exe.new"), fx.read("sound/libFLAC.dll.old")),
        (None, None, None)
    );
    assert!(fx.read("bin/keep.old").is_some());
    assert_eq!(fx.read("bin/dragon.exe").as_deref(), Some("new"));

    // Blackbird 1.0's swap, cut off between its two renames, is undone. A file that is there is never replaced.
    std::fs::rename(fx.bo3().join("bin/dragon.exe"), fx.bo3().join("bin/dragon.exe.old")).unwrap();
    fx.put("bin/stocklib/stocklib.exe", "new");
    fx.put("bin/stocklib/stocklib.exe.old", "old");
    fx.put("bin/plugins/StockLibrary/StockLibrary.dll.new", "new plugin");
    fx.io.clean_leftovers().unwrap();
    assert_eq!(fx.read("bin/dragon.exe").as_deref(), Some("new"));
    assert_eq!(fx.read("bin/stocklib/stocklib.exe").as_deref(), Some("new"));
    assert_eq!(fx.read("bin/stocklib/stocklib.exe.old"), None);
    assert_eq!(fx.read("bin/plugins/StockLibrary/StockLibrary.dll.new"), None);
}

#[test]
fn bb_comp_10_blockers() {
    let mut fx = fixture(Box::new(|_, _| CliResult::not_started()));
    assert_eq!(fx.io.blocker(&[]), None);
    fx.io.busy = Arc::new(|| Some("a build is running".to_string()));
    assert_eq!(
        fx.io.blocker(&["dragon".into()]).as_deref(),
        Some("A build is running. It installs when that finishes.")
    );

    let root = fx.bo3();
    let runs = |names: &'static [&'static str]| move |name: &str, _: &Path| names.contains(&name);
    assert_eq!(
        in_use_reason_with(&root, &[&DRAGON], &runs(&["dragon"])).as_deref(),
        Some("Dragon is linking right now. It installs when the link finishes.")
    );
    assert_eq!(
        in_use_reason_with(&root, &[&ULTRASOUND], &runs(&["snd_convert"])).as_deref(),
        Some("Ultrasound is converting sounds right now. It installs when that finishes.")
    );
    assert_eq!(
        in_use_reason_with(&root, &[&STOCK_LIBRARY], &runs(&["stocklib"])).as_deref(),
        Some("Apex or Radiant has the Stock Library open. Close them to update it, or wait here.")
    );
    assert_eq!(
        in_use_reason_with(&root, &[&STOCK_LIBRARY], &runs(&["radiant_modtools"])),
        None,
        "no plugin host, no plugin"
    );
    fx.put("bin/plugins/RadiantPlugins.dll", "host");
    assert_eq!(
        in_use_reason_with(&root, &[&STOCK_LIBRARY], &runs(&["radiant_modtools"])).as_deref(),
        Some("Radiant has the Stock Library plugin open. Close it to update, or wait here.")
    );
    // The real probe: nothing named like this runs here.
    fx.io.busy = Arc::new(|| None);
    fx.io.in_use = Arc::new(ProcessInUse);
    assert_eq!(fx.io.blocker(&["dragon".into(), "stocklib".into(), "ultrasound".into()]), None);
}

#[test]
fn bb_comp_04_ultrasound_rule() {
    use crate::win32::VersionInfo;
    let exe = Path::new("C:\\BO3\\sound\\snd_convert.exe");
    let named = |product: &str, company: &str| VersionInfo {
        product_name: Some(product.into()),
        company_name: Some(company.into()),
        ..VersionInfo::default()
    };
    assert!(ultrasound_rule(&named("ULTRASOUND", ""), None, exe));
    assert!(!ultrasound_rule(&named("snd_convert", "Treyarch"), Some("C:\\BO3\\sound\\snd_convert.exe"), exe));
    assert!(!ultrasound_rule(
        &VersionInfo { legal_copyright: Some("(c) Activision".into()), ..VersionInfo::default() },
        None,
        exe
    ));
    assert!(ultrasound_rule(&VersionInfo::default(), Some("c:/bo3/sound/SND_CONVERT.exe"), exe));
    assert!(!ultrasound_rule(&VersionInfo::default(), Some("C:\\other\\snd_convert.exe"), exe));
    assert!(!ultrasound_rule(&VersionInfo::default(), None, exe));
}
