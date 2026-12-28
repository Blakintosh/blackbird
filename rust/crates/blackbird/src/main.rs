//! Blackbird (modlauncher.exe): the BO3 Mod Tools launcher. See docs/rust/plan.md and architecture.md.

mod analysis;
mod appearance;
mod boot;
mod build_session;
mod builds;
mod chrome;
mod commands;
mod components_dialog;
mod dispatch;
mod dvars_dialog;
mod empty_states;
mod export2rust;
mod first_run;
mod game_run;
mod guard;
mod handoff;
mod keys;
mod launch_config;
mod log_actions;
mod log_model;
mod menus;
mod modules_dialog;
mod packages_dialog;
mod palette;
mod palette_score;
mod presets;
mod project_filter;
mod project_ops;
mod projects;
mod publish;
mod run_map;
mod settings_model;
mod setup_doctor;
mod steps;
mod tool_prompts;
mod tool_windows;
mod tools;
mod updates;
mod updates_view;
mod workbench;
mod workbench_tools;
mod workshop;

// Only the Chase host spawns here (its simulated background failure).
#[cfg(feature = "chase")]
use crate::guard::GuardedSpawn as _;
use titanium::prelude::*;

fn main() {
    // Before anything loads a DLL, then finish an update, then make sure this is the only Blackbird.
    let Some(_instance) = boot::start() else { return };
    titanium::app::application().run(|cx: &mut App| {
        let settings = settings_model::SettingsModel::load();
        let theme = appearance::theme_id(&settings.snapshot.theme, titanium::theme::system_is_dark(cx));
        titanium::init(theme, cx);
        titanium::app::set_app_mark(
            include_bytes!("../../../../Blackbird/Assets/blackbird_48.png"),
            include_bytes!("../../../../Blackbird/Assets/blackbird_128.png"),
            cx,
        );
        keys::bind(cx);
        // Mica only where Windows grants it; otherwise the solid theme colour (BB-BOOT-06).
        // `BLACKBIRD_MICA=0` keeps the solid colour (comparisons, screenshots).
        let mica = std::env::var("BLACKBIRD_MICA").map_or(true, |v| v != "0") && bb_services::display::mica_available();
        Theme::set_backdrop(mica, cx);
        let s = &settings.snapshot;
        let saved = WindowPlacement {
            width: s.window_width,
            height: s.window_height,
            x: s.window_x,
            y: s.window_y,
            maximized: s.window_maximized,
        };
        // GPUI opens the window asynchronously; dropping the task would cancel it.
        let opening = titanium::app::open_window(window_options(mica, Some(saved), cx), cx, move |window, cx| {
            cx.new(|cx| workbench::Workbench::new(settings, window, cx))
        });
        // Closing the window ends the app, which runs the quit hooks (settings flushed, update installed on close).
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        // The Chase probe attaches once the window is open.
        #[cfg(feature = "chase")]
        cx.spawn(async move |cx| {
            let Ok((window, bench)) = opening.await else { return };
            cx.update(move |cx| {
                let host = chase::probe::Host {
                    set: Box::new(move |key, value, window, cx| match key {
                        // `chase set open first-run|setup-doctor`: dialogs the real install can't reach on its own.
                        "open" => {
                            let command = match value {
                                "first-run" => None,
                                "setup-doctor" => Some(commands::Command::SetupDoctor),
                                _ => return Err(format!("can't open {value}; try first-run or setup-doctor")),
                            };
                            bench.update(cx, |b, cx| match command {
                                Some(command) => b.run_command(command, window, cx),
                                None => b.open_first_run(window, cx),
                            });
                            Ok(format!("opened {value}"))
                        }
                        // `chase set stats switch`: saved-log switch times since the last ask (p50, p95, max).
                        // `chase set fail background`: an action's background work stops unexpectedly (BB-BOOT-04 check).
                        "fail" if value == "background" => {
                            #[allow(clippy::panic)] // allow: the debug-only check of what an unexpected failure does
                            cx.guarded_spawn(async { panic!("chase: simulated failure in background work") }).detach();
                            Ok("failed a background task".into())
                        }
                        "stats" if value == "renders" => {
                            let renders = bench.update(cx, |b, _| std::mem::take(&mut b.renders));
                            Ok(format!("{renders} workbench renders; focus: {:?}", window.focused(cx).is_some()))
                        }
                        "stats" => {
                            let times =
                                bench.update(cx, |b, cx| b.log.update(cx, |l, _| std::mem::take(&mut l.switch_ms)));
                            if times.is_empty() {
                                return Ok("no switches yet".into());
                            }
                            let mut sorted = times.clone();
                            sorted.sort_unstable();
                            let at = |q: f64| sorted[((sorted.len() - 1) as f64 * q).round() as usize];
                            Ok(format!(
                                "{} switches · p50 {} ms · p95 {} ms · max {} ms",
                                sorted.len(),
                                at(0.5),
                                at(0.95),
                                at(1.0)
                            ))
                        }
                        "theme" => {
                            let id = ThemeId::from_name(value).ok_or_else(|| format!("no theme {value}"))?;
                            Theme::set(id, cx);
                            Ok(format!("theme {value}"))
                        }
                        _ => Err(format!("unknown setting {key}; try theme or open")),
                    }),
                };
                chase::probe::start(window, "app", host, cx).ok();
            });
        })
        .detach();
        #[cfg(not(feature = "chase"))]
        opening.detach();
    });
}
