use super::*;

#[test]
fn bb_game_08_run_targets_round_trip_per_selection() {
    for target in [
        RunTarget::Map { map: "zm_castle_redux".into() },
        RunTarget::MapWithMod { map: "zm_castle_redux".into(), mod_name: "castle_weapons".into() },
        RunTarget::ModOnRunMap { mod_name: "castle_weapons".into(), run_map: String::new() },
        RunTarget::ModOnRunMap { mod_name: "castle_weapons".into(), run_map: "zm_castle".into() },
    ] {
        assert_eq!(RunTarget::from_stored(&target.stored()), Some(target));
    }
    assert_eq!(RunTarget::from_stored("nonsense"), None);
    assert_eq!(selection_key(&["mod:b".into(), "map:A".into()]), "map:A|mod:b");
}
use crate::dvars::{Catalogue, LaunchConfig, build_command_args};

fn offline() -> LaunchVia {
    LaunchVia::Offline {
        game_path: "C:\\Program Files (x86)\\Steam\\steamapps\\common\\Call of Duty Black Ops III".into(),
    }
}

#[test]
fn bb_game_01_offline_command_line() {
    let dvars = build_command_args(&Catalogue::manual(), &LaunchConfig::Dev.preset());
    let map = RunTarget::Map { map: "zm_castle_redux".into() };
    let command = game_command(&offline(), run_args(&dvars, &map, "+set g_speed 300"));
    assert_eq!(
        command.to_command_line(),
        "\"C:\\Program Files (x86)\\Steam\\steamapps\\common\\Call of Duty Black Ops III\\BlackOps3.exe\" +set com_clientfieldsDebug 1 +set developer 2 +set scr_mod_enable_devblock 1 +set fs_game zm_castle_redux +devmap zm_castle_redux +set g_speed 300"
    );
    assert_eq!(command.working_dir(), "C:\\Program Files (x86)\\Steam\\steamapps\\common\\Call of Duty Black Ops III");
    assert_eq!(command.description, "Run game");
}

#[test]
fn bb_game_02_online_through_steam() {
    let target = RunTarget::ModOnRunMap { mod_name: "castle_weapons".into(), run_map: String::new() };
    let steam = LaunchVia::Online { steam_exe: Some("C:\\Program Files (x86)\\Steam\\steam.exe".into()) };
    assert_eq!(
        game_command(&steam, run_args(&[], &target, "")).to_command_line(),
        "\"C:\\Program Files (x86)\\Steam\\steam.exe\" -applaunch 311210 +set fs_game castle_weapons"
    );
    assert_eq!(
        game_command(&LaunchVia::Online { steam_exe: None }, vec![]).to_command_line(),
        "steam.exe -applaunch 311210"
    );
}

#[test]
fn bb_runmap_05_mod_and_map_run_commands() {
    let on_map = RunTarget::ModOnRunMap { mod_name: "castle_weapons".into(), run_map: "zm_castle".into() };
    assert_eq!(on_map.args().join(" "), "+set fs_game castle_weapons +devmap zm_castle");
    let pair = RunTarget::MapWithMod { map: "zm_castle_redux".into(), mod_name: "castle_weapons".into() };
    assert_eq!(pair.args().join(" "), "+set fs_game castle_weapons +devmap zm_castle_redux");
    assert_eq!(pair.label(), "zm_castle_redux with castle_weapons");
    assert_eq!(RunTarget::ModOnRunMap { mod_name: "m".into(), run_map: String::new() }.label(), "m at the main menu");
}

#[test]
fn bb_game_05_run_options_split_quote_aware() {
    assert_eq!(
        split_run_options("  +set a 1   +set b \"two words\" "),
        vec!["+set", "a", "1", "+set", "b", "two words"]
    );
    assert_eq!(split_run_options("x\"\"y \"\""), vec!["xy", ""]);
    assert_eq!(split_run_options(r#"+say \"hi\" "a \"b\" c""#), vec!["+say", "\"hi\"", "a \"b\" c"]);
    assert_eq!(split_run_options(r"a\b"), vec![r"a\b"]);
    assert_eq!(split_run_options("\"unterminated rest"), vec!["unterminated rest"]);
    assert!(split_run_options("   ").is_empty());
    // Round trip through the command line's quoting.
    let args = split_run_options(r#"+set name "a b""#);
    assert_eq!(crate::build::command::format_command("x", &args), "x +set name \"a b\"");
}

#[test]
fn bb_game_01_launch_texts() {
    let command = Command::new("C:\\G\\BlackOps3.exe", vec!["+set".into(), "fs_game".into(), "m".into()], "Run game");
    assert_eq!(
        launch_log_lines(false, &command),
        "\n[launcher] Offline launch requested.\n[launcher] Starting game: C:\\G\\BlackOps3.exe +set fs_game m\n"
    );
    assert_eq!(
        launch_log_lines(true, &command),
        "\n[launcher] Online launch requested.\n[launcher] Handing launch to Steam: C:\\G\\BlackOps3.exe +set fs_game m\n"
    );
    assert_eq!(executable_missing("C:\\G\\BlackOps3.exe"), "Launch executable wasn't found: C:\\G\\BlackOps3.exe");
    assert_eq!(
        launch_result_texts(true, &LaunchResult::HandedToSteam),
        (
            Some("Launch handed to Steam.".into()),
            "[launcher] Steam handoff complete. Waiting for Black Ops III to start.\n".into()
        )
    );
    let failed = LaunchResult::Failed { why: "Windows couldn't start the program.".into(), message: "boom".into() };
    assert_eq!(
        launch_result_texts(false, &failed),
        (
            Some("Couldn't start Black Ops III. Windows couldn't start the program.".into()),
            "[launcher] Launch failed: boom\n".into()
        )
    );
    assert_eq!(launcher_missing_status(false), "BlackOps3.exe wasn't found. Open Setup Doctor to check the game path.");
}

#[test]
fn bb_runmap_01_run_tooltip() {
    let base = RunContext { has_project: true, can_launch: true, ..RunContext::default() };
    assert_eq!(base.tooltip(BuildMode::Build), "Run the game (F5)");
    assert_eq!(base.tooltip(BuildMode::BuildAndRun), "Run the game without building");
    let mod_ctx = RunContext { run_map: Some(RunMapState { map: String::new(), found: true }), ..base.clone() };
    assert_eq!(mod_ctx.tooltip(BuildMode::Build), "Run the game at the main menu (F5)");
    let in_map = RunContext { run_map: Some(RunMapState { map: "zm_castle".into(), found: true }), ..base.clone() };
    assert_eq!(in_map.tooltip(BuildMode::BuildAndRun), "Run the game in zm_castle without building");
    let missing = RunContext { run_map: Some(RunMapState { map: "zm_gone".into(), found: false }), ..base.clone() };
    assert_eq!(missing.tooltip(BuildMode::Build), "zm_gone wasn't found. Pick another map to run.");
    assert!(!missing.can_run());
    assert!(in_map.can_run());
    assert_eq!(
        RunContext { game_running: true, ..base.clone() }.tooltip(BuildMode::Build),
        "Black Ops III is already running. Close it from the status bar."
    );
    assert_eq!(
        RunContext { can_launch: false, launch_online: true, ..base }.tooltip(BuildMode::Build),
        "Steam.exe wasn't found. Switch Launch config to Offline, or install Steam."
    );
}

#[test]
fn bb_game_08_run_targets_for_a_selection() {
    let map = |n: &str| Selected::Map(n.into());
    let mod_ = |n: &str, r: &str| Selected::Mod { name: n.into(), run_map: r.into() };
    let one_map = run_targets(&[map("zm_a")]);
    assert_eq!(one_map, vec![("Map only", vec![RunTarget::Map { map: "zm_a".into() }])]);
    let one_mod = run_targets(&[mod_("m", "zm_castle")]);
    assert_eq!(
        one_mod,
        vec![(
            "Mod on its run map",
            vec![RunTarget::ModOnRunMap { mod_name: "m".into(), run_map: "zm_castle".into() }]
        )]
    );
    let mixed = run_targets(&[map("zm_a"), mod_("m1", ""), mod_("m2", "zm_b")]);
    let groups: Vec<(&str, Vec<String>)> =
        mixed.iter().map(|(g, t)| (*g, t.iter().map(RunTarget::label).collect())).collect();
    assert_eq!(
        groups,
        vec![
            ("Map with a mod", vec!["zm_a with m1".to_string(), "zm_a with m2".to_string()]),
            ("Map only", vec!["zm_a".to_string()]),
            ("Mod on its run map", vec!["m1 at the main menu".to_string(), "m2 in zm_b".to_string()]),
        ]
    );
    // One map selected: the map alone is the default; a saved target wins while it's offered.
    assert_eq!(default_target(&mixed, None), Some(RunTarget::Map { map: "zm_a".into() }));
    let saved = RunTarget::MapWithMod { map: "zm_a".into(), mod_name: "m2".into() };
    assert_eq!(default_target(&mixed, Some(&saved)), Some(saved));
    let gone = RunTarget::Map { map: "zm_z".into() };
    let two_maps = run_targets(&[map("zm_a"), map("zm_b")]);
    assert_eq!(default_target(&two_maps, Some(&gone)), Some(RunTarget::Map { map: "zm_a".into() }));
    assert_eq!(default_target(&[], None), None);
}
