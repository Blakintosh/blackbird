//! What New, Rename, Duplicate, Delete, Project info and favourites change in settings. Pure functions over
//! `Settings`, ported from `MainWindowViewModel` (`OpenCreatedProjectAsync`, `RenameSelectedProjectAsync`,
//! `DuplicateSelectedProjectAsync`, `UpdateSelectedProjectMetadataAsync`, `ToggleFavorite`,
//! `MoveSelectedProjectToRecycleBinAsync`).

use bb_settings::{ProjectSettings, ProjectTypeTag, Settings};
use bo3::project::{ProjectKey, ProjectKind};

/// Maps start in Maps, mods in Mods.
pub fn default_category(kind: ProjectKind) -> &'static str {
    match kind {
        ProjectKind::Map => "Maps",
        ProjectKind::Mod => "Mods",
    }
}

/// C# `NormalizeDisplayNameForStorage`: colour codes stripped and trimmed; the folder name itself is stored as "".
pub fn display_name_for_storage(display_name: &str, project_name: &str) -> String {
    let trimmed = bb_core::log::strip(display_name).trim().to_string();
    if trimmed == project_name { String::new() } else { trimmed }
}

/// C# `NormalizeCategoryForStorage`: trimmed; the kind's own category is stored as "".
pub fn category_for_storage(category: &str, default: &str) -> String {
    let trimmed = category.trim();
    if trimmed == default { String::new() } else { trimmed.to_string() }
}

/// The name a project is shown by: its display name, or its folder name.
pub fn shown_name(settings: &Settings, kind: ProjectKind, name: &str) -> String {
    settings
        .project(ProjectKey::new(kind, name).as_str())
        .map(|p| bb_core::log::strip(&p.display_name).trim().to_string())
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| name.to_string())
}

/// The category a project is in: the one the user set, or its kind's.
pub fn category_of(settings: &Settings, kind: ProjectKind, name: &str) -> String {
    settings
        .project(ProjectKey::new(kind, name).as_str())
        .map(|p| p.category.trim().to_string())
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| default_category(kind).to_string())
}

/// A new project gets fresh settings (a deleted project of the same name may have left its own behind), with the
/// display name and category picked in the New dialog.
pub fn created(settings: &mut Settings, kind: ProjectKind, name: &str, display_name: &str, category: &str) {
    let ps = ProjectSettings {
        display_name: display_name_for_storage(display_name, name),
        category: category_for_storage(category, default_category(kind)),
        ..Default::default()
    };
    settings.projects.insert(ProjectKey::new(kind, name).as_str().to_string(), ps);
}

/// A rename moves the project's settings as they are to the new key, follows it in the last active project and the
/// recents, and (maps) rewrites every QuickLaunchMap that named it (BB-RUNMAP-05).
pub fn renamed(settings: &mut Settings, kind: ProjectKind, old_name: &str, new_name: &str) {
    let (old_key, new_key) = (ProjectKey::new(kind, old_name), ProjectKey::new(kind, new_name));
    let mut ps = settings.projects.shift_remove(old_key.as_str()).unwrap_or_default();
    // The stored display name and category pass through, normalised against the new name.
    let display = if ps.display_name.trim().is_empty() { new_name.to_string() } else { ps.display_name.clone() };
    ps.display_name = display_name_for_storage(&display, new_name);
    ps.category = category_for_storage(&ps.category, default_category(kind));
    settings.projects.insert(new_key.as_str().to_string(), ps);

    if kind == ProjectKind::Map {
        for project in settings.projects.values_mut() {
            if let Some(map) = bb_fsops::renamed_quick_launch_map(&project.quick_launch_map, old_name, new_name) {
                project.quick_launch_map = map;
            }
        }
    }

    if settings.last_active_project.eq_ignore_ascii_case(old_name) {
        settings.last_active_project = new_name.to_string();
        settings.last_active_project_type = type_tag(kind);
    }
    for recent in &mut settings.recent_projects {
        if recent.eq_ignore_ascii_case(old_key.as_str()) {
            *recent = new_key.as_str().to_string();
        }
    }
}

/// A duplicate copies the original's settings (QuickLaunchMap included), with the display name and category picked
/// in the dialog, and starts with no notes and no build or publish-prep result.
pub fn duplicated(
    settings: &mut Settings,
    kind: ProjectKind,
    source_name: &str,
    new_name: &str,
    display_name: &str,
    category: &str,
) {
    let mut ps = settings.project_or_default(ProjectKey::new(kind, source_name).as_str());
    let display = if display_name.trim().is_empty() { new_name } else { display_name };
    let category = if category.trim().is_empty() { default_category(kind) } else { category };
    ps.display_name = display_name_for_storage(display, new_name);
    ps.category = category_for_storage(category, default_category(kind));
    ps.notes = String::new();
    ps.last_build_status = None;
    ps.last_build_error_count = 0;
    ps.last_build_warning_count = 0;
    ps.last_build_timestamp = None;
    ps.last_build_duration_ms = 0;
    ps.last_build_steps = None;
    ps.last_publish_prep_timestamp = None;
    ps.extra = Default::default();
    settings.projects.insert(ProjectKey::new(kind, new_name).as_str().to_string(), ps);
}

/// Only commit changed controls, preserving unrecognised keys and implicit defaults.
pub(super) fn save_modules(settings: &mut Settings, key: &str, edits: bb_settings::ModuleSettings) {
    let ps = settings.projects.entry(key.to_string()).or_default();
    for (id, values) in edits {
        ps.module_settings.entry(id).or_default().extend(values);
    }
}

/// Project info's Save. `notes: None` leaves them as they are.
pub fn edit_info(
    settings: &mut Settings,
    kind: ProjectKind,
    name: &str,
    display_name: &str,
    category: &str,
    notes: Option<&str>,
) {
    let ps = settings.projects.entry(ProjectKey::new(kind, name).as_str().to_string()).or_default();
    ps.display_name = display_name_for_storage(display_name, name);
    ps.category = category_for_storage(category, default_category(kind));
    if let Some(notes) = notes {
        ps.notes = notes.trim().to_string();
    }
}

/// Add to / Remove from favorites. Returns whether it's now a favourite.
pub fn toggle_favorite(settings: &mut Settings, key: &str) -> bool {
    let ps = settings.projects.entry(key.to_string()).or_default();
    ps.is_favorite = !ps.is_favorite;
    ps.is_favorite
}

/// A deleted project keeps its settings (restoring the folder brings them back); only the last active project
/// forgets it.
pub fn deleted(settings: &mut Settings, kind: ProjectKind, name: &str) {
    if settings.last_active_project == name && settings.last_active_project_type == type_tag(kind) {
        settings.last_active_project = String::new();
        settings.last_active_project_type = ProjectTypeTag::Unset;
    }
}

fn type_tag(kind: ProjectKind) -> ProjectTypeTag {
    match kind {
        ProjectKind::Map => ProjectTypeTag::Map,
        ProjectKind::Mod => ProjectTypeTag::Mod,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_name_and_category_store_blank_for_the_defaults() {
        assert_eq!(display_name_for_storage("  zm_x ", "zm_x"), "");
        assert_eq!(display_name_for_storage("^1Castle^7 ", "zm_x"), "Castle");
        assert_eq!(category_for_storage(" Maps ", "Maps"), "");
        assert_eq!(category_for_storage("maps", "Maps"), "maps");
    }

    #[test]
    fn bb_runmap_05_rename_moves_settings_history_and_quick_launch_maps() {
        let mut s = Settings::default();
        s.projects.insert(
            "map:zm_old".into(),
            ProjectSettings { notes: "keep".into(), category: "Maps".into(), ..Default::default() },
        );
        s.projects
            .insert("mod:weapons".into(), ProjectSettings { quick_launch_map: "ZM_OLD".into(), ..Default::default() });
        s.projects
            .insert("mod:other".into(), ProjectSettings { quick_launch_map: "zm_older".into(), ..Default::default() });
        s.last_active_project = "zm_old".into();
        s.last_active_project_type = ProjectTypeTag::Map;
        s.recent_projects = vec!["mod:weapons".into(), "map:zm_old".into()];

        renamed(&mut s, ProjectKind::Map, "zm_old", "zm_new");

        assert!(s.project("map:zm_old").is_none());
        let moved = s.project("map:zm_new").expect("moved");
        assert_eq!(moved.notes, "keep");
        assert_eq!(moved.category, "", "the default category is stored blank");
        assert_eq!(s.project("mod:weapons").map(|p| p.quick_launch_map.as_str()), Some("zm_new"));
        assert_eq!(s.project("mod:other").map(|p| p.quick_launch_map.as_str()), Some("zm_older"));
        assert_eq!(s.last_active_project, "zm_new");
        assert_eq!(s.recent_projects, vec!["mod:weapons".to_string(), "map:zm_new".to_string()]);
    }

    #[test]
    fn bb_runmap_05_duplicate_copies_quick_launch_map_and_resets_results() {
        let mut s = Settings::default();
        s.projects.insert(
            "mod:weapons".into(),
            ProjectSettings {
                quick_launch_map: "zm_x".into(),
                notes: "n".into(),
                last_build_error_count: 3,
                is_favorite: true,
                ..Default::default()
            },
        );
        duplicated(&mut s, ProjectKind::Mod, "weapons", "weapons_copy", "", "Mods");
        let copy = s.project("mod:weapons_copy").expect("copied");
        assert_eq!(copy.quick_launch_map, "zm_x");
        assert!(copy.is_favorite);
        assert_eq!(copy.notes, "");
        assert_eq!(copy.last_build_error_count, 0);
        assert_eq!((copy.display_name.as_str(), copy.category.as_str()), ("", ""));
        assert_eq!(s.project("mod:weapons").map(|p| p.notes.as_str()), Some("n"));
    }

    #[test]
    fn created_gets_fresh_settings_and_delete_forgets_last_active() {
        let mut s = Settings::default();
        s.projects.insert("map:zm_x".into(), ProjectSettings { notes: "stale".into(), ..Default::default() });
        created(&mut s, ProjectKind::Map, "zm_x", "Castle", "Remakes");
        let ps = s.project("map:zm_x").expect("created");
        assert_eq!((ps.notes.as_str(), ps.display_name.as_str(), ps.category.as_str()), ("", "Castle", "Remakes"));

        s.last_active_project = "zm_x".into();
        s.last_active_project_type = ProjectTypeTag::Map;
        deleted(&mut s, ProjectKind::Mod, "zm_x");
        assert_eq!(s.last_active_project, "zm_x", "a mod of the same name isn't the last active map");
        deleted(&mut s, ProjectKind::Map, "zm_x");
        assert_eq!(s.last_active_project, "");
        assert!(s.project("map:zm_x").is_some(), "settings stay for a restore");
    }

    #[test]
    fn favourites_toggle_and_info_saves_notes() {
        let mut s = Settings::default();
        assert!(toggle_favorite(&mut s, "map:zm_x"));
        assert!(!toggle_favorite(&mut s, "map:zm_x"));
        edit_info(&mut s, ProjectKind::Map, "zm_x", "zm_x", "Maps", Some("  todo  "));
        let ps = s.project("map:zm_x").expect("saved");
        assert_eq!((ps.display_name.as_str(), ps.category.as_str(), ps.notes.as_str()), ("", "", "todo"));
    }
}
