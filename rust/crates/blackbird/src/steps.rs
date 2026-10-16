//! The steps column: build preset, Compile / Light / Link, launch config, Run and the Build split button.

use bo3::project::ProjectKind;
use titanium::prelude::*;

use crate::projects::Projects;
use crate::workbench::{BuildMode, Steps, Workbench};

/// The two menus the column shows: their faces and entries ("Custom", "Dev · Offline").
pub struct ColumnMenus {
    pub preset: (String, Vec<MenuEntry>),
    pub launch: (String, Vec<MenuEntry>),
}

pub fn column(
    bench: Entity<Workbench>,
    key: String,
    kind: ProjectKind,
    steps: Steps,
    mode: BuildMode,
    menus: ColumnMenus,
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
    let modes = [BuildMode::Build, BuildMode::BuildAndRun, BuildMode::BuildAndRunIgnoringErrors]
        .into_iter()
        .map(|m| {
            let bench = bench.clone();
            MenuEntry::item(Workbench::mode_label(m), move |_, cx| bench.update(cx, |b, cx| b.set_mode(m, cx))).checked(m == mode)
        })
        .collect();
    body.child(spacer())
        .child(
            hstack()
                .gap(Space::S2)
                .align(Align::Center)
                .child(Button::new("run", "Run").icon(Icon::Play))
                .child(spacer())
                .child(MenuButton::new("launch-config", launch_label, launch_entries)),
        )
        .child(SplitButton::new(
            Button::new("build", Workbench::mode_label(mode))
                .kind(ButtonKind::Primary)
                .icon(Icon::Build)
                .size(ControlSize::Large)
                .full_width(),
            "build-mode",
            "Build mode",
            modes,
        ))
        .into_column()
}

/// More than one project selected: a read-only summary of what each will build (BB-BATCH-02).
pub fn batch_column(projects: &Entity<Projects>, count: usize, cx: &App) -> impl IntoElement {
    let names: Vec<String> = projects.read(cx).selected_projects().iter().map(|p| p.name.clone()).collect();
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
                .children(names.into_iter().map(|n| text(Text::Mono, n))),
        )
        .child(text(Text::Caption, "Each project builds with its own saved steps. Select one project to change them.").fg(Fg::Subtle))
        .child(spacer())
        .child(
            hstack()
                .gap(Space::S2)
                .child(Button::new("run", "Run").icon(Icon::Play).size(ControlSize::Large))
                .child(Button::new("build", format!("Build {count} projects")).kind(ButtonKind::Primary).icon(Icon::Build).size(ControlSize::Large)),
        )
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
