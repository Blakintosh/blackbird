//! L3 `MessageDialog` / `Confirm`: the one message and confirmation dialog (Blackbird's C# `Views/MessageDialog.cs`).
//! Anything that tells the user something or asks before acting goes through here, so every message has the same
//! anatomy.
//!
//! # Use when
//! Telling the user something that needs acknowledging, or confirming an action that loses work the Recycle Bin
//! can't restore (at most one confirmation per action).
//! # Don't use when
//! The message fits in a status line, or the action is recoverable: just do it. Forms are a `DialogSpec`.
//! # Example
//! ```ignore
//! Message::new("Settings couldn't be loaded", text).open(window, cx, |_, _, _| {});
//! Message::new(format!("Delete the build preset '{name}'?"), "Your build steps stay as they are. The preset can't be restored.")
//!     .confirm("Delete")
//!     .destructive()
//!     .open(window, cx, move |choice, window, cx| if choice == Choice::Primary { … });
//! ```

use std::path::PathBuf;
use std::rc::Rc;

use crate::prelude::*;

/// What the user chose. Closing (Esc, Cancel, Close) never calls back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Primary,
    Secondary,
}

/// A message or confirmation, built then opened with [`Message::open`].
pub struct Message {
    title: SharedString,
    message: SharedString,
    folder: Option<PathBuf>,
    primary: Option<SharedString>,
    secondary: Option<SharedString>,
    destructive: bool,
    close: SharedString,
}

impl Message {
    /// Tells the user something. One button, "Close".
    pub fn new(title: impl Into<SharedString>, message: impl Into<SharedString>) -> Self {
        Message {
            title: title.into(),
            message: message.into(),
            folder: None,
            primary: None,
            secondary: None,
            destructive: false,
            close: "Close".into(),
        }
    }

    /// Asks before acting: `verb` is what the button does ("Move to Recycle Bin"), never "OK". Cancel closes.
    pub fn confirm(mut self, verb: impl Into<SharedString>) -> Self {
        self.primary = Some(verb.into());
        self.close = "Cancel".into();
        self
    }

    /// One or two follow-up actions beside "Close".
    pub fn choose(mut self, primary: impl Into<SharedString>, secondary: Option<SharedString>) -> Self {
        self.primary = Some(primary.into());
        self.secondary = secondary;
        self.close = "Close".into();
        self
    }

    /// Danger style, and Enter doesn't confirm: data loss takes a deliberate click.
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    /// Shown on its own line under the message, with "Open folder" when it exists. Leave it out of the message.
    pub fn folder(mut self, folder: impl Into<PathBuf>) -> Self {
        self.folder = Some(folder.into());
        self
    }

    pub fn open(self, window: &mut Window, cx: &mut App, on_choice: impl Fn(Choice, &mut Window, &mut App) + 'static) {
        let on_choice = Rc::new(on_choice);
        // Whether the folder exists decides "Open folder"; that's disk IO, so it's checked off the UI thread and
        // the button appears when the answer lands.
        let folder_exists = cx.new(|_| false);
        if let Some(folder) = self.folder.clone() {
            let exists = folder_exists.downgrade();
            let check = cx.background_spawn(async move { folder.is_dir() });
            // detach: the check is a single stat; its result is dropped if the dialog's entity is gone.
            cx.spawn(async move |cx| {
                let found = check.await;
                exists
                    .update(cx, |e, cx| {
                        *e = found;
                        cx.notify();
                    })
                    .ok();
            })
            .detach();
        }
        let this = Rc::new(self);
        crate::overlay::open_dialog(window, cx, move |_, cx| {
            let m = &this;
            let mut body = vstack().gap(Space::S3).child(text(Text::Body, m.message.clone()));
            if let Some(folder) = &m.folder {
                body = body.child(
                    panel(Surface::Sunken)
                        .border(Border::Default)
                        .radius(Radius::Sm)
                        .pad_x(Space::S2)
                        .pad_y(Space::S1_5)
                        .child(text(Text::MonoSmall, folder.to_string_lossy().into_owned()).fg(Fg::Muted).truncate()),
                );
            }
            let mut spec = match &m.primary {
                None => DialogSpec::message(m.title.clone(), body, m.close.clone()),
                Some(verb) => {
                    let choice = on_choice.clone();
                    let mut spec =
                        DialogSpec::new(m.title.clone(), body, Verb::new(verb.clone()), move |window, cx| {
                            crate::overlay::close_dialog(window, cx);
                            choice(Choice::Primary, window, cx);
                        })
                        .cancel(m.close.clone());
                    if m.destructive {
                        spec = spec.destructive();
                    }
                    if let Some(secondary) = &m.secondary {
                        let choice = on_choice.clone();
                        spec = spec.secondary(secondary.clone(), move |window, cx| {
                            crate::overlay::close_dialog(window, cx);
                            choice(Choice::Secondary, window, cx);
                        });
                    }
                    spec
                }
            };
            if *folder_exists.read(cx)
                && let Some(folder) = m.folder.clone()
            {
                spec = spec.status(
                    Button::new("open-folder", "Open folder")
                        .kind(ButtonKind::Ghost)
                        .size(ControlSize::Compact)
                        .on_click(move |_, _, cx| cx.open_with_system(&folder)),
                );
            }
            spec
        });
    }
}
