//! The project operations' pieces of the main window: the "⋯" project actions button, the active-filter chip, the
//! picker's empty line and the tree rows' right-click menu.

use std::rc::Rc;

use titanium::prelude::*;
use titanium::primitives::Stack;

use super::ProjectOps;
use super::menus::{RunCommand, project_actions};
use crate::commands::Command;
use crate::project_filter::ProjectScope;
use crate::projects::{ProjectMenu, Projects};
use crate::workbench::Workbench;

/// Gives the tree its right-click menu: the project actions for the row, which select it first.
pub fn attach_row_menu(projects: &Entity<Projects>, ops: &Entity<ProjectOps>, cx: &mut Context<Workbench>) {
    let workbench = cx.entity().downgrade();
    // Weak: the tree is owned below the operations, which hold it.
    let ops = ops.downgrade();
    let row_bench = workbench.clone();
    let menu: ProjectMenu = Rc::new(move |project, cx| {
        let key = project.key().as_str().to_string();
        let workbench = workbench.clone();
        let target = key.clone();
        let run: RunCommand = Rc::new(move |command, window, cx| {
            let key = target.clone();
            workbench
                .update(cx, |b, cx| {
                    b.select_project(&key, cx);
                    // A running build keeps the selection; then the menu acts on nothing rather than the wrong project.
                    if b.projects.read(cx).active().is_some_and(|p| p.key().as_str() == key) {
                        b.run_command(command, window, cx);
                    }
                })
                .ok();
        });
        let (Some(ops), Some(bench)) = (ops.upgrade(), row_bench.upgrade()) else { return Vec::new() };
        let ops = ops.read(cx);
        let favourite = ops.settings.read(cx).snapshot.project(&key).is_some_and(|p| p.is_favorite);
        let label = if favourite { "Remove from favorites" } else { "Add to favorites" };
        project_actions(run, project.kind, label, &|c| bench.read(cx).blocked_for(c, Some(project), cx))
    });
    projects.update(cx, |p, _| p.menu = Some(menu));
}

impl Workbench {
    fn run_from_menu(cx: &Context<Self>) -> RunCommand {
        let workbench = cx.entity().downgrade();
        Rc::new(move |command: Command, window: &mut Window, cx: &mut App| {
            workbench.update(cx, |b, cx| b.run_command(command, window, cx)).ok();
        })
    }

    /// "⋯": everything else about the selected project (hidden without one).
    pub(crate) fn project_actions_button(&self, cx: &Context<Self>) -> Option<MenuButton> {
        let project = self.projects.read(cx).active()?;
        let ops = self.ops.read(cx);
        let entries =
            project_actions(Self::run_from_menu(cx), project.kind, ops.favorite_label(cx), &|c| self.blocked(c, cx));
        Some(MenuButton::new("project-actions", "Project actions", entries).icon(Icon::More).tab_stop())
    }

    /// The active filter as a chip; clicking it shows all projects again.
    pub(crate) fn project_filter_chip(&self, cx: &App) -> Option<Stack> {
        let scope = &self.projects.read(cx).scope;
        if *scope == ProjectScope::All {
            return None;
        }
        let projects = self.projects.clone();
        let chip = FilterChip::new("active-filter", scope.label().to_string(), Intent::Accent)
            .active(true)
            .on_toggle(move |_, cx| projects.update(cx, |p, cx| p.set_scope(ProjectScope::All, cx)));
        Some(hstack().pad_x(Space::S2).child(chip))
    }

    /// Why the tree is empty: the search, the filter, or no projects at all (C# `PickerEmptyText`).
    pub(crate) fn picker_empty_text(&self, cx: &App) -> Option<Stack> {
        let projects = self.projects.read(cx);
        if !projects.nothing_shown() {
            return None;
        }
        let query = projects.filter.trim();
        let line = if !query.is_empty() {
            format!("No projects match “{query}”.")
        } else if projects.scope != ProjectScope::All {
            format!("No projects in {}.", projects.scope.label())
        } else {
            "No projects yet.".to_string()
        };
        Some(hstack().pad_x(Space::S3).pad_y(Space::S2).child(text(Text::Body, line).fg(Fg::Subtle)))
    }
}
