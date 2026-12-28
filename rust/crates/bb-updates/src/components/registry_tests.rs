use super::*;
use bb_core::build::command::Linker;
use chrono::TimeZone;

fn at(seconds: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 10, 16, 9, 0, 0).single().unwrap() + chrono::Duration::seconds(i64::from(seconds))
}

#[test]
fn bb_comp_01_install_hash_golden() {
    // Cross-checked with an independent FNV-1a 64 over the same bytes.
    let bo3 = "C:\\Program Files (x86)\\Steam\\steamapps\\common\\Call of Duty Black Ops III";
    assert_eq!(fnv1a64_hex(bo3), "db50f330ab079a74");
    assert_eq!(
        fnv1a64_hex("c:/program files (x86)/steam/steamapps/common/call of duty black ops iii\\"),
        "db50f330ab079a74"
    );
    assert_eq!(fnv1a64_hex("D:\\Games\\BO3"), "5c6e47cba3f5e098");
    assert_eq!(fnv1a64_hex(""), "cbf29ce484222325");
}

#[test]
fn bb_comp_01_canonical_path() {
    let dir = tempfile::tempdir().unwrap();
    let real = std::fs::canonicalize(dir.path()).unwrap().to_string_lossy().trim_start_matches("\\\\?\\").to_string();
    assert_eq!(canonical(&dir.path().to_string_lossy()), real);
    assert!(!canonical(&dir.path().to_string_lossy()).starts_with("\\\\?\\"));
    // A folder that isn't there is hashed as given, made absolute.
    assert_eq!(canonical("C:\\nope\\..\\Missing\\BO3"), "C:\\Missing\\BO3");
    assert_eq!(install_hash("C:\\Missing\\BO3\\"), fnv1a64_hex("C:\\Missing\\BO3"));
}

#[test]
fn bb_comp_01_registry_root_and_entries() {
    let paths = RegistryPaths::new(None, Path::new("C:\\Users\\me\\AppData\\Local"));
    assert_eq!(paths.root, PathBuf::from("C:\\Users\\me\\AppData\\Local\\BO3ModTools"));
    let overridden = RegistryPaths::new(Some(Path::new("D:\\data")), Path::new("C:\\x"));
    assert_eq!(overridden.root, PathBuf::from("D:\\data\\BO3ModTools"));
    let hash = install_hash("D:\\Games\\BO3");
    assert_eq!(
        paths.entry("D:\\Games\\BO3", "stocklib"),
        paths.root.join("components").join(&hash).join("stocklib.json")
    );
    assert_eq!(paths.stock_db("D:\\Games\\BO3"), paths.root.join("stock").join(&hash).join("stock.db"));
    assert_eq!(paths.update_cache("dragon"), paths.root.join("updates").join("dragon.json"));
}

fn dragon() -> DragonState {
    DragonState {
        configured: "C:\\BO3\\bin\\dragon.exe".into(),
        found: true,
        version: Some("1.0.0".into()),
        has_stock_carry: true,
        dev_build: false,
    }
}

#[test]
fn bb_comp_02_entry_golden() {
    let install = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let install_path = install.path().to_string_lossy().into_owned();
    let mut registry = ComponentRegistry::new(RegistryPaths::new(Some(data.path()), Path::new("unused")));
    let d = dragon();
    let inputs = EntryInputs {
        install: &install_path,
        version: "0.4.4",
        exe_path: "C:\\BO3\\bin\\modlauncher.exe",
        use_dragon: true,
        dragon: &d,
    };
    let outcome = LinkOutcome { linker: Linker::Dragon, fell_back: false, exit_code: 0, ran: true };
    registry.record_build(&inputs, "zm_b", &outcome, at(1));
    let stock = LinkOutcome { linker: Linker::Stock, fell_back: true, exit_code: 195_100_673, ran: true };
    registry.record_build(&inputs, "mp_A", &stock, at(2));

    let written = std::fs::read_to_string(registry.paths().entry(&install_path, "blackbird")).unwrap();
    let golden = r#"{
  "id": "blackbird",
  "version": "0.4.4",
  "path": "C:\\BO3\\bin\\modlauncher.exe",
  "use_dragon": true,
  "dragon_path": "C:\\BO3\\bin\\dragon.exe",
  "dragon_effective": true,
  "dragon_version": "1.0.0",
  "dragon_dev_build": false,
  "written_at": "2026-10-16T09:00:02.0000000Z",
  "last_builds": {
    "mp_A": {
      "linker": "stock",
      "fell_back": true,
      "exit": 195100673,
      "ran": true,
      "time": "2026-10-16T09:00:02.0000000Z"
    },
    "zm_b": {
      "linker": "dragon",
      "fell_back": false,
      "exit": 0,
      "ran": true,
      "time": "2026-10-16T09:00:01.0000000Z"
    }
  }
}"#;
    assert_eq!(written, golden);
    let leftovers: Vec<_> = std::fs::read_dir(registry.paths().components_folder(&install_path)).unwrap().collect();
    assert_eq!(leftovers.len(), 1, "the temp file was moved over the entry");
}

#[test]
fn bb_comp_02_effective_needs_switch_found_and_carry() {
    let mut registry = ComponentRegistry::new(RegistryPaths::new(Some(Path::new("C:\\none")), Path::new("x")));
    let missing = DragonState { found: false, ..dragon() };
    let render = |r: &mut ComponentRegistry, use_dragon: bool, d: &DragonState| -> Value {
        let inputs = EntryInputs { install: "C:\\none\\bo3", version: "1", exe_path: "", use_dragon, dragon: d };
        serde_json::from_str(&r.render(&inputs, at(0))).unwrap()
    };
    assert_eq!(render(&mut registry, true, &dragon())["dragon_effective"], true);
    assert_eq!(render(&mut registry, false, &dragon())["dragon_effective"], false);
    let off = render(&mut registry, true, &missing);
    assert_eq!((off["dragon_effective"].clone(), off["dragon_version"].clone()), (Value::Bool(false), Value::Null));
    let no_carry = DragonState { has_stock_carry: false, dev_build: true, ..dragon() };
    let v = render(&mut registry, true, &no_carry);
    assert_eq!((v["dragon_effective"].clone(), v["dragon_dev_build"].clone()), (Value::Bool(false), Value::Bool(true)));
}

#[test]
fn bb_drag_06_keeps_old_builds_and_the_newest_hundred() {
    let install = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let install_path = install.path().to_string_lossy().into_owned();
    let paths = RegistryPaths::new(Some(data.path()), Path::new("unused"));
    let entry = paths.entry(&install_path, "blackbird");
    std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
    std::fs::write(
        &entry,
        r#"{"last_builds":{"Old":{"time":"2020-01-01T00:00:00.0000000Z","linker":"stock","extra":1},"bad":3}}"#,
    )
    .unwrap();

    let d = dragon();
    let inputs = EntryInputs { install: &install_path, version: "1", exe_path: "", use_dragon: false, dragon: &d };
    let mut registry = ComponentRegistry::new(paths.clone());
    let outcome = LinkOutcome { linker: Linker::Dragon, fell_back: false, exit_code: 0, ran: true };
    for i in 0..MAX_PROJECTS {
        registry.record_build(&inputs, &format!("p{i:03}"), &outcome, at(u32::try_from(i).unwrap() + 10));
    }
    let root: Value = serde_json::from_str(&std::fs::read_to_string(&entry).unwrap()).unwrap();
    let builds = root["last_builds"].as_object().unwrap();
    assert_eq!(builds.len(), MAX_PROJECTS);
    assert!(!builds.contains_key("Old"), "the oldest went");
    assert!(!builds.contains_key("bad"), "a record that isn't an object is dropped");

    // Same project, other case: replaced, not added.
    registry.record_build(&inputs, "P000", &outcome, at(500));
    let root: Value = serde_json::from_str(&std::fs::read_to_string(&entry).unwrap()).unwrap();
    assert_eq!(root["last_builds"].as_object().unwrap().len(), MAX_PROJECTS);
    assert_eq!(root["last_builds"]["p000"]["time"], "2026-10-16T09:08:20.0000000Z");

    // A fresh registry reads what is there first, an unknown record kept as it was.
    let mut fresh = ComponentRegistry::new(paths);
    std::fs::write(&entry, r#"{"last_builds":{"Old":{"time":"2020","linker":"stock","extra":1}}}"#).unwrap();
    let json = fresh.render(&inputs, at(0));
    assert!(json.contains("\"extra\": 1"), "{json}");
}

#[test]
fn bb_comp_02_skips_a_missing_install() {
    let data = tempfile::tempdir().unwrap();
    let mut registry = ComponentRegistry::new(RegistryPaths::new(Some(data.path()), Path::new("unused")));
    let d = dragon();
    let inputs =
        EntryInputs { install: "C:\\definitely\\not\\here", version: "1", exe_path: "", use_dragon: true, dragon: &d };
    registry.write(&inputs, at(0));
    assert!(!data.path().join("BO3ModTools").exists());
}
