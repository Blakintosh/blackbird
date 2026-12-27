//! The steps column: build preset, Compile / Light / Link, launch config, Run and the Build split button.

use bb_core::launch::RunTarget;
use bo3::project::ProjectKind;
use titanium::prelude::*;
use titanium::primitives::Stack;

use crate::workbench::{BuildMode, Steps, Workbench};

/// The Build button's face and why it can't start (empty when it can).
pub type BuildFace = (String, String);
/// Whether Run can start, and its tooltip.
pub type RunFace = (bool, String);

fn build_button(bench: &Entity<Workbench>, (label, blocked): BuildFace, mode: BuildMode) -> Button {
    let cancel = label == "Cancel";
    let bench = bench.clone();
    let face = if !cancel && mode == BuildMode::BuildAndRunIgnoringErrors && label == mode.label() {
        "Build & run".to_owned()
    } else {
        label.clone()
    };
    let mut button = Button::new("build", face)
        .accessible_name(label)
        .kind(if cancel { ButtonKind::Secondary } else { ButtonKind::Primary })
        .icon(if cancel { Icon::Close } else { Icon::Build })
        .size(ControlSize::Large)
        .full_width()
        .on_click(move |_, window, cx| {
            bench.update(cx, |b, cx| b.build(bb_core::build::mode::Trigger::Button(core(mode)), window, cx))
        });
    if !blocked.is_empty() && !cancel {
        button = button.disabled(blocked).show_reason();
    }
    button
}

fn run_button(bench: &Entity<Workbench>, (can_run, tooltip): RunFace) -> Button {
    let bench = bench.clone();
    let button = Button::new("run", "Run")
        .icon(Icon::Play)
        .size(ControlSize::Large)
        .tooltip(tooltip.clone())
        .on_click(move |_, _, cx| bench.update(cx, |b, cx| b.run_game(cx)));
    if can_run { button } else { button.disabled(tooltip) }
}

/// The Build split's menu: the three modes, the current one checked.
fn mode_entries(bench: &Entity<Workbench>, mode: BuildMode) -> Vec<MenuEntry> {
    [BuildMode::Build, BuildMode::BuildAndRun, BuildMode::BuildAndRunIgnoringErrors]
        .into_iter()
        .map(|m| {
            let bench = bench.clone();
            MenuEntry::item(Workbench::mode_label(m), move |_, cx| bench.update(cx, |b, cx| b.set_mode(m, cx)))
                .checked(m == mode)
        })
        .collect()
}

fn core(mode: BuildMode) -> bb_core::build::BuildMode {
    match mode {
        BuildMode::Build => bb_core::build::BuildMode::Build,
        BuildMode::BuildAndRun => bb_core::build::BuildMode::BuildAndRun,
        BuildMode::BuildAndRunIgnoringErrors => bb_core::build::BuildMode::BuildAndRunIgnoringErrors,
    }
}

/// What the column builds: the project's name, and what its Link covers (a map's zone, a mod's ticked zones).
pub struct Target {
    pub compact: bool,
    pub name: String,
    pub actions: Option<MenuButton>,
    pub linker: MenuButton,
    pub link_scope: Vec<String>,
}

/// The two menus the column shows: their faces and entries ("Custom", "Dev · Offline").
pub struct ColumnMenus {
    pub preset: (String, Vec<MenuEntry>),
    pub launch: (String, Vec<MenuEntry>),
}

#[allow(clippy::too_many_arguments)]
pub fn column(
    bench: Entity<Workbench>,
    key: String,
    kind: ProjectKind,
    target: Target,
    steps: Steps,
    mode: BuildMode,
    menus: ColumnMenus,
    build: BuildFace,
    run: RunFace,
    run_map: Option<bb_core::runmap::RunMapState>,
    controls: Vec<bb_modules::Control>,
) -> impl IntoElement {
    use bb_modules::Placement::*;
    let slot = |placement| controls.iter().filter(move |c| c.placement == Some(placement))
        .map(|control| module_control(&bench, &key, control));
    let ColumnMenus { preset: (preset_label, preset_entries), launch: (launch_label, launch_entries) } = menus;
    let set = |f: fn(&mut Steps, usize), bench: &Entity<Workbench>, key: &str| {
        let bench = bench.clone();
        let key = key.to_string();
        move |value: usize, _: &mut Window, cx: &mut App| {
            bench.update(cx, |b, cx| b.set_steps(&key, cx, |s| f(s, value)))
        }
    };
    let check = |f: fn(&mut Steps, bool), bench: &Entity<Workbench>, key: &str| {
        let bench = bench.clone();
        let key = key.to_string();
        move |value: bool, _: &mut Window, cx: &mut App| {
            bench.update(cx, |b, cx| b.set_steps(&key, cx, |s| f(s, value)))
        }
    };
    // The project this column builds, as the batch column says how many it builds.
    let icon = if kind == ProjectKind::Map { Icon::MapGrid } else { Icon::Layers };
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
                    .child(Checkbox::new("step-compile", "Compile", steps.compile).on_toggle(check(
                        |s, v| s.compile = v,
                        &bench,
                        &key,
                    )))
                    .child(
                        Segmented::new(
                            "compile-mode",
                            "Compile mode",
                            vec!["Ents".into(), "Full".into()],
                            usize::from(steps.compile_full),
                        )
                        .compact()
                        .on_pick(set(|s, v| s.compile_full = v == 1, &bench, &key)),
                    ),
            )
            .children(slot(AfterCompile))
            .child(
                row()
                    .child(Checkbox::new("step-light", "Light", steps.light).on_toggle(check(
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
                        .on_pick(set(|s, v| s.light_quality = v, &bench, &key)),
                    ),
            );
    }
    if kind == ProjectKind::Mod { body = body.children(slot(AfterCompile)); }
    body = body.children(slot(AfterLight)).child(
        row()
            .child(Checkbox::new("step-link", "Link", steps.link).on_toggle(check(|s, v| s.link = v, &bench, &key)))
            .child(target.linker),
    );
    if kind == ProjectKind::Mod {
        body = body.child(zone_summary(&target.link_scope));
    }
    body =
        body.children(slot(AfterLink)).child(divider()).children(slot(BeforeRun)).child(row().child(run_after(&bench, mode)).child(
            MenuButton::new("launch-config", launch_label, launch_entries).outlined().size(ControlSize::Compact),
        ));
    if let Some(state) = run_map {
        let bench = bench.clone();
        let mut picker = Button::new("run-map", short_option(state.face()))
            .size(ControlSize::Compact)
            .tooltip(state.tooltip())
            .on_click(move |_, window, cx| bench.update(cx, |b, cx| b.open_run_map_picker(window, cx)));
        if state.is_missing() {
            picker = picker.icon(Icon::Warning);
        }
        body = body.child(row().child(text(Text::Body, "Run map").fg(Fg::Muted)).child(picker));
    }
    rail(body, &bench, mode, build, run)
}

fn module_control(bench: &Entity<Workbench>, key: &str, c: &bb_modules::Control) -> AnyElement {
    let (bench, key, module, setting) = (bench.clone(), key.to_owned(), c.module.clone(), c.setting.id.clone());
    let set = move |value: serde_json::Value, cx: &mut App| {
        bench.update(cx, |b, cx| {
            b.settings.update(cx, |s, cx| s.update_project(&key, cx, |ps| {
                ps.module_settings.entry(module.clone()).or_default().insert(setting.clone(), value);
            }));
            cx.notify();
        });
    };
    let id = SharedString::from(format!("module-{}-{}", c.module, c.id));
    if let Some(checked) = c.value.as_bool() {
        return Checkbox::new(id, c.setting.label.clone(), checked)
            .on_toggle(move |v, _, cx| set(v.into(), cx)).into_any_element();
    }
    let items = c.setting.values.iter().map(|v| {
        let (value, set) = (v.clone(), set.clone());
        MenuEntry::item(v.clone(), move |_, cx| set(value.clone().into(), cx)).checked(c.value == *v)
    }).collect();
    row().child(text(Text::Body, c.setting.label.clone()))
        .child(MenuButton::new(id, c.value.as_str().unwrap_or_default().to_string(), items).outlined())
        .into_any_element()
}

fn zone_summary(scope: &[String]) -> impl IntoElement {
    let zones = scope.join(", ");
    if zones.is_empty() {
        text(Text::Caption, "Tick a zone in the tree to link.").intent(Intent::Caution)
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

fn run_after(bench: &Entity<Workbench>, mode: BuildMode) -> Checkbox {
    let bench = bench.clone();
    Checkbox::new("run-after", "Run after build", mode != BuildMode::Build)
        .tooltip("Use the Build menu to change error handling.")
        .on_toggle(move |checked, _, cx| {
            let next = if checked { BuildMode::BuildAndRun } else { BuildMode::Build };
            bench.update(cx, |b, cx| b.set_mode(next, cx));
        })
}

/// Keep the actions reachable regardless of the seam position or the batch size.
fn rail(body: Stack, bench: &Entity<Workbench>, mode: BuildMode, build: BuildFace, run: RunFace) -> Card {
    let busy = build.0 == "Cancel";
    let actions = hstack()
        .align(Align::Center)
        .gap(Space::S1_5)
        .min_height(ControlSize::Large)
        .children((!busy).then(|| run_button(bench, run)))
        .child(
            SplitButton::new(build_button(bench, build, mode), "build-mode", "Build mode", mode_entries(bench, mode))
                .hide_menu(busy),
        );
    Card::new().width(Width::StepsColumn).child(
        vstack()
            .fill()
            .pad_x(Space::S3)
            .pad_y(Space::S2)
            .gap(Space::S2)
            .child(vstack().grow().scroll("build-options").child(body))
            .children(
                (mode == BuildMode::BuildAndRunIgnoringErrors && !busy)
                    .then(|| text(Text::Caption, "Run even if the build reports errors").intent(Intent::Caution)),
            )
            .child(actions),
    )
}

fn target_menu(
    bench: &Entity<Workbench>,
    groups: Vec<(&'static str, Vec<RunTarget>)>,
    current: Option<RunTarget>,
) -> MenuButton {
    let mut entries = Vec::new();
    for (i, (heading, targets)) in groups.into_iter().enumerate() {
        if i > 0 {
            entries.push(MenuEntry::Separator);
        }
        entries.push(MenuEntry::Header(heading.into()));
        for target in targets {
            let bench = bench.clone();
            let checked = current.as_ref() == Some(&target);
            let label = target.label();
            entries.push(
                MenuEntry::item(label, move |_, cx| bench.update(cx, |b, cx| b.pick_run_target(target.clone(), cx)))
                    .checked(checked),
            );
        }
    }
    let label = current.map_or_else(|| "Choose run target".to_string(), |t| t.label());
    MenuButton::new("run-target", middle_trim(&label), entries)
        .accessible_name(format!("Run target: {label}"))
        .outlined()
        .size(ControlSize::Compact)
}

#[allow(clippy::too_many_arguments)]
pub fn batch_column(
    bench: Entity<Workbench>,
    count: usize,
    summaries: Vec<(String, String)>,
    mode: BuildMode,
    build: BuildFace,
    run: RunFace,
    targets: Vec<(&'static str, Vec<RunTarget>)>,
    current: Option<RunTarget>,
) -> impl IntoElement {
    let body = vstack()
        .gap(Space::S1_5)
        .child(text(Text::BodyStrong, format!("{count} projects selected")))
        .child(text(Text::Caption, "Select one project to edit its saved steps.").fg(Fg::Muted))
        .child(divider())
        .child(row().child(run_after(&bench, mode)))
        .child(text(Text::Caption, "Run target").fg(Fg::Muted))
        .child(target_menu(&bench, targets, current))
        .child(divider())
        .child(vstack().gap(Space::S2).children(summaries.into_iter().map(|(name, what)| {
            vstack()
                .gap(Space::S0_5)
                .child(text(Text::Mono, middle_trim(&name)).truncate().tooltip(name))
                .child(text(Text::Caption, what).fg(Fg::Muted))
        })));
    rail(body, &bench, mode, build, run)
}
