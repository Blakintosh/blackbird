//! Build presets (BB-BUILD-16): the "Build preset" menu in the steps column. Named step sets, plus "All steps" and
//! "Custom" on the button's face, apply to the project's steps; "Save steps as build preset…" names what's ticked.
//! The rules are `bb_core::build::preset`'s; this module maps settings to them and draws the menu and prompt.

use bb_core::build::preset::{self, BuildPreset as CorePreset};
use bb_core::build::steps::{CompileMode, LightQuality, MapSteps, ProjectSteps, Zone};
use bb_settings::{BuildPreset, ProjectSettings};
use bo3::project::{Project, ProjectKind};
use titanium::prelude::*;

use crate::workbench::Workbench;
use titanium::message::{Choice, Message};

/// What the project builds now, from its saved steps (a mod with no saved zones links all of them).
pub fn steps_of(project: &Project, ps: &ProjectSettings) -> ProjectSteps {
    match project.kind {
        ProjectKind::Map => ProjectSteps::Map {
            name: project.name.clone(),
            steps: MapSteps {
                compile: ps.is_compile_checked,
                compile_mode: CompileMode::from_index(ps.compile_mode.index()),
                light: ps.is_light_checked,
                light_quality: LightQuality::from_index(ps.light_quality.index()),
                link: ps.is_link_checked,
            },
        },
        ProjectKind::Mod => ProjectSteps::Mod {
            name: project.name.clone(),
            link: ps.is_link_checked,
            zones: project
                .zones
                .iter()
                .map(|z| Zone {
                    mod_name: project.name.clone(),
                    name: z.name.clone(),
                    checked: ps.checked_zones.as_ref().is_none_or(|saved| saved.iter().any(|n| n == &z.name)),
                })
                .collect(),
        },
    }
}

/// Writes steps back into the project's settings.
pub fn store(ps: &mut ProjectSettings, steps: &ProjectSteps) {
    match steps {
        ProjectSteps::Map { steps, .. } => {
            ps.is_compile_checked = steps.compile;
            ps.compile_mode = bb_settings::CompileMode::from_index(steps.compile_mode.index());
            ps.is_light_checked = steps.light;
            ps.light_quality = bb_settings::LightQuality::from_index(steps.light_quality.index());
            ps.is_link_checked = steps.link;
        }
        ProjectSteps::Mod { link, zones, .. } => {
            ps.is_link_checked = *link;
            ps.checked_zones = Some(zones.iter().filter(|z| z.checked).map(|z| z.name.clone()).collect());
        }
    }
}

fn to_core(p: &BuildPreset) -> CorePreset {
    CorePreset {
        name: p.name.clone(),
        is_compile_checked: p.is_compile_checked,
        compile_mode_index: p.compile_mode.index(),
        is_light_checked: p.is_light_checked,
        light_quality_index: p.light_quality.index(),
        is_link_checked: p.is_link_checked,
        checked_zones: p.checked_zones.clone(),
    }
}

fn from_core(p: &CorePreset) -> BuildPreset {
    BuildPreset {
        name: p.name.clone(),
        is_compile_checked: p.is_compile_checked,
        compile_mode: bb_settings::CompileMode::from_index(p.compile_mode_index),
        is_light_checked: p.is_light_checked,
        light_quality: bb_settings::LightQuality::from_index(p.light_quality_index),
        is_link_checked: p.is_link_checked,
        checked_zones: p.checked_zones.clone(),
        module_settings: Default::default(),
        extra: Default::default(),
    }
}

pub fn presets_of(ps: &ProjectSettings) -> Vec<CorePreset> {
    ps.build_presets.iter().map(to_core).collect()
}

fn matching_candidates(ps: &ProjectSettings) -> Vec<CorePreset> {
    ps.build_presets
        .iter()
        .filter(|p| {
            p.module_settings.iter().all(|(id, values)| {
                values.iter().all(|(key, value)| {
                    // Never set is off.
                    ps.module_settings
                        .get(id)
                        .and_then(|m| m.get(key))
                        .map_or(*value == false, |current| current == value)
                })
            })
        })
        .map(to_core)
        .collect()
}

/// The preset button's face: a matching preset's name, "All steps", or "Custom".
pub fn label(project: &Project, ps: &ProjectSettings) -> String {
    preset::label(&matching_candidates(ps), &steps_of(project, ps))
}

impl Workbench {
    fn edit_steps(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut ProjectSettings, &ProjectSteps) -> ProjectSteps,
    ) {
        let Some(project) = self.projects.read(cx).active().cloned() else { return };
        let key = project.key().to_string();
        self.settings.update(cx, |s, cx| {
            s.update_project(&key, cx, |ps| {
                let steps = steps_of(&project, ps);
                let next = f(ps, &steps);
                store(ps, &next);
            })
        });
        // The tree shows a mod's zones as checkboxes; redraw it with the new ticks.
        self.projects.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    /// "All steps": every step and zone ticked; modes and quality unchanged.
    pub(crate) fn select_all_build_steps(&mut self, cx: &mut Context<Self>) {
        self.edit_steps(cx, |_, steps| {
            let mut next = steps.clone();
            next.enable_all();
            next
        });
    }

    pub(crate) fn apply_build_preset(&mut self, name: &str, cx: &mut Context<Self>) {
        let name = name.to_string();
        self.edit_steps(cx, move |ps, steps| {
            let Some(preset) = ps.build_presets.iter().find(|p| p.name.eq_ignore_ascii_case(&name)).cloned() else {
                return steps.clone();
            };
            let next = to_core(&preset).apply(steps);
            for (id, values) in preset.module_settings {
                ps.module_settings.entry(id).or_default().extend(values);
            }
            next
        });
    }

    fn save_build_preset(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(project) = self.projects.read(cx).active().cloned() else { return };
        let key = project.key().to_string();
        let name = name.trim().to_string();
        let saved = name.clone();
        let catalogue = self.launch_env.as_ref().map(|env| env.modules.clone()).unwrap_or_default();
        self.settings.update(cx, |s, cx| {
            s.update_project(&key, cx, |ps| {
                let next = preset::save(&presets_of(ps), &saved, &steps_of(&project, ps));
                // The project takes the defaults the preset records, so it matches what was just saved.
                let values = catalogue.preset(&ps.module_settings);
                for (id, values) in &values {
                    ps.module_settings.entry(id.clone()).or_default().extend(values.clone());
                }
                ps.build_presets = next
                    .iter()
                    .map(|p| {
                        if p.name.eq_ignore_ascii_case(&saved) {
                            // Saving over one keeps what this Blackbird or this PC doesn't know about.
                            let old =
                                ps.build_presets.iter().find(|old| old.name.eq_ignore_ascii_case(&saved)).cloned();
                            let (modules, extra) = old.map(|o| (o.module_settings, o.extra)).unwrap_or_default();
                            let mut new = from_core(p);
                            new.module_settings = modules;
                            new.module_settings.extend(values.clone());
                            new.extra = extra;
                            new
                        } else {
                            ps.build_presets
                                .iter()
                                .find(|old| old.name == p.name)
                                .cloned()
                                .unwrap_or_else(|| from_core(p))
                        }
                    })
                    .collect();
            })
        });
        self.status = Some(format!("Saved build preset “{name}”.").into());
        cx.notify();
    }

    fn delete_build_preset(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(key) = self.projects.read(cx).active().map(|p| p.key().to_string()) else { return };
        let name = name.to_string();
        self.settings.update(cx, |s, cx| s.update_project(&key, cx, |ps| ps.build_presets.retain(|p| p.name != name)));
        cx.notify();
    }

    /// "Save steps as build preset…": a name prompt, suggesting the matching preset's name.
    pub(crate) fn prompt_save_build_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.projects.read(cx).active().cloned() else { return };
        let ps = self.settings.read(cx).snapshot.project_or_default(&project.key().to_string());
        let suggested = preset::matching(&matching_candidates(&ps), &steps_of(&project, &ps))
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let bench = cx.entity();
        window.defer(cx, move |window, cx| open_save_prompt(bench, suggested, window, cx));
    }
}

/// The Save build preset prompt. The name's problem shows under the field once Save was tried or the name is too
/// long, and Save stays blocked with it as the reason.
fn open_save_prompt(bench: Entity<Workbench>, suggested: String, window: &mut Window, cx: &mut App) {
    let input = cx.new(|cx| text_input("", window, cx).default_value(suggested));
    let tried = cx.new(|_| false);
    let focus = input.clone();
    window.defer(cx, move |window, cx| {
        focus.update(cx, |i, cx| {
            i.focus(window, cx);
            i.select_all(window, cx);
        })
    });
    titanium::overlay::open_dialog(window, cx, move |_, cx| {
        let name = input.read(cx).value().trim().to_string();
        let problem = preset::validate_name(&name);
        let shown = problem.filter(|_| *tried.read(cx) || name.chars().count() > preset::MAX_NAME_LENGTH);
        let (bench, tried) = (bench.clone(), tried.clone());
        DialogSpec::new(
            "Save build preset",
            Field::new("Name", TextField::new(&input)).error(shown),
            Verb::new("Save"),
            move |window, cx| match problem {
                Some(_) => tried.update(cx, |t, cx| {
                    *t = true;
                    cx.notify();
                }),
                None => {
                    titanium::overlay::close_dialog(window, cx);
                    let name = name.clone();
                    bench.update(cx, |b, cx| b.save_build_preset(&name, cx));
                }
            },
        )
        .subtitle("Saves which steps are ticked now. A preset with the same name is replaced.")
    });
}

/// The preset button's menu: each saved preset (the matching one checked), "All steps", "Save steps as build
/// preset…", and "Delete preset ▸" when there are presets.
pub fn menu(bench: &Entity<Workbench>, project: &Project, ps: &ProjectSettings) -> Vec<MenuEntry> {
    let presets = presets_of(ps);
    let steps = steps_of(project, ps);
    let matching = preset::matching(&matching_candidates(ps), &steps).map(|p| p.name.clone());
    let mut entries: Vec<MenuEntry> = presets
        .iter()
        .map(|p| {
            let bench = bench.clone();
            let name = p.name.clone();
            MenuEntry::item(p.name.clone(), move |_, cx| bench.update(cx, |b, cx| b.apply_build_preset(&name, cx)))
                .detail(p.summary())
                .checked(matching.as_deref() == Some(p.name.as_str()))
        })
        .collect();
    if !entries.is_empty() {
        entries.push(MenuEntry::Separator);
    }
    let all = {
        let bench = bench.clone();
        MenuEntry::item(preset::ALL_STEPS_NAME, move |_, cx| bench.update(cx, |b, cx| b.select_all_build_steps(cx)))
            .checked(matching.is_none() && steps.all_selected())
    };
    let save = {
        let bench = bench.clone();
        MenuEntry::item("Save steps as build preset…", move |window, cx| {
            bench.update(cx, |b, cx| b.prompt_save_build_preset(window, cx))
        })
    };
    entries.extend([all, MenuEntry::Separator, save]);
    if !presets.is_empty() {
        let delete = presets
            .iter()
            .map(|p| {
                let bench = bench.clone();
                let name = p.name.clone();
                MenuEntry::item(format!("{}…", p.name), move |window, cx| {
                    confirm_delete(bench.clone(), name.clone(), window, cx)
                })
            })
            .collect();
        entries.push(MenuEntry::submenu("Delete preset", delete));
    }
    entries
}

fn confirm_delete(bench: Entity<Workbench>, name: String, window: &mut Window, cx: &mut App) {
    Message::new(
        format!("Delete the build preset '{name}'?"),
        "Your build steps stay as they are. The preset can't be restored.",
    )
    .confirm("Delete")
    .destructive()
    .open(window, cx, move |choice, _, cx| {
        if choice == Choice::Primary {
            bench.update(cx, |b, cx| b.delete_build_preset(&name, cx));
        }
    });
}

/// The palette's "Build preset: <name>" entries: (id, title, detail, keywords).
pub fn palette_entries(ps: &ProjectSettings) -> Vec<(String, String, String, String)> {
    presets_of(ps)
        .iter()
        .map(|p| {
            (
                format!("preset:{}", p.name),
                format!("Build preset: {}", p.name),
                p.summary(),
                format!("build preset apply steps {}", p.name),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn map() -> Project {
        Project { kind: ProjectKind::Map, name: "zm_test".into(), path: PathBuf::from("x"), zones: Vec::new() }
    }

    #[test]
    fn bb_build_16_presets_round_trip_through_settings() {
        let mut ps = ProjectSettings {
            is_compile_checked: true,
            is_light_checked: true,
            is_link_checked: true,
            ..Default::default()
        };
        assert_eq!(label(&map(), &ps), "All steps");
        ps.is_light_checked = false;
        assert_eq!(label(&map(), &ps), "Custom");
        ps.build_presets = preset::save(&[], "Quick", &steps_of(&map(), &ps)).iter().map(from_core).collect();
        assert_eq!(label(&map(), &ps), "Quick");
        assert_eq!(palette_entries(&ps)[0].1, "Build preset: Quick");
        assert_eq!(palette_entries(&ps)[0].2, "Compile · Link");
        let mut all = steps_of(&map(), &ps);
        all.enable_all();
        store(&mut ps, &all);
        assert_eq!(label(&map(), &ps), "All steps");
        let quick = presets_of(&ps)[0].apply(&steps_of(&map(), &ps));
        store(&mut ps, &quick);
        assert!(!ps.is_light_checked && ps.is_compile_checked && ps.is_link_checked);
    }
}
