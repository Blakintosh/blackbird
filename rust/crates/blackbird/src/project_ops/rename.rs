//! Rename folder… (BB-OPS-04, BB-RUNMAP-05). Copy from `Views/RenameProjectDialog.axaml` and its view model. The
//! explanation in the dialog is the one confirmation: pressing Rename is the decision.

use crate::guard::GuardedSpawn as _;
use std::path::PathBuf;
use std::rc::Rc;

use bb_core::names::{self, NameKind};
use bb_fsops::{ChangeError, ProjectChange, RenameOutcome};
use bo3::project::ProjectKind;
use titanium::prelude::*;

use super::form::{self, Submission};
use super::{ProjectOps, Target, message, settings_edits};

/// Told the new name and folder after a rename (Project info follows it).
pub(crate) type OnRenamed = Rc<dyn Fn(String, PathBuf, &mut Window, &mut App)>;

pub(crate) struct RenameForm {
    ops: Entity<ProjectOps>,
    target: Target,
    game: PathBuf,
    /// The stored display name, passed through unchanged ("" when it's the folder name).
    display: String,
    name: Entity<TextInput>,
    show_error: bool,
    /// Another map's source is where this one's would go (found when Rename ran).
    conflict: Option<String>,
    existing: Vec<(NameKind, String)>,
    submission: Submission,
    on_renamed: Option<OnRenamed>,
    task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

pub(crate) fn open(ops: Entity<ProjectOps>, on_renamed: Option<OnRenamed>, window: &mut Window, cx: &mut App) {
    let (Some(target), Some((game, _)), None) =
        (ops.read(cx).active(cx), ops.read(cx).install(cx), ops.read(cx).blocked(cx))
    else {
        return;
    };
    let existing = ops.read(cx).existing_names(cx);
    let display = ops
        .read(cx)
        .settings
        .read(cx)
        .snapshot
        .project(&target.key())
        .map(|p| p.display_name.clone())
        .unwrap_or_default();
    let seed = Seed { target, game, display, existing, on_renamed };
    let form = cx.new(|cx| RenameForm::new(ops, seed, window, cx));
    let name = form.read(cx).name.clone();
    let view = form.clone();
    titanium::overlay::open_dialog(window, cx, move |_, cx| view.read(cx).spec(&view, cx));
    form::focus_first(&name, true, window, cx);
}

/// What the dialog starts from.
struct Seed {
    target: Target,
    game: PathBuf,
    display: String,
    existing: Vec<(NameKind, String)>,
    on_renamed: Option<OnRenamed>,
}

impl RenameForm {
    fn new(ops: Entity<ProjectOps>, seed: Seed, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Seed { target, game, display, existing, on_renamed } = seed;
        let name = form::input_with("", &target.name, window, cx);
        let subscriptions = vec![cx.subscribe(&name, |this: &mut Self, _, event: &TextInputEvent, cx| match event {
            TextInputEvent::Change => {
                this.conflict = None;
                cx.notify();
            }
            TextInputEvent::Blur => {
                this.show_error = true;
                cx.notify();
            }
            // Enter runs the dialog's primary (titanium::dialog).
            TextInputEvent::PressEnter { .. } | TextInputEvent::Focus => {}
        })];
        RenameForm {
            ops,
            target,
            game,
            display,
            name,
            show_error: false,
            conflict: None,
            existing,
            submission: Submission::Editing,
            on_renamed,
            task: None,
            _subscriptions: subscriptions,
        }
    }

    fn unchanged(&self, cx: &App) -> bool {
        form::value(&self.name, cx) == self.target.name
    }

    fn compute_error(&self, cx: &App) -> Option<String> {
        if self.unchanged(cx) {
            return None;
        }
        let kind = if self.target.kind == ProjectKind::Map { NameKind::Map } else { NameKind::Mod };
        let existing = self.existing.iter().map(|(k, n)| (*k, n.as_str()));
        names::validate(
            &form::value(&self.name, cx),
            kind,
            names::map_prefix_of(&self.target.name),
            existing,
            Some(&self.target.name),
        )
        .or_else(|| self.conflict.clone())
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submission.busy() || self.unchanged(cx) {
            return;
        }
        self.show_error = true;
        if self.compute_error(cx).is_some() {
            self.name.update(cx, |i, cx| i.focus(window, cx));
            cx.notify();
            return;
        }
        let new_name = form::value(&self.name, cx);
        let (target, game, display) = (self.target.clone(), self.game.clone(), self.display.clone());
        let job_name = new_name.clone();
        let held = match self.ops.read(cx).hold() {
            Ok(held) => held,
            Err(wait) => {
                self.submission = Submission::Failed(wait);
                return cx.notify();
            }
        };
        let job = cx.guarded_spawn(async move {
            let _held = held;
            bb_fsops::rename_project(&ProjectChange {
                game: &game,
                kind: target.kind,
                folder: &target.folder,
                old_name: &target.name,
                new_name: &job_name,
                display_name: &display,
            })
        });
        self.submission = Submission::Submitting;
        cx.notify();
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            this.update_in(cx, |this, window, cx| this.finished(new_name, result, window, cx)).ok();
        }));
    }

    fn finished(
        &mut self,
        new_name: String,
        result: Result<RenameOutcome, ChangeError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.submission = Submission::Editing;
        let renamed = match result {
            Ok(outcome) => outcome.renamed(),
            Err(ChangeError::MapSourceConflict(conflict)) => {
                self.conflict = Some(conflict);
                cx.notify();
                return;
            }
            Err(error) => {
                self.submission = Submission::Failed(format!("Couldn't rename the project. {error}").into());
                cx.notify();
                return;
            }
        };
        let old = self.target.clone();
        let folder = renamed.as_ref().map(|r| r.folder.clone()).unwrap_or_else(|| old.folder.clone());
        if let Some(renamed) = &renamed {
            let (old_key, new_key) = (renamed.old_key.as_str().to_string(), renamed.new_key.as_str().to_string());
            self.ops.update(cx, |ops, cx| {
                ops.settings
                    .update(cx, |s, cx| s.update(cx, |s| settings_edits::renamed(s, old.kind, &old.name, &new_name)));
                ops.move_build_log(old_key, new_key.clone(), cx);
                ops.rescan_and_select(new_key, cx);
                ops.status_after_scan(format!("Renamed {} to {new_name}.", old.name), cx);
            });
        }
        titanium::overlay::close_dialog(window, cx);
        if let Some(on_renamed) = &self.on_renamed {
            on_renamed(new_name.clone(), folder.clone(), window, cx);
        }
        if let Some(partial) = renamed.and_then(|r| r.partial) {
            let text = format!(
                "The folder was renamed to {new_name}, but some files inside it couldn't be updated, so they may still use the old name {}. {}",
                old.name, partial.cause
            );
            message(window, cx, "Rename incomplete", text, Some(folder));
        }
    }

    fn spec(&self, this: &Entity<Self>, cx: &App) -> DialogSpec {
        let busy = self.submission.busy();
        let current = &self.target.name;
        let error = if self.show_error { self.compute_error(cx) } else { None };
        let explanation = format!(
            "Blackbird renames the folder, then replaces “{current}” with the new name in file names and text files wherever it appears as a whole name. Longer names that only start with it, like “{current}2”, are left alone. Settings, logs, map source and Workshop metadata move with it."
        );
        let body = vstack()
            .gap(Space::S4)
            .child(Field::input("New folder name", TextField::new(&self.name).locked(busy)).error(error))
            .child(text(Text::Body, explanation).fg(Fg::Muted));
        let submit = this.clone();
        DialogSpec::new(format!("Rename {current}"), body, Verb::new("Rename"), move |window, cx| {
            submit.update(cx, |f, cx| f.submit(window, cx))
        })
        .busy(busy)
        .blocked(self.unchanged(cx).then(|| "Enter a different name.".into()))
        .error(self.submission.error())
    }
}
