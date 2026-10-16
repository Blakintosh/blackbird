//! The project filter menu: the built-in scopes, then the user's own categories (BB-PROJ-05). Pure: the tree asks
//! which projects a scope keeps and how to order them; the menu asks for the labels.

use bb_settings::Settings;
use bo3::project::{Project, ProjectKind};

/// The built-in scopes, in the C# menu's order (`BuiltInProjectFilters`).
pub const BUILT_IN: [&str; 8] =
    ["All", "Recent", "Favorites", "ZM maps", "MP maps", "Mods", "Published", "Unpublished"];

/// The categories every project starts in; they never become filters of their own.
const DEFAULT_CATEGORIES: [&str; 2] = ["Maps", "Mods"];

/// One entry of the filter menu.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ProjectScope {
    #[default]
    All,
    Recent,
    Favorites,
    ZmMaps,
    MpMaps,
    Mods,
    Published,
    Unpublished,
    /// A category the user typed, as it's spelled in the menu.
    Category(String),
}

impl ProjectScope {
    pub const BUILT_IN: [ProjectScope; 8] = [
        ProjectScope::All,
        ProjectScope::Recent,
        ProjectScope::Favorites,
        ProjectScope::ZmMaps,
        ProjectScope::MpMaps,
        ProjectScope::Mods,
        ProjectScope::Published,
        ProjectScope::Unpublished,
    ];

    pub fn label(&self) -> &str {
        match self {
            ProjectScope::All => BUILT_IN[0],
            ProjectScope::Recent => BUILT_IN[1],
            ProjectScope::Favorites => BUILT_IN[2],
            ProjectScope::ZmMaps => BUILT_IN[3],
            ProjectScope::MpMaps => BUILT_IN[4],
            ProjectScope::Mods => BUILT_IN[5],
            ProjectScope::Published => BUILT_IN[6],
            ProjectScope::Unpublished => BUILT_IN[7],
            ProjectScope::Category(name) => name,
        }
    }

    /// Whether `project` is in this scope. `published` is BB-PROJ-04's answer for it.
    pub fn keeps(&self, project: &Project, published: bool, settings: &Settings) -> bool {
        let key = project.key();
        let ps = settings.project(key.as_str());
        let starts = |prefix: &str| {
            project.name.len() >= prefix.len() && project.name[..prefix.len()].eq_ignore_ascii_case(prefix)
        };
        match self {
            ProjectScope::All => true,
            ProjectScope::Recent => recent_rank(settings, key.as_str()).is_some(),
            ProjectScope::Favorites => ps.is_some_and(|p| p.is_favorite),
            ProjectScope::ZmMaps => project.kind == ProjectKind::Map && starts("zm_"),
            ProjectScope::MpMaps => project.kind == ProjectKind::Map && starts("mp_"),
            ProjectScope::Mods => project.kind == ProjectKind::Mod,
            ProjectScope::Published => published,
            ProjectScope::Unpublished => !published,
            ProjectScope::Category(name) => category_of(project, settings).eq_ignore_ascii_case(name),
        }
    }
}

/// The project's category: the one the user set, or Maps / Mods.
pub fn category_of<'a>(project: &Project, settings: &'a Settings) -> &'a str {
    let set = settings.project(project.key().as_str()).map(|p| p.category.trim()).unwrap_or("");
    match (set, project.kind) {
        ("", ProjectKind::Map) => DEFAULT_CATEGORIES[0],
        ("", ProjectKind::Mod) => DEFAULT_CATEGORIES[1],
        (set, _) => set,
    }
}

/// Where `key` sits in the recents (0 = most recent), ignoring case (C# `SortByRecent`).
pub fn recent_rank(settings: &Settings, key: &str) -> Option<usize> {
    settings.recent_projects.iter().position(|k| k.eq_ignore_ascii_case(key))
}

/// The user's own categories: set on some project, not Maps or Mods or a built-in scope's name, one per spelling
/// ignoring case, A–Z (C# `GetCustomProjectCategories`).
pub fn custom_categories(projects: &[Project], settings: &Settings) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for project in projects {
        let category = category_of(project, settings);
        let reserved = DEFAULT_CATEGORIES.iter().chain(BUILT_IN.iter()).any(|c| c.eq_ignore_ascii_case(category));
        if !reserved && !found.iter().any(|f| f.eq_ignore_ascii_case(category)) {
            found.push(category.to_string());
        }
    }
    found.sort_by_key(|c| c.to_lowercase());
    found
}

/// After a rescan: a category that no longer exists falls back to All (C# `RefreshProjectFilters`).
pub fn still_offered(scope: ProjectScope, custom: &[String]) -> ProjectScope {
    match scope {
        ProjectScope::Category(name) => match custom.iter().find(|c| c.eq_ignore_ascii_case(&name)) {
            Some(c) => ProjectScope::Category(c.clone()),
            None => ProjectScope::All,
        },
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bb_settings::ProjectSettings;
    use std::path::PathBuf;

    fn project(kind: ProjectKind, name: &str) -> Project {
        Project { kind, name: name.into(), path: PathBuf::from(name), zones: Vec::new() }
    }

    fn settings() -> Settings {
        let mut s = Settings::default();
        s.projects.insert("map:zm_fav".into(), ProjectSettings { is_favorite: true, ..Default::default() });
        s.projects.insert("map:mp_town".into(), ProjectSettings { category: "Remakes".into(), ..Default::default() });
        s.projects.insert("mod:weapons".into(), ProjectSettings { category: "remakes".into(), ..Default::default() });
        s.projects.insert("mod:other".into(), ProjectSettings { category: "Mods".into(), ..Default::default() });
        s.recent_projects = vec!["mod:weapons".into(), "MAP:ZM_FAV".into()];
        s
    }

    #[test]
    fn bb_proj_05_built_in_scopes() {
        let s = settings();
        let (fav, town, weapons) = (
            project(ProjectKind::Map, "zm_fav"),
            project(ProjectKind::Map, "mp_town"),
            project(ProjectKind::Mod, "weapons"),
        );
        assert!(ProjectScope::All.keeps(&town, false, &s));
        assert!(ProjectScope::Favorites.keeps(&fav, false, &s));
        assert!(!ProjectScope::Favorites.keeps(&town, false, &s));
        assert!(ProjectScope::ZmMaps.keeps(&fav, false, &s));
        assert!(!ProjectScope::ZmMaps.keeps(&town, false, &s));
        assert!(ProjectScope::MpMaps.keeps(&town, false, &s));
        assert!(!ProjectScope::MpMaps.keeps(&project(ProjectKind::Mod, "mp_mod"), false, &s));
        assert!(ProjectScope::Mods.keeps(&weapons, false, &s));
        assert!(ProjectScope::Published.keeps(&weapons, true, &s));
        assert!(ProjectScope::Unpublished.keeps(&weapons, false, &s));
        assert!(ProjectScope::Recent.keeps(&fav, false, &s), "recents match ignoring case");
        assert!(!ProjectScope::Recent.keeps(&town, false, &s));
        assert_eq!(recent_rank(&s, "mod:weapons"), Some(0));
    }

    #[test]
    fn bb_proj_05_custom_categories_skip_defaults_and_merge_case() {
        let s = settings();
        let projects = vec![
            project(ProjectKind::Map, "zm_fav"),
            project(ProjectKind::Map, "mp_town"),
            project(ProjectKind::Mod, "weapons"),
            project(ProjectKind::Mod, "other"),
        ];
        assert_eq!(custom_categories(&projects, &s), vec!["Remakes".to_string()]);
        let scope = ProjectScope::Category("REMAKES".into());
        assert!(scope.keeps(&projects[2], false, &s));
        assert!(!scope.keeps(&projects[0], false, &s));
        assert_eq!(still_offered(scope, &[]), ProjectScope::All);
        assert_eq!(
            still_offered(ProjectScope::Category("remakes".into()), &["Remakes".into()]),
            ProjectScope::Category("Remakes".into())
        );
    }
}
