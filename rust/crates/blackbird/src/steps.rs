//! The steps column: build preset, Compile / Light / Link, launch config, Run and the Build split button.

use bb_core::launch::RunTarget;
use bo3::project::ProjectKind;
use titanium::prelude::*;

use crate::projects::Projects;
use crate::workbench::{BuildMode, Steps, Workbench};

/// The Build button's face and why it can't start (empty when it can).
pub type BuildFace = (String, String);
/// Whether Run can start, and its tooltip.
pub type RunFace = (bool, String);

fn build_button(bench: &Entity<Workbench>, (label, blocked): BuildFace, mode: BuildMode) -> Button {
    let cancel = label == "Cancel";
    let bench = bench.clone();
    let mut button = Button::new("build", label)
        .kind(if cancel { ButtonKind::Secondary } else { ButtonKind::Primary })
        .icon(if cancel { Icon::Close } else { Icon::Build })
        .size(ControlSize::Large)
        .full_width()
        .on_click(move |_, window, cx| {
            bench.update(cx, |b, cx| b.build(bb_core::build::mode::Trigger::Button(core(mode)), window, cx))
        });
    if !blocked.is_empty() && !cancel {
        button = button.disabled(blocked);
    }
    button
}

fn run_button(bench: &Entity<Workbench>, (can_run, tooltip): RunFace, size: ControlSize) -> Button {
    let bench = bench.clone();
    let button = Button::new("run", "Run").icon(Icon::Play).size(size).on_click(move |_, _, cx| bench.update(cx, |b, cx| b.run_game(cx)));
    if can_run { button } else { button.disabled(tooltip) }
}

/// The Build split's menu: the three modes, the current one checked.
fn mode_entries(bench: &Entity<Workbench>, mode: BuildMode) -> Vec<MenuEntry> {
    [BuildMode::Build, BuildMode::BuildAndRun, BuildMode::BuildAndRunIgnoringErrors]
        .into_iter()
        .map(|m| {
            let bench = bench.clone();
            MenuEntry::item(Workbench::mode_label(m), move |_, cx| bench.update(cx, |b, cx| b.set_mode(m, cx))).checked(m == mode)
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
    steps: Steps,
    mode: BuildMode,
    menus: ColumnMenus,
    build: BuildFace,
    run: RunFace,
    run_map: Option<bb_core::runmap::RunMapState>,
) -> impl IntoElement {
    let ColumnMenus { preset: (preset_label, preset_entries), launch: (launch_label, launch_entries) } = menus;
    let set = |f: fn(&mut Steps, usize), bench: &Entity<Workbench>, key: &str| {
        let bench = bench.clone();
        let key = key.to_string();
        move |value: usize, _: &mut Window, cx: &mut App| bench.update(cx, |b, cx| b.set_steps(&key, cx, |s| f(s, value)))
    };
    let check = |f: fn(&mut Steps, bool), bench: &Entity<Workbench>, key: &str| {
        let bench = bench.clone();
        let key = key.to_string();
        move |value: bool, _: &mut Window, cx: &mut App| bench.update(cx, |b, cx| b.set_steps(&key, cx, |s| f(s, value)))
    };
    let mut body = vstack().gap(Space::S2_5).pad(Space::S3).fill().child(
        hstack()
            .justify(Justify::Between)
            .align(Align::Center)
            .child(text(Text::Body, "Build preset").fg(Fg::Muted))
            .child(MenuButton::new("preset", preset_label, preset_entries)),
    );
    if kind == ProjectKind::Map {
        body = body
            .child(
                hstack()
                    .justify(Justify::Between)
                    .align(Align::Center)
                    .child(Checkbox::new("step-compile", "Compile", steps.compile).on_toggle(check(|s, v| s.compile = v, &bench, &key)))
                    .child(
                        Segmented::new("compile-mode", "Compile mode", vec!["Ents".into(), "Full".into()], usize::from(steps.compile_full))
                            .compact()
                            .on_pick(set(|s, v| s.compile_full = v == 1, &bench, &key)),
                    ),
            )
            .child(
                hstack()
                    .justify(Justify::Between)
                    .align(Align::Center)
                    .child(Checkbox::new("step-light", "Light", steps.light).on_toggle(check(|s, v| s.light = v, &bench, &key)))
                    .child(
                        Segmented::new("light-quality", "Light quality", vec!["Low".into(), "Medium".into(), "High".into()], steps.light_quality)
                            .compact()
                            .on_pick(set(|s, v| s.light_quality = v, &bench, &key)),
                    ),
            );
    }
    body = body.child(Checkbox::new("step-link", "Link", steps.link).on_toggle(check(|s, v| s.link = v, &bench, &key)));
    let modes = mode_entries(&bench, mode);
    body.child(spacer())
        .child(
            hstack()
                .justify(Justify::Between)
                .align(Align::Center)
                .child(text(Text::Body, "Launch config").fg(Fg::Muted))
                .child(MenuButton::new("launch-config", launch_label, launch_entries)),
        )
        .child(
            hstack()
                .gap(Space::S2)
                .align(Align::Center)
                .child(run_button(&bench, run, ControlSize::Default))
                // A mod's map half: the map it runs into, and the picker (BB-RUNMAP-01/06).
                .children(run_map.map(|state| {
                    let bench = bench.clone();
                    let mut half = Button::new("run-map", state.face().to_string())
                        .tooltip(state.tooltip())
                        .on_click(move |_, window, cx| bench.update(cx, |b, cx| b.open_run_map_picker(window, cx)));
                    if state.is_missing() {
                        half = half.icon(Icon::Warning);
                    }
                    half
                })),
        )
        .child(SplitButton::new(
            build_button(&bench, build, mode),
            "build-mode",
            "Build mode",
            modes,
        ))
        .into_column()
}

/// More than one project selected: a read-only summary of what each will build (BB-BATCH-02).
/// Run with its target menu, for a selection that offers more than one way to run (BB-GAME-08).
fn run_split(bench: &Entity<Workbench>, run: RunFace, groups: Vec<(&'static str, Vec<RunTarget>)>, current: Option<RunTarget>) -> SplitButton {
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
            entries.push(MenuEntry::item(label, move |_, cx| bench.update(cx, |b, cx| b.pick_run_target(target.clone(), cx))).checked(checked));
        }
    }
    SplitButton::new(run_button(bench, run, ControlSize::Large), "run-target", "Run target", entries)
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
    let modes = mode_entries(&bench, mode);
    vstack()
        .gap(Space::S2_5)
        .pad(Space::S3)
        .fill()
        .child(text(Text::BodyStrong, format!("{count} projects selected")))
        .child(
            panel(Surface::Sunken)
                .border(Border::Default)
                .radius(Radius::Md)
                .pad(Space::S2_5)
                .gap(Space::S2)
                // What each will build, from its own saved steps (BB-BATCH-02).
                .children(summaries.into_iter().map(|(name, what)| {
                    vstack().gap(Space::S0_5).child(text(Text::Mono, name)).child(text(Text::Caption, what).fg(Fg::Subtle))
                })),
        )
        .child(text(Text::Caption, "Each project builds with its own saved steps. Select one project to change them.").fg(Fg::Subtle))
        .child(spacer())
        .child(hstack().child(run_split(&bench, run, targets, current)))
        // All three modes stay available for a batch (BB-BATCH-03).
        .child(SplitButton::new(build_button(&bench, build, mode), "build-mode", "Build mode", modes))
        .into_column()
}

trait IntoColumn {
    fn into_column(self) -> Card;
}

impl IntoColumn for titanium::primitives::Stack {
    fn into_column(self) -> Card {
        Card::new().width(Width::StepsColumn).child(self)
    }
}
