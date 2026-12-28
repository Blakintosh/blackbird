//! The steps column: build preset, Compile / Light / Link, launch config, Run and the Build split button.

use bb_core::build::BuildMode;
use bb_core::launch::RunTarget;
use bo3::project::ProjectKind;
use titanium::prelude::*;
use titanium::primitives::Stack;

use crate::workbench::{Steps, Workbench};

/// The Build button: what it says, and why it can't start.
pub enum BuildFace {
    Ready { label: String, tooltip: &'static str, note: &'static str, blocked: Option<String> },
    Building { cancelling: bool },
}
/// Whether Run can start, and its tooltip.
pub type RunFace = (bool, String);

/// What the rail's two buttons show.
pub struct Faces {
    pub mode: BuildMode,
    pub after: RunAfter,
    pub build: BuildFace,
    pub run: RunFace,
    /// Why the run target, run map and launch config can't change now.
    pub launch_taken: Option<&'static str>,
}

/// Run after build: whether the game runs, and why that can't change now.
pub struct RunAfter {
    pub checked: bool,
    pub locked: Option<&'static str>,
}

/// A menu's current choice and its entries.
pub type Choice = (String, Vec<MenuEntry>);

/// The two actions never move: Run's place holds Cancel while a build runs, so a click meant for Build can't land on
/// Cancel.
fn actions(bench: &Entity<Workbench>, faces: Faces) -> Stack {
    let mode = faces.mode;
    let on = |f: fn(&mut Workbench, &mut Window, &mut Context<Workbench>)| {
        let bench = bench.clone();
        move |_: &titanium::actions::gpui::ClickEvent, window: &mut Window, cx: &mut App| {
            bench.update(cx, |b, cx| f(b, window, cx))
        }
    };
    let primary = |label: String| {
        Button::new("build", label).kind(ButtonKind::Primary).icon(Icon::Build).size(ControlSize::Large).full_width()
    };
    let (side, build, building) = match faces.build {
        BuildFace::Building { cancelling } => {
            let cancel =
                Button::new("cancel-build", "Cancel").icon(Icon::Stop).on_click(on(|b, _, cx| b.cancel_build(cx)));
            let cancel = if cancelling { cancel.disabled("Stopping the build…") } else { cancel };
            (cancel, primary("Building…".into()).disabled("A build is running."), true)
        }
        BuildFace::Ready { label, tooltip: build_tooltip, blocked, .. } => {
            let (can_run, tooltip) = faces.run;
            let run = Button::new("run", "Run")
                .icon(Icon::Play)
                .tooltip(tooltip.clone())
                .on_click(on(|b, _, cx| b.run_game(cx)));
            let build = primary(label).tooltip(build_tooltip).on_click(on(|b, window, cx| b.build(b.mode, window, cx)));
            let build = match blocked {
                Some(reason) => build.disabled(reason).show_reason(),
                None => build,
            };
            (if can_run { run } else { run.disabled(tooltip) }, build, false)
        }
    };
    hstack()
        .align(Align::Center)
        .gap(Space::S1_5)
        .min_height(ControlSize::Large)
        .child(side.size(ControlSize::Large).width(Width::Column96))
        .child(
            SplitButton::new(build, "build-mode", "After build", mode_entries(bench, mode))
                .tab_stop()
                .hide_menu(building),
        )
}

/// The Build split's menu: what happens once the build ends, the current choice ticked.
fn mode_entries(bench: &Entity<Workbench>, mode: BuildMode) -> Vec<MenuEntry> {
    let choices = BuildMode::ALL.into_iter().map(|m| {
        let bench = bench.clone();
        MenuEntry::item(m.after_build(), move |_, cx| bench.update(cx, |b, cx| b.set_mode(m, cx))).radio(m == mode)
    });
    std::iter::once(MenuEntry::Header("After build".into())).chain(choices).collect()
}

/// What the column builds: the project's name, and what its Link covers (a map's zone, a mod's ticked zones).
pub struct Target {
    pub compact: bool,
    pub name: String,
    pub actions: Option<MenuButton>,
    /// Offered only where Crucible is installed.
    pub compiler: Option<Choice>,
    pub linker: Choice,
    /// The modules its link includes, when any are installed.
    pub modules: Option<Choice>,
    pub link_scope: Vec<String>,
}

/// The two menus the column shows: their faces and entries ("Custom", "Dev · Offline").
pub struct ColumnMenus {
    pub preset: Choice,
    pub launch: Choice,
}

#[allow(clippy::too_many_arguments)]
pub fn column(
    bench: Entity<Workbench>,
    key: String,
    kind: ProjectKind,
    target: Target,
    steps: Steps,
    menus: ColumnMenus,
    faces: Faces,
    run_map: Option<bb_core::runmap::RunMapState>,
    controls: Vec<bb_modules::Control>,
) -> impl IntoElement {
    use bb_modules::Placement::*;
    let slot = |placement| {
        controls
            .iter()
            .filter(move |c| c.placement == Some(placement))
            .map(|control| module_control(&bench, &key, control))
    };
    let ColumnMenus { preset: (preset_label, preset_entries), launch: (launch_label, launch_entries) } = menus;
    // The project this column builds, as the batch column says how many it builds.
    let icon = crate::projects::icon(kind);
    let heading = hstack()
        .gap(Space::S1_5)
        .align(Align::Center)
        .child(Glyph::new(icon, None, if kind == ProjectKind::Map { "Map" } else { "Mod" }))
        .child(vstack().grow().child(text(Text::Mono, middle_trim(&target.name)).truncate().tooltip(target.name)))
        .children(target.actions);
    let mut body = vstack()
        .gap(if target.compact { Space::S1 } else { Space::S1_5 })
        .child(heading)
        .child(
            row().child(text(Text::Body, "Build preset").fg(Fg::Muted)).child(
                MenuButton::new("preset", short_option(&preset_label), preset_entries)
                    .accessible_name(preset_label)
                    .outlined()
                    .size(ControlSize::Compact),
            ),
        )
        .child(divider());
    if kind == ProjectKind::Map {
        body = body
            .child(
                row()
                    .child(Checkbox::new("step-compile", "Compile", steps.compile).on_toggle(on_step(
                        |s, v| s.compile = v,
                        &bench,
                        &key,
                    )))
                    .child(spacer())
                    .children(target.compiler.map(|c| tool_menu("compiler", "Compiler", c)))
                    .child(
                        Segmented::new(
                            "compile-mode",
                            "Compile mode",
                            vec!["Ents".into(), "Full".into()],
                            usize::from(steps.compile_full),
                        )
                        .compact()
                        .on_pick(on_step(|s, v| s.compile_full = v == 1, &bench, &key)),
                    ),
            )
            .children(slot(AfterCompile))
            .child(
                row()
                    .child(Checkbox::new("step-light", "Light", steps.light).on_toggle(on_step(
                        |s, v| s.light = v,
                        &bench,
                        &key,
                    )))
                    .child(
                        Segmented::new(
                            "light-quality",
                            "Light quality",
                            vec!["Low".into(), "Medium".into(), "High".into()],
                            steps.light_quality,
                        )
                        .compact()
                        .on_pick(on_step(|s, v| s.light_quality = v, &bench, &key)),
                    ),
            );
    }
    if kind == ProjectKind::Mod {
        body = body.children(slot(AfterCompile));
    }
    body = body.children(slot(AfterLight)).child(
        row()
            .child(Checkbox::new("step-link", "Link", steps.link).on_toggle(on_step(|s, v| s.link = v, &bench, &key)))
            .child(tool_menu("linker", "Linker", target.linker)),
    );
    if kind == ProjectKind::Mod {
        body = body.child(zone_summary(&target.link_scope));
    }
    // They go in with the link, so they have nothing to do without it.
    body = body.children(
        target
            .modules
            .filter(|_| steps.link)
            .map(|choice| labelled("Modules", tool_menu("modules", "Modules", choice))),
    );
    body = body.children(slot(AfterLink)).child(divider()).children(slot(BeforeRun)).child(
        row().child(run_after(&bench, &faces.after)).child(taken(
            MenuButton::new("launch-config", launch_label.clone(), launch_entries),
            &launch_label,
            &faces,
        )),
    );
    body = body.children(run_map.map(|state| run_map_row(&bench, &state, faces.launch_taken)));
    rail(body, &bench, faces)
}

/// What a step's control does: writes its choice to the project's settings.
fn on_step<V: 'static>(
    set: fn(&mut Steps, V),
    bench: &Entity<Workbench>,
    key: &str,
) -> impl Fn(V, &mut Window, &mut App) + 'static {
    let (bench, key) = (bench.clone(), key.to_string());
    move |value, _, cx| bench.update(cx, |b, cx| b.set_steps(&key, cx, |s| set(s, value)))
}

/// The map a mod runs in: a choice, so it looks like the menus above it.
fn run_map_row(bench: &Entity<Workbench>, state: &bb_core::runmap::RunMapState, taken: Option<&'static str>) -> Stack {
    let bench = bench.clone();
    let mut picker = Button::new("run-map", short_option(&state.title()))
        .size(ControlSize::Compact)
        .picker()
        .accessible_name(state.accessible_name())
        .tooltip(state.tooltip())
        .on_click(move |_, window, cx| bench.update(cx, |b, cx| b.open_run_map_picker(window, cx)));
    if state.is_missing() {
        picker = picker.icon(Icon::Warning);
    }
    if let Some(why) = taken {
        picker = picker.disabled(format!("{}. {why}", state.title())).show_reason();
    }
    labelled("Run map", picker)
}

/// The rail with nothing selected: what to do next, where the steps will appear.
pub fn empty_column(bench: Entity<Workbench>) -> Card {
    let find = Button::new("choose-project", "Find a project").tooltip("Find a project (Ctrl+P)").on_click(
        move |_, window, cx| {
            bench.update(cx, |b, cx| b.run_command(crate::commands::Command::ProjectPicker, window, cx));
        },
    );
    Card::new().width(Width::StepsColumn).child(
        vstack()
            .fill()
            .pad(Space::S3)
            .gap(Space::S2)
            .child(text(Text::BodyStrong, "No project selected"))
            .child(
                text(
                    Text::Body,
                    "Select a map or mod to choose its steps. Ctrl+click or tick several to build them together.",
                )
                .fg(Fg::Muted),
            )
            .child(hstack().child(find)),
    )
}

/// A choice of what runs after the build, off while a build that has one runs. Hovering then shows it in full.
fn taken(menu: MenuButton, choice: &str, faces: &Faces) -> MenuButton {
    let menu = menu.outlined().size(ControlSize::Compact);
    match faces.launch_taken {
        Some(why) => menu.disabled(format!("{choice}. {why}")),
        None => menu,
    }
}

/// A choice of program for a step. It holds for every project, which the menu's header says.
fn tool_menu(id: &'static str, what: &str, (face, entries): Choice) -> MenuButton {
    MenuButton::new(id, face.clone(), entries)
        .accessible_name(format!("{what}: {face}"))
        .outlined()
        .size(ControlSize::Compact)
}

fn labelled(label: &'static str, control: impl IntoElement) -> Stack {
    row().child(text(Text::Body, label).fg(Fg::Muted)).child(control)
}

fn module_control(bench: &Entity<Workbench>, key: &str, c: &bb_modules::Control) -> AnyElement {
    let (bench, key, module, setting) = (bench.clone(), key.to_owned(), c.module.clone(), c.setting.id.clone());
    let set = move |value: serde_json::Value, cx: &mut App| {
        bench.update(cx, |b, cx| b.set_module(&key, &module, &setting, value, cx));
    };
    let id = SharedString::from(format!("module-{}-{}", c.module, c.id));
    if let Some(checked) = c.value.as_bool() {
        return Checkbox::new(id, c.setting.label.clone(), checked)
            .on_toggle(move |v, _, cx| set(v.into(), cx))
            .into_any_element();
    }
    let items = c
        .setting
        .values
        .iter()
        .map(|v| {
            let (value, set) = (v.clone(), set.clone());
            MenuEntry::item(v.clone(), move |_, cx| set(value.clone().into(), cx)).radio(c.value == *v)
        })
        .collect();
    row()
        .child(text(Text::Body, c.setting.label.clone()))
        .child(MenuButton::new(id, c.value.as_str().unwrap_or_default().to_string(), items).outlined())
        .into_any_element()
}

fn zone_summary(scope: &[String]) -> impl IntoElement {
    let zones = scope.join(", ");
    if zones.is_empty() {
        text(Text::Caption, "0 zones ticked").intent(Intent::Caution)
    } else {
        text(Text::MonoSmall, zones.clone()).fg(Fg::Muted).truncate().tooltip(zones)
    }
}

// Keep the label beside its control in the fixed-width column.
fn short_option(name: &str) -> String {
    if name.chars().count() <= 18 {
        name.to_owned()
    } else {
        format!("{}…", name.chars().take(17).collect::<String>())
    }
}

fn row() -> Stack {
    hstack().justify(Justify::Between).align(Align::Center).gap(Space::S1_5).min_height(ControlSize::Compact)
}

fn run_after(bench: &Entity<Workbench>, face: &RunAfter) -> Checkbox {
    let bench = bench.clone();
    let checkbox = Checkbox::new("run-after", "Run after build", face.checked)
        .tooltip("Use the Build menu to change error handling.")
        .on_toggle(move |checked, _, cx| {
            let next = if checked { BuildMode::BuildAndRun } else { BuildMode::Build };
            bench.update(cx, |b, cx| b.set_mode(next, cx));
        });
    match face.locked {
        Some(why) => checkbox.disabled(why),
        None => checkbox,
    }
}

/// Keep the actions reachable regardless of the seam position or the batch size.
fn rail(body: Stack, bench: &Entity<Workbench>, faces: Faces) -> Card {
    // Why Build is off, in words beside it: a tooltip on a dead button is found too late.
    let note = match &faces.build {
        BuildFace::Building { .. } => None,
        BuildFace::Ready { blocked: Some(reason), .. } => Some(reason.clone()),
        BuildFace::Ready { note, .. } => (!note.is_empty()).then(|| (*note).to_string()),
    };
    Card::new().width(Width::StepsColumn).child(
        vstack()
            .fill()
            .pad_y(Space::S2)
            .gap(Space::S2)
            // The side padding is inside the scrolling part, so its bar has the card's edge to itself.
            .child(vstack().grow().scroll("build-options").scrollbar().child(body.pad_x(Space::S3)))
            .child(
                vstack()
                    .pad_x(Space::S3)
                    .gap(Space::S2)
                    .children(note.map(|n| text(Text::Caption, n).intent(Intent::Caution)))
                    .child(actions(bench, faces)),
            ),
    )
}

fn target_menu(
    bench: &Entity<Workbench>,
    groups: Vec<(&'static str, Vec<RunTarget>)>,
    current: Option<RunTarget>,
    faces: &Faces,
) -> MenuButton {
    let mut entries = Vec::new();
    for (i, (heading, targets)) in groups.into_iter().enumerate() {
        if i > 0 {
            entries.push(MenuEntry::Separator);
        }
        entries.push(MenuEntry::Header(heading.into()));
        for target in targets {
            let bench = bench.clone();
            let chosen = current.as_ref() == Some(&target);
            let label = target.label();
            entries.push(
                MenuEntry::item(label, move |_, cx| bench.update(cx, |b, cx| b.pick_run_target(target.clone(), cx)))
                    .radio(chosen),
            );
        }
    }
    let label = current.map_or_else(|| "Choose run target".to_string(), |t| t.label());
    let menu = MenuButton::new("run-target", short_option(&label), entries);
    taken(menu.accessible_name(format!("Run target: {label}")), &label, faces)
}

/// One selected project in the batch column.
pub struct BatchRow {
    pub name: String,
    pub what: String,
    /// Why this batch leaves it out.
    pub skipped: Option<&'static str>,
}

/// What the column shows for several selected projects.
pub struct Batch {
    pub rows: Vec<BatchRow>,
    pub targets: Vec<(&'static str, Vec<RunTarget>)>,
    pub current: Option<RunTarget>,
    pub compiler: Option<Choice>,
    pub linker: Choice,
}

pub fn batch_column(bench: Entity<Workbench>, batch: Batch, faces: Faces) -> impl IntoElement {
    let skipped = batch.rows.iter().filter(|r| r.skipped.is_some()).count();
    let mut heading = format!("{} selected", batch.rows.len());
    if skipped > 0 {
        heading.push_str(&format!(" · {skipped} skipped"));
    }
    let body = vstack()
        .gap(Space::S1_5)
        .child(
            text(Text::BodyStrong, heading).tooltip("Each builds with its own saved steps. Select one to change them."),
        )
        .child(divider())
        .children(batch.compiler.map(|c| labelled("Compiler", tool_menu("compiler", "Compiler", c))))
        .child(labelled("Linker", tool_menu("linker", "Linker", batch.linker)))
        .child(row().child(run_after(&bench, &faces.after)))
        .child(labelled("Run target", target_menu(&bench, batch.targets, batch.current, &faces)))
        .child(divider())
        .child(vstack().gap(Space::S1).children(batch.rows.into_iter().map(|r| {
            let what = match r.skipped {
                Some(why) => text(Text::Caption, why).intent(Intent::Caution),
                None => text(Text::Caption, r.what.clone()).fg(Fg::Muted).truncate().tooltip(r.what),
            };
            vstack().child(text(Text::Mono, middle_trim(&r.name)).truncate().tooltip(r.name)).child(what)
        })));
    rail(body, &bench, faces)
}
