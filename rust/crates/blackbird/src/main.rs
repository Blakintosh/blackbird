//! Blackbird (modlauncher.exe): the BO3 Mod Tools launcher. See docs/rust/plan.md and architecture.md.

mod analysis;
mod appearance;
mod build_session;
mod builds;
mod chrome;
mod commands;
mod dispatch;
mod dvars_dialog;
mod empty_states;
mod export2rust;
mod first_run;
mod keys;
mod launch_config;
mod log_actions;
mod log_model;
mod menus;
mod palette;
mod palette_score;
mod presets;
mod project_filter;
mod project_ops;
mod projects;
mod publish;
mod settings_model;
mod setup_doctor;
mod steps;
mod tool_windows;
mod workbench;
mod workshop;

use titanium::prelude::*;

fn main() {
    titanium::app::application().run(|cx: &mut App| {
        let settings = settings_model::SettingsModel::load();
        let theme = appearance::theme_id(&settings.snapshot.theme, titanium::theme::system_is_dark(cx));
        titanium::init(theme, cx);
        keys::bind(cx);
        let opened = titanium::app::open_window(window_options(), cx, |window, cx| {
            cx.new(|cx| workbench::Workbench::new(settings, window, cx))
        });
        #[cfg(feature = "chase")]
        if let Ok((window, bench)) = opened {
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
                    "theme" => {
                        let id = ThemeId::from_name(value).ok_or_else(|| format!("no theme {value}"))?;
                        Theme::set(id, cx);
                        Ok(format!("theme {value}"))
                    }
                    _ => Err(format!("unknown setting {key}; try theme or open")),
                }),
            };
            chase::probe::start(window, "app", host, cx).ok();
        }
        #[cfg(not(feature = "chase"))]
        let _ = opened;
    });
}
