//! Quitting with a Workshop draft open, or just closed: an upload asks first (BB-WS-09), and the last edit is on disk
//! before Blackbird goes, or the user has said to go without it (BB-BOOT-09).

use std::time::Duration;

use smol::future::or;
use titanium::prelude::*;

use super::model::{self, PublishModel};
use super::slot;

/// How quitting ends: the whole app, or only the main window.
pub(super) type Leave = fn(&mut Window, &mut App);

/// How long a save gets before the user is asked: longer only when another file is stuck ahead of it.
const PATIENCE: Duration = Duration::from_secs(5);

/// Runs `leave` once nothing of Publish's would be lost.
pub(crate) fn quit(window: &mut Window, cx: &mut App, leave: Leave) {
    // Already waiting or asking.
    if slot(cx).quitting.is_some() {
        return;
    }
    let Some(model) = slot(cx).model.as_ref().and_then(WeakEntity::upgrade) else { return leave(window, cx) };
    if model.read(cx).flow.is_uploading() {
        return window.defer(cx, move |window, cx| model::confirm_stop(model, Some(leave), window, cx));
    }
    leave_when_saved(model, leave, window, cx);
}

/// Closing the main window is quitting too.
pub(super) fn guard_main_window(window: &mut Window, cx: &mut App) {
    window.on_window_should_close(cx, |window, cx| {
        window.defer(cx, |window, cx| quit(window, cx, |window, _| window.remove_window()));
        false
    });
}

pub(super) fn leave_when_saved(model: Entity<PublishModel>, leave: Leave, window: &mut Window, cx: &mut App) {
    let Some(saving) = model.update(cx, |m, cx| m.save_now(cx)) else { return leave(window, cx) };
    let waiting = window.spawn(cx, async move |cx| {
        let landed = async {
            // Nothing is ever sent: it closes once the save has been dealt with.
            saving.recv().await.ok();
            true
        };
        let timer = cx.background_executor().timer(PATIENCE);
        let landed = or(landed, async {
            timer.await;
            false
        })
        .await;
        cx.update(|window, cx| {
            let why = if landed { model.read(cx).save_failed.clone() } else { Some(STUCK.to_owned()) };
            match why {
                Some(why) => ask(model, &why, leave, window, cx),
                // Again, for an edit made in the meantime.
                None => leave_when_saved(model, leave, window, cx),
            }
        })
        .ok();
    });
    slot(cx).quitting = Some(waiting);
}

const STUCK: &str = "Blackbird is still waiting to write it.";

/// The draft isn't on disk: try again, go without it, or stay.
fn ask(model: Entity<PublishModel>, why: &str, leave: Leave, window: &mut Window, cx: &mut App) {
    let name = &model.read(cx).name;
    let message: SharedString = format!("The last changes to {name}'s Workshop draft aren't saved. {why}").into();
    titanium::overlay::open_dialog(window, cx, move |_, _| {
        let model = model.clone();
        let retry = move |window: &mut Window, cx: &mut App| {
            titanium::overlay::close_dialog(window, cx);
            leave_when_saved(model.clone(), leave, window, cx);
        };
        DialogSpec::new("Quit without saving?", text(Text::Body, message.clone()), Verb::new("Try again"), retry)
            .secondary("Quit anyway", move |window, cx| {
                titanium::overlay::close_dialog(window, cx);
                leave(window, cx);
            })
            .on_close(|_, cx| slot(cx).quitting = None)
    });
}
