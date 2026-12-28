//! Publish to Workshop (BB-WS-01…09, C# `MainWindow.OnPublishAsync` and `PublishDialog`). Opening starts Steam
//! (lazily, BB-WS-01), reads the Workshop versions and walks the project for the preflight off the UI thread, then
//! shows the two-column dialog. The flow is `bb_workshop::flow`; the Steam calls go through the Steam actor.

mod checks;
mod model;
mod quit;
mod run;
mod versions;
mod view;

pub(crate) use quit::quit;

use crate::guard::GuardedSpawn as _;
use bb_services::writes;
use bb_workshop::files::WorkshopFileError;
use titanium::actions::{KeyBinding, actions, gpui};
use titanium::prelude::*;

use crate::workbench::Workbench;
use crate::workshop::{self, SteamHandle};
use checks::ProjectLook;
use model::{Opened, PublishModel};

actions!(publish, [BbBold, BbItalic, BbUnderline]);

/// The open Publish dialog, and the load that opens it.
#[derive(Default)]
struct PublishSlot {
    bound: bool,
    opening: Option<Task<()>>,
    reveal: Option<Task<()>>,
    model: Option<WeakEntity<PublishModel>>,
    /// Quitting is waiting for the draft, or asking what to do about it.
    quitting: Option<Task<()>>,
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
        let steam = workshop::steam(cx);
        let key = project.key();
        let look = ProjectLook::new(self, project, cx);
        let (bench, lease) = (cx.entity(), self.updates.read(cx).lease.clone());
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
                    let (profiles, media_folder) = look.versions()?;
                    let checks = look.checks((initialized, detail));
                    Ok(Opened { project: look.project, name, profiles, checks, media_folder })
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
                let opened = match opened {
                    Ok(opened) => opened,
                    Err(error) => {
                        cx.notify();
                        return cant_open(error, window, cx);
                    }
                };
                let model = cx.new(|cx| PublishModel::new(opened, steam, (bench, lease), window, cx));
                model.update(cx, |m, cx| m.start_sync_check(cx));
                slot(cx).model = Some(model.downgrade());
                quit::guard_main_window(window, cx);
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

/// The saved versions can't be read, so there's nothing safe to edit: a draft made up in their place would be saved
/// over them (BB-WS-06).
fn cant_open(error: WorkshopFileError, window: &mut Window, cx: &mut App) {
    const TITLE: &str = "Couldn't open the Workshop draft";
    let message: SharedString = error.to_string().into();
    let WorkshopFileError::Corrupt { path } = error else {
        return titanium::overlay::message(window, cx, TITLE, message);
    };
    titanium::overlay::open_dialog(window, cx, move |_, _| {
        let path = path.clone();
        DialogSpec::new(TITLE, text(Text::Body, message.clone()), Verb::new("Open file"), move |window, cx| {
            titanium::overlay::close_dialog(window, cx);
            cx.open_with_system(&path);
        })
        .cancel("Close")
    });
}
