//! The project actions menu (the "⋯" button and a project row's right-click menu) and the project filter menu.
//! Entries and order are `MainWindow.axaml`'s; every entry runs a command, so it does what the palette does.

use std::rc::Rc;

use bo3::project::ProjectKind;
use titanium::prelude::*;

use crate::commands::Command;
use crate::project_filter::ProjectScope;
use crate::projects::Projects;

/// Runs a command for the menu.
pub type RunCommand = Rc<dyn Fn(Command, &mut Window, &mut App)>;

/// The project actions: edit, open, Workshop, copy, delete. `favorite` is the toggle's current label and `blocked`
/// why the files can't change now (a build is running), which disables Duplicate, Clean XPaks and Delete.
pub fn project_actions(
    run: RunCommand,
    kind: ProjectKind,
    favorite: &'static str,
    blocked: Option<SharedString>,
) -> Vec<MenuEntry> {
    let item = |label: &'static str, command: Command| {
        let run = run.clone();
        MenuEntry::item(label, move |window, cx| run(command, window, cx))
    };
    let guarded = |label: &'static str, command: Command| item(label, command).disabled(blocked.clone());
    let mut open = vec![
        item("Project folder", Command::OpenFolder),
        item("Zone file", Command::OpenZone),
        item("Zone source folder", Command::OpenZoneSourceFolder),
    ];
    if kind == ProjectKind::Map {
        open.extend([
            item("Map source file", Command::OpenMapSource),
            item("Map source folder", Command::OpenMapSourceFolder),
            item("Sound zone config (SZC)", Command::OpenSzc),
        ]);
    }
    open.extend([
        MenuEntry::Separator,
        item("Scripts in VS Code", Command::OpenScripts),
        item("LUI in VS Code", Command::OpenLui),
    ]);
    vec![
        item("Project info…", Command::ProjectDetails),
        guarded("Duplicate…", Command::DuplicateProject),
        item("Analyze…", Command::AnalyzeProject),
        item(favorite, Command::ToggleFavorite),
        MenuEntry::Separator,
        MenuEntry::submenu("Open", open),
        MenuEntry::submenu(
            "Workshop",
            vec![
                item("Publish to Workshop…", Command::Publish),
                MenuEntry::Separator,
                item("Open Workshop page", Command::OpenWorkshopPage),
                item("Copy Workshop URL", Command::CopyWorkshopUrl),
                MenuEntry::Separator,
                item("Open workshop.json", Command::OpenWorkshopJson),
                item("Open Workshop content folder", Command::OpenWorkshopContentFolder),
                MenuEntry::Separator,
                guarded("Clean XPaks", Command::CleanXpaks),
            ],
        ),
        MenuEntry::submenu(
            "Copy",
            vec![
                item("Run command", Command::CopyRunCommand),
                item("Build commands", Command::CopyBuildCommands),
                item("Project name", Command::CopyProjectName),
                item("Folder path", Command::CopyProjectFolder),
            ],
        ),
        MenuEntry::Separator,
        guarded("Delete project", Command::DeleteProject),
    ]
}

/// The filter menu: the built-in scopes, then a divider and the user's own categories, the current one ticked
/// (C# `OnProjectFilterMenuOpening`).
pub fn filter_entries(projects: &Entity<Projects>, cx: &App) -> Vec<MenuEntry> {
    let current = projects.read(cx).scope.clone();
    let custom = projects.read(cx).custom_categories(cx);
    let entry = |scope: ProjectScope| {
        let projects = projects.clone();
        let checked = scope == current;
        MenuEntry::item(scope.label().to_string(), move |_, cx| {
            projects.update(cx, |p, cx| p.set_scope(scope.clone(), cx))
        })
        .checked(checked)
    };
    let mut entries: Vec<MenuEntry> = ProjectScope::BUILT_IN.into_iter().map(entry).collect();
    if !custom.is_empty() {
        entries.push(MenuEntry::Separator);
        entries.extend(custom.into_iter().map(|c| entry(ProjectScope::Category(c))));
    }
    entries
}
