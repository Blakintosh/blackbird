//! BB-INST-01, BB-INST-03, BB-INST-05: install detection order, validity, setup checks.

mod common;

use std::path::PathBuf;

use bo3::{
    DetectInputs, DetectionSource, SetupCheckKind, detect_paths, initial_paths, is_game_path, is_tools_path,
    validate_setup,
};
use common::*;

#[test]
fn bb_inst_01_lookup_order_prefers_saved_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let saved = make_install(&tmp.path().join("Saved BO3"));
    let env = make_install(&tmp.path().join("Env BO3"));
    let lib = make_library(&tmp.path().join("SteamLibrary"));
    make_install(&common_bo3(&lib));

    let inputs = DetectInputs {
        saved_game: s(&saved),
        saved_tools: s(&saved),
        env_game: Some(s(&env)),
        env_tools: Some(s(&env)),
        exe_dir: Some(env.join("bin")),
        steam: steam_at(&lib),
    };
    let found = detect_paths(&inputs, &probe());
    assert_eq!(found.game_path, Some(saved.clone()));
    assert_eq!(found.tools_path, Some(saved));
    assert_eq!(found.source, Some(DetectionSource::ExistingSetting));
    assert_eq!(DetectionSource::ExistingSetting.label(), "Existing setting");
}

#[test]
fn bb_inst_01_environment_beats_exe_folder_and_steam() {
    let tmp = tempfile::tempdir().unwrap();
    let env_game = make_game(&tmp.path().join("EnvGame"));
    let env_tools = make_tools(&tmp.path().join("EnvTools"));
    let exe_install = make_install(&tmp.path().join("ExeInstall"));
    let lib = make_library(&tmp.path().join("SteamLibrary"));
    make_install(&common_bo3(&lib));

    let inputs = DetectInputs {
        env_game: Some(s(&env_game)),
        env_tools: Some(s(&env_tools)),
        exe_dir: Some(exe_install.join("bin")),
        steam: steam_at(&lib),
        ..empty_inputs()
    };
    let found = detect_paths(&inputs, &probe());
    assert_eq!(found.game_path, Some(env_game));
    assert_eq!(found.tools_path, Some(env_tools));
    assert_eq!(found.source, Some(DetectionSource::Detected));
    assert_eq!(DetectionSource::Detected.label(), "Detected from Steam or environment");
}

#[test]
fn bb_inst_01_exe_in_bin_beats_steam() {
    let tmp = tempfile::tempdir().unwrap();
    let exe_install = make_install(&tmp.path().join("ExeInstall"));
    let lib = make_library(&tmp.path().join("SteamLibrary"));
    make_install(&common_bo3(&lib));

    let inputs = DetectInputs {
        // Running from <BO3>\BIN: the folder name matches case-insensitively.
        exe_dir: Some(exe_install.join("BIN")),
        steam: steam_at(&lib),
        ..empty_inputs()
    };
    let found = detect_paths(&inputs, &probe());
    assert_eq!(found.game_path, Some(exe_install.clone()));
    assert_eq!(found.tools_path, Some(exe_install));

    // An exe anywhere but a `bin` folder names no install.
    let elsewhere = DetectInputs { exe_dir: Some(tmp.path().join("ExeInstall").join("tools")), ..empty_inputs() };
    assert_eq!(detect_paths(&elsewhere, &probe()).game_path, None);
}

#[test]
fn bb_inst_01_steam_libraries_come_last_and_tools_default_to_the_game_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let steam = make_library(&tmp.path().join("Steam"));
    let lib = make_library(&tmp.path().join("SteamLibrary"));
    write(&steam.join("steamapps").join("libraryfolders.vdf"), &libraryfolders_vdf(&[&steam, &lib]));
    let install = make_install(&common_bo3(&lib));

    let inputs = DetectInputs {
        // Invalid environment values are skipped, not fatal.
        env_game: Some(s(&tmp.path().join("nowhere"))),
        env_tools: Some(String::new()),
        steam: steam_at(&steam),
        ..empty_inputs()
    };
    let found = detect_paths(&inputs, &probe());
    assert_eq!(found.game_path, Some(install.clone()));
    assert_eq!(found.tools_path, Some(install));
    assert_eq!(found.source, Some(DetectionSource::Detected));
}

#[test]
fn bb_inst_01_tools_are_searched_from_the_saved_game_folder_when_no_game_is_found() {
    let tmp = tempfile::tempdir().unwrap();
    // A saved game folder that lost BlackOps3.exe but still has the tools.
    let broken = make_tools(&tmp.path().join("Broken"));
    let inputs = DetectInputs { saved_game: s(&broken), ..empty_inputs() };
    let found = detect_paths(&inputs, &probe());
    assert_eq!(found.game_path, None);
    assert_eq!(found.tools_path, Some(broken));
    // The source then describes the tools.
    assert_eq!(found.source, Some(DetectionSource::Detected));
}

#[test]
fn bb_inst_01_source_is_existing_setting_when_only_saved_tools_are_valid() {
    let tmp = tempfile::tempdir().unwrap();
    let tools = make_tools(&tmp.path().join("Tools"));
    let inputs = DetectInputs { saved_tools: s(&tools), ..empty_inputs() };
    let found = detect_paths(&inputs, &probe());
    assert_eq!(found.game_path, None);
    assert_eq!(found.source, Some(DetectionSource::ExistingSetting));
}

#[test]
fn bb_inst_01_nothing_found_on_an_empty_machine() {
    let found = detect_paths(&empty_inputs(), &probe());
    assert_eq!(found, bo3::SetupDetection::default());
}

#[test]
fn bb_inst_01_saved_paths_are_normalised() {
    let tmp = tempfile::tempdir().unwrap();
    let install = make_install(&tmp.path().join("BO3"));
    let probe = bo3::FsProbe::with_vars([("BO3ROOT", s(tmp.path()))]);
    // Environment references (any case), quotes, padding, forward and trailing slashes.
    let saved = "  \"%bo3root%/BO3/\"  ".to_owned();
    let inputs = DetectInputs { saved_game: saved.clone(), saved_tools: saved, ..empty_inputs() };
    let found = detect_paths(&inputs, &probe);
    assert_eq!(found.game_path, Some(install.clone()));
    assert_eq!(found.tools_path, Some(install));
}

#[test]
fn bb_inst_01_initial_paths_fill_blanks_from_environment_then_detection() {
    let tmp = tempfile::tempdir().unwrap();
    let env_game = make_game(&tmp.path().join("EnvGame"));
    let lib = make_library(&tmp.path().join("SteamLibrary"));
    let steam_install = make_install(&common_bo3(&lib));

    let inputs =
        DetectInputs { env_game: Some(format!("{}\\", s(&env_game))), steam: steam_at(&lib), ..empty_inputs() };
    let paths = initial_paths(&inputs, &probe());
    assert_eq!(PathBuf::from(&paths.game), env_game);
    // The tools search starts from the game folder just filled in, which has none, then Steam.
    assert_eq!(PathBuf::from(&paths.tools), steam_install);
    assert!(paths.changed);
}

#[test]
fn bb_inst_01_initial_paths_keep_a_stale_saved_path() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = make_library(&tmp.path().join("SteamLibrary"));
    make_install(&common_bo3(&lib));
    let stale = s(&tmp.path().join("Uninstalled"));

    let inputs =
        DetectInputs { saved_game: stale.clone(), saved_tools: stale.clone(), steam: steam_at(&lib), ..empty_inputs() };
    let paths = initial_paths(&inputs, &probe());
    assert_eq!(paths.game, stale);
    assert_eq!(paths.tools, stale);
    assert!(!paths.changed);
}

#[test]
fn bb_inst_01_initial_paths_unchanged_when_nothing_is_found() {
    let paths = initial_paths(&empty_inputs(), &probe());
    assert_eq!(paths, bo3::InitialPaths::default());
}

#[test]
fn bb_inst_03_game_folder_needs_blackops3_exe() {
    let tmp = tempfile::tempdir().unwrap();
    let game = make_game(&tmp.path().join("Game"));
    assert!(is_game_path(&s(&game), &probe()));
    let not_game = tmp.path().join("Empty");
    std::fs::create_dir_all(not_game.join("BlackOps3.exe")).unwrap(); // a folder, not the exe
    assert!(!is_game_path(&s(&not_game), &probe()));
}

#[test]
fn bb_inst_03_tools_folder_needs_both_linker_and_radiant() {
    let tmp = tempfile::tempdir().unwrap();
    let tools = make_tools(&tmp.path().join("Tools"));
    assert!(is_tools_path(&s(&tools), &probe()));

    let linker_only = tmp.path().join("LinkerOnly");
    touch(&linker_only.join("bin").join("linker_modtools.exe"));
    assert!(!is_tools_path(&s(&linker_only), &probe()));

    let radiant_only = tmp.path().join("RadiantOnly");
    touch(&radiant_only.join("bin").join("radiant_modtools.exe"));
    assert!(!is_tools_path(&s(&radiant_only), &probe()));
}

#[test]
fn bb_inst_03_blank_paths_are_never_valid() {
    for blank in ["", "   ", "\"\"", "\\"] {
        assert!(!is_game_path(blank, &probe()), "{blank:?}");
        assert!(!is_tools_path(blank, &probe()), "{blank:?}");
    }
}

#[test]
fn bb_inst_05_setup_checks_in_order_with_optional_ones() {
    let tmp = tempfile::tempdir().unwrap();
    let install = make_install(&tmp.path().join("BO3"));
    for file in ["bin/AssetEditor_modtools.exe", "bin/cod2map64.exe", "gdtdb/gdtdb.exe"] {
        touch(&install.join(file));
    }
    std::fs::create_dir_all(install.join("rex").join("templates")).unwrap();

    let result = validate_setup(&s(&install), &s(&install), &probe());
    let names: Vec<_> = result.checks.iter().map(|c| c.kind.label()).collect();
    assert_eq!(
        names,
        [
            "Game folder",
            "BlackOps3.exe",
            "usermaps folder",
            "mods folder",
            "Tools folder",
            "Asset Editor",
            "Radiant",
            "Compiler",
            "Linker",
            "GDT database updater",
            "Map templates",
            "Export2Rust",
        ]
    );
    // usermaps, mods and Export2Rust are missing but optional.
    let failed: Vec<_> = result.checks.iter().filter(|c| !c.passed).map(|c| c.kind).collect();
    assert_eq!(failed, [SetupCheckKind::UsermapsFolder, SetupCheckKind::ModsFolder, SetupCheckKind::Export2Rust]);
    assert!(result.is_healthy());
    assert_eq!(result.checks[1].detail(), s(&install.join("BlackOps3.exe")));
}

#[test]
fn bb_inst_05_blank_folders_fail_with_no_path_configured() {
    let result = validate_setup("", "  ", &probe());
    assert!(result.checks.iter().all(|c| !c.passed));
    assert!(result.checks.iter().all(|c| c.detail() == "No path configured"));
    assert_eq!(result.required_failures(), 9);
    assert!(!result.is_healthy());
}
