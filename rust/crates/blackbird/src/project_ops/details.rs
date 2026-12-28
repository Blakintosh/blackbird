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
    let profiles = bb_fsops::workshop::read_profiles(&zone, data.as_ref());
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
    let Some((game, tools)) = ops.install(cx) else { return };
    let text = |p: std::path::PathBuf| p.to_string_lossy().into_owned();
    let install = bb_services::build_inputs::Install { game: text(game), tools: text(tools) };
    let load = cx.guarded_spawn(async move { (workshop_details(&folder), bb_services::modules::installed(&install)) });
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
    /// Each module's name, why it sits out of this launch config, and its settings.
    modules: Vec<ModuleForm>,
}

struct ModuleForm {
    name: String,
    sits_out: Option<&'static str>,
    settings: Vec<(bb_modules::Control, Entity<TextInput>)>,
}

fn open(
    ops: Entity<ProjectOps>,
    target: Target,
    ((summary, versions), catalogue): ((String, Vec<Version>), bb_modules::ContributionCatalogue),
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
        let notes = cx
            .new(|cx| text_area("Reminders, publish to-dos, where you left off", window, cx).default_value(notes_text));
        InfoForm {
            ops,
            target: target.clone(),
            header,
            display,
            category,
            notes,
            summary,
            versions,
            suggestions,
            status: None,
            submission: Submission::Editing,
            modules: module_forms(&catalogue, bb_services::modules::context(target.kind, &ps), window, cx),
        }
    });
    let display = form.read(cx).display.clone();
    let view = form.clone();
    titanium::overlay::open_dialog(window, cx, move |_, cx| view.read(cx).spec(&view, cx));
    form::focus_first(&display, true, window, cx);
}

fn module_forms(
    catalogue: &bb_modules::ContributionCatalogue,
    context: bb_modules::Context<'_>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<ModuleForm> {
    let mut states = catalogue.states(context);
    // Single switches first, as the Modules menu has them, so none reads as part of a group above it.
    states.sort_by_key(|m| m.switches.len() != 1 || m.has_options);
    states
        .into_iter()
        .map(|state| ModuleForm {
            settings: catalogue
                .settings(&state, context)
                .into_iter()
                .map(|c| {
                    let value = c.value.as_str().map(str::to_owned).unwrap_or_else(|| c.value.to_string());
                    let input = form::input_with("", &value, window, cx);
                    (c, input)
                })
                .collect(),
            name: state.name,
            sits_out: state.sits_out,
        })
        .collect()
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
        self.status = Some("Folder renamed. Save applies other edits.".into());
        // A title that was the folder's name is the new one's now; a display name stays.
        if self.header == self.target.name {
            self.header.clone_from(&name);
        }
        self.display.update(cx, |i, cx| i.set_placeholder(name.clone(), window, cx));
        self.target.name = name;
        self.target.folder = folder;
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let display = form::value(&self.display, cx);
        let category = form::value(&self.category, cx);
        let notes = self.notes.read(cx).value().to_string();
        let mut edits = bb_settings::ModuleSettings::new();
        for (c, input) in self.modules.iter().flat_map(|m| &m.settings) {
            let raw = input.read(cx).value().to_string();
            let value = match c.setting.kind {
                bb_modules::SettingType::Number => {
                    let Ok(n) = raw.trim().parse::<serde_json::Number>() else {
                        self.submission = Submission::Failed(format!("Enter a number for {}.", c.setting.label).into());
                        cx.notify();
                        return;
                    };
                    serde_json::Value::Number(n)
                }
                bb_modules::SettingType::Boolean => serde_json::Value::Bool(raw == "true"),
                _ => serde_json::Value::String(raw),
            };
            if value != c.value {
                edits.entry(c.module.clone()).or_default().insert(c.setting.id.clone(), value);
            }
        }
        let target = self.target.clone();
        self.ops.update(cx, |ops, cx| {
            ops.settings.update(cx, |s, cx| {
                s.update(cx, |s| {
                    settings_edits::edit_info(s, target.kind, &target.name, &display, &category, Some(&notes));
                    settings_edits::save_modules(s, &target.key(), edits);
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
        let folder = hstack()
            .gap(Space::S2)
            .align(Align::Center)
            .child(vstack().grow().child(super::folder_text(Text::Mono, &self.target.folder)))
            .child(rename_button);
        let folder = vstack()
            .gap(Space::S1)
            .child(folder)
            .children(self.status.clone().map(|s| text(Text::Caption, s).fg(Fg::Muted)));

        let body = vstack()
            .gap(Space::S4)
            .child(names)
            .child(Field::new("Folder", folder))
            .child(Field::new("Workshop", self.workshop()))
            .children((!self.modules.is_empty()).then(|| Field::new("Modules", self.module_fields(cx))))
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
        // In a row of its own, so the footer doesn't stretch it.
        .status(
            hstack().child(
                Button::new("restore-defaults", "Restore defaults")
                    .kind(ButtonKind::Ghost)
                    .on_click(move |_, window, cx| restore.update(cx, |f, cx| f.restore_defaults(window, cx))),
            ),
        )
    }

    fn module_fields(&self, cx: &App) -> Stack {
        vstack().gap(Space::S3).children(self.modules.iter().map(|module| {
            // A lone switch is the module itself: its name says it all.
            let titled = module.settings.len() != 1;
            let rows = vstack()
                .gap(Space::S2)
                .children(titled.then(|| text(Text::BodyStrong, module.name.clone())))
                .children(module.sits_out.map(|why| text(Text::Caption, why).fg(Fg::Muted)));
            module.settings.iter().fold(rows, |rows, (c, input)| self.module_field(rows, c, input, cx))
        }))
    }

    fn module_field(&self, mut rows: Stack, c: &bb_modules::Control, input: &Entity<TextInput>, cx: &App) -> Stack {
        {
            let id = SharedString::from(format!("setting-{}-{}", c.module, c.id));
            let value = input.read(cx).value().to_string();
            let label = c.setting.label.clone();
            let input = input.clone();
            rows = match c.setting.kind {
                bb_modules::SettingType::Boolean => {
                    rows.child(Checkbox::new(id, label, value == "true").on_toggle(move |v, window, cx| {
                        input.update(cx, |i, cx| i.set_value(v.to_string(), window, cx))
                    }))
                }
                bb_modules::SettingType::Enum => {
                    let entries = c
                        .setting
                        .values
                        .iter()
                        .map(|choice| {
                            let (input, next) = (input.clone(), choice.clone());
                            MenuEntry::item(choice.clone(), move |window, cx| {
                                input.update(cx, |i, cx| i.set_value(next.clone(), window, cx))
                            })
                            .radio(*choice == value)
                        })
                        .collect();
                    rows.child(Field::new(label, MenuButton::new(id, value, entries).outlined()))
                }
                _ => rows.child(Field::new(label, TextField::new(&input))),
            };
            if let Some(help) = &c.setting.description {
                rows = rows.child(text(Text::Caption, help.clone()).fg(Fg::Muted));
            }
        }
        rows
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
