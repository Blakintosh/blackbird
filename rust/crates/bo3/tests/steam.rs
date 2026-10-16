//! BB-INST-02: Steam libraries from the one registry lookup, `libraryfolders.vdf` and the app
//! manifests.

mod common;

use std::path::PathBuf;

use bo3::steam::{installdir_from_acf, library_paths_from_vdf};
use bo3::{DetectInputs, SteamLocations, SteamRegistry, detect_paths};
use common::*;

#[test]
fn bb_inst_02_libraryfolders_current_format_with_escaped_backslashes() {
    let text = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Program Files (x86)\\\\Steam\"\n\
                \t\t\"label\"\t\t\"\"\n\t\t\"apps\"\n\t\t{\n\t\t\t\"311210\"\t\t\"103154542843\"\n\t\t}\n\t}\n\
                \t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t\t\"label\"\t\t\"Games\"\n\t}\n\
                \t\"2\"\n\t{\n\t\t\"path\"\t\t\"E:\\\\Games\\\\Steam Library\"\n\t}\n}\n";
    assert_eq!(
        library_paths_from_vdf(text),
        ["C:\\Program Files (x86)\\Steam", "D:\\SteamLibrary", "E:\\Games\\Steam Library"]
    );
}

#[test]
fn bb_inst_02_libraryfolders_legacy_numbered_format() {
    let text = "\"LibraryFolders\"\n{\n\t\"TimeNextStatsReport\"\t\t\"1617000000\"\n\
                \t\"ContentStatsID\"\t\t\"-1234567890123456789\"\n\
                \t\"1\"\t\t\"D:\\\\SteamLibrary\"\n\t\"2\"\t\t\"f:\\\\Steam\"\n}\n";
    assert_eq!(library_paths_from_vdf(text), ["D:\\SteamLibrary", "f:\\Steam"]);
}

#[test]
fn bb_inst_02_libraryfolders_reads_what_the_csharp_regex_read() {
    // "path" entries come before numbered ones, wherever they sit in the file.
    let mixed = "\"1\" \"D:\\\\Old\" \"x\" { \"path\" \"E:\\\\New\" }";
    assert_eq!(library_paths_from_vdf(mixed), ["E:\\New", "D:\\Old"]);
    // Truncated mid-file, braces unbalanced.
    let truncated = "\"libraryfolders\" { \"0\" { \"path\" \"C:\\\\Steam\" } } } \"1\" { \"path\" \"D:\\\\Lib";
    assert_eq!(library_paths_from_vdf(truncated), ["C:\\Steam", "D:\\Lib"]);
    // Hand-written single backslashes and a trailing one survive.
    assert_eq!(library_paths_from_vdf("\"path\" \"D:\\Games\\\""), ["D:\\Games\\"]);
    // Numbered values that aren't drive paths, empty paths and app sizes are ignored.
    let noise = "\"apps\" { \"311210\" \"1234\" } \"1\" \"D:\" \"path\" \"\"";
    assert!(library_paths_from_vdf(noise).is_empty());
}

#[test]
fn bb_inst_02_installdir_from_manifest() {
    let text = appmanifest("455130", "Call of Duty Black Ops III", "english");
    assert_eq!(installdir_from_acf(&text).as_deref(), Some("Call of Duty Black Ops III"));
    assert_eq!(installdir_from_acf("\"AppState\" { \"installdir\" \"\" }"), None);
    assert_eq!(installdir_from_acf("\"AppState\" { \"installdir\""), None);
    assert_eq!(installdir_from_acf("not a manifest"), None);
}

#[test]
fn bb_inst_02_registry_root_prefers_steam_path_then_steam_exe_then_install_path() {
    let all = SteamRegistry {
        steam_path: Some("c:/program files (x86)/steam".into()),
        steam_exe: Some("d:/steam/steam.exe".into()),
        install_path: Some("E:\\Steam".into()),
    };
    assert_eq!(all.root().as_deref(), Some("c:/program files (x86)/steam"));
    let exe = SteamRegistry { steam_path: Some("  ".into()), ..all.clone() };
    assert_eq!(exe.root().as_deref(), Some("d:\\steam"));
    let install = SteamRegistry { steam_path: None, steam_exe: None, ..all };
    assert_eq!(install.root().as_deref(), Some("E:\\Steam"));
    assert_eq!(SteamRegistry::default().root(), None);
}

#[test]
fn bb_inst_02_library_roots_follow_registry_program_files_and_every_vdf() {
    let tmp = tempfile::tempdir().unwrap();
    let steam = make_library(&tmp.path().join("Steam"));
    let pf86 = tmp.path().join("PF86");
    let default_steam = make_library(&pf86.join("Steam"));
    let lib_a = make_library(&tmp.path().join("LibA"));
    let lib_b = make_library(&tmp.path().join("LibB"));
    let missing = tmp.path().join("Unplugged");
    // Steam's own file lists itself (in different case), a library and an unplugged drive.
    let upper = PathBuf::from(s(&steam).to_uppercase());
    write(&steam.join("steamapps").join("libraryfolders.vdf"), &libraryfolders_vdf(&[&upper, &lib_a, &missing]));
    // A library found later has its own (older) file naming another.
    write(&lib_a.join("steamapps").join("libraryfolders.vdf"), &legacy_libraryfolders_vdf(&[&lib_b]));
    let locations = SteamLocations { program_files_x86: Some(pf86), ..steam_at(&steam) };
    assert_eq!(locations.library_roots(&probe()), [steam, default_steam, lib_a, lib_b]);
}

#[test]
fn bb_inst_02_manifest_installdir_finds_a_renamed_install() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = make_library(&tmp.path().join("SteamLibrary"));
    let game = make_game(&lib.join("steamapps").join("common").join("BO3 Renamed"));
    let tools = make_tools(&lib.join("steamapps").join("common").join("BO3 Tools"));
    write_manifest(&lib, "311210", "BO3 Renamed", "english");
    write_manifest(&lib, "455130", "BO3 Tools", "english");

    let inputs = DetectInputs { steam: steam_at(&lib), ..empty_inputs() };
    let found = detect_paths(&inputs, &probe());
    assert_eq!(found.game_path, Some(game));
    assert_eq!(found.tools_path, Some(tools));
}

#[test]
fn bb_inst_02_broken_installs_and_manifests_are_skipped() {
    let tmp = tempfile::tempdir().unwrap();
    let steam = make_library(&tmp.path().join("Steam"));
    let broken = make_library(&tmp.path().join("BrokenLib"));
    let good = make_library(&tmp.path().join("GoodLib"));
    write(&steam.join("steamapps").join("libraryfolders.vdf"), &libraryfolders_vdf(&[&steam, &broken, &good]));
    // Steam's own library: a manifest pointing at a folder that isn't there.
    write_manifest(&steam, "311210", "Gone", "english");
    // The broken library: an install without BlackOps3.exe, tools missing Radiant, and a manifest
    // with no installdir.
    let half = common_bo3(&broken);
    touch(&half.join("bin").join("linker_modtools.exe"));
    write(&broken.join("steamapps").join("appmanifest_455130.acf"), "\"AppState\" { \"appid\" \"455130\" ");
    let install = make_install(&common_bo3(&good));

    let inputs = DetectInputs { steam: steam_at(&steam), ..empty_inputs() };
    let found = detect_paths(&inputs, &probe());
    assert_eq!(found.game_path, Some(install.clone()));
    assert_eq!(found.tools_path, Some(install));
}

#[test]
fn bb_inst_02_steam_executable_registry_then_program_files() {
    let tmp = tempfile::tempdir().unwrap();
    let steam = tmp.path().join("Steam");
    let pf86 = tmp.path().join("PF86");
    let pf = tmp.path().join("PF");
    let locations =
        SteamLocations { program_files_x86: Some(pf86.clone()), program_files: Some(pf.clone()), ..steam_at(&steam) };
    assert_eq!(locations.executable(&probe()), None);
    touch(&pf.join("Steam").join("steam.exe"));
    assert_eq!(locations.executable(&probe()), Some(pf.join("Steam").join("steam.exe")));
    touch(&pf86.join("Steam").join("steam.exe"));
    assert_eq!(locations.executable(&probe()), Some(pf86.join("Steam").join("steam.exe")));
    touch(&steam.join("steam.exe"));
    assert_eq!(locations.executable(&probe()), Some(steam.join("steam.exe")));

    // Only SteamExe set: the same registry lookup resolves the executable.
    let exe_only = SteamLocations {
        registry: SteamRegistry {
            steam_exe: Some(s(&steam.join("steam.exe")).replace('\\', "/")),
            ..SteamRegistry::default()
        },
        ..SteamLocations::default()
    };
    assert_eq!(exe_only.executable(&probe()), Some(steam.join("steam.exe")));
}
