//! Project operations: New map or mod, Rename folder, Duplicate, Project info, Delete, Clean XPaks and favourites
//! (BB-OPS-01..06, BB-PROJ-04/05). The file work is `bb_fsops`, run off the UI thread; this module owns the dialogs
//! and the settings that follow each change.

mod details;
mod duplicate;
mod form;
mod menus;
mod new_item;
mod rename;
pub mod settings_edits;
mod workbench_ui;

use crate::guard::GuardedSpawn as _;
use std::path::PathBuf;

use bb_core::names::NameKind;
use bb_services::lease::{Held, ToolsLease, Work};
use bo3::project::{Project, ProjectKind};
use titanium::prelude::*;

use crate::commands::Command;
use crate::projects::{InstallState, Projects, ProjectsEvent};
use crate::settings_model::SettingsModel;

pub use menus::filter_entries;
pub use workbench_ui::attach_row_menu;

/// What the workbench hears from project operations.
pub enum OpsEvent {
    /// One line for the status bar.
    Status(SharedString),
    /// Run another command (a dialog's "Setup Doctor…").
    Run(Command),
}

impl EventEmitter<OpsEvent> for ProjectOps {}

/// The project a dialog or action works on, captured when it starts.
#[derive(Clone, Debug)]
pub(crate) struct Target {
    pub kind: ProjectKind,
    pub name: String,
    pub folder: PathBuf,
}

impl Target {
    fn of(project: &Project) -> Self {
        Target { kind: project.kind, name: project.name.clone(), folder: project.path.clone() }
    }

    pub fn key(&self) -> String {
        bo3::project::ProjectKey::new(self.kind, &self.name).as_str().to_string()
    }
}

pub struct ProjectOps {
    pub(crate) settings: Entity<SettingsModel>,
    pub(crate) projects: Entity<Projects>,
    /// Delete or Clean XPaks while the Recycle Bin works; a second one replaces the first.
    lease: ToolsLease,
    work: Option<Task<()>>,
    /// Loading Project info's Workshop versions before the dialog opens.
    details_load: Option<Task<()>>,
    /// Moving a renamed project's build log.
    housekeeping: Option<Task<()>>,
    /// Said once the rescan after a change lands (switching project clears the status line).
    pending_status: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl ProjectOps {
    pub fn new(
        settings: Entity<SettingsModel>,
        projects: Entity<Projects>,
        lease: ToolsLease,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = vec![cx.subscribe(&projects, |this, _, event: &ProjectsEvent, cx| match event {
            ProjectsEvent::SelectionChanged { .. } => {
                if let Some(text) = this.pending_status.take() {
                    cx.emit(OpsEvent::Status(text));
                }
            }
        })];
        ProjectOps {
            settings,
            projects,
            lease,
            work: None,
            details_load: None,
            housekeeping: None,
            pending_status: None,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn status(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        cx.emit(OpsEvent::Status(text.into()));
    }

    /// The status line for a change whose rescan is under way.
    pub(crate) fn status_after_scan(&mut self, text: impl Into<SharedString>, _: &mut Context<Self>) {
        self.pending_status = Some(text.into());
    }

    /// `(game, tools)` once the install is known.
    pub(crate) fn install(&self, cx: &App) -> Option<(PathBuf, PathBuf)> {
        match &self.projects.read(cx).install {
            InstallState::Ready { game, tools } => Some((PathBuf::from(game), PathBuf::from(tools))),
            _ => None,
        }
    }

    pub(crate) fn active(&self, cx: &App) -> Option<Target> {
        self.projects.read(cx).active().map(Target::of)
    }

    /// Why the project's files can't change right now (C# `ModifyProjectBlockedReason`).
    pub fn blocked(&self, cx: &App) -> Option<SharedString> {
        self.projects.read(cx).locked.clone()
    }

    /// Keeps builds, uploads and installs off the project's files; whoever changes them holds it until it's done.
    pub(crate) fn hold(&self) -> Result<Held, SharedString> {
        self.lease.take(Work::Project).map_err(|other| other.wait().into())
    }

    /// Every project's name, for the name rules' "already exists".
    pub(crate) fn existing_names(&self, cx: &App) -> Vec<(NameKind, String)> {
        self.projects
            .read(cx)
            .projects
            .iter()
            .map(|p| (if p.kind == ProjectKind::Map { NameKind::Map } else { NameKind::Mod }, p.name.clone()))
            .collect()
    }

    /// Category suggestions: every project's, plus Maps and Mods, A–Z (C# `AddCategorySuggestions`).
    pub(crate) fn category_suggestions(&self, cx: &App) -> Vec<String> {
        let settings = &self.settings.read(cx).snapshot;
        let mut found: Vec<String> = Vec::new();
        let all =
            self.projects.read(cx).projects.iter().map(|p| settings_edits::category_of(settings, p.kind, &p.name));
        for category in all.chain(["Maps".to_string(), "Mods".to_string()]) {
            if !category.trim().is_empty() && !found.iter().any(|f| f.eq_ignore_ascii_case(&category)) {
                found.push(category);
            }
        }
        found.sort_by_key(|c| c.to_lowercase());
        found
    }

    /// After a change on disk: rescan and select `key` when it appears.
    pub(crate) fn rescan_and_select(&mut self, key: String, cx: &mut Context<Self>) {
        self.projects.update(cx, |p, cx| p.rescan_and_select(key, cx));
    }

    pub(crate) fn move_build_log(&mut self, old_key: String, new_key: String, cx: &mut Context<Self>) {
        let Some(data) = self.settings.read(cx).data.clone() else { return };
        self.housekeeping = Some(cx.guarded_spawn(async move {
            // Best effort: log housekeeping never fails the rename that caused it.
            bb_services::settings::move_build_log(&data, &old_key, &new_key).ok();
        }));
    }

    /// Add to / Remove from favorites.
    pub fn toggle_favorite(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.active(cx) else { return };
        let key = target.key();
        self.settings.update(cx, |s, cx| {
            s.update(cx, |s| {
                settings_edits::toggle_favorite(s, &key);
            })
        });
        self.projects.update(cx, |p, cx| p.refresh(cx));
    }

    /// "Add to favorites" or "Remove from favorites" for the active project.
    pub fn favorite_label(&self, cx: &App) -> &'static str {
        let favourite = self
            .active(cx)
            .and_then(|t| self.settings.read(cx).snapshot.project(&t.key()).map(|p| p.is_favorite))
            .unwrap_or(false);
        if favourite { "Remove from favorites" } else { "Add to favorites" }
    }

    /// Delete project: to the Recycle Bin, no confirmation (BB-OPS-06).
    pub fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.active(cx) else { return };
        let held = match self.hold() {
            Ok(held) => held,
            Err(wait) => return self.status(wait, cx),
        };
        let shown = settings_edits::shown_name(&self.settings.read(cx).snapshot, target.kind, &target.name);
        let folder = target.folder.clone();
        let task = cx.guarded_spawn(async move {
            let _held = held;
            bb_fsops::recycle_project(&folder, &bb_fsops::ShellRecycleBin)
        });
        self.work = Some(cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            this.update_in(cx, |this, window, cx| match outcome {
                Ok(bb_fsops::recycle::RecycleOutcome::Recycled) => {
                    this.settings
                        .update(cx, |s, cx| s.update(cx, |s| settings_edits::deleted(s, target.kind, &target.name)));
                    this.projects.update(cx, |p, cx| p.rescan(cx));
                    this.status_after_scan(
                        format!("Moved {shown} to the Recycle Bin. Restore it from there to bring it back."),
                        cx,
                    );
                }
                Ok(bb_fsops::recycle::RecycleOutcome::Declined) => {
                    this.status(format!("Kept {shown}. Nothing was deleted."), cx)
                }
                Err(error) => {
                    let text = format!("It couldn't be moved to the Recycle Bin. {error}");
                    message(window, cx, "Couldn't delete the project", text, None);
                }
            })
            .ok();
        }));
    }

    /// Clean XPaks: the project's generated .xpak files to the Recycle Bin, no confirmation (BB-OPS-06).
    pub fn clean_xpaks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.active(cx) else { return };
        let held = match self.hold() {
            Ok(held) => held,
            Err(wait) => return self.status(wait, cx),
        };
        let shown = settings_edits::shown_name(&self.settings.read(cx).snapshot, target.kind, &target.name);
        let folder = target.folder.clone();
        let task = cx.guarded_spawn(async move {
            let _held = held;
            bb_fsops::clean_xpaks(&folder, &bb_fsops::ShellRecycleBin, &|| true)
        });
        self.work = Some(cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            this.update_in(cx, |this, window, cx| match outcome {
                Ok(None) => this.status("Stopped cleaning XPaks. Nothing was deleted permanently.", cx),
                Ok(Some(0)) => this.status(format!("{shown} has no XPaks to clean."), cx),
                Ok(Some(moved)) => this
                    .status(format!("Moved {moved} XPak{} to the Recycle Bin.", if moved == 1 { "" } else { "s" }), cx),
                Err(error) => {
                    let text = format!("Some XPaks couldn't be moved to the Recycle Bin. {error}");
                    message(window, cx, "Couldn't clean XPaks", text, None);
                }
            })
            .ok();
        }));
    }

    pub fn new_item(this: Entity<Self>, window: &mut Window, cx: &mut App) {
        new_item::open(this, window, cx);
    }

    pub fn rename(this: Entity<Self>, window: &mut Window, cx: &mut App) {
        rename::open(this, None, window, cx);
    }

    pub fn duplicate(this: Entity<Self>, window: &mut Window, cx: &mut App) {
        duplicate::open(this, window, cx);
    }

    pub fn details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        details::load_and_open(self, window, cx);
    }
}

/// The one message dialog; `folder` adds "Open folder".
pub(crate) fn message(window: &mut Window, cx: &mut App, title: &str, text: String, folder: Option<PathBuf>) {
    let title = SharedString::from(title.to_string());
    let text = SharedString::from(text);
    titanium::overlay::open_dialog(window, cx, move |_, _| {
        let body = titanium::primitives::text(Text::Body, text.clone());
        match folder.clone() {
            Some(folder) => DialogSpec::new(title.clone(), body, Verb::new("Open folder"), move |window, cx| {
                cx.open_with_system(&folder);
                titanium::overlay::close_dialog(window, cx);
            })
            .cancel("Close"),
            None => DialogSpec::message(title.clone(), body, "Close"),
        }
    });
}

/// A folder by its last two names, which tell it apart, with the whole path as its tooltip.
pub(crate) fn folder_text(style: Text, folder: &std::path::Path) -> impl IntoElement + use<> {
    let names: Vec<_> = folder.iter().map(|name| name.to_string_lossy()).collect();
    let full = folder.display().to_string();
    let short = match names.as_slice() {
        [.., parent, name] if names.len() > 4 => format!("…\\{parent}\\{name}"),
        _ => full.clone(),
    };
    titanium::primitives::text(style, short).fg(Fg::Muted).truncate().tooltip(full)
}
