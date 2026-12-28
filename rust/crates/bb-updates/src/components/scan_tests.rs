use std::sync::Arc;

use super::*;
use crate::components::io::{ChannelWait, ProcessInUse};
use crate::components::registry::RegistryPaths;
use crate::runner::{CliResult, ToolRunner};

struct Answers(fn(&Path, &[String]) -> CliResult);

impl ToolRunner for Answers {
    fn run(&self, exe: &Path, args: &[String], _env: &[(String, String)], _timeout: std::time::Duration) -> CliResult {
        (self.0)(exe, args)
    }
}

fn io(root: &Path, runner: fn(&Path, &[String]) -> CliResult, dragon_override: Option<String>) -> ComponentIo {
    let bo3 = root.join("BO3");
    std::fs::create_dir_all(bo3.join("bin")).unwrap();
    ComponentIo {
        game_path: bo3.to_string_lossy().into(),
        tools_path: String::new(),
        registry: RegistryPaths { root: root.join("BO3ModTools") },
        download_folder: root.join("downloads"),
        log_file: None,
        feed_override: None,
        dragon_override,
        user_agent: "blackbird/test".into(),
        runner: Arc::new(Answers(runner)),
        busy: Arc::new(|| None),
        in_use: Arc::new(ProcessInUse),
        waiter: Arc::new(ChannelWait),
    }
}

fn put(root: &Path, relative: &str) {
    let path = root.join("BO3").join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "x").unwrap();
}

fn row<'a>(report: &'a ComponentsReport, id: &str) -> &'a ComponentRow {
    report.rows.iter().find(|r| r.id == id).unwrap()
}

fn carrying(_: &Path, args: &[String]) -> CliResult {
    match args[0].as_str() {
        "-capabilities" => CliResult {
            started: true,
            exit_code: 0,
            stdout: "{\"version\":\"1.0.0\",\"capabilities\":[\"stock-carry\",\"runtime-modules\",\"hotpatch\"],\"carry_contract\":1}".into(),
            stderr: String::new(),
        },
        _ => CliResult::not_started(),
    }
}

#[test]
fn bb_comp_03_empty_install() {
    let dir = tempfile::tempdir().unwrap();
    let report = io(dir.path(), |_, _| CliResult::not_started(), None).scan(true, None, "0.4.4");
    let ids: Vec<_> = report.rows.iter().map(|r| r.id).collect();
    assert_eq!(ids, ["blackbird", "apex", "dragon", "stocklib", "ultrasound", "radiant"]);
    assert_eq!(row(&report, "blackbird").state_text, "0.4.4 · this app");
    for (id, label) in [
        ("apex", "Get Apex"),
        ("dragon", "Get Dragon"),
        ("stocklib", "Get Stock Library"),
        ("ultrasound", "Get Ultrasound"),
    ] {
        assert_eq!(
            (row(&report, id).state, row(&report, id).state_text.as_str()),
            (RowState::Missing, "not installed"),
            "{id}"
        );
        assert_eq!(row(&report, id).action.map(|a| a.0), Some(label));
    }
    let radiant = row(&report, "radiant");
    assert_eq!(
        (radiant.state, radiant.state_text.as_str(), radiant.action),
        (RowState::Attention, "MTPlugins not found", Some(("Get MTPlugins", MT_PLUGINS_URL)))
    );
    assert_eq!(
        (report.use_directly, report.use_directly_reason.as_str()),
        (false, "Dragon isn't installed, so only the stock linker is available.")
    );
}

#[test]
fn bb_comp_04_detection() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "bin/Apex.exe");
    put(dir.path(), "bin/dragon.exe");
    put(dir.path(), "bin/stocklib/stocklib.exe");
    put(dir.path(), "bin/plugins/RadiantPlugins.dll");
    put(dir.path(), "sound/snd_convert.exe");
    let io = io(dir.path(), carrying, None);
    let apex_entry = io.registry.entry(&io.game_path, "apex");
    std::fs::create_dir_all(apex_entry.parent().unwrap()).unwrap();
    std::fs::write(&apex_entry, "{\"version\":\"0.9.0\"}").unwrap();
    let report = io.scan(true, None, "0.4.4");
    assert!(report.module_capabilities.iter().any(|c| c == "link.runtime-modules@1"));
    assert!(report.module_capabilities.iter().any(|c| c == "link.hotpatch@1"));
    assert_eq!(row(&report, "apex").state_text, "0.9.0 · installed");
    assert_eq!(row(&report, "dragon").state_text, "1.0.0 · installed · stock-carry");
    assert_eq!(row(&report, "dragon").detail, "Supports linking stock assets by name.");
    assert_eq!(
        (row(&report, "stocklib").state, row(&report, "stocklib").state_text.as_str()),
        (RowState::Attention, "installed · no index")
    );
    // A plain file named snd_convert.exe isn't Ultrasound.
    assert_eq!(row(&report, "ultrasound").state, RowState::Missing);
    assert_eq!(row(&report, "radiant").state_text, "MTPlugins found · no StockLibrary plugin");
    assert_eq!(
        row(&report, "radiant").detail,
        "The StockLibrary plugin adds stock models to Radiant's model browser. Reinstall Stock Library to add it."
    );
    assert_eq!(report.use_directly_reason, "The Stock Library index isn't built yet.");

    // With the index and the plugin.
    let db = io.registry.stock_db(&io.game_path);
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    std::fs::write(&db, "").unwrap();
    put(dir.path(), "bin/plugins/StockLibrary/StockLibrary.dll");
    let report = io.scan(false, None, "0.4.4");
    assert!(
        row(&report, "stocklib").state_text.starts_with("installed · index "),
        "{}",
        row(&report, "stocklib").state_text
    );
    assert_eq!(row(&report, "radiant").state, RowState::Ready);
    assert!(report.use_directly_reason.starts_with("Dragon isn't the linker in use."), "{report:?}");
    let report = io.scan(true, None, "0.4.4");
    assert_eq!(
        (report.use_directly, report.use_directly_reason.as_str()),
        (true, "Stock assets link by name; Dragon carries them, so there are no copies to make.")
    );
}

#[test]
fn bb_comp_04_dragon_variants() {
    let dir = tempfile::tempdir().unwrap();
    let missing_dev = io(dir.path(), carrying, Some("C:\\dev\\dragon.exe".into())).scan(true, None, "1");
    assert_eq!(row(&missing_dev, "dragon").state_text, "dev build missing");
    assert_eq!(
        missing_dev.use_directly_reason,
        "BLACKBIRD_DRAGON names a Dragon that isn't there, so builds use the stock linker."
    );
    assert_eq!(
        row(&missing_dev, "dragon").detail,
        "BLACKBIRD_DRAGON names C:\\dev\\dragon.exe, which doesn't exist, so builds use the stock linker."
    );

    put(dir.path(), "bin/dragon.exe");
    let old = io(
        dir.path(),
        |_, _| CliResult { started: true, exit_code: 1, stdout: "usage".into(), stderr: String::new() },
        None,
    )
    .scan(true, None, "1");
    assert_eq!(row(&old, "dragon").state_text, "installed · no stock-carry");
    assert_eq!(old.use_directly_reason, "This Dragon can't carry stock assets. Update it.");

    let other_contract = io(
        dir.path(),
        |_, _| CliResult {
            started: true,
            exit_code: 0,
            stdout: "{\"version\":\"2.0.0\",\"capabilities\":[\"stock-carry\"],\"carry_contract\":2}".into(),
            stderr: String::new(),
        },
        None,
    )
    .scan(true, None, "1");
    assert_eq!(row(&other_contract, "dragon").state_text, "2.0.0 · installed · carry contract 2");
    assert_eq!(
        other_contract.use_directly_reason,
        "Dragon's carry contract is 2; Blackbird and the Stock Library need 1. Update them to the same release."
    );
}

#[test]
fn bb_comp_05_stock_library_verdict_wins() {
    assert_eq!(
        parse_stock_verdict(
            0,
            "{\"verdicts\":{\"use_directly\":{\"ok\":false,\"reason\":\"Dragon is too old.\",\"fix\":\"Update Dragon.\"}}}"
        ),
        Some((false, "Dragon is too old. Update Dragon.".to_string()))
    );
    assert_eq!(
        parse_stock_verdict(0, "{\"verdicts\":{\"use_directly\":{\"ok\":true,\"reason\":\"Fine\",\"fix\":\"\"}}}"),
        Some((true, "Fine".into()))
    );
    assert_eq!(parse_stock_verdict(1, "{}"), None);
    assert_eq!(parse_stock_verdict(0, "{\"verdicts\":{}}"), None);

    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "bin/stocklib/stocklib.exe");
    put(dir.path(), "bin/dragon.exe");
    let says_yes = |_: &Path, args: &[String]| match args[0].as_str() {
        "status" => CliResult {
            started: true,
            exit_code: 0,
            stdout: "{\"verdicts\":{\"use_directly\":{\"ok\":true,\"reason\":\"Stock assets link by name.\"}}}".into(),
            stderr: String::new(),
        },
        _ => CliResult::not_started(),
    };
    let report = io(dir.path(), says_yes, None).scan(true, None, "1");
    assert_eq!(
        (report.use_dragon, report.use_directly, report.use_directly_reason.as_str()),
        (true, true, "Stock assets link by name.")
    );
    // It judges the installed Dragon, but builds here would use one that isn't there.
    let missing = io(dir.path(), says_yes, Some("C:\\dev\\dragon.exe".into())).scan(true, None, "1");
    assert_eq!(
        (missing.use_dragon, missing.use_directly, missing.use_directly_reason.as_str()),
        (false, false, "BLACKBIRD_DRAGON names a Dragon that isn't there, so builds use the stock linker.")
    );
}

#[test]
fn bb_comp_05_local_rules() {
    let carrying = DragonFacts {
        module_capabilities: Vec::new(),
        found: true,
        can_carry: true,
        dev_build: false,
        carry_contract: Some(1),
    };
    let stock = StockFacts { installed: true, has_index: true, exe: None };
    assert_eq!(
        use_directly(&carrying, &StockFacts::default(), true).1,
        "Stock Library isn't installed, so Dragon has no index of the stock assets."
    );
    let dev = DragonFacts { dev_build: true, ..carrying.clone() };
    assert_eq!(
        use_directly(&dev, &stock, true),
        (true, "Stock assets link by name with the dev build of Dragon (BLACKBIRD_DRAGON); the Stock Library may judge the installed Dragon instead.".into())
    );
}
