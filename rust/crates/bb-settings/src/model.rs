//! The settings data, field for field as C# writes it. Field order is C#'s property order, so the JSON text matches.

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::enums::{BuildMode, BuildStatus, CompileMode, LaunchConfig, LightQuality, ProjectTypeTag, Theme};
use crate::timestamp::Timestamp;

/// `null` reads as the default. C# declares most of these non-nullable, and System.Text.Json either stores the null
/// (strings, lists) or rejects the whole file (numbers, bools); defaults are safer than either.
fn null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

fn is_empty(list: &[String]) -> bool {
    list.is_empty()
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's skip_serializing_if hands a reference
fn is_false(value: &bool) -> bool {
    !*value
}

/// `settings.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "SettingsWire")]
pub struct Settings {
    #[serde(rename = "WindowWidth")]
    pub window_width: f64,
    #[serde(rename = "WindowHeight")]
    pub window_height: f64,
    #[serde(rename = "WindowX")]
    pub window_x: f64,
    #[serde(rename = "WindowY")]
    pub window_y: f64,
    #[serde(rename = "WindowMaximized")]
    pub window_maximized: bool,
    #[serde(rename = "GamePath")]
    pub game_path: String,
    #[serde(rename = "ToolsPath")]
    pub tools_path: String,
    /// The last project's folder name (not its key).
    #[serde(rename = "LastActiveProject")]
    pub last_active_project: String,
    #[serde(rename = "LastActiveProjectType")]
    pub last_active_project_type: ProjectTypeTag,
    /// Project keys (`map:name`), newest first, at most [`crate::RECENT_PROJECTS_MAX`].
    #[serde(rename = "RecentProjects")]
    pub recent_projects: Vec<String>,
    /// Command palette action keys, newest first, at most [`crate::RECENT_COMMANDS_MAX`].
    #[serde(rename = "RecentCommandActions")]
    pub recent_command_actions: Vec<String>,
    #[serde(rename = "CollapsedProjectGroups")]
    pub collapsed_project_groups: Vec<String>,
    #[serde(rename = "CachedProjects")]
    pub cached_projects: Vec<CachedProject>,
    /// Per-project settings by project key. Ordinal, case-sensitive keys, in the file's order.
    #[serde(rename = "Projects")]
    pub projects: IndexMap<String, ProjectSettings>,
    #[serde(rename = "ToolShortcuts")]
    pub tool_shortcuts: Vec<ToolShortcut>,
    #[serde(rename = "Theme")]
    pub theme: Theme,
    /// Link with Dragon (when installed) instead of the stock linker.
    #[serde(rename = "UseDragon")]
    pub use_dragon: bool,
    /// Compile with Crucible (when installed) instead of cod2map64 (BB-CRU-01). Off by default, and left out of the
    /// file while off, so a file stays the same as C# 1.0.0 would write it.
    #[serde(rename = "UseCrucible", skip_serializing_if = "is_false")]
    pub use_crucible: bool,
    /// When the automatic update check last ran.
    #[serde(rename = "LastUpdateCheckUtc")]
    pub last_update_check_utc: Option<Timestamp>,
    #[serde(rename = "CheckComponentUpdates")]
    pub check_component_updates: bool,
    /// The project keys selected in the tree, restored on launch (BB-BATCH-09). New in the Rust app; C# ignores it,
    /// and it's left out of the file while empty so a file stays the same as C# would write it.
    #[serde(rename = "SelectedProjects", skip_serializing_if = "is_empty")]
    pub selected_projects: Vec<String>,
    /// Keys this version doesn't know, written back as they were.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            window_width: 1024.0,
            window_height: 640.0,
            window_x: 200.0,
            window_y: 200.0,
            window_maximized: false,
            game_path: String::new(),
            tools_path: String::new(),
            last_active_project: String::new(),
            last_active_project_type: ProjectTypeTag::Unset,
            recent_projects: Vec::new(),
            recent_command_actions: Vec::new(),
            collapsed_project_groups: Vec::new(),
            cached_projects: Vec::new(),
            projects: IndexMap::new(),
            tool_shortcuts: Vec::new(),
            theme: Theme::System,
            use_dragon: true,
            use_crucible: false,
            last_update_check_utc: None,
            check_component_updates: true,
            selected_projects: Vec::new(),
            extra: Map::new(),
        }
    }
}

/// What the file holds, before defaults and migrations. Every field is optional because C# reads each one with a
/// `??` fallback (`JsonSettingsService.Apply`).
#[derive(Deserialize)]
struct SettingsWire {
    #[serde(rename = "WindowWidth")]
    window_width: Option<f64>,
    #[serde(rename = "WindowHeight")]
    window_height: Option<f64>,
    #[serde(rename = "WindowX")]
    window_x: Option<f64>,
    #[serde(rename = "WindowY")]
    window_y: Option<f64>,
    #[serde(rename = "WindowMaximized")]
    window_maximized: Option<bool>,
    #[serde(rename = "GamePath")]
    game_path: Option<String>,
    #[serde(rename = "ToolsPath")]
    tools_path: Option<String>,
    #[serde(rename = "LastActiveProject")]
    last_active_project: Option<String>,
    #[serde(rename = "LastActiveProjectType", default)]
    last_active_project_type: ProjectTypeTag,
    #[serde(rename = "RecentProjects")]
    recent_projects: Option<Vec<String>>,
    #[serde(rename = "RecentCommandActions")]
    recent_command_actions: Option<Vec<String>>,
    #[serde(rename = "CollapsedProjectGroups")]
    collapsed_project_groups: Option<Vec<String>>,
    #[serde(rename = "CachedProjects")]
    cached_projects: Option<Vec<CachedProject>>,
    #[serde(rename = "Projects")]
    projects: Option<IndexMap<String, ProjectSettings>>,
    #[serde(rename = "ToolShortcuts")]
    tool_shortcuts: Option<Vec<ToolShortcut>>,
    #[serde(rename = "Theme", default)]
    theme: Theme,
    #[serde(rename = "UseDragon")]
    use_dragon: Option<bool>,
    /// The branch-era name for `UseDragon`. C# 1.0.0 drops it; here it's read when `UseDragon` isn't set
    /// (BB-SET-01/07), and the file is written back with `UseDragon` only.
    #[serde(rename = "UseBbLinker")]
    use_bb_linker: Option<bool>,
    #[serde(rename = "UseCrucible")]
    use_crucible: Option<bool>,
    /// `UseCrucible`'s name in the C# builds that had it.
    #[serde(rename = "UseHexagon")]
    use_hexagon: Option<bool>,
    #[serde(rename = "LastUpdateCheckUtc")]
    last_update_check_utc: Option<Timestamp>,
    #[serde(rename = "CheckComponentUpdates")]
    check_component_updates: Option<bool>,
    #[serde(rename = "SelectedProjects")]
    selected_projects: Option<Vec<String>>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl From<SettingsWire> for Settings {
    fn from(wire: SettingsWire) -> Self {
        let defaults = Self::default();
        Self {
            window_width: wire.window_width.unwrap_or(defaults.window_width),
            window_height: wire.window_height.unwrap_or(defaults.window_height),
            window_x: wire.window_x.unwrap_or(defaults.window_x),
            window_y: wire.window_y.unwrap_or(defaults.window_y),
            window_maximized: wire.window_maximized.unwrap_or_default(),
            game_path: wire.game_path.unwrap_or_default(),
            tools_path: wire.tools_path.unwrap_or_default(),
            last_active_project: wire.last_active_project.unwrap_or_default(),
            last_active_project_type: wire.last_active_project_type,
            recent_projects: wire.recent_projects.unwrap_or_default(),
            recent_command_actions: wire.recent_command_actions.unwrap_or_default(),
            collapsed_project_groups: wire.collapsed_project_groups.unwrap_or_default(),
            cached_projects: wire.cached_projects.unwrap_or_default(),
            projects: wire.projects.unwrap_or_default(),
            tool_shortcuts: wire.tool_shortcuts.unwrap_or_default(),
            theme: wire.theme,
            use_dragon: wire.use_dragon.or(wire.use_bb_linker).unwrap_or(true),
            use_crucible: wire.use_crucible.or(wire.use_hexagon).unwrap_or(false),
            last_update_check_utc: wire.last_update_check_utc,
            check_component_updates: wire.check_component_updates.unwrap_or(true),
            selected_projects: wire.selected_projects.unwrap_or_default(),
            extra: wire.extra,
        }
    }
}

/// `CachedProjectData`: what the last scan found, so the list shows before the next scan finishes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CachedProject {
    #[serde(rename = "Name", deserialize_with = "null_default")]
    pub name: String,
    #[serde(rename = "FolderPath", deserialize_with = "null_default")]
    pub folder_path: String,
    #[serde(rename = "ZoneFilePath", deserialize_with = "null_default")]
    pub zone_file_path: String,
    #[serde(rename = "Type")]
    pub project_type: ProjectTypeTag,
    #[serde(rename = "ZoneFiles", deserialize_with = "null_default")]
    pub zone_files: Vec<String>,
    #[serde(rename = "SizeBytes", deserialize_with = "null_default")]
    pub size_bytes: i64,
    #[serde(rename = "IsPublished", deserialize_with = "null_default")]
    pub is_published: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `ToolShortcut`: an external tool on the Tools menu.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolShortcut {
    #[serde(rename = "Name", deserialize_with = "null_default")]
    pub name: String,
    #[serde(rename = "ExePath", deserialize_with = "null_default")]
    pub exe_path: String,
    #[serde(rename = "Arguments", deserialize_with = "null_default")]
    pub arguments: String,
    #[serde(rename = "IconCachePath")]
    pub icon_cache_path: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

pub type SettingValue = serde_json::Value;
pub type ModuleSettings = std::collections::BTreeMap<String, std::collections::BTreeMap<String, SettingValue>>;

/// `BuildPreset`: a named set of build steps.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildPreset {
    #[serde(rename = "ModuleSettings", skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub module_settings: ModuleSettings,
    #[serde(rename = "Name", deserialize_with = "null_default")]
    pub name: String,
    #[serde(rename = "IsCompileChecked", deserialize_with = "null_default")]
    pub is_compile_checked: bool,
    #[serde(rename = "CompileModeIndex")]
    pub compile_mode: CompileMode,
    #[serde(rename = "IsLightChecked", deserialize_with = "null_default")]
    pub is_light_checked: bool,
    #[serde(rename = "LightQualityIndex")]
    pub light_quality: LightQuality,
    #[serde(rename = "IsLinkChecked", deserialize_with = "null_default")]
    pub is_link_checked: bool,
    /// Mod zones to link; `None` means "every zone" and is written as `null`.
    #[serde(rename = "CheckedZones")]
    pub checked_zones: Option<Vec<String>>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl BuildPreset {
    /// What the build bar shows when every step is ticked, or a mix no preset matches; reserved as preset names.
    pub const ALL_STEPS_NAME: &'static str = "All steps";
    pub const CUSTOM_NAME: &'static str = "Custom";
}

/// `ProjectSettings`: everything Blackbird remembers about one project (BB-SET-02).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectSettings {
    #[serde(rename = "ModuleSettings", skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub module_settings: ModuleSettings,
    /// Display metadata. Doesn't rename folders or assets.
    #[serde(rename = "DisplayName", deserialize_with = "null_default")]
    pub display_name: String,
    #[serde(rename = "Category", deserialize_with = "null_default")]
    pub category: String,
    #[serde(rename = "IsFavorite", deserialize_with = "null_default")]
    pub is_favorite: bool,
    #[serde(rename = "Notes", deserialize_with = "null_default")]
    pub notes: String,
    #[serde(rename = "LaunchConfigIndex")]
    pub launch_config: LaunchConfig,
    /// Dvars per launch config key (`"Dev"`, `"Ship"`).
    #[serde(rename = "EnvironmentDvars", deserialize_with = "null_default")]
    pub environment_dvars: IndexMap<String, IndexMap<String, String>>,
    /// Build language per launch config key: a language name, or [`LaunchConfig::DEFAULT_BUILD_LANGUAGE`].
    #[serde(rename = "EnvironmentBuildLanguages", deserialize_with = "null_default")]
    pub environment_build_languages: IndexMap<String, String>,
    #[serde(rename = "IsCompileChecked", deserialize_with = "null_default")]
    pub is_compile_checked: bool,
    #[serde(rename = "CompileModeIndex")]
    pub compile_mode: CompileMode,
    #[serde(rename = "IsLightChecked", deserialize_with = "null_default")]
    pub is_light_checked: bool,
    #[serde(rename = "LightQualityIndex")]
    pub light_quality: LightQuality,
    #[serde(rename = "IsLinkChecked", deserialize_with = "null_default")]
    pub is_link_checked: bool,
    #[serde(rename = "BuildPresets", deserialize_with = "null_default")]
    pub build_presets: Vec<BuildPreset>,
    #[serde(rename = "BuildModeIndex")]
    pub build_mode: BuildMode,
    /// Mod zones to link; `None` (written `null`) for a map, or a mod never saved.
    #[serde(rename = "CheckedZones")]
    pub checked_zones: Option<Vec<String>>,
    #[serde(rename = "RunOptions", deserialize_with = "null_default")]
    pub run_options: String,
    #[serde(rename = "QuickLaunchMap", deserialize_with = "null_default")]
    pub quick_launch_map: String,
    #[serde(rename = "LaunchOnline", deserialize_with = "null_default")]
    pub launch_online: bool,
    #[serde(rename = "LastBuildStatus")]
    pub last_build_status: Option<BuildStatus>,
    #[serde(rename = "LastBuildErrorCount", deserialize_with = "null_default")]
    pub last_build_error_count: i32,
    #[serde(rename = "LastBuildWarningCount", deserialize_with = "null_default")]
    pub last_build_warning_count: i32,
    #[serde(rename = "LastBuildTimestamp")]
    pub last_build_timestamp: Option<Timestamp>,
    #[serde(rename = "LastBuildDurationMs", deserialize_with = "null_default")]
    pub last_build_duration_ms: i64,
    /// The last submitted step summary. Older launchers recorded the outcome alone.
    #[serde(rename = "LastBuildSteps", skip_serializing_if = "Option::is_none")]
    pub last_build_steps: Option<String>,
    /// Set when "Prepare for publish" succeeds; cleared by any later build so the publish dialog can warn that the
    /// linked output is stale.
    #[serde(rename = "LastPublishPrepTimestamp")]
    pub last_publish_prep_timestamp: Option<Timestamp>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl ProjectSettings {
    /// True when the user hasn't set anything worth keeping (C#'s `PreferLegacySettings.IsEmpty`).
    #[must_use]
    pub fn holds_nothing(&self) -> bool {
        self.display_name.is_empty()
            && self.category.is_empty()
            && self.notes.is_empty()
            && self.environment_dvars.values().all(IndexMap::is_empty)
            && self.build_presets.is_empty()
            && self.module_settings.is_empty()
            && self.run_options.is_empty()
            && self.quick_launch_map.is_empty()
    }

    /// Whether a mod's build includes this zone: every one, until some are chosen.
    #[must_use]
    pub fn builds_zone(&self, zone: &str) -> bool {
        self.checked_zones.as_ref().is_none_or(|chosen| chosen.iter().any(|c| c.eq_ignore_ascii_case(zone)))
    }
}

#[test]
fn module_values_survive_uninstall_and_reload() {
    let mut settings = crate::Settings::default();
    let project = settings.projects.entry("Map:zm_demo".into()).or_default();
    project.module_settings = serde_json::from_value(serde_json::json!({
        "future":{"unknown":[1,2],"custom":{"x":false}},
        "livewire":{"hotReload":true,"futureOption":"value"}
    }))
    .unwrap();
    assert!(!project.holds_nothing());
    let saved = crate::to_json(&settings);
    assert_eq!(crate::parse(&saved).unwrap().projects, settings.projects);
}
