//! Steam: where it is installed, its library folders and the app manifests in them.

use std::path::{Path, PathBuf};

use crate::kv::{self, Token};
use crate::probe::{Probe, normalize_path, path_key};

/// Black Ops III's Steam app ID.
pub const GAME_APP_ID: &str = "311210";
/// Black Ops III Mod Tools' Steam app ID.
pub const MOD_TOOLS_APP_ID: &str = "455130";
/// The folder Steam installs both apps into under `steamapps\common`.
pub const COMMON_FOLDER: &str = "Call of Duty Black Ops III";

/// The values under `HKCU\Software\Valve\Steam`, read once. This is the single Steam registry
/// lookup: library detection and the Steam executable both resolve from it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SteamRegistry {
    /// `SteamPath`, usually `c:/program files (x86)/steam` with forward slashes.
    pub steam_path: Option<String>,
    /// `SteamExe`, the full path of `steam.exe`.
    pub steam_exe: Option<String>,
    /// `InstallPath`, which some installs carry under HKCU too.
    pub install_path: Option<String>,
}

impl SteamRegistry {
    /// Reads `HKCU\Software\Valve\Steam`. Missing key, missing values and errors all read as
    /// `None`; blank values count as missing.
    #[must_use]
    pub fn read() -> Self {
        read_registry()
    }

    /// The Steam folder: `SteamPath`, else the folder holding `SteamExe`, else `InstallPath`.
    /// Unnormalised; callers normalise.
    #[must_use]
    pub fn root(&self) -> Option<String> {
        let exe_dir = || {
            let exe = self.steam_exe.as_deref()?.replace('/', "\\");
            let (dir, _) = exe.rsplit_once('\\')?;
            Some(dir.to_owned())
        };
        non_blank(self.steam_path.as_deref())
            .map(str::to_owned)
            .or_else(exe_dir)
            .or_else(|| non_blank(self.install_path.as_deref()).map(str::to_owned))
    }
}

#[cfg(windows)]
fn read_registry() -> SteamRegistry {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\Valve\\Steam") else {
        return SteamRegistry::default();
    };
    let value = |name: &str| key.get_value::<String, _>(name).ok().filter(|s| !s.trim().is_empty());
    SteamRegistry { steam_path: value("SteamPath"), steam_exe: value("SteamExe"), install_path: value("InstallPath") }
}

#[cfg(not(windows))]
fn read_registry() -> SteamRegistry {
    SteamRegistry::default()
}

fn non_blank(s: Option<&str>) -> Option<&str> {
    s.filter(|s| !s.trim().is_empty())
}

/// Everything Steam-related detection starts from: the registry values and the Program Files
/// folders Steam installs into by default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SteamLocations {
    /// The Steam registry values.
    pub registry: SteamRegistry,
    /// `Program Files (x86)`.
    pub program_files_x86: Option<PathBuf>,
    /// `Program Files`.
    pub program_files: Option<PathBuf>,
}

impl SteamLocations {
    /// Reads the registry and the Program Files folders from this machine.
    #[must_use]
    pub fn from_system() -> Self {
        let folder = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        Self {
            registry: SteamRegistry::read(),
            program_files_x86: folder("ProgramFiles(x86)"),
            program_files: folder("ProgramFiles"),
        }
    }

    /// Steam library folders: the registry's Steam folder, then `Program Files (x86)\Steam`, then
    /// every library listed in each known library's `steamapps\libraryfolders.vdf` (libraries
    /// found later are read too). Only existing folders, each once (case-insensitive).
    #[must_use]
    pub fn library_roots(&self, probe: &dyn Probe) -> Vec<PathBuf> {
        let mut roots: Vec<String> = Vec::new();
        if let Some(root) = self.registry.root() {
            add_if_dir(&mut roots, &root, probe);
        }
        if let Some(pf86) = &self.program_files_x86 {
            add_if_dir(&mut roots, &pf86.join("Steam").to_string_lossy(), probe);
        }
        let mut i = 0;
        while i < roots.len() {
            let file = Path::new(&roots[i]).join("steamapps").join("libraryfolders.vdf");
            if probe.is_file(&file)
                && let Some(text) = probe.read_to_string(&file)
            {
                for path in library_paths_from_vdf(&text) {
                    add_if_dir(&mut roots, &path, probe);
                }
            }
            i += 1;
        }
        roots.into_iter().map(PathBuf::from).collect()
    }

    /// `steam.exe`: in the registry's Steam folder, then `Program Files (x86)\Steam`, then
    /// `Program Files\Steam`. The first that exists.
    #[must_use]
    pub fn executable(&self, probe: &dyn Probe) -> Option<PathBuf> {
        let registry = self
            .registry
            .root()
            .map(|root| normalize_path(&root, probe))
            .filter(|root| !root.is_empty())
            .map(|root| Path::new(&root).join("steam.exe"));
        let in_program_files = |pf: &Option<PathBuf>| pf.as_ref().map(|pf| pf.join("Steam").join("steam.exe"));
        [registry, in_program_files(&self.program_files_x86), in_program_files(&self.program_files)]
            .into_iter()
            .flatten()
            .find(|candidate| probe.is_file(candidate))
    }
}

fn add_if_dir(roots: &mut Vec<String>, path: &str, probe: &dyn Probe) {
    let normalized = normalize_path(path, probe);
    if normalized.is_empty() || !probe.is_dir(Path::new(&normalized)) {
        return;
    }
    let key = path_key(&normalized);
    if !roots.iter().any(|r| path_key(r) == key) {
        roots.push(normalized);
    }
}

/// The library paths listed in a `libraryfolders.vdf`, in the order the C# reads them: every
/// `"path"` value first (the current format), then every numbered entry whose value is a drive
/// path (the pre-2021 format, `"1" "D:\\SteamLibrary"`). Reads structure-blind, so a truncated or
/// hand-edited file still yields its paths. `\\` becomes `\`.
#[must_use]
pub fn library_paths_from_vdf(text: &str) -> Vec<String> {
    let tokens = kv::tokenize(text);
    let mut paths: Vec<String> = kv::adjacent_pairs(&tokens, |k| k.eq_ignore_ascii_case("path"), |v| !v.is_empty())
        .into_iter()
        .map(str::to_owned)
        .collect();
    let numbered =
        kv::adjacent_pairs(&tokens, |k| !k.is_empty() && k.chars().all(|c| c.is_ascii_digit()), is_drive_path);
    paths.extend(numbered.into_iter().map(str::to_owned));
    paths
}

/// `[A-Za-z]:` followed by at least one character.
fn is_drive_path(v: &str) -> bool {
    let mut chars = v.chars();
    matches!(
        (chars.next(), chars.next(), chars.next()),
        (Some(d), Some(':'), Some(_)) if d.is_ascii_alphabetic()
    )
}

/// The `installdir` value of an app manifest: the first non-empty one anywhere in the file.
#[must_use]
pub fn installdir_from_acf(text: &str) -> Option<String> {
    let tokens = kv::tokenize(text);
    kv::adjacent_pairs(&tokens, |k| k.eq_ignore_ascii_case("installdir"), |v| !v.is_empty())
        .first()
        .map(|s| (*s).to_owned())
}

/// The language Steam runs the app in: the first non-empty `language` inside a `UserConfig`
/// block (`MountedConfig` and the rest are ignored).
#[must_use]
pub fn user_config_language_from_acf(text: &str) -> Option<String> {
    let tokens = kv::tokenize(text);
    let mut i = 0;
    while i + 1 < tokens.len() {
        let opens_user_config =
            matches!(&tokens[i], Token::Str(k) if k.eq_ignore_ascii_case("UserConfig")) && tokens[i + 1] == Token::Open;
        if opens_user_config {
            let end = block_end(&tokens, i + 1);
            let found =
                kv::adjacent_pairs(&tokens[i + 2..end], |k| k.eq_ignore_ascii_case("language"), |v| !v.is_empty());
            if let Some(language) = found.first() {
                return Some((*language).to_owned());
            }
        }
        i += 1;
    }
    None
}

/// The index of the `}` closing the block opened at `open`, or the end of the tokens.
fn block_end(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0usize;
    for (i, token) in tokens.iter().enumerate().skip(open) {
        match token {
            Token::Open => depth += 1,
            Token::Close => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i;
                }
            }
            Token::Str(_) => {}
        }
    }
    tokens.len()
}

/// `appmanifest_<app_id>.acf`.
#[must_use]
pub fn manifest_file_name(app_id: &str) -> String {
    format!("appmanifest_{app_id}.acf")
}

/// `<library>\steamapps\appmanifest_<app_id>.acf`.
#[must_use]
pub fn manifest_path(library: &Path, app_id: &str) -> PathBuf {
    library.join("steamapps").join(manifest_file_name(app_id))
}

/// Where an app's manifest says it is installed in this library:
/// `<library>\steamapps\common\<installdir>`. `None` when the manifest is missing, unreadable or
/// has no `installdir`.
#[must_use]
pub fn install_dir_from_manifest(library: &Path, app_id: &str, probe: &dyn Probe) -> Option<PathBuf> {
    let manifest = manifest_path(library, app_id);
    if !probe.is_file(&manifest) {
        return None;
    }
    let dir = installdir_from_acf(&probe.read_to_string(&manifest)?)?;
    Some(library.join("steamapps").join("common").join(dir))
}
