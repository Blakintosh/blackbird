//! Project info… : display name, category, notes and the folder (with Rename folder…), and the Workshop versions,
//! read-only. Copy from `Views/ProjectDetailsDialog.axaml` and its view model.

use crate::guard::GuardedSpawn as _;
use std::path::Path;
use std::rc::Rc;

use bo3::project::ProjectKind;
use titanium::prelude::*;
use titanium::primitives::Stack;

use super::form::{self, Submission};
use super::{ProjectOps, Target, rename, settings_edits};

/// A Workshop version as Project info lists it.
#[derive(Clone, Debug)]
pub(crate) struct Version {
    name: String,
    active: bool,
    /// The item ID, or "" before it's published.
    publisher_id: String,
}

/// "Not published to the Workshop." when there's nothing to list, else the versions (C# `BuildProjectWorkshopDetails`).
fn workshop_details(folder: &Path) -> (String, Vec<Version>) {
    let zone = folder.join("zone");
    let has_metadata = bb_fsops::workshop::has_metadata(&zone);
    if !has_metadata {
        return ("Not published to the Workshop.".to_string(), Vec::new());
    }
    let data = bb_fsops::workshop::read_workshop_json(&zone);
    let profiles = bb_fsops::workshop::read_workshop_profiles(&zone, data.as_ref());
    let versions = profiles
        .profiles
        .iter()
        .map(|p| Version {
            name: p.name.clone(),
            active: p.id.eq_ignore_ascii_case(&profiles.active_profile_id),
            publisher_id: p.workshop_json.as_ref().map(|w| w.publisher_id.trim().to_string()).unwrap_or_default(),
        })
        .collect();
    (String::new(), versions)
}

/// Reads the Workshop versions off the UI thread, then opens the dialog for the project that was active.
pub(super) fn load_and_open(ops: &mut ProjectOps, window: &mut Window, cx: &mut Context<ProjectOps>) {
    let Some(target) = ops.active(cx) else { return };
    let folder = target.folder.clone();
    let load = cx.guarded_spawn(async move { workshop_details(&folder) });
    ops.details_load = Some(cx.spawn_in(window, async move |this, cx| {
        let details = load.await;
        this.update_in(cx, |ops, window, cx| {
            // The user switched projects while the details loaded: these belong to the old one.
            if ops.active(cx).map(|t| t.key()) != Some(target.key()) {
                return;
            }
            let entity = cx.entity();
            window.defer(cx, move |window, cx| open(entity, target, details, window, cx));
        })
        .ok();
    }));
}

pub(crate) struct InfoForm {
    ops: Entity<ProjectOps>,
    target: Target,
    header: String,
    display: Entity<TextInput>,
    category: Entity<TextInput>,
    notes: Entity<TextAreaState>,
    summary: String,
    versions: Vec<Version>,
    suggestions: Vec<String>,
    status: Option<SharedString>,
    submission: Submission,
}

fn open(
    ops: Entity<ProjectOps>,
    target: Target,
    (summary, versions): (String, Vec<Version>),
    window: &mut Window,
    cx: &mut App,
) {
    let settings = ops.read(cx).settings.read(cx).snapshot.clone();
    let ps = settings.project_or_default(&target.key());
    let header = settings_edits::shown_name(&settings, target.kind, &target.name);
    let suggestions = ops.read(cx).category_suggestions(cx);
    let category = settings_edits::category_of(&settings, target.kind, &target.name);
    let display_value = if header == target.name { String::new() } else { header.clone() };
    let form = cx.new(|cx| {
        let display = form::input_with(target.name.clone(), &display_value, window, cx);
        let category = form::input_with(settings_edits::default_category(target.kind), &category, window, cx);
        let notes_text = SharedString::from(ps.notes.trim().to_string());
        let notes = cx.new(|cx| {
            text_area("Reminders, publish to-dos, where you left off", window, cx).default_value(notes_text)
        });
        InfoForm {
            ops,
            target,
            header,
            display,
            category,
            notes,
            summary,
            versions,
            suggestions,
            status: None,
            submission: Submission::Editing,
        }
    });
    let display = form.read(cx).display.clone();
    let view = form.clone();
    titanium::overlay::open_dialog(window, cx, move |_, cx| view.read(cx).spec(&view, cx));
    form::focus_first(&display, true, window, cx);
}

impl InfoForm {
    /// Display name and category go back to the project's own. Notes stay.
    fn restore_defaults(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let default = settings_edits::default_category(self.target.kind);
        self.display.update(cx, |i, cx| i.set_value("", window, cx));
        self.category.update(cx, |i, cx| i.set_value(default, window, cx));
        self.status = None;
        cx.notify();
    }

    fn renamed(&mut self, name: String, folder: std::path::PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.status = Some(format!("Renamed the folder to {name}.").into());
        self.display.update(cx, |i, cx| i.set_placeholder(name.clone(), window, cx));
        self.target.name = name;
        self.target.folder = folder;
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let display = form::value(&self.display, cx);
        let category = form::value(&self.category, cx);
        let notes = self.notes.read(cx).value().to_string();
        let target = self.target.clone();
        self.ops.update(cx, |ops, cx| {
            ops.settings.update(cx, |s, cx| {
                s.update(cx, |s| {
                    settings_edits::edit_info(s, target.kind, &target.name, &display, &category, Some(&notes))
                })
            });
            ops.projects.update(cx, |p, cx| p.refresh(cx));
        });
        titanium::overlay::close_dialog(window, cx);
    }

    fn spec(&self, this: &Entity<Self>, cx: &App) -> DialogSpec {
        let busy = self.submission.busy();
        let names = hstack()
            .gap(Space::S4)
            .child(vstack().grow().child(Field::new("Display name", TextField::new(&self.display).locked(busy))))
            .child(vstack().grow().child(Field::new(
                "Category",
                form::category_field("info-category-pick", &self.category, &self.suggestions, busy),
            )));

        let blocked = self.ops.read(cx).blocked(cx);
        let mut rename_button = Button::new("rename-folder", "Rename folder…");
        rename_button = match blocked {
            Some(reason) => rename_button.disabled(reason),
            None => {
                let (ops, this) = (self.ops.clone(), this.downgrade());
                rename_button.on_click(move |_, window, cx| {
                    let this = this.clone();
                    let on_renamed: rename::OnRenamed = Rc::new(move |name, folder, window, cx| {
                        this.update(cx, |f, cx| f.renamed(name, folder, window, cx)).ok();
                    });
                    rename::open(ops.clone(), Some(on_renamed), window, cx)
                })
            }
        };
        let folder =
            hstack()
                .gap(Space::S2)
                .align(Align::Center)
                .child(vstack().grow().child(
                    text(Text::Mono, self.target.folder.to_string_lossy().into_owned()).fg(Fg::Muted).truncate(),
                ))
                .child(rename_button);

        let body = vstack()
            .gap(Space::S4)
            .child(names)
            .child(Field::new("Folder", folder))
            .child(Field::new("Workshop", self.workshop()))
            .child(Field::new("Notes", TextArea::new(&self.notes, AreaHeight::Short).locked(busy)));

        let (save, restore) = (this.clone(), this.clone());
        let kind = if self.target.kind == ProjectKind::Map { "Map" } else { "Mod" };
        DialogSpec::new(self.header.clone(), body, Verb::new("Save"), move |window, cx| {
            save.update(cx, |f, cx| f.save(window, cx))
        })
        .subtitle(format!("{kind} · {}", self.target.name))
        .width(Width::Dialog560)
        .busy(busy)
        .error(self.submission.error())
        .status(
            hstack()
                .gap(Space::S2)
                .align(Align::Center)
                .child(
                    Button::new("restore-defaults", "Restore defaults")
                        .kind(ButtonKind::Ghost)
                        .on_click(move |_, window, cx| restore.update(cx, |f, cx| f.restore_defaults(window, cx))),
                )
                .children(self.status.clone().map(|s| text(Text::Body, s).fg(Fg::Muted))),
        )
    }

    fn workshop(&self) -> Stack {
        if !self.summary.is_empty() {
            return vstack().child(text(Text::Body, self.summary.clone()).fg(Fg::Subtle));
        }
        let rows = self.versions.iter().enumerate().map(|(i, v)| {
            let id = if v.publisher_id.is_empty() {
                text(Text::Body, "Not published").fg(Fg::Subtle)
            } else {
                text(Text::Mono, v.publisher_id.clone()).fg(Fg::Subtle)
            };
            vstack().children((i > 0).then(divider)).child(
                hstack()
                    .gap(Space::S2)
                    .align(Align::Center)
                    .pad_x(Space::S3)
                    .pad_y(Space::S2)
                    .child(text(Text::Body, v.name.clone()).truncate())
                    .children(v.active.then(|| Badge::new("Active")))
                    .child(spacer())
                    .child(id),
            )
        });
        vstack().border(Border::Default).radius(Radius::Md).children(rows)
    }
}
