//! L3 `Dialog`: the one dialog anatomy (blackbird-craft). Header (title, optional subtitle), body, footer with an
//! inline status on the left and buttons on the right: Cancel, then exactly one primary verb.

use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::dialog::Dialog as KitDialog;
use gpui_kit::{AnyElement, App, IntoElement, ParentElement, SharedString, Styled, Window, div, px};

use crate::button::{Button, ButtonKind};
use crate::primitives::text;
use crate::theme::{Fg, Theme};
use crate::tokens::{Space, Text, Width};

/// A button verb. Dialog buttons say what they do ("Create", "Rename", "Publish update"), never "OK".
#[derive(Clone, Debug)]
pub struct Verb(SharedString);

const BANNED: [&str; 6] = ["OK", "Ok", "Yes", "No", "Submit", "Confirm"];

impl Verb {
    pub fn new(label: impl Into<SharedString>) -> Self {
        let label = label.into();
        debug_assert!(!BANNED.contains(&label.as_ref()), "dialog buttons name their action, not {label:?}");
        Verb(label)
    }
}

pub type DialogAction = Rc<dyn Fn(&mut Window, &mut App)>;

/// What a dialog shows on this render.
pub struct DialogSpec {
    pub title: SharedString,
    pub subtitle: Option<SharedString>,
    pub width: Width,
    pub body: AnyElement,
    pub primary: Verb,
    pub on_primary: DialogAction,
    /// A destructive primary is drawn as Danger, and Enter doesn't trigger it.
    pub destructive: bool,
    /// The primary can't run yet; the reason is its tooltip.
    pub blocked: Option<SharedString>,
    /// Work is running: inputs lock and the primary shows busy.
    pub busy: bool,
    /// The last failure, inline in the footer. The dialog stays open with the input intact.
    pub error: Option<SharedString>,
    /// A neutral note in the footer ("Renamed the folder to zm_new."), shown when there's no error.
    pub status: Option<SharedString>,
    /// One secondary action at the footer's left ("Restore defaults").
    pub footer_action: Option<Button>,
    pub cancel: SharedString,
    /// A message with nothing to decide: the primary closes it and there is no Cancel ([`DialogSpec::message`]).
    pub informational: bool,
}

impl DialogSpec {
    pub fn new(title: impl Into<SharedString>, body: impl IntoElement, primary: Verb, on_primary: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        DialogSpec {
            title: title.into(),
            subtitle: None,
            width: Width::Dialog480,
            body: body.into_any_element(),
            primary,
            on_primary: Rc::new(on_primary),
            destructive: false,
            blocked: None,
            busy: false,
            error: None,
            status: None,
            footer_action: None,
            cancel: "Cancel".into(),
            informational: false,
        }
    }
    /// The one shared message dialog: a title, one or two plain sentences and Close (blackbird-craft "Messages and
    /// confirmations"). Give it a primary with [`DialogSpec::message_action`] when the message has a fix.
    pub fn message(title: impl Into<SharedString>, message: impl Into<SharedString>) -> Self {
        let body = text(Text::Body, message.into());
        let mut spec = DialogSpec::new(title, body, Verb::new("Close"), |window, cx| window.close_dialog(cx));
        spec.informational = true;
        spec
    }
    /// A message whose primary does something ("Open folder") beside Close.
    pub fn message_action(mut self, verb: Verb, action: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.primary = verb;
        self.on_primary = Rc::new(action);
        self.informational = false;
        self.cancel = "Close".into();
        self
    }
    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }
    pub fn width(mut self, width: Width) -> Self {
        self.width = width;
        self
    }
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }
    pub fn blocked(mut self, reason: Option<SharedString>) -> Self {
        self.blocked = reason;
        self
    }
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }
    pub fn error(mut self, error: Option<SharedString>) -> Self {
        self.error = error;
        self
    }
    pub fn status(mut self, status: Option<SharedString>) -> Self {
        self.status = status;
        self
    }
    pub fn footer_action(mut self, button: Button) -> Self {
        self.footer_action = Some(button);
        self
    }
    pub fn cancel(mut self, label: impl Into<SharedString>) -> Self {
        self.cancel = label.into();
        self
    }
}

/// Opens a dialog whose content is rebuilt from `build` on every render, so busy/error/validation states stay live.
pub fn open(window: &mut Window, cx: &mut App, build: impl Fn(&mut Window, &mut App) -> DialogSpec + 'static) {
    window.open_dialog(cx, move |dialog: KitDialog, window, cx| {
        let spec = build(window, cx);
        let p = Theme::get(cx).palette;
        let header = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(text(Text::Title, spec.title.clone()))
            .children(spec.subtitle.clone().map(|s| text(Text::Body, s).fg(Fg::Muted)));
        let primary = {
            let action = spec.on_primary.clone();
            let mut b = Button::new("dialog-primary", spec.primary.0.clone())
                .kind(if spec.destructive { ButtonKind::Danger } else { ButtonKind::Primary })
                .busy(spec.busy)
                .on_click(move |_, window, cx| action(window, cx));
            if let Some(reason) = spec.blocked.clone() {
                b = b.disabled(reason);
            }
            b
        };
        let mut cancel = Button::new("dialog-cancel", spec.cancel.clone()).on_click(|_, window, cx| window.close_dialog(cx));
        if spec.busy {
            cancel = cancel.disabled("Wait for it to finish.");
        }
        let footer = div()
            .flex()
            .items_center()
            .gap(Space::S2.px())
            .w_full()
            .children(spec.footer_action)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(Text::Body.metrics().0)
                    .line_height(Text::Body.metrics().1)
                    .text_color(if spec.error.is_some() { p.danger.hsla() } else { p.muted.hsla() })
                    .children(spec.error.clone().or(spec.status.clone())),
            )
            .children((!spec.informational).then_some(cancel))
            .child(primary);
        dialog
            .w(px(spec.width.px()))
            .close_button(false)
            // Work in progress can't be walked away from halfway (files half-written).
            .keyboard(!spec.busy)
            .overlay_closable(!spec.busy)
            // Enter runs the primary (never a destructive one) instead of closing; the primary closes the dialog
            // itself when its work succeeds.
            .on_ok({
                let action = spec.on_primary.clone();
                let runs = !spec.destructive && spec.blocked.is_none() && !spec.busy;
                move |_, window, cx| {
                    if runs {
                        action(window, cx);
                    }
                    false
                }
            })
            .title(header)
            .child(div().flex().flex_col().gap(Space::S4.px()).child(spec.body))
            .footer(footer)
    });
}

pub fn close(window: &mut Window, cx: &mut App) {
    window.close_dialog(cx);
}

/// A labelled form field: label above, `S2`, the control, then a reserved line for its error or hint.
#[derive(gpui_kit::IntoElement)]
pub struct Field {
    label: SharedString,
    control: AnyElement,
    error: Option<SharedString>,
    hint: Option<SharedString>,
    action: Option<AnyElement>,
}

impl Field {
    pub fn new(label: impl Into<SharedString>, control: impl IntoElement) -> Self {
        Field { label: label.into(), control: control.into_any_element(), error: None, hint: None, action: None }
    }
    pub fn error(mut self, error: Option<impl Into<SharedString>>) -> Self {
        self.error = error.map(Into::into);
        self
    }
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }
    /// A fix at the end of the message line ("Use zm_my_map").
    pub fn action(mut self, action: Option<impl IntoElement>) -> Self {
        self.action = action.map(IntoElement::into_any_element);
        self
    }
}

impl gpui_kit::RenderOnce for Field {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = Theme::get(cx).palette;
        let (size, line, _, face) = Text::Caption.metrics();
        let note = match (self.error, self.hint) {
            (Some(e), _) => div().text_color(p.danger.hsla()).child(e),
            (None, Some(h)) => div().text_color(p.subtle.hsla()).child(h),
            (None, None) => div(),
        };
        div()
            .flex()
            .flex_col()
            .gap(Space::S2.px())
            .child(text(Text::BodyStrong, self.label))
            .child(self.control)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(Space::S2.px())
                    .min_h(px(16.))
                    .mt(px(-4.))
                    .child(note.flex_1().min_w_0().text_size(size).line_height(line).font_family(face.family()))
                    // A compact button is 24 px; the line reserves 16, so the fix appearing never moves the form.
                    .children(self.action.map(|action| div().my(px(-4.)).child(action))),
            )
    }
}
