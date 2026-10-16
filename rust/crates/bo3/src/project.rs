//! Maps and mods in a game folder, and the map templates in a Mod Tools folder.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::probe::{Probe, normalize_path};

/// The zones a mod may have, in the order the C# lists them.
pub const MOD_ZONES: [&str; 4] = ["core_mod", "mp_mod", "cp_mod", "zm_mod"];

/// A map or a mod.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProjectKind {
    /// `usermaps\<name>`
    Map,
    /// `mods\<name>`
    Mod,
}

impl ProjectKind {
    /// `map` or `mod`, as project keys spell it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::Mod => "mod",
        }
    }

    /// The folder under the game folder that holds this kind: `usermaps` or `mods`.
    #[must_use]
    pub fn folder(self) -> &'static str {
        match self {
            Self::Map => "usermaps",
            Self::Mod => "mods",
        }
    }
}

/// A project's identity in settings, recents and log names: `map:<name>` or `mod:<name>`. A map
/// and a mod may share a name; their keys differ. The name keeps its case.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct ProjectKey(String);

impl ProjectKey {
    /// The key for a project of this kind and folder name (C# `ProjectItem.KeyFor`).
    #[must_use]
    pub fn new(kind: ProjectKind, name: &str) -> Self {
        Self(format!("{}:{name}", kind.as_str()))
    }

    /// The key as stored.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProjectKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One zone a project builds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Zone {
    /// The zone name: the map's name, or one of [`MOD_ZONES`].
    pub name: String,
    /// `<project>\zone_source\<name>.zone`.
    pub file: PathBuf,
}

/// A map or mod found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    /// Map or mod.
    pub kind: ProjectKind,
    /// The folder name.
    pub name: String,
    /// `<game>\usermaps\<name>` or `<game>\mods\<name>`.
    pub path: PathBuf,
    /// A map's single zone, or the mod zones present, in [`MOD_ZONES`] order. Never empty.
    pub zones: Vec<Zone>,
}

impl Project {
    /// The project's settings key.
    #[must_use]
    pub fn key(&self) -> ProjectKey {
        ProjectKey::new(self.kind, &self.name)
    }
}

/// Subfolders sorted by name, case-insensitively, so results don't depend on the filesystem's
/// listing order (NTFS lists them this way already).
fn sorted_subdirectories(dir: &Path, probe: &dyn Probe) -> Vec<(String, PathBuf)> {
    let mut dirs: Vec<(String, PathBuf)> = probe
        .subdirectories(dir)
        .into_iter()
        .filter_map(|p| Some((p.file_name()?.to_string_lossy().into_owned(), p)))
        .collect();
    dirs.sort_by(|(a, _), (b, _)| a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b)));
    dirs
}

fn zone_file(project_dir: &Path, zone: &str) -> PathBuf {
    project_dir.join("zone_source").join(format!("{zone}.zone"))
}

/// The game folder's `usermaps` or `mods`, or `None` when the game folder is blank (the C# would
/// have scanned the working directory) or the folder doesn't exist.
fn kind_folder(game_path: &str, kind: ProjectKind, probe: &dyn Probe) -> Option<PathBuf> {
    let game = normalize_path(game_path, probe);
    if game.is_empty() {
        return None;
    }
    let folder = Path::new(&game).join(kind.folder());
    probe.is_dir(&folder).then_some(folder)
}

/// Maps: every `usermaps\<n>` holding `zone_source\<n>.zone` (C# `ScanMaps`).
#[must_use]
pub fn scan_maps(game_path: &str, probe: &dyn Probe) -> Vec<Project> {
    let Some(folder) = kind_folder(game_path, ProjectKind::Map, probe) else {
        return Vec::new();
    };
    sorted_subdirectories(&folder, probe)
        .into_iter()
        .filter_map(|(name, path)| {
            let file = zone_file(&path, &name);
            probe.is_file(&file).then(|| Project {
                kind: ProjectKind::Map,
                zones: vec![Zone { name: name.clone(), file }],
                name,
                path,
            })
        })
        .collect()
}

/// Mods: every `mods\<n>` holding at least one of `zone_source\{core,mp,cp,zm}_mod.zone`
/// (C# `ScanMods`).
#[must_use]
pub fn scan_mods(game_path: &str, probe: &dyn Probe) -> Vec<Project> {
    let Some(folder) = kind_folder(game_path, ProjectKind::Mod, probe) else {
        return Vec::new();
    };
    sorted_subdirectories(&folder, probe)
        .into_iter()
        .filter_map(|(name, path)| {
            let zones: Vec<Zone> = MOD_ZONES
                .iter()
                .map(|zone| Zone { name: (*zone).to_owned(), file: zone_file(&path, zone) })
                .filter(|zone| probe.is_file(&zone.file))
                .collect();
            (!zones.is_empty()).then_some(Project { kind: ProjectKind::Mod, name, path, zones })
        })
        .collect()
}

/// Maps, then mods.
#[must_use]
pub fn scan_projects(game_path: &str, probe: &dyn Probe) -> Vec<Project> {
    let mut projects = scan_maps(game_path, probe);
    projects.extend(scan_mods(game_path, probe));
    projects
}

/// Map templates: the folders in `<tools>\rex\templates` that hold a `usermaps\template` tree
/// (the same folder also holds the "Mod" template, which doesn't), sorted by name
/// case-insensitively (C# `ScanMapTemplates`).
#[must_use]
pub fn scan_map_templates(tools_path: &str, probe: &dyn Probe) -> Vec<String> {
    let tools = normalize_path(tools_path, probe);
    if tools.is_empty() {
        return Vec::new();
    }
    let folder = Path::new(&tools).join("rex").join("templates");
    if !probe.is_dir(&folder) {
        return Vec::new();
    }
    sorted_subdirectories(&folder, probe)
        .into_iter()
        .filter(|(_, path)| probe.is_dir(&path.join("usermaps").join("template")))
        .map(|(name, _)| name)
        .collect()
}
