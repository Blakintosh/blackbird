//! Pure functions over settings: project keys, recents, lookup and validation.

use crate::enums::ProjectTypeTag;
use crate::model::{ProjectSettings, Settings};

/// `MainWindowViewModel.RecentProjectsMax`.
pub const RECENT_PROJECTS_MAX: usize = 8;
/// The command palette keeps eight recent actions (`MainWindow.UpdateRecentCommandAction`).
pub const RECENT_COMMANDS_MAX: usize = 8;

/// A project's type, as its key spells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProjectType {
    Map,
    Mod,
}

impl ProjectType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::Mod => "mod",
        }
    }

    /// The tag `LastActiveProjectType` and `CachedProjects[].Type` store.
    #[must_use]
    pub const fn tag(self) -> ProjectTypeTag {
        match self {
            Self::Map => ProjectTypeTag::Map,
            Self::Mod => ProjectTypeTag::Mod,
        }
    }
}

impl ProjectTypeTag {
    /// The project type this tag names, if it names one.
    #[must_use]
    pub const fn project_type(&self) -> Option<ProjectType> {
        match self {
            Self::Map => Some(ProjectType::Map),
            Self::Mod => Some(ProjectType::Mod),
            Self::Unset | Self::Other(_) => None,
        }
    }
}

/// The key a project's settings, recents and build log go under: `map:name` or `mod:name` (`ProjectItem.KeyFor`). A
/// map and a mod may share a name.
#[must_use]
pub fn project_key(project_type: ProjectType, name: &str) -> String {
    format!("{}:{name}", project_type.as_str())
}

/// Splits a `type:name` key. `None` for a name-only key from before keys had types, or an unknown type.
#[must_use]
pub fn parse_project_key(key: &str) -> Option<(ProjectType, &str)> {
    let (project_type, name) = key.split_once(':')?;
    match project_type {
        "map" => Some((ProjectType::Map, name)),
        "mod" => Some((ProjectType::Mod, name)),
        _ => None,
    }
}

/// C#'s `StringComparison.OrdinalIgnoreCase`: compares by simple uppercase mapping.
fn eq_ignore_case(a: &str, b: &str) -> bool {
    a.chars().flat_map(char::to_uppercase).eq(b.chars().flat_map(char::to_uppercase))
}

/// Moves `key` to the front of a recents list, dropping any other copy of it (ignoring case) and trimming the list to
/// `max`.
#[must_use]
pub fn push_recent(list: &[String], key: &str, max: usize) -> Vec<String> {
    std::iter::once(key.to_owned())
        .chain(list.iter().filter(|existing| !eq_ignore_case(existing, key)).cloned())
        .take(max)
        .collect()
}

/// `MainWindowViewModel.UpdateRecentProjects`.
#[must_use]
pub fn push_recent_project(list: &[String], key: &str) -> Vec<String> {
    push_recent(list, key, RECENT_PROJECTS_MAX)
}

/// `MainWindow.UpdateRecentCommandAction`: a blank action key leaves the list as it is.
#[must_use]
pub fn push_recent_command(list: &[String], action_key: &str) -> Vec<String> {
    if action_key.trim().is_empty() {
        return list.to_vec();
    }
    push_recent(list, action_key, RECENT_COMMANDS_MAX)
}

/// Something in the settings that the app shouldn't trust as is. None of these stop the file loading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Issue {
    /// The window size or position isn't a finite number, or the size isn't positive.
    WindowBounds,
    /// More recent projects than [`RECENT_PROJECTS_MAX`].
    TooManyRecentProjects(usize),
    /// More recent command actions than [`RECENT_COMMANDS_MAX`].
    TooManyRecentCommands(usize),
    /// A per-project entry whose key has no type (`MigrateNameOnlyProjectKeys` hasn't run, or couldn't place it).
    NameOnlyProjectKey(String),
}

impl Settings {
    /// The settings saved for a project key, matched exactly (C#'s dictionary is ordinal).
    #[must_use]
    pub fn project(&self, key: &str) -> Option<&ProjectSettings> {
        self.projects.get(key)
    }

    /// The settings for a project key, or a fresh default (C#'s `GetOrCreateProjectSettings`, without the create).
    #[must_use]
    pub fn project_or_default(&self, key: &str) -> ProjectSettings {
        self.project(key).cloned().unwrap_or_default()
    }

    /// The key of the last active project, when one is recorded with its type.
    #[must_use]
    pub fn last_active_project_key(&self) -> Option<String> {
        let project_type = self.last_active_project_type.project_type()?;
        (!self.last_active_project.is_empty()).then(|| project_key(project_type, &self.last_active_project))
    }

    /// What the app shouldn't trust as is.
    #[must_use]
    pub fn validate(&self) -> Vec<Issue> {
        let mut issues = Vec::new();
        let bounds = [self.window_width, self.window_height, self.window_x, self.window_y];
        if bounds.iter().any(|value| !value.is_finite()) || self.window_width <= 0.0 || self.window_height <= 0.0 {
            issues.push(Issue::WindowBounds);
        }
        if self.recent_projects.len() > RECENT_PROJECTS_MAX {
            issues.push(Issue::TooManyRecentProjects(self.recent_projects.len()));
        }
        if self.recent_command_actions.len() > RECENT_COMMANDS_MAX {
            issues.push(Issue::TooManyRecentCommands(self.recent_command_actions.len()));
        }
        issues.extend(
            self.projects.keys().filter(|key| !key.contains(':')).map(|key| Issue::NameOnlyProjectKey(key.clone())),
        );
        issues
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|&item| item.to_owned()).collect()
    }

    #[test]
    fn bb_set_01_recent_projects_move_to_front_ignoring_case_and_cap_at_eight() {
        let list = strings(&["map:a", "map:b", "map:c", "map:d", "map:e", "map:f", "map:g", "map:h"]);
        assert_eq!(
            push_recent_project(&list, "MAP:C"),
            strings(&["MAP:C", "map:a", "map:b", "map:d", "map:e", "map:f", "map:g", "map:h"])
        );
        let pushed = push_recent_project(&list, "mod:new");
        assert_eq!(pushed.len(), RECENT_PROJECTS_MAX);
        assert_eq!(pushed.first().map(String::as_str), Some("mod:new"));
        assert_eq!(pushed.last().map(String::as_str), Some("map:g"));
    }

    #[test]
    fn bb_set_01_palette_recents_cap_at_eight_and_ignore_blank_keys() {
        let list = strings(&["a", "b", "c", "d", "e", "f", "g", "h"]);
        assert_eq!(push_recent_command(&list, "  "), list);
        assert_eq!(push_recent_command(&list, "z"), strings(&["z", "a", "b", "c", "d", "e", "f", "g"]));
    }

    #[test]
    fn bb_set_01_project_keys() {
        assert_eq!(project_key(ProjectType::Map, "zm_a"), "map:zm_a");
        assert_eq!(parse_project_key("mod:zm_a:b"), Some((ProjectType::Mod, "zm_a:b")));
        assert_eq!(parse_project_key("zm_a"), None);
        let settings = Settings {
            last_active_project: "zm_a".into(),
            last_active_project_type: ProjectTypeTag::Map,
            ..Settings::default()
        };
        assert_eq!(settings.last_active_project_key().as_deref(), Some("map:zm_a"));
        assert_eq!(settings.project_or_default("map:zm_a"), ProjectSettings::default());
    }

    #[test]
    fn bb_set_01_validate_flags_untrusted_values() {
        let mut settings = Settings { window_width: f64::NAN, ..Settings::default() };
        settings.recent_projects = vec!["x".into(); 9];
        settings.projects.insert("zm_old".into(), ProjectSettings::default());
        assert_eq!(
            settings.validate(),
            vec![Issue::WindowBounds, Issue::TooManyRecentProjects(9), Issue::NameOnlyProjectKey("zm_old".into())]
        );
        assert!(Settings::default().validate().is_empty());
    }
}
