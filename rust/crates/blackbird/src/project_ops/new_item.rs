//! New map or mod… (BB-OPS-01/02/03). Copy from `Views/NewItemDialog.axaml` and `NewItemDialogViewModel`.

use crate::guard::GuardedSpawn as _;
use std::path::PathBuf;

use bb_core::names::{self, NameKind};
use bb_fsops::template::CreateError;
use bo3::project::{ProjectKey, ProjectKind};
use titanium::prelude::*;

use super::form::{self, Submission};
use super::{OpsEvent, ProjectOps, settings_edits};
use crate::commands::Command;

/// The zone checkboxes, in the C# order, with the zone each creates.
const ZONES: [(&str, &str); 4] = [("Core", "core_mod"), ("Zombies", "zm_mod"), ("MP", "mp_mod"), ("CP", "cp_mod")];

pub(crate) struct NewItemForm {
    ops: Entity<ProjectOps>,
    game: PathBuf,
    tools: PathBuf,
    name: Entity<TextInput>,
    display: Entity<TextInput>,
    category: Entity<TextInput>,
    kind: ProjectKind,
    /// `None` while the templates folder is read.
    templates: Option<Vec<String>>,
    template: usize,
    zones: [bool; 4],
    /// Name errors show once the field has lost focus (or on Create), then live.
    show_name_error: bool,
    show_zone_error: bool,
    existing: Vec<(NameKind, String)>,
    suggestions: Vec<String>,
    submission: Submission,
    task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

pub(super) fn open(ops: Entity<ProjectOps>, window: &mut Window, cx: &mut App) {
    let Some((game, tools)) = ops.read(cx).install(cx) else { return };
    let existing = ops.read(cx).existing_names(cx);
    let suggestions = ops.read(cx).category_suggestions(cx);
    let form = cx.new(|cx| NewItemForm::new(ops, game, tools, existing, suggestions, window, cx));
    let name = form.read(cx).name.clone();
    let view = form.clone();
    titanium::overlay::open_dialog(window, cx, move |_, cx| view.read(cx).spec(&view, cx));
    form::focus_first(&name, false, window, cx);
}

impl NewItemForm {
    fn new(
        ops: Entity<ProjectOps>,
        game: PathBuf,
        tools: PathBuf,
        existing: Vec<(NameKind, String)>,
        suggestions: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = form::input_with("zm_my_map", "", window, cx);
        let display = form::input_with("", "", window, cx);
        let category = form::input_with("", "Maps", window, cx);
        let subscriptions =
            vec![cx.subscribe_in(&name, window, |this, _, event: &TextInputEvent, window, cx| match event {
                TextInputEvent::Change => this.name_changed(window, cx),
                TextInputEvent::Blur => {
                    if !this.name.read(cx).value().is_empty() {
                        this.show_name_error = true;
                        cx.notify();
                    }
                }
                // Enter runs the dialog's primary (titanium::dialog).
                TextInputEvent::PressEnter { .. } | TextInputEvent::Focus => {}
            })];
        let probe_tools = tools.to_string_lossy().into_owned();
        let scan =
            cx.guarded_spawn(
                async move { bo3::project::scan_map_templates(&probe_tools, &bo3::probe::FsProbe::new()) },
            );
        let task = cx.spawn_in(window, async move |this, cx| {
            let templates = scan.await;
            this.update_in(cx, |this, window, cx| this.templates_loaded(templates, window, cx)).ok();
        });
        NewItemForm {
            ops,
            game,
            tools,
            name,
            display,
            category,
            kind: ProjectKind::Map,
            templates: None,
            template: 0,
            zones: [true, true, false, false],
            show_name_error: false,
            show_zone_error: false,
            existing,
            suggestions,
            submission: Submission::Editing,
            task: Some(task),
            _subscriptions: subscriptions,
        }
    }

    /// The zombies template comes first when there is one.
    fn templates_loaded(&mut self, templates: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.template = templates.iter().position(|t| names::map_prefix_for_template(t) == Some("zm_")).unwrap_or(0);
        self.templates = Some(templates);
        self.task = None;
        self.placeholders(window, cx);
        cx.notify();
    }

    fn template_name(&self) -> Option<&str> {
        self.templates.as_ref()?.get(self.template).map(String::as_str)
    }

    fn template_prefix(&self) -> Option<&'static str> {
        self.template_name().and_then(names::map_prefix_for_template)
    }

    fn templates_missing(&self) -> bool {
        self.kind == ProjectKind::Map && self.templates.as_ref().is_some_and(Vec::is_empty)
    }

    fn name_kind(&self) -> NameKind {
        if self.kind == ProjectKind::Map { NameKind::Map } else { NameKind::Mod }
    }

    fn compute_name_error(&self, cx: &App) -> Option<String> {
        let name = form::value(&self.name, cx);
        let prefix = if self.kind == ProjectKind::Map { self.template_prefix() } else { None };
        names::validate(&name, self.name_kind(), prefix, self.existing.iter().map(|(k, n)| (*k, n.as_str())), None)
    }

    fn name_error(&self, cx: &App) -> Option<String> {
        if self.show_name_error { self.compute_name_error(cx) } else { None }
    }

    fn chosen_zones(&self) -> Vec<&'static str> {
        ZONES.iter().zip(self.zones).filter(|(_, on)| *on).map(|((_, zone), _)| *zone).collect()
    }

    fn zone_error(&self) -> Option<&'static str> {
        (self.show_zone_error && self.kind == ProjectKind::Mod && self.chosen_zones().is_empty())
            .then_some("Choose at least one zone.")
    }

    /// The name with the template's prefix added or swapped in, when it's missing ("Use zm_castle").
    fn prefixed_name(&self, cx: &App) -> Option<String> {
        let name = form::value(&self.name, cx);
        let prefix = self.template_prefix().filter(|_| self.kind == ProjectKind::Map)?;
        if name.is_empty() || (name.len() >= prefix.len() && name[..prefix.len()].eq_ignore_ascii_case(prefix)) {
            return None;
        }
        let rest = match names::map_prefix_of(&name) {
            Some(existing) => &name[existing.len()..],
            None => name.as_str(),
        };
        Some(format!("{prefix}{rest}"))
    }

    fn hint(&self) -> String {
        match self.kind {
            ProjectKind::Mod => "Lowercase letters, numbers and underscores.".to_string(),
            ProjectKind::Map => {
                format!("Maps from this template start with {}.", self.template_prefix().unwrap_or("zm_ or mp_"))
            }
        }
    }

    fn placeholders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = match self.kind {
            ProjectKind::Mod => "my_mod".to_string(),
            ProjectKind::Map => format!("{}my_map", self.template_prefix().unwrap_or("zm_")),
        };
        self.name.update(cx, |i, cx| i.set_placeholder(name, window, cx));
    }

    fn name_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The display name's placeholder follows the name (C# `Watermark="{Binding TrimmedName}"`).
        let name = form::value(&self.name, cx);
        self.display.update(cx, |i, cx| i.set_placeholder(name, window, cx));
        cx.notify();
    }

    fn set_kind(&mut self, kind: ProjectKind, window: &mut Window, cx: &mut Context<Self>) {
        if self.kind == kind {
            return;
        }
        let old_default = settings_edits::default_category(self.kind);
        self.kind = kind;
        let category = form::value(&self.category, cx);
        if category.is_empty() || category.eq_ignore_ascii_case(old_default) {
            let new_default = settings_edits::default_category(kind);
            self.category.update(cx, |i, cx| i.set_value(new_default, window, cx));
        }
        self.placeholders(window, cx);
        cx.notify();
    }

    fn set_template(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.template = index;
        self.placeholders(window, cx);
        cx.notify();
    }

    fn apply_prefix_fix(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(fixed) = self.prefixed_name(cx) {
            self.name.update(cx, |i, cx| {
                i.set_value(fixed, window, cx);
                i.focus(window, cx);
            });
            self.name_changed(window, cx);
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submission.busy()
            || self.templates_missing()
            || self.templates.is_none() && self.kind == ProjectKind::Map
        {
            return;
        }
        self.show_name_error = true;
        self.show_zone_error = true;
        if self.compute_name_error(cx).is_some() || self.zone_error().is_some() {
            if self.compute_name_error(cx).is_some() {
                self.name.update(cx, |i, cx| i.focus(window, cx));
            }
            cx.notify();
            return;
        }
        let name = form::value(&self.name, cx);
        let display = form::value(&self.display, cx);
        let category = form::value(&self.category, cx);
        let (kind, game, tools) = (self.kind, self.game.clone(), self.tools.clone());
        let template = self.template_name().unwrap_or_default().to_string();
        let zones = self.chosen_zones();
        let job_name = name.clone();
        let job = cx.guarded_spawn(async move {
            match kind {
                ProjectKind::Map => bb_fsops::create_map_from_template(&game, &tools, &job_name, &template),
                ProjectKind::Mod => bb_fsops::create_mod(&game, &tools, &job_name, &zones),
            }
        });
        self.submission = Submission::Submitting;
        cx.notify();
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(_) => this.created(kind, name, display, category, window, cx),
                Err(error) => {
                    this.submission = Submission::Failed(describe(&error).into());
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    /// Stores the details picked here, rescans and switches to the new project (C# `OpenCreatedProjectAsync`).
    fn created(
        &mut self,
        kind: ProjectKind,
        name: String,
        display: String,
        category: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = ProjectKey::new(kind, &name).as_str().to_string();
        self.ops.update(cx, |ops, cx| {
            let opened = ops.blocked(cx).is_none();
            ops.settings
                .update(cx, |s, cx| s.update(cx, |s| settings_edits::created(s, kind, &name, &display, &category)));
            ops.rescan_and_select(key, cx);
            let word = if kind == ProjectKind::Map { "map" } else { "mod" };
            ops.status_after_scan(
                if opened {
                    format!("Created {word} '{name}'.")
                } else {
                    format!("Created {word} '{name}'. Switch to it once the build finishes.")
                },
                cx,
            );
        });
        self.submission = Submission::Editing;
        titanium::overlay::close_dialog(window, cx);
    }

    fn spec(&self, this: &Entity<Self>, cx: &App) -> DialogSpec {
        let busy = self.submission.busy();
        let name_error = self.name_error(cx);
        let fix = if name_error.is_some() { self.prefixed_name(cx) } else { None };
        let fix_button = fix.map(|fixed| {
            let this = this.clone();
            Button::new("use-prefix", format!("Use {fixed}"))
                .kind(ButtonKind::Ghost)
                .size(ControlSize::Compact)
                .on_click(move |_, window, cx| this.update(cx, |f, cx| f.apply_prefix_fix(window, cx)))
        });
        let name_field = Field::new("Name", TextField::new(&self.name).locked(busy))
            .error(name_error)
            .hint(self.hint())
            .action(fix_button);

        let kind_pick = {
            let this = this.clone();
            Segmented::new(
                "kind",
                "Type",
                vec!["Map".into(), "Mod".into()],
                if self.kind == ProjectKind::Map { 0 } else { 1 },
            )
            .on_pick(move |i, window, cx| {
                let kind = if i == 0 { ProjectKind::Map } else { ProjectKind::Mod };
                this.update(cx, |f, cx| f.set_kind(kind, window, cx))
            })
        };
        let second = match self.kind {
            ProjectKind::Map => self.template_field(this, busy),
            ProjectKind::Mod => self.zones_field(this),
        };
        let row = hstack().gap(Space::S4).child(Field::new("Type", kind_pick)).child(vstack().grow().child(second));
        let details = hstack()
            .gap(Space::S4)
            .child(vstack().grow().child(Field::new("Display name", TextField::new(&self.display).locked(busy))))
            .child(vstack().grow().child(Field::new(
                "Category",
                form::category_field("category-pick", &self.category, &self.suggestions, busy),
            )));
        let body = vstack().gap(Space::S4).child(name_field).child(row).child(details);

        let submit = this.clone();
        let blocked = if self.templates_missing() {
            Some("No map templates found.".into())
        } else if self.kind == ProjectKind::Map && self.templates.is_none() {
            Some("Looking for map templates…".into())
        } else {
            None
        };
        DialogSpec::new("New map or mod", body, Verb::new("Create"), move |window, cx| {
            submit.update(cx, |f, cx| f.submit(window, cx))
        })
        .width(Width::Dialog560)
        .busy(busy)
        .blocked(blocked)
        .error(self.submission.error())
    }

    fn template_field(&self, this: &Entity<Self>, busy: bool) -> Field {
        match &self.templates {
            Some(templates) if templates.is_empty() => {
                let folder = self.tools.join("rex").join("templates").to_string_lossy().into_owned();
                let ops = self.ops.clone();
                Field::new(
                    "Template",
                    hstack()
                        .gap(Space::S2)
                        .align(Align::Center)
                        .child(Button::new("setup-doctor", "Setup Doctor…").on_click(move |_, _, cx| {
                            ops.update(cx, |_, cx| cx.emit(OpsEvent::Run(Command::SetupDoctor)))
                        }))
                        .child(text(Text::Caption, folder).fg(Fg::Subtle).truncate()),
                )
                .error(Some("No map templates found."))
            }
            Some(templates) => {
                let entries = templates
                    .iter()
                    .enumerate()
                    .map(|(i, t)| {
                        let this = this.clone();
                        MenuEntry::item(t.clone(), move |window, cx| {
                            this.update(cx, |f, cx| f.set_template(i, window, cx))
                        })
                        .checked(i == self.template)
                    })
                    .collect();
                // While Create runs the menu has nothing to pick, like the other inputs.
                let entries = if busy { Vec::new() } else { entries };
                let label = self.template_name().unwrap_or_default().to_string();
                Field::new("Template", MenuButton::new("template", label, entries).outlined())
            }
            None => Field::new("Template", text(Text::Body, "Loading…").fg(Fg::Subtle)),
        }
    }

    fn zones_field(&self, this: &Entity<Self>) -> Field {
        let boxes = ZONES.iter().enumerate().map(|(i, (label, _))| {
            let this = this.clone();
            Checkbox::new(("zone", i), *label, self.zones[i]).on_toggle(move |on, _, cx| {
                this.update(cx, |f, cx| {
                    f.zones[i] = on;
                    cx.notify();
                })
            })
        });
        Field::new("Zones", hstack().gap(Space::S4).align(Align::Center).children(boxes)).error(self.zone_error())
    }
}

/// C# `DescribeFailure`: a rule's message after "Couldn't create the project.", a disk failure after "Couldn't create
/// the project files."
fn describe(error: &CreateError) -> String {
    match error {
        CreateError::Io { source, .. } => {
            format!("Couldn't create the project files. {}", bb_fsops::text::describe_io(source))
        }
        other => format!("Couldn't create the project. {other}"),
    }
}
