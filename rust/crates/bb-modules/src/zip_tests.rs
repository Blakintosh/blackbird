#![allow(clippy::unwrap_used)]
//! Install from ZIP, the shared setup lock, and the default first-party catalogue.
use super::*;
use std::io::Write as _;
use std::path::PathBuf;

const REAL_WEAPON_TECH: &str = "../../../../weapon-tech/dist/weapon-tech-0.1.1-win-x64.zip";

fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let mut w = zip::ZipWriter::new(fs::File::create(path).unwrap());
    for (name, data) in entries {
        w.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(data).unwrap();
    }
    drop(w.finish().unwrap());
}

fn file(path: &str, data: &[u8]) -> Value {
    json!({"path":path,"size":data.len(),"sha256":gsi_facts::sha256_bytes(data)})
}

/// A stand-in for weapon-tech's packed release: the same layout, runtime and Apex contribution.
fn weapon_tech_fixture(dir: &Path, name: &str) -> PathBuf {
    let files: [(&str, &[u8]); 5] = [
        ("bin/weapon-tech/weapon_tech.dll", b"MZ weapon tech"),
        ("bin/weapon-tech/weapon_tech.cfg", b"# cfg"),
        ("bin/weapon-tech/apex/extension.json", b"{}"),
        ("bin/weapon-tech/apex/weapon_tech_sim.dll", b"MZ sim"),
        ("share/raw/shaders_stable/blak/blak_scope_lens.hlsl", b"float4 main() : SV_Target { return 0; }"),
    ];
    let manifest = json!({"schema":SCHEMA,"release":"weapon-tech","repo":"Blakintosh/weapon-tech","version":"0.1.1",
        "components":[{"id":"weapon-tech","name":"Weapon Tech","summary":"Test","register":true,
            "busy":["BlackOps3.exe","Apex.exe"],
            "provides":["runtime.weapon-tech@1","apex.ext.weapon-tech@1"],
            "files":files.iter().map(|(p, d)| file(p, d)).collect::<Vec<_>>(),
            "runtime":{"api":1,"scope":"both","exes":["enhanced","retail"],
                "dll":{"source":"bin/weapon-tech/weapon_tech.dll","deployName":"weapon_tech.dll"},
                "loader":{"mode":"standard","rawfile":"ui/t7/utility/weapon_tech_loader.lua","export":"init","args":[true],
                    "expectReturn":"truthy","phase":"normal","order":200}},
            "contributes":{"apex":{"api":1,"extensionDir":"bin/weapon-tech/apex"},
                "blackbird":{"api":1,"projectKey":"weapontech",
                    "settings":[{"id":"enabled","type":"boolean","scope":"project","default":false,"label":"Weapon Tech"}],
                    "build":[{"stage":"link","when":{"setting":"enabled","equals":true},
                        "effect":{"type":"runtimeModule","module":"weapon-tech"}}]}}}]});
    let text = manifest.to_string();
    let mut entries: Vec<(&str, &[u8])> = files.to_vec();
    entries.push(("weapon-tech.json", text.as_bytes()));
    let path = dir.join(name);
    write_zip(&path, &entries);
    path
}

struct Rig {
    _temp: tempfile::TempDir,
    root: PathBuf,
    local: PathBuf,
    dir: PathBuf,
}

fn rig() -> Rig {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("BO3");
    let local = temp.path().join("local");
    let dir = temp.path().join("zips");
    for d in [&root, &local, &dir] {
        fs::create_dir_all(d).unwrap();
    }
    Rig { root, local, dir, _temp: temp }
}

impl Rig {
    fn manager(&self) -> Manager {
        Manager {
            root: self.root.clone(),
            local: self.local.clone(),
            contributions: ContributionCatalogue::load(&self.local, &self.root),
            catalogue: Catalogue::default(),
            running: Some(Default::default()),
        }
    }
}

fn install_and_uninstall(zip: &Path) {
    let rig = rig();
    let manager = rig.manager();
    let summary = manager.inspect_zip(zip).unwrap();
    assert!(summary.can_install(), "{:?}", summary.problems);
    assert_eq!((summary.release.as_str(), summary.version.as_str()), ("weapon-tech", "0.1.1"));
    assert_eq!(summary.modules[0].id, "weapon-tech");
    assert_eq!(summary.modules[0].installed, None);
    assert_eq!(summary.steps, vec!["Install weapon-tech 0.1.1".to_string()]);
    // Inspecting changes nothing.
    assert!(!rig.root.join("bin").exists());

    manager.install_zip(zip).unwrap();
    for f in [
        "bin/weapon-tech/weapon_tech.dll",
        "bin/weapon-tech/apex/extension.json",
        "bin/weapon-tech/apex/weapon_tech_sim.dll",
        "share/raw/shaders_stable/blak/blak_scope_lens.hlsl",
    ] {
        assert!(rig.root.join(f).is_file(), "{f} wasn't installed");
    }
    let receipt_path = gsi_engine::Store::new(&rig.local).path(&rig.root, &ComponentId::new("weapon-tech").unwrap());
    let receipt: Value = serde_json::from_slice(&fs::read(&receipt_path).unwrap()).unwrap();
    assert_eq!(receipt["schema"], gsi_engine::RECEIPT_SCHEMA);
    assert_eq!(gsi_engine::RECEIPT_SCHEMA, "bo3mt.receipt/3");
    assert_eq!(receipt["version"], "0.1.1");
    let record = gsi_engine::record_path(&rig.local, &rig.root, "weapon-tech");
    assert!(record.starts_with(rig.local.join("BO3ModTools").join("components").join(gsi_facts::install_hash(&rig.root))));
    let record: Value = serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
    assert_eq!(record["contributes"]["apex"]["extensionDir"], "bin/weapon-tech/apex");
    assert_eq!(record["runtime"]["dll"]["deployName"], "weapon_tech.dll");
    assert_eq!(record["version"], "0.1.1");

    // Blackbird picks it up at once: managed, with its build-bar setting.
    let manager = rig.manager();
    assert_eq!(manager.contributions.managed["weapon-tech"], "0.1.1");
    assert_eq!(manager.inspect()[0].state, "Installed");
    let settings = ModuleSettings::new();
    let ctx = Context { kind: ProjectKind::Mod, ship: false, settings: &settings };
    assert!(manager.contributions.controls(ctx, false).iter().any(|c| c.module == "weapon-tech" && c.id == "enabled"));
    // Inspecting again knows what's there.
    assert_eq!(manager.inspect_zip(zip).unwrap().modules[0].installed.as_deref(), Some("0.1.1"));

    manager.apply("weapon-tech", true).unwrap();
    assert!(!rig.root.join("bin/weapon-tech").exists() || fs::read_dir(rig.root.join("bin/weapon-tech")).unwrap().next().is_none());
    assert!(!rig.root.join("bin/weapon-tech/weapon_tech.dll").exists());
    assert!(!rig.root.join("share/raw/shaders_stable/blak/blak_scope_lens.hlsl").exists());
    assert!(!receipt_path.exists());
    assert!(!gsi_engine::record_path(&rig.local, &rig.root, "weapon-tech").exists());
    assert!(!ContributionCatalogue::load(&rig.local, &rig.root).installed.contains_key("weapon-tech"));
}

#[test]
fn weapon_tech_fixture_zip_installs_and_uninstalls_cleanly() {
    let rig = rig();
    install_and_uninstall(&weapon_tech_fixture(&rig.dir, "weapon-tech-0.1.1-win-x64.zip"));
}

#[test]
fn real_weapon_tech_zip_installs_and_uninstalls_cleanly() {
    let real = Path::new(env!("CARGO_MANIFEST_DIR")).join(REAL_WEAPON_TECH);
    if !real.is_file() {
        // weapon-tech isn't packed on this machine; the fixture test covers the same path.
        return;
    }
    install_and_uninstall(&real);
    // As setup hands it over: %LOCALAPPDATA%\BO3ModTools\handoff\<release>-<version>.zip.
    let rig = rig();
    let handoff = rig.dir.join("weapon-tech-0.1.1.zip");
    fs::copy(&real, &handoff).unwrap();
    install_and_uninstall(&handoff);
}

#[test]
fn a_running_game_blocks_the_install_until_it_closes() {
    let rig = rig();
    let zip = weapon_tech_fixture(&rig.dir, "weapon-tech-0.1.1-win-x64.zip");
    let manager = Manager { running: Some(BTreeSet::from(["BlackOps3.exe".to_string()])), ..rig.manager() };
    let summary = manager.inspect_zip(&zip).unwrap();
    assert!(!summary.can_install());
    assert!(summary.problems[0].contains("BlackOps3.exe"), "{:?}", summary.problems);
    assert!(manager.install_zip(&zip).unwrap_err().to_string().contains("first"));
    assert!(!rig.root.join("bin/weapon-tech/weapon_tech.dll").exists());
}

#[test]
fn handoff_named_zip_reads_its_version_from_the_manifest() {
    let rig = rig();
    let zip = weapon_tech_fixture(&rig.dir, "weapon-tech-0.1.1.zip");
    let release = load_zip(&zip).unwrap();
    assert_eq!((release.name.as_str(), release.version.to_string()), ("weapon-tech", "0.1.1".to_string()));
}

#[test]
fn damaged_or_wrong_zips_are_refused_before_anything_is_written() {
    let rig = rig();
    let manager = rig.manager();
    let data = b"payload";
    let manifest = |size: usize, sha: String| {
        json!({"schema":SCHEMA,"release":"sample","repo":"x/sample","version":"1.0.0",
            "components":[{"id":"sample","name":"Sample","summary":"","files":[{"path":"bin/sample.txt","size":size,"sha256":sha}]}]})
        .to_string()
    };
    let good_sha = gsi_facts::sha256_bytes(data);
    type Case<'a> = (&'a str, Vec<(&'a str, Vec<u8>)>, &'a str);
    let cases: [Case<'_>; 4] = [
        ("hash", vec![("sample.json", manifest(7, good_sha.clone()).into_bytes()), ("bin/sample.txt", b"PAYLOAD".to_vec())], "doesn't match its manifest"),
        ("size", vec![("sample.json", manifest(99, good_sha.clone()).into_bytes()), ("bin/sample.txt", data.to_vec())], "size"),
        ("missing", vec![("sample.json", manifest(7, good_sha.clone()).into_bytes())], "isn't in"),
        ("bare", vec![("bin/sample.txt", data.to_vec())], "no bo3mt.components manifest"),
    ];
    for (name, entries, why) in cases {
        let path = rig.dir.join(format!("sample-{name}-1.0.0-win-x64.zip"));
        let refs: Vec<(&str, &[u8])> = entries.iter().map(|(n, d)| (*n, d.as_slice())).collect();
        write_zip(&path, &refs);
        let err = manager.install_zip(&path).unwrap_err().to_string();
        assert!(err.contains(why), "{name}: {err}");
        assert!(manager.inspect_zip(&path).is_err());
    }
    let corrupt = rig.dir.join("corrupt.zip");
    fs::write(&corrupt, b"not a zip").unwrap();
    assert!(manager.install_zip(&corrupt).unwrap_err().to_string().contains("Not a readable ZIP"));
    assert!(check_zip_path(&rig.dir.join("gone.zip")).unwrap_err().to_string().contains("isn't there"));
    assert!(check_zip_path(&rig.dir).unwrap_err().to_string().contains("isn't a file"));
    let txt = rig.dir.join("notes.txt");
    fs::write(&txt, b"x").unwrap();
    assert!(check_zip_path(&txt).unwrap_err().to_string().contains("isn't a .zip"));
    assert!(!rig.root.join("bin").exists());
}

#[test]
fn the_setup_lock_is_shared_with_bo3mt_setup() {
    let rig = rig();
    let manager = rig.manager();
    let zip = weapon_tech_fixture(&rig.dir, "weapon-tech-0.1.1-win-x64.zip");
    // Setup holds it (gsi_engine::setup_lock, as bo3mt-setup takes it): Blackbird is refused, nothing written.
    let setup = gsi_engine::setup_lock::try_acquire(&rig.local).unwrap();
    let err = manager.install_zip(&zip).unwrap_err().to_string();
    assert!(err.starts_with("Blackbird or another setup is installing"), "{err}");
    assert!(!rig.root.join("bin/weapon-tech/weapon_tech.dll").exists());
    // Inspecting needs no lock.
    assert!(manager.inspect_zip(&zip).unwrap().can_install());
    drop(setup);
    // The same file and the same exclusive lock the old hand-rolled open used.
    assert_eq!(gsi_engine::setup_lock::lock_path(&rig.local), rig.local.join("BO3ModTools/setup.lock"));
    let by_hand = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(rig.local.join("BO3ModTools/setup.lock"))
        .unwrap();
    by_hand.try_lock().unwrap();
    assert!(manager.install_zip(&zip).is_err());
    drop(by_hand);
    manager.install_zip(&zip).unwrap();
    // While Blackbird would hold it, setup can't start a job.
    assert!(rig.root.join("bin/weapon-tech/weapon_tech.dll").is_file());
    assert!(gsi_engine::setup_lock::try_acquire(&rig.local).is_ok());
}

fn release_json(assets: Value) -> String {
    json!({"tag_name":"v0.1.1","html_url":"https://example/r","assets":assets}).to_string()
}

#[test]
fn feed_override_substitutes_the_repository_name() {
    assert_eq!(feed_url("Blakintosh/weapon-tech", None), "https://api.github.com/repos/Blakintosh/weapon-tech/releases/latest");
    assert_eq!(feed_url("Blakintosh/weapon-tech", Some("")), "https://api.github.com/repos/Blakintosh/weapon-tech/releases/latest");
    assert_eq!(feed_url("Blakintosh/bo3-shaders", Some("C:/feeds/{id}.json")), "C:/feeds/bo3-shaders.json");
    assert!(FIRST_PARTY.contains(&"Blakintosh/weapon-tech") && FIRST_PARTY.contains(&"Blakintosh/bo3-mt-patches"));
}

#[test]
fn default_catalogue_reads_each_release_and_skips_the_rest_quietly() {
    let rig = rig();
    let feeds = rig.dir.join("feeds");
    fs::create_dir_all(&feeds).unwrap();
    let zip = weapon_tech_fixture(&rig.dir, "weapon-tech-0.1.1-win-x64.zip");
    let digest = format!("sha256:{}", gsi_facts::sha256_file(&zip).unwrap());
    // weapon-tech: zip + digest, no manifest asset (read from the verified zip).
    fs::write(
        feeds.join("weapon-tech.json"),
        release_json(json!([{"name":"weapon-tech-0.1.1-win-x64.zip","browser_download_url":zip,"digest":digest}])),
    )
    .unwrap();
    // bo3-engine-fixes: zip + digest + a packed manifest asset.
    let data = b"fix";
    let fixes = json!({"schema":SCHEMA,"release":"engine-fixes","repo":"Blakintosh/bo3-engine-fixes","version":"1.2.0",
        "components":[{"id":"engine-fixes","name":"Engine Fixes","summary":"","files":[file("bin/fixes.dll", data)]}]});
    let fixes_zip = rig.dir.join("engine-fixes-1.2.0-win-x64.zip");
    let fixes_text = fixes.to_string();
    write_zip(&fixes_zip, &[("engine-fixes.json", fixes_text.as_bytes()), ("bin/fixes.dll", data)]);
    let fixes_manifest = rig.dir.join("engine-fixes.json");
    fs::write(&fixes_manifest, &fixes_text).unwrap();
    fs::write(
        feeds.join("bo3-engine-fixes.json"),
        release_json(json!([
            {"name":"engine-fixes-1.2.0-win-x64.zip","browser_download_url":fixes_zip,
             "digest":format!("sha256:{}", gsi_facts::sha256_file(&fixes_zip).unwrap())},
            {"name":"engine-fixes.json","browser_download_url":fixes_manifest}])),
    )
    .unwrap();
    // A release with no zip, one with a zip but no digest, GitHub's 404 body; the other repos have no feed at all.
    fs::write(feeds.join("bo3-devruntime.json"), release_json(json!([{"name":"notes.txt","browser_download_url":"C:/x"}]))).unwrap();
    fs::write(
        feeds.join("bo3-render-improvements.json"),
        release_json(json!([{"name":"render-improvements-1.0.0-win-x64.zip","browser_download_url":"C:/x.zip"}])),
    )
    .unwrap();
    fs::write(feeds.join("bo3-shaders.json"), r#"{"message":"Not Found"}"#).unwrap();

    let pattern = format!("{}/{{id}}.json", feeds.display());
    let catalogue = Catalogue::discover(Some(&pattern));
    let ids: Vec<_> = catalogue.releases.iter().map(|p| p.manifest.release.to_string()).collect();
    assert_eq!(ids, ["weapon-tech", "engine-fixes"]);
    assert_eq!(catalogue.skipped.len(), 4, "{:?}", catalogue.skipped);
    assert!(catalogue.skipped.iter().any(|s| s.starts_with("Blakintosh/bo3-shaders: no release yet")));
    assert!(catalogue.skipped.iter().any(|s| s.contains("no SHA-256 digest")));

    // The discovered catalogue installs, downloading and verifying the zip.
    let manager = Manager { catalogue, ..rig.manager() };
    assert!(manager.inspect().iter().all(|r| r.state == "Available"));
    manager.apply("engine-fixes", false).unwrap();
    assert_eq!(fs::read(rig.root.join("bin/fixes.dll")).unwrap(), data);
    manager.apply("weapon-tech", false).unwrap();
    assert!(rig.root.join("bin/weapon-tech/apex/weapon_tech_sim.dll").is_file());
}

/// A loopback server that answers every request with `status`.
fn serve(status: &'static str) -> String {
    use std::io::Read as _;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/repos/x/releases/latest", listener.local_addr().unwrap().port());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten().take(4) {
            let mut stream = stream;
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let body = r#"{"message":"Not Found"}"#;
            let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    url
}

#[test]
fn offline_and_404_repositories_are_skipped_not_errors() {
    let not_found = serve("404 Not Found");
    let closed = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://127.0.0.1:{}/feed", l.local_addr().unwrap().port())
    };
    let catalogue = Catalogue::discover_from(&["Blakintosh/weapon-tech", "Blakintosh/bo3-shaders", "Blakintosh/none"], |repo| {
        match repo {
            "Blakintosh/weapon-tech" => not_found.clone(),
            "Blakintosh/bo3-shaders" => closed.clone(),
            _ => "not a url".into(),
        }
    });
    assert!(catalogue.releases.is_empty());
    assert_eq!(catalogue.skipped.len(), 3);
    assert!(catalogue.skipped[0].contains("HTTP 404"), "{:?}", catalogue.skipped);
    // An empty catalogue still lists what's installed.
    let rig = rig();
    assert!(Manager { catalogue, ..rig.manager() }.inspect().is_empty());
}

#[test]
fn blackbirds_own_manifest_is_bo3mt_components_1() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../components.json");
    let m = parse(&fs::read(file).unwrap()).unwrap();
    assert_eq!((m.schema.as_str(), m.release.as_str()), (SCHEMA, "blackbird"));
    let c = &m.components[0];
    let provides: Vec<_> = c.provides.iter().map(ToString::to_string).collect();
    assert_eq!(provides, ["host.component-manager@1", "host.build-profiles@1"]);
    assert_eq!(c.busy, ["modlauncher.exe"]);
    assert_eq!(c.files.len(), 2);
}
