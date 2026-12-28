//! Publish to Workshop (BB-WS-01…09, C# `MainWindow.OnPublishAsync` and `PublishDialog`). Opening starts Steam
//! (lazily, BB-WS-01), reads the Workshop versions and walks the project for the preflight off the UI thread, then
//! shows the two-column dialog. The flow is `bb_workshop::flow`; the Steam calls go through the Steam actor.

mod model;
mod run;
mod versions;
mod view;

use crate::guard::GuardedSpawn as _;
use std::path::PathBuf;

use bb_services::writes;
use bb_workshop::files;
use bb_workshop::preflight::{self, GatherInput};
use titanium::actions::{KeyBinding, actions, gpui};
use titanium::prelude::*;

use crate::projects::InstallState;
use crate::workbench::Workbench;
use crate::workshop::{self, SteamHandle};
use model::{Opened, PublishModel};

actions!(publish, [BbBold, BbItalic, BbUnderline]);

/// The open Publish dialog, and the load that opens it.
#[derive(Default)]
struct PublishSlot {
    bound: bool,
    opening: Option<Task<()>>,
    reveal: Option<Task<()>>,
    model: Option<WeakEntity<PublishModel>>,
}

impl gpui::Global for PublishSlot {}

fn slot(cx: &mut App) -> &mut PublishSlot {
    if !cx.has_global::<PublishSlot>() {
        cx.set_global(PublishSlot::default());
    }
    cx.global_mut::<PublishSlot>()
}

impl Workbench {
    /// Publish to Workshop… (Ctrl+Shift+U).
    pub(crate) fn open_publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.projects.read(cx).active().cloned() else { return };
        if slot(cx).opening.is_some() {
            return;
        }
        if slot(cx).model.as_ref().and_then(WeakEntity::upgrade).is_some_and(|m| m.read(cx).flow.is_uploading()) {
            self.status = Some("An upload to Steam Workshop is already running.".into());
            cx.notify();
            return;
        }
        if !slot(cx).bound {
            slot(cx).bound = true;
            cx.bind_keys([
                KeyBinding::new("ctrl-b", BbBold, Some("BbCode")),
                KeyBinding::new("ctrl-i", BbItalic, Some("BbCode")),
                KeyBinding::new("ctrl-u", BbUnderline, Some("BbCode")),
            ]);
        }
        let name = self.display_name(&project, cx);
        let ps = self.settings.read(cx).snapshot.project_or_default(project.key().as_str());
        let last_prep =
            ps.last_publish_prep_timestamp.as_ref().and_then(|t| bb_workshop::form::local_time_of(t.as_str()));
        let ship = preflight::ship_build_language(ps.environment_build_languages.get("Ship").map(String::as_str));
        let selected_zones = ps.checked_zones.clone().unwrap_or_default();
        let (game, tools) = match &self.projects.read(cx).install {
            InstallState::Ready { game, tools } => (game.clone(), tools.clone()),
            _ => (String::new(), String::new()),
        };
        let steam = workshop::steam(cx);
        let key = project.key();
        let bench = cx.entity().downgrade();
        // The main window says so only if loading passes 150 ms.
        let reveal = cx.spawn(async |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
            this.update(cx, |b, cx| {
                b.status = Some("Loading Workshop details…".into());
                cx.notify();
            })
            .ok();
        });
        slot(cx).reveal = Some(reveal);
        let task = cx.spawn_in(window, async move |this, cx| {
            let (initialized, detail) = match &steam {
                SteamHandle::Ready(api) => {
                    let ok = api.initialize().recv().await.unwrap_or(false);
                    (ok, api.status().detail)
                }
                SteamHandle::Unavailable(reason) => (false, reason.clone()),
            };
            let opened = cx
                .guarded_spawn(writes::after_saves(move || {
                    let probe = bo3::probe::FsProbe::new();
                    let setup_healthy = bo3::validate::validate_setup(&game, &tools, &probe).is_healthy();
                    let xpak_count = bb_fsops::xpak_files(&project.path).map(|x| x.len()).unwrap_or(0);
                    let snapshot = preflight::gather(&GatherInput {
                        project: &project,
                        game_path: &PathBuf::from(&game),
                        selected_zones: &selected_zones,
                        setup_healthy,
                        steam_initialized: initialized,
                        steam_detail: detail,
                        last_publish_prep: last_prep,
                        ship_language: ship,
                        xpak_count,
                        development_files: bb_services::modules::deployed(&project.path).dev_only,
                    });
                    let zone = project.path.join("zone");
                    let current = files::read_workshop_json(&zone);
                    let profiles = files::read_profiles(&zone, current.as_ref());
                    let media_folder = files::existing_media_folder(&zone);
                    Opened { project, name, profiles, checks: preflight::build(&snapshot), media_folder }
                }))
                .await;
            this.update_in(cx, |b, window, cx| {
                slot(cx).opening = None;
                slot(cx).reveal = None;
                b.status = None;
                // The user switched projects while this was loading.
                if b.projects.read(cx).active().map(|p| p.key()) != Some(key) {
                    cx.notify();
                    return;
                }
                let model = cx.new(|cx| PublishModel::new(opened, steam, bench, window, cx));
                model.update(cx, |m, cx| m.start_sync_check(cx));
                slot(cx).model = Some(model.downgrade());
                guard_main_window(model.downgrade(), window, cx);
                let m = model.clone();
                titanium::overlay::open_dialog(window, cx, move |_, cx| m.read(cx).spec(&m, cx));
                // Focus goes to Title once the dialog has taken it on its first frame.
                let title = model.read(cx).title.clone();
                window.on_next_frame(move |window, cx| title.update(cx, |t, cx| t.focus(window, cx)));
                cx.notify();
            })
            .ok();
        });
        slot(cx).opening = Some(task);
    }
}

/// Closing the main window during an upload asks first (BB-WS-09): Blackbird can stop waiting, but Steam may still
/// finish.
fn guard_main_window(model: WeakEntity<PublishModel>, window: &mut Window, cx: &mut App) {
    window.on_window_should_close(cx, move |window, cx| {
        let Some(model) = model.upgrade().filter(|m| m.read(cx).flow.is_uploading()) else { return true };
        window.defer(cx, move |window, cx| model::confirm_stop(model, true, window, cx));
        false
    });
}
