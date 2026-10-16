//! Finding the Black Ops III game and Mod Tools folders.
//!
//! The decision is a pure function of [`DetectInputs`] and a [`Probe`]. Only
//! [`DetectInputs::from_system`] reads the environment, the registry and the executable's folder.

use std::collections::HashSet;
use std::iter;
use std::path::{Path, PathBuf};

use crate::probe::{Probe, normalize_path, path_key};
use crate::steam::{COMMON_FOLDER, GAME_APP_ID, MOD_TOOLS_APP_ID, SteamLocations, install_dir_from_manifest};

/// The game's executable, relative to the game folder.
pub const GAME_EXE: &str = "BlackOps3.exe";
/// The two tools that mark a Mod Tools folder, relative to it.
pub const TOOLS_MARKERS: [&str; 2] = ["bin\\linker_modtools.exe", "bin\\radiant_modtools.exe"];

/// Everything install detection starts from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DetectInputs {
    /// The saved game folder setting (may be blank, stale or unnormalised).
    pub saved_game: String,
    /// The saved Mod Tools folder setting.
    pub saved_tools: String,
    /// `TA_GAME_PATH`.
    pub env_game: Option<String>,
    /// `TA_TOOLS_PATH`.
    pub env_tools: Option<String>,
    /// The folder holding the running executable. When it is `<BO3>\bin`, `<BO3>` is a candidate.
    pub exe_dir: Option<PathBuf>,
    /// The Steam registry values and Program Files folders.
    pub steam: SteamLocations,
}

impl DetectInputs {
    /// Inputs read from this machine: the two `TA_*` variables, the running executable's folder
    /// and the Steam registry. The saved settings are the caller's.
    #[must_use]
    pub fn from_system(saved_game: impl Into<String>, saved_tools: impl Into<String>) -> Self {
        Self {
            saved_game: saved_game.into(),
            saved_tools: saved_tools.into(),
            env_game: std::env::var("TA_GAME_PATH").ok(),
            env_tools: std::env::var("TA_TOOLS_PATH").ok(),
            exe_dir: std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)),
            steam: SteamLocations::from_system(),
        }
    }
}

/// Where a detected path came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetectionSource {
    /// The saved setting was already valid.
    ExistingSetting,
    /// Found through the environment, the executable's folder or Steam.
    Detected,
}

impl DetectionSource {
    /// The C# label (`SetupDetectionResult.Source`).
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::ExistingSetting => "Existing setting",
            Self::Detected => "Detected from Steam or environment",
        }
    }
}

/// What [`detect_paths`] found. Paths are normalised.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SetupDetection {
    /// A valid game folder, if any.
    pub game_path: Option<PathBuf>,
    /// A valid Mod Tools folder, if any.
    pub tools_path: Option<PathBuf>,
    /// The source of the game path, or of the tools path when no game path was found.
    pub source: Option<DetectionSource>,
}

/// Whether `path` is a game folder: it holds `BlackOps3.exe`. Blank paths never are (the C#
/// would have probed the working directory for a path that normalised to nothing).
#[must_use]
pub fn is_game_path(path: &str, probe: &dyn Probe) -> bool {
    let normalized = normalize_path(path, probe);
    !normalized.is_empty() && probe.is_file(&Path::new(&normalized).join(GAME_EXE))
}

/// Whether `path` is a Mod Tools folder: it holds `bin\linker_modtools.exe` and
/// `bin\radiant_modtools.exe`.
#[must_use]
pub fn is_tools_path(path: &str, probe: &dyn Probe) -> bool {
    let normalized = normalize_path(path, probe);
    !normalized.is_empty()
        && TOOLS_MARKERS.iter().all(|marker| probe.is_file(&marker_path(Path::new(&normalized), marker)))
}

fn marker_path(root: &Path, marker: &str) -> PathBuf {
    marker.split('\\').fold(root.to_path_buf(), |p, part| p.join(part))
}

/// `<BO3>` when the executable runs from `<BO3>\bin` in place of the official launcher.
#[must_use]
pub fn install_root_from_exe(exe_dir: &Path) -> Option<PathBuf> {
    let name = exe_dir.file_name()?.to_string_lossy();
    if name.eq_ignore_ascii_case("bin") { exe_dir.parent().map(Path::to_path_buf) } else { None }
}

/// Finds the game and Mod Tools folders (C# `DetectPaths`).
///
/// Game: the saved setting if valid, else the first valid of `TA_GAME_PATH`, the executable's
/// `<BO3>`, then for each Steam library its `common\Call of Duty Black Ops III` and the folder
/// `appmanifest_311210.acf` names. Tools: the saved setting if valid, else the first valid of
/// `TA_TOOLS_PATH`, the game folder (detected, else the saved one), the executable's `<BO3>`, then
/// for each library its common folder and the `455130` and `311210` manifests' folders.
/// Candidates are tried lazily and once each; Steam is only consulted when the earlier ones fail.
#[must_use]
pub fn detect_paths(inputs: &DetectInputs, probe: &dyn Probe) -> SetupDetection {
    let mut result = SetupDetection::default();
    let mut libraries: Option<Vec<PathBuf>> = None;
    let exe_root =
        || inputs.exe_dir.as_deref().and_then(install_root_from_exe).map(|p| p.to_string_lossy().into_owned());

    if is_game_path(&inputs.saved_game, probe) {
        result.game_path = Some(PathBuf::from(normalize_path(&inputs.saved_game, probe)));
        result.source = Some(DetectionSource::ExistingSetting);
    } else {
        let early = [inputs.env_game.clone(), exe_root()];
        let found = first_valid(&early, &mut libraries, inputs, probe, &[GAME_APP_ID], is_game_path);
        if let Some(found) = found {
            result.game_path = Some(found);
            result.source = Some(DetectionSource::Detected);
        }
    }

    if is_tools_path(&inputs.saved_tools, probe) {
        result.tools_path = Some(PathBuf::from(normalize_path(&inputs.saved_tools, probe)));
        result.source.get_or_insert(DetectionSource::ExistingSetting);
    } else {
        let game_for_tools =
            result.game_path.as_ref().map_or_else(|| inputs.saved_game.clone(), |p| p.to_string_lossy().into_owned());
        let early = [inputs.env_tools.clone(), Some(game_for_tools), exe_root()];
        let apps = [MOD_TOOLS_APP_ID, GAME_APP_ID];
        if let Some(found) = first_valid(&early, &mut libraries, inputs, probe, &apps, is_tools_path) {
            result.tools_path = Some(found);
            result.source.get_or_insert(DetectionSource::Detected);
        }
    }

    result
}

/// The first candidate that passes `is_valid`: the `early` ones, then per Steam library its
/// common folder and each app's manifest folder. Blank and repeated (case-insensitive) candidates
/// are skipped. The library list is computed on first need and shared between calls.
fn first_valid(
    early: &[Option<String>],
    libraries: &mut Option<Vec<PathBuf>>,
    inputs: &DetectInputs,
    probe: &dyn Probe,
    app_ids: &[&str],
    is_valid: fn(&str, &dyn Probe) -> bool,
) -> Option<PathBuf> {
    let mut seen = HashSet::new();
    let mut try_candidate = |candidate: Option<String>| -> Option<PathBuf> {
        let candidate = candidate.filter(|c| !c.trim().is_empty())?;
        let normalized = normalize_path(&candidate, probe);
        if !seen.insert(path_key(&normalized)) || !is_valid(&normalized, probe) {
            return None;
        }
        Some(PathBuf::from(normalized))
    };

    if let Some(found) = early.iter().cloned().find_map(&mut try_candidate) {
        return Some(found);
    }

    let libraries = libraries.get_or_insert_with(|| inputs.steam.library_roots(probe));
    libraries.iter().find_map(|library| {
        let common = library.join("steamapps").join("common").join(COMMON_FOLDER);
        iter::once(Some(common))
            .chain(app_ids.iter().map(|app| install_dir_from_manifest(library, app, probe)))
            .find_map(|candidate| try_candidate(candidate.map(|p| p.to_string_lossy().into_owned())))
    })
}

/// The settings to start with (C# `ApplyInitialPaths`): a blank saved path is filled from its
/// `TA_*` variable when that is valid, then from [`detect_paths`]. A non-blank saved path is kept
/// as it is, even when it no longer points at an install.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InitialPaths {
    /// The game folder setting to use.
    pub game: String,
    /// The Mod Tools folder setting to use.
    pub tools: String,
    /// Whether either differs from what was saved, so the settings need writing.
    pub changed: bool,
}

/// Computes [`InitialPaths`] from the saved settings and the machine.
#[must_use]
pub fn initial_paths(inputs: &DetectInputs, probe: &dyn Probe) -> InitialPaths {
    let mut paths = InitialPaths { game: inputs.saved_game.clone(), tools: inputs.saved_tools.clone(), changed: false };
    let fill_from_env = |current: &mut String, env: Option<&str>, valid: fn(&str, &dyn Probe) -> bool| match env {
        Some(env) if current.trim().is_empty() && valid(env, probe) => {
            *current = normalize_path(env, probe);
            true
        }
        _ => false,
    };
    paths.changed |= fill_from_env(&mut paths.game, inputs.env_game.as_deref(), is_game_path);
    paths.changed |= fill_from_env(&mut paths.tools, inputs.env_tools.as_deref(), is_tools_path);

    if paths.game.trim().is_empty() || paths.tools.trim().is_empty() {
        let current =
            DetectInputs { saved_game: paths.game.clone(), saved_tools: paths.tools.clone(), ..inputs.clone() };
        let detected = detect_paths(&current, probe);
        if paths.game.trim().is_empty()
            && let Some(game) = detected.game_path
        {
            paths.game = game.to_string_lossy().into_owned();
            paths.changed = true;
        }
        if paths.tools.trim().is_empty()
            && let Some(tools) = detected.tools_path
        {
            paths.tools = tools.to_string_lossy().into_owned();
            paths.changed = true;
        }
    }
    paths
}
