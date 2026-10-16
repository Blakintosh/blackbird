//! Blackbird (modlauncher.exe): the BO3 Mod Tools launcher. See docs/rust/plan.md and architecture.md.

mod boot;
mod chrome;
mod commands;
mod components_dialog;
mod dispatch;
mod keys;
mod log_model;
mod palette;
mod palette_score;
mod projects;
mod settings_model;
mod steps;
mod tool_prompts;
mod tools;
mod updates;
mod updates_view;
mod workbench;
mod workbench_tools;

use titanium::prelude::*;

fn main() {
    // Before anything loads a DLL, then finish an update, then make sure this is the only Blackbird.
    let Some(_instance) = boot::start() else { return };
    titanium::app::application().run(|cx: &mut App| {
        titanium::init(ThemeId::default(), cx);
        keys::bind(cx);
        let settings = settings_model::SettingsModel::load();
        let opened = titanium::app::open_window(window_options(), cx, |window, cx| {
            cx.new(|cx| workbench::Workbench::new(settings, window, cx))
        });
        // Closing the window ends the app, which runs the quit hooks (settings flushed, update installed on close).
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        #[cfg(feature = "chase")]
        if let Ok((window, _)) = opened {
            let host = chase::probe::Host {
                set: Box::new(|key, value, _, cx| match key {
                    "theme" => {
                        let id = ThemeId::from_name(value).ok_or_else(|| format!("no theme {value}"))?;
                        Theme::set(id, cx);
                        Ok(format!("theme {value}"))
                    }
                    _ => Err(format!("unknown setting {key}; try theme")),
                }),
            };
            chase::probe::start(window, "app", host, cx).ok();
        }
        #[cfg(not(feature = "chase"))]
        let _ = opened;
    });
}
