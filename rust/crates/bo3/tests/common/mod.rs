//! Fake installs and Steam files for the bo3 tests.
#![allow(dead_code)]
// Fixture helpers run only inside tests; a failed setup should fail the test loudly.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};

use bo3::{DetectInputs, FsProbe, SteamLocations, SteamRegistry};

/// A probe over the real filesystem with an empty environment.
pub fn probe() -> FsProbe {
    FsProbe::with_vars(Vec::<(String, String)>::new())
}

pub fn touch(path: &Path) {
    write(path, "");
}

pub fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

pub fn s(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// `path` written the way Steam writes it in a VDF: every backslash doubled.
pub fn vdf_escape(path: &Path) -> String {
    s(path).replace('\\', "\\\\")
}

/// A game folder: `BlackOps3.exe`.
pub fn make_game(dir: &Path) -> PathBuf {
    touch(&dir.join("BlackOps3.exe"));
    dir.to_path_buf()
}

/// A Mod Tools folder: the linker and Radiant.
pub fn make_tools(dir: &Path) -> PathBuf {
    touch(&dir.join("bin").join("linker_modtools.exe"));
    touch(&dir.join("bin").join("radiant_modtools.exe"));
    dir.to_path_buf()
}

/// A game folder with Mod Tools installed into it, as Steam does.
pub fn make_install(dir: &Path) -> PathBuf {
    make_tools(&make_game(dir))
}

/// A Steam library folder with a `steamapps\common` folder.
pub fn make_library(dir: &Path) -> PathBuf {
    fs::create_dir_all(dir.join("steamapps").join("common")).unwrap();
    dir.to_path_buf()
}

pub fn common_bo3(library: &Path) -> PathBuf {
    library.join("steamapps").join("common").join("Call of Duty Black Ops III")
}

/// A current-format `libraryfolders.vdf` (Steam since mid-2021) listing these libraries.
pub fn libraryfolders_vdf(libraries: &[&Path]) -> String {
    let mut out = String::from("\"libraryfolders\"\n{\n");
    for (i, lib) in libraries.iter().enumerate() {
        out.push_str(&format!(
            "\t\"{i}\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t\t\"label\"\t\t\"\"\n\t\t\"contentid\"\t\t\"5512381208893224337\"\n\
             \t\t\"totalsize\"\t\t\"0\"\n\t\t\"update_clean_bytes_tally\"\t\t\"4207120530\"\n\
             \t\t\"time_last_update_verified\"\t\t\"1697000000\"\n\t\t\"apps\"\n\t\t{{\n\
             \t\t\t\"228980\"\t\t\"393542463\"\n\t\t\t\"311210\"\t\t\"103154542843\"\n\t\t}}\n\t}}\n",
            vdf_escape(lib)
        ));
    }
    out.push_str("}\n");
    out
}

/// The pre-2021 `libraryfolders.vdf`: numbered keys whose values are the paths.
pub fn legacy_libraryfolders_vdf(libraries: &[&Path]) -> String {
    let mut out = String::from(
        "\"LibraryFolders\"\n{\n\t\"TimeNextStatsReport\"\t\t\"1617000000\"\n\t\"ContentStatsID\"\t\t\"-1234567890123456789\"\n",
    );
    for (i, lib) in libraries.iter().enumerate() {
        out.push_str(&format!("\t\"{}\"\t\t\"{}\"\n", i + 1, vdf_escape(lib)));
    }
    out.push_str("}\n");
    out
}

/// An `appmanifest_<id>.acf` like Steam writes.
pub fn appmanifest(app_id: &str, installdir: &str, language: &str) -> String {
    format!(
        "\"AppState\"\n{{\n\t\"appid\"\t\t\"{app_id}\"\n\t\"Universe\"\t\t\"1\"\n\
         \t\"name\"\t\t\"Call of Duty: Black Ops III\"\n\t\"StateFlags\"\t\t\"4\"\n\
         \t\"installdir\"\t\t\"{installdir}\"\n\t\"LastUpdated\"\t\t\"1696000000\"\n\
         \t\"SizeOnDisk\"\t\t\"103154542843\"\n\t\"buildid\"\t\t\"8443211\"\n\
         \t\"InstalledDepots\"\n\t{{\n\t\t\"311211\"\n\t\t{{\n\t\t\t\"manifest\"\t\t\"6286853393432425350\"\n\
         \t\t\t\"size\"\t\t\"1404112048\"\n\t\t}}\n\t}}\n\
         \t\"UserConfig\"\n\t{{\n\t\t\"language\"\t\t\"{language}\"\n\t}}\n\
         \t\"MountedConfig\"\n\t{{\n\t\t\"language\"\t\t\"english\"\n\t}}\n}}\n"
    )
}

pub fn write_manifest(library: &Path, app_id: &str, installdir: &str, language: &str) {
    write(
        &library.join("steamapps").join(format!("appmanifest_{app_id}.acf")),
        &appmanifest(app_id, installdir, language),
    );
}

/// Inputs with nothing saved, no environment and no Steam.
pub fn empty_inputs() -> DetectInputs {
    DetectInputs::default()
}

/// Steam whose registry `SteamPath` is `root` (written with forward slashes, as Steam does).
pub fn steam_at(root: &Path) -> SteamLocations {
    SteamLocations {
        registry: SteamRegistry { steam_path: Some(s(root).replace('\\', "/")), ..SteamRegistry::default() },
        ..SteamLocations::default()
    }
}
