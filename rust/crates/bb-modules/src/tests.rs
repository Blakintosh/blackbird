#![allow(clippy::unwrap_used)]
use super::*;
fn real() -> ContributionCatalogue {
    let mut cat = ContributionCatalogue::default();
    for repo in ["bo3-devruntime", "weapon-tech", "bo3-engine-fixes", "bo3-render-improvements"] {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..").join(repo).join("components.json");
        let m = parse(&fs::read(file).unwrap()).unwrap();
        assert_eq!(m.schema, SCHEMA);
        for c in m.components {
            assert!(cat.insert(c))
        }
    }
    cat
}
#[test]
fn livewire_controls() {
    let mut cat = real();
    let settings = ModuleSettings::new();
    for kind in [ProjectKind::Map, ProjectKind::Mod] {
        let ctx = Context { kind, ship: false, settings: &settings };
        cat.capabilities.clear();
        assert!(!cat.controls(ctx, true).iter().any(|c| c.id == "hot-reload-toggle"));
        cat.add_dragon(
            &bb_core::build::dragon::parse_capabilities(r#"{"capabilities":["runtime-modules","hotpatch"]}"#).unwrap(),
        );
        assert!(cat.capabilities.contains("link.runtime-modules@1"));
        assert!(
            cat.controls(ctx, true)
                .iter()
                .any(|c| c.id == "hot-reload-toggle" && c.placement == Some(Placement::AfterLink))
        );
        assert!(!cat.controls(Context { ship: true, ..ctx }, true).iter().any(|c| c.module == "livewire"));
    }
}
#[test]
fn overlays_and_presets() {
    let cat = real();
    let mut settings: ModuleSettings = serde_json::from_value(json!({
        "livewire": {"hotReload":true,"gscDebug":true,"luaRepl":true},
        "weapon-tech": {"enabled":true},
        "engine-fixes": {"enabled":true}
    }))
    .unwrap();
    let ctx = Context { kind: ProjectKind::Mod, ship: false, settings: &settings };
    let effects = cat.resolve(ctx);
    assert_eq!(
        serde_json::from_str::<Value>(&effects.overlay().unwrap()).unwrap(),
        json!({"modules":{
            "livewire":{"enabled":true,"options":{"hotReload":true,"gscDebug":true,"luaRepl":true}},
            "weapon-tech":{"enabled":true,"options":{}},"engine-fixes":{"enabled":true,"options":{}}
        }})
    );
    assert!(effects.features["luadebug"]);
    assert_eq!(json!(cat.preset(&settings)), json!({"livewire":{"hotReload":true}}));
    let ship = cat.resolve(Context { ship: true, ..ctx });
    assert!(!ship.modules.contains_key("livewire") && ship.features.is_empty());
    settings.clear();
    assert!(cat.resolve(Context { kind: ProjectKind::Map, ship: false, settings: &settings }).overlay().is_none());
    settings.entry("weapon-tech".into()).or_default().insert("enabled".into(), json!(false));
    assert_eq!(
        cat.resolve(Context { kind: ProjectKind::Map, ship: false, settings: &settings }).modules["weapon-tech"]["enabled"],
        false
    );
}
#[test]
fn registry_and_receipts_are_scoped_and_validated() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("tools");
    let cat = real();
    let c = &cat.installed["livewire"];
    let path = gsi_engine::record_path(temp.path(), &root, "livewire");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut v = json!({"id":"livewire","install":root,"runtime":c.runtime,"contributes":c.contributes});
    fs::write(&path, v.to_string()).unwrap();
    assert!(ContributionCatalogue::load(temp.path(), &root).installed.contains_key("livewire"));
    v["contributes"]["blackbird"]["api"] = json!(99);
    fs::write(&path, v.to_string()).unwrap();
    assert!(ContributionCatalogue::load(temp.path(), &root).installed.is_empty());
    let mut r = gsi_engine::Receipt::new(c.id.clone(), "livewire", &root);
    r.manifest = Some(c.clone());
    r.version = "1.0.0".into();
    gsi_engine::Store::new(temp.path()).save(&r).unwrap();
    assert_eq!(ContributionCatalogue::load(temp.path(), &root).managed["livewire"], "1.0.0");
    assert!(ContributionCatalogue::load(temp.path(), temp.path()).installed.is_empty());
}

#[test]
fn verified_zip_install_repair_update_and_uninstall() {
    use std::io::Write;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("tools");
    fs::create_dir_all(&root).unwrap();
    let local = temp.path().join("local");
    let zip = temp.path().join("sample.zip");
    let index = temp.path().join("catalogue.json");
    let package = |version: &str, data: &[u8]| {
        let manifest = json!({"schema":SCHEMA,"repo":"example/sample","release":"sample","version":version,
          "components":[{"id":"sample","name":"Sample","summary":"Test","register":true,
          "files":[{"path":"bin/sample.txt","sha256":gsi_facts::sha256_bytes(data),"size":data.len()}],
          "contributes":{"blackbird":{"api":1,"projectKey":"sample"}}}]});
        let mut writer = zip::ZipWriter::new(fs::File::create(&zip).unwrap());
        writer.start_file("components.json", zip::write::SimpleFileOptions::default()).unwrap();
        writer.write_all(manifest.to_string().as_bytes()).unwrap();
        writer.start_file("bin/sample.txt", zip::write::SimpleFileOptions::default()).unwrap();
        writer.write_all(data).unwrap();
        drop(writer.finish().unwrap());
        fs::write(
            &index,
            json!({"releases":[{"manifest":manifest,"url":zip,"sha256":gsi_facts::sha256_file(&zip).unwrap()}]})
                .to_string(),
        )
        .unwrap();
        Manager {
            root: root.clone(),
            local: local.clone(),
            contributions: ContributionCatalogue::load(&local, &root),
            catalogue: Catalogue::read(index.to_str().unwrap()).unwrap(),
            running: Some(Default::default()),
        }
    };
    let path = root.join("bin/sample.txt");
    let manager = package("1.0.0", b"first");
    let mut incompatible = manager.clone();
    incompatible.catalogue.releases[0].manifest.components[0]
        .requires
        .push(serde_json::from_value(json!({"capability":"link.hotpatch@1"})).unwrap());
    assert_eq!(incompatible.inspect()[0].state, "Incompatible");
    incompatible.contributions.capabilities.insert("link.hotpatch@1".into());
    assert_eq!(incompatible.inspect()[0].state, "Available");
    assert_eq!(manager.inspect()[0].state, "Available");
    let original = fs::read(&zip).unwrap();
    fs::write(&zip, b"corrupt").unwrap();
    assert!(manager.apply("sample", false).unwrap_err().to_string().contains("SHA-256"));
    assert!(!path.exists());
    fs::write(&zip, original).unwrap();
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open({
            fs::create_dir_all(local.join("BO3ModTools")).unwrap();
            local.join("BO3ModTools/setup.lock")
        })
        .unwrap();
    lock.try_lock().unwrap();
    assert!(manager.apply("sample", false).unwrap_err().to_string().contains("installing or removing"));
    drop(lock);
    manager.apply("sample", false).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"first");
    fs::remove_file(&path).unwrap();
    let repair = package("1.0.0", b"first");
    assert_eq!(repair.inspect()[0].state, "Repairable");
    repair.apply("sample", false).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"first");
    let upgrade = package("1.1.0", b"second");
    assert_eq!(upgrade.inspect()[0].state, "Update available");
    upgrade.apply("sample", false).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"second");
    upgrade.apply("sample", true).unwrap();
    assert!(!path.exists());
    assert!(!ContributionCatalogue::load(&local, &root).installed.contains_key("sample"));
}

#[test]
fn typed_controls_sort_and_predicates_gate_each_stage() {
    let mut cat = ContributionCatalogue::default();
    let component: Component = serde_json::from_value(json!({
        "id":"sample","name":"Sample","summary":"","files":[],
        "contributes":{"blackbird":{"api":1,"projectKey":"sample",
            "settings":[
                {"type":"enum","id":"mode","label":"Mode","scope":"project","values":["a","b"],"default":"a"},
                {"type":"boolean","id":"on","label":"On","scope":"project","default":true},
                {"type":"number","id":"scale","label":"Scale","scope":"project","default":1.5},
                {"type":"string","id":"name","label":"Name","scope":"project","default":"test"}
            ],
            "buildBar":[
                {"id":"toggle","type":"checkbox","placement":"beforeRun","setting":"on","order":9},
                {"id":"pick","type":"select","placement":"beforeRun","setting":"mode","order":1}
            ],
            "build":[
                {"stage":"compile","when":{"setting":"mode","equals":"a"},"effect":{"type":"env","name":"MODE","value":"a"}},
                {"stage":"link","when":{"projectKind":["map"]},"effect":{"type":"env","name":"MAP","value":"1"}},
                {"stage":"run","when":{"notEnv":["ship"]},"effect":{"type":"env","name":"DEV","value":"1"}}
            ]
        }}
    })).unwrap();
    assert!(cat.insert(component));
    let settings = ModuleSettings::new();
    let ctx = Context { kind: ProjectKind::Map, ship: false, settings: &settings };
    assert_eq!(cat.controls(ctx, true)[0].id, "pick");
    assert_eq!(cat.controls(ctx, false).len(), 4);
    let effects = cat.resolve(ctx);
    assert_eq!(effects.compile_env[0].0, "MODE");
    assert_eq!(effects.link_env[0].0, "MAP");
    assert_eq!(effects.run_env[0].0, "DEV");
    let ship = cat.resolve(Context { kind: ProjectKind::Mod, ship: true, ..ctx });
    assert!(ship.run_env.is_empty() && ship.link_env.is_empty());
}
