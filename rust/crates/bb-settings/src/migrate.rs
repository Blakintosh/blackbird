//! Migrations, as pure functions over settings.
//!
//! `UseBbLinker` → `UseDragon` happens as the file is read (see `SettingsWire`), because it only renames a key.

use crate::model::{ProjectSettings, Settings};
use crate::ops::{ProjectType, project_key};

/// What [`migrate_name_only_keys`] changed.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyMigration {
    pub settings: Settings,
    /// Each `(name, key)` moved: the store renames `logs/<name>_last.log` to `logs/<key>_last.log` (C#'s
    /// `MoveBuildLog`).
    pub moved: Vec<(String, String)>,
    /// True when anything changed, so the settings need saving.
    pub changed: bool,
}

/// `MainWindowViewModel.MigrateNameOnlyProjectKeys` (BB-SET-06). Settings saved before keys carried a type were
/// keyed by folder name alone. Each such entry moves to `type:name` for the project of that name on disk, a map
/// before a mod; entries with no matching project stay as they are, for a project that may come back. When a keyed
/// entry already exists, the old one replaces it only when [`prefer_legacy`] says so. Recents move the same way.
///
/// `projects` is every project on disk, as `(type, folder name)`.
#[must_use]
pub fn migrate_name_only_keys(settings: &Settings, projects: &[(ProjectType, &str)]) -> KeyMigration {
    let current_key = |name: &str| {
        [ProjectType::Map, ProjectType::Mod]
            .into_iter()
            .find(|&wanted| projects.iter().any(|&(project_type, project)| project_type == wanted && project == name))
            .map(|project_type| project_key(project_type, name))
    };

    let mut migrated = settings.clone();
    let mut moved = Vec::new();
    let name_only: Vec<String> = settings.projects.keys().filter(|key| !key.contains(':')).cloned().collect();
    for name in name_only {
        let Some(key) = current_key(&name) else { continue };
        let Some(legacy) = migrated.projects.shift_remove(&name) else { continue };
        let keep_legacy = migrated.projects.get(&key).is_none_or(|current| prefer_legacy(&legacy, current));
        if keep_legacy {
            // An existing key keeps its place; a new one goes last, as a C# dictionary orders them.
            migrated.projects.insert(key.clone(), legacy);
        }
        moved.push((name, key));
    }

    let mut recents_changed = false;
    for recent in &mut migrated.recent_projects {
        if !recent.contains(':')
            && let Some(key) = current_key(recent)
        {
            *recent = key;
            recents_changed = true;
        }
    }

    let changed = !moved.is_empty() || recents_changed;
    KeyMigration { settings: migrated, moved, changed }
}

/// C#'s `PreferLegacySettings`: when an old name-only entry and a keyed one both exist, keep the one built most
/// recently; with no builds to tell them apart, the one that holds anything over an empty one; else the keyed one.
///
/// C# compares `DateTime` ticks without regard to their kind, so a UTC and a local time compare by wall clock. Both
/// are written by `DateTime.Now`, so in practice they share a kind; this compares instants.
fn prefer_legacy(legacy: &ProjectSettings, current: &ProjectSettings) -> bool {
    let built = |settings: &ProjectSettings| settings.last_build_timestamp.as_ref().and_then(|at| at.unix_ticks());
    let (legacy_built, current_built) = (built(legacy), built(current));
    if legacy_built != current_built {
        return legacy_built > current_built;
    }
    current.holds_nothing() && !legacy.holds_nothing()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Timestamp;

    fn built_at(text: &str) -> ProjectSettings {
        ProjectSettings { last_build_timestamp: Some(Timestamp::from_text(text)), ..ProjectSettings::default() }
    }

    #[test]
    fn bb_set_06_newer_build_wins_then_content_then_keyed() {
        let old = built_at("2026-01-01T00:00:00+01:00");
        let new = built_at("2026-02-01T00:00:00+01:00");
        assert!(prefer_legacy(&new, &old));
        assert!(!prefer_legacy(&old, &new));
        assert!(prefer_legacy(&new, &ProjectSettings::default()), "any build beats none");

        let notes = ProjectSettings { notes: "keep me".into(), ..ProjectSettings::default() };
        assert!(prefer_legacy(&notes, &ProjectSettings::default()));
        assert!(!prefer_legacy(&ProjectSettings::default(), &notes));
        assert!(!prefer_legacy(&notes, &notes.clone()), "a tie keeps the keyed entry");
    }
}
