//! Duplicate project… (BB-OPS-05, BB-RUNMAP-05). Copy from `Views/DuplicateProjectDialog.axaml` and its view model.

use crate::guard::GuardedSpawn as _;
use std::path::PathBuf;

use bb_core::names::{self, NameKind};
use bb_fsops::{ChangeError, Duplicated, ProjectChange};
use bo3::project::ProjectKind;
use titanium::prelude::*;

use super::form::{self, Submission};
use super::{ProjectOps, Target, settings_edits};

pub(crate) struct DuplicateForm {
    ops: Entity<ProjectOps>,
    target: Target,
    game: PathBuf,
    shown: String,
    name: Entity<TextInput>,
    display: Entity<TextInput>,
    category: Entity<TextInput>,
    show_error: bool,
    conflict: Option<String>,
    existing: Vec<(NameKind, String)>,
    suggestions: Vec<String>,
    submission: Submission,
    task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

/// `zm_x` → `zm_x_copy`; `zm_x_copy` → `zm_x_copy2` (C# `BuildSuggestedName`).
fn suggested_name(source: &str) -> String {
    let lower = source.to_ascii_lowercase();
    if lower.ends_with("_copy") { format!("{source}2") } else { format!("{source}_copy") }
}

pub(super) fn open(ops: Entity<ProjectOps>, window: &mut Window, cx: &mut App) {
    let (Some(target), Some((game, _)), None) =
        (ops.read(cx).active(cx), ops.read(cx).install(cx), ops.read(cx).blocked(cx))
    else {
        return;
    };
    let existing = ops.read(cx).existing_names(cx);
    let suggestions = ops.read(cx).category_suggestions(cx);
    let settings = ops.read(cx).settings.read(cx).snapshot.clone();
    let shown = settings_edits::shown_name(&settings, target.kind, &target.name);
    let category = settings_edits::category_of(&settings, target.kind, &target.name);
    let form = cx.new(|cx| {
        let new_name = suggested_name(&target.name);
        let display = if shown == target.name { String::new() } else { format!("{shown} copy") };
        let name = form::input_with("", &new_name, window, cx);
        let display = form::input_with(new_name.clone(), &display, window, cx);
        let category = form::input_with(settings_edits::default_category(target.kind), &category, window, cx);
        let subscriptions =
            vec![cx.subscribe_in(&name, window, |this: &mut DuplicateForm, _, event: &TextInputEvent, window, cx| {
                match event {
                    TextInputEvent::Change => {
                        this.conflict = None;
                        let name = form::value(&this.name, cx);
                        this.display.update(cx, |i, cx| i.set_placeholder(name, window, cx));
                        cx.notify();
                    }
                    TextInputEvent::Blur => {
                        this.show_error = true;
                        cx.notify();
                    }
                    // Enter runs the dialog's primary (titanium::dialog).
                    TextInputEvent::PressEnter { .. } | TextInputEvent::Focus => {}
                }
            })];
        DuplicateForm {
            ops,
            target,
            game,
            shown,
            name,
            display,
            category,
            show_error: false,
            conflict: None,
            existing,
            suggestions,
            submission: Submission::Editing,
            task: None,
            _subscriptions: subscriptions,
        }
    });
    let name = form.read(cx).name.clone();
    let view = form.clone();
    titanium::overlay::open_dialog(window, cx, move |_, cx| view.read(cx).spec(&view, cx));
    form::focus_first(&name, true, window, cx);
}

impl DuplicateForm {
    fn compute_error(&self, cx: &App) -> Option<String> {
        let kind = if self.target.kind == ProjectKind::Map { NameKind::Map } else { NameKind::Mod };
        let existing = self.existing.iter().map(|(k, n)| (*k, n.as_str()));
        names::validate(&form::value(&self.name, cx), kind, names::map_prefix_of(&self.target.name), existing, None)
            .or_else(|| self.conflict.clone())
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submission.busy() {
            return;
        }
        self.show_error = true;
        if self.compute_error(cx).is_some() {
            self.name.update(cx, |i, cx| i.focus(window, cx));
            cx.notify();
            return;
        }
        let new_name = form::value(&self.name, cx);
        let display = form::value(&self.display, cx);
        let category = form::value(&self.category, cx);
        let (target, game) = (self.target.clone(), self.game.clone());
        let (job_name, job_display) = (new_name.clone(), display.clone());
        let held = match self.ops.read(cx).hold() {
            Ok(held) => held,
            Err(wait) => {
                self.submission = Submission::Failed(wait);
                return cx.notify();
            }
        };
        let job = cx.guarded_spawn(async move {
            let _held = held;
            bb_fsops::duplicate_project(&ProjectChange {
                game: &game,
                kind: target.kind,
                folder: &target.folder,
                old_name: &target.name,
                new_name: &job_name,
                display_name: &job_display,
            })
        });
        self.submission = Submission::Submitting;
        cx.notify();
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            this.update_in(cx, |this, window, cx| this.finished((new_name, display, category), result, window, cx))
                .ok();
        }));
    }

    fn finished(
        &mut self,
        (new_name, display, category): (String, String, String),
        result: Result<Duplicated, ChangeError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.submission = Submission::Editing;
        match result {
            Ok(done) => {
                let source = self.target.clone();
                self.ops.update(cx, |ops, cx| {
                    ops.settings.update(cx, |s, cx| {
                        s.update(cx, |s| {
                            settings_edits::duplicated(s, source.kind, &source.name, &new_name, &display, &category)
                        })
                    });
                    ops.rescan_and_select(done.new_key.as_str().to_string(), cx);
                    ops.status_after_scan(format!("Duplicated {} as {new_name}.", source.name), cx);
                });
                titanium::overlay::close_dialog(window, cx);
            }
            Err(ChangeError::MapSourceConflict(conflict)) => {
                self.conflict = Some(conflict);
                cx.notify();
            }
            Err(error) => {
                self.submission = Submission::Failed(format!("Couldn't duplicate the project. {error}").into());
                cx.notify();
            }
        }
    }

    fn spec(&self, this: &Entity<Self>, cx: &App) -> DialogSpec {
        let busy = self.submission.busy();
        let error = if self.show_error { self.compute_error(cx) } else { None };
        let details = hstack()
            .gap(Space::S4)
            .child(vstack().grow().child(Field::input("Display name", TextField::new(&self.display).locked(busy))))
            .child(vstack().grow().child(Field::new(
                "Category",
                form::category_field("duplicate-category-pick", &self.category, &self.suggestions, busy),
            )));
        let body = vstack()
            .gap(Space::S4)
            .child(Field::input("New name", TextField::new(&self.name).locked(busy)).error(error))
            .child(details);
        let submit = this.clone();
        DialogSpec::new(format!("Duplicate {}", self.shown), body, Verb::new("Duplicate"), move |window, cx| {
            submit.update(cx, |f, cx| f.submit(window, cx))
        })
        .subtitle(format!("Copies {}. Generated XPaks are skipped and Workshop IDs are cleared.", self.target.name))
        .busy(busy)
        .error(self.submission.error())
    }
}

#[cfg(test)]
mod tests {
    use super::suggested_name;

    #[test]
    fn bb_ops_05_suggested_name() {
        assert_eq!(suggested_name("zm_castle"), "zm_castle_copy");
        assert_eq!(suggested_name("zm_castle_COPY"), "zm_castle_COPY2");
    }
}
