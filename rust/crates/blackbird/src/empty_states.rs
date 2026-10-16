//! The main window's empty states (`MainWindowViewModel.EmptyStateTitle`/`Message`): the Black Ops III folder
//! needed, Finding projects, Choose a project, and No maps or mods yet. Each says what happened in one line with one
//! action that fixes it.

use titanium::prelude::*;

use crate::commands::Command;
use crate::projects::{InstallState, Projects};
use crate::workbench::Workbench;

fn run(
    bench: Entity<Workbench>,
    command: Command,
) -> impl Fn(&titanium::actions::gpui::ClickEvent, &mut Window, &mut App) + 'static {
    move |_, window, cx| bench.update(cx, |b, cx| b.run_command(command, window, cx))
}

/// While the install is being found, or when it wasn't.
pub fn install(install: &InstallState, bench: Entity<Workbench>) -> impl IntoElement {
    match install {
        InstallState::NotFound => EmptyState::new("no-install", "Blackbird needs your Black Ops III folder")
            .message("Point it at your Black Ops III install to find your maps and mods.")
            .action(
                Button::new("find-install", "Find Black Ops III…")
                    .kind(ButtonKind::Primary)
                    .on_click(move |_, window, cx| bench.update(cx, |b, cx| b.open_first_run(window, cx))),
            ),
        InstallState::Searching | InstallState::Ready { .. } => EmptyState::new("finding-projects", "Finding projects")
            .message("Scanning maps and mods in your Black Ops III folder."),
    }
}

/// In place of the log when there's nothing to build: no projects at all, or none selected.
pub fn projects(projects: &Projects, bench: Entity<Workbench>) -> Option<impl IntoElement> {
    if projects.projects.is_empty() {
        return Some(
            EmptyState::new("no-projects", "No maps or mods yet")
                .message("Create a map from a template, or a mod with the zones you need.")
                .action(
                    Button::new("new-project", "New map or mod…")
                        .kind(ButtonKind::Primary)
                        .on_click(run(bench, Command::NewMap)),
                ),
        );
    }
    projects.selected.is_empty().then(|| {
        EmptyState::new("choose-project", "Choose a project")
            .message("Pick a map or mod to build, run and publish it.")
            .action(
                Button::new("choose-project", "Choose a project")
                    .kind(ButtonKind::Primary)
                    .on_click(run(bench, Command::ProjectPicker)),
            )
    })
}
