//! Leaving a Workshop draft: closing Publish, a fix that runs in the main window, and quitting. All of them save first
//! and go ahead once the last edit is on disk, or the user has said to go without it (BB-WS-05, BB-BOOT-09). While an
//! upload runs they ask to stop it instead (BB-WS-09).

use std::rc::Rc;
use std::time::Duration;

use bb_workshop::flow;
use bb_workshop::saves::OnDisk;
use smol::future::or;
use titanium::prelude::*;

use super::model::PublishModel;
use super::slot;

/// How quitting ends: the whole app, or only the main window.
pub(super) type Quit = fn(&mut Window, &mut App);
/// What was asked for in the main window.
pub(super) type Next = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone)]
pub(super) enum Leaving {
    /// Closes the dialog, then runs what was asked for.
    Publish(Entity<PublishModel>, Option<Next>),
    /// Every draft that isn't finished with, on screen or not.
    App(Quit),
}

/// How long a save gets before the user is asked: longer only when another file is stuck ahead of it.
const PATIENCE: Duration = Duration::from_secs(5);

/// Quits, or closes the main window, once nothing of Publish's would be lost.
pub(crate) fn quit(window: &mut Window, cx: &mut App, quit: Quit) {
    leave(Leaving::App(quit), window, cx);
}

/// Closing the main window is quitting too.
pub(super) fn guard_main_window(window: &mut Window, cx: &mut App) {
    window.on_window_should_close(cx, |window, cx| {
        window.defer(cx, |window, cx| quit(window, cx, |window, _| window.remove_window()));
        false
    });
}

pub(super) fn leave(leaving: Leaving, window: &mut Window, cx: &mut App) {
    // Already waiting or asking.
    if slot(cx).leaving.is_some() {
        return;
    }
    match leaving.drafts(cx).into_iter().find(|d| d.read(cx).flow.is_uploading()) {
        Some(draft) => window.defer(cx, move |window, cx| confirm_stop(draft, leaving, window, cx)),
        None => save_then_go(leaving, window, cx),
    }
}

impl Leaving {
    fn drafts(&self, cx: &mut App) -> Vec<Entity<PublishModel>> {
        match self {
            Leaving::Publish(draft, _) => vec![draft.clone()],
            Leaving::App(_) => slot(cx).drafts.clone(),
        }
    }

    fn go(self, window: &mut Window, cx: &mut App) {
        match self {
            Leaving::Publish(draft, next) => {
                // Something opened over Publish in the meantime: the user has gone on with it.
                let dialog = draft.read(cx).dialog.clone();
                if dialog.is_none() || titanium::overlay::top_dialog(window, cx) != dialog {
                    return;
                }
                titanium::overlay::close_dialog(window, cx);
                draft.update(cx, |draft, cx| draft.closed(cx));
                if let Some(next) = next {
                    next(window, cx);
                }
            }
            Leaving::App(quit) => quit(window, cx),
        }
    }
}

fn save_then_go(leaving: Leaving, window: &mut Window, cx: &mut App) {
    slot(cx).leaving = None;
    let mut waiting = None;
    for draft in leaving.drafts(cx) {
        // Closing needn't wait for Steam: the app keeps the draft and saves it then.
        if matches!(leaving, Leaving::Publish(..)) && draft.read(cx).saves.is_held() {
            continue;
        }
        draft.update(cx, |draft, cx| draft.save_changes(cx));
        match draft.read(cx).saves.state() {
            OnDisk::Yes => {}
            OnDisk::Waiting => waiting = waiting.or(Some(draft)),
            OnDisk::No(why) => return ask(draft, why.message, why.changed_outside, leaving, window, cx),
        }
    }
    match waiting {
        Some(draft) => wait(draft, leaving, window, cx),
        None => leaving.go(window, cx),
    }
}

fn wait(draft: Entity<PublishModel>, leaving: Leaving, window: &mut Window, cx: &mut App) {
    let (landed, answer) = smol::channel::bounded::<()>(1);
    let watch = cx.observe(&draft, move |draft, cx| {
        if draft.read(cx).saves.state() != OnDisk::Waiting {
            landed.try_send(()).ok();
        }
    });
    let waiting = window.spawn(cx, async move |cx| {
        let _watch = watch;
        let timer = cx.background_executor().timer(PATIENCE);
        let in_time = or(async { answer.recv().await.is_ok() }, async {
            timer.await;
            false
        })
        .await;
        cx.update(|window, cx| {
            if let OnDisk::No(why) = draft.read(cx).saves.state() {
                return ask(draft, why.message, why.changed_outside, leaving, window, cx);
            }
            if in_time {
                // Again, for an edit made in the meantime or another draft.
                return save_then_go(leaving, window, cx);
            }
            let why = if draft.read(cx).saves.is_held() {
                "Steam is still using the project's files."
            } else {
                "Blackbird is still waiting to write it."
            };
            ask(draft, why.to_owned(), false, leaving, window, cx);
        })
        .ok();
    });
    slot(cx).leaving = Some(waiting);
}

/// The draft isn't on disk: try again, go without it, or stay.
fn ask(
    draft: Entity<PublishModel>,
    why: String,
    changed_outside: bool,
    leaving: Leaving,
    window: &mut Window,
    cx: &mut App,
) {
    // Set until the question is answered, so leaving again doesn't ask twice.
    slot(cx).leaving = Some(Task::ready(()));
    let (title, anyway) = match leaving {
        Leaving::Publish(..) => ("Close without saving?", "Close anyway"),
        Leaving::App(_) => ("Quit without saving?", "Quit anyway"),
    };
    let name = &draft.read(cx).name;
    let message: SharedString = format!("The last changes to {name}'s Workshop draft aren't saved. {why}").into();
    titanium::overlay::open_dialog(window, cx, move |_, _| {
        let verb = if changed_outside { "Keep my changes" } else { "Try again" };
        let answer = |act: fn(&mut PublishModel, &mut Context<PublishModel>)| {
            let (draft, leaving) = (draft.clone(), leaving.clone());
            move |window: &mut Window, cx: &mut App| {
                titanium::overlay::close_dialog(window, cx);
                draft.update(cx, act);
                save_then_go(leaving.clone(), window, cx);
            }
        };
        let again = answer(if changed_outside { PublishModel::keep_changes } else { PublishModel::save_changes });
        DialogSpec::new(title, text(Text::Body, message.clone()), Verb::new(verb), again)
            .secondary(anyway, answer(PublishModel::discard_changes))
            .on_close(|_, cx| slot(cx).leaving = None)
    });
}

/// "Stop the upload?" (BB-WS-09). Publish stays open either way; quitting goes on once it's stopped. An upload that
/// ends first takes the question with it, so Publish shows how it went.
fn confirm_stop(draft: Entity<PublishModel>, leaving: Leaving, window: &mut Window, cx: &mut App) {
    // The upload has ended, or closing the window again found the question still up.
    let up = titanium::overlay::top_dialog(window, cx);
    let asked = slot(cx).asking_to_stop.as_ref().is_some_and(|(question, _)| Some(question) == up.as_ref());
    if asked || !draft.read(cx).flow.is_uploading() {
        return;
    }
    let uploading = draft.clone();
    titanium::overlay::confirm(
        window,
        cx,
        flow::STOP_UPLOAD_TITLE,
        flow::STOP_UPLOAD_MESSAGE,
        Verb::new(flow::STOP_UPLOAD_BUTTON),
        true,
        move |window, cx| {
            // The upload may have finished while the question was open: nothing left to stop.
            draft.update(cx, |draft, cx| {
                if draft.flow.is_uploading() {
                    draft.stop_upload(cx);
                }
            });
            if matches!(leaving, Leaving::App(_)) {
                save_then_go(leaving.clone(), window, cx);
            }
        },
    );
    let Some(question) = titanium::overlay::top_dialog(window, cx) else { return };
    let asked = question.clone();
    let ended = window.observe(&uploading, cx, move |draft, window, cx| {
        if !draft.read(cx).flow.is_uploading() {
            slot(cx).asking_to_stop = None;
            if titanium::overlay::top_dialog(window, cx).as_ref() == Some(&asked) {
                titanium::overlay::close_dialog(window, cx);
            }
        }
    });
    slot(cx).asking_to_stop = Some((question, ended));
}
