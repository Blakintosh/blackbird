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
/// Decides whether Cancel or Esc may close the dialog (true closes); see [`DialogSpec::guard_close`].
pub type DialogGuard = Rc<dyn Fn(&mut Window, &mut App) -> bool>;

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
    pub cancel: SharedString,
    /// Replaces the footer's status line (a progress line, a success line). An error still wins.
    pub status: Option<AnyElement>,
    /// Asked before Cancel or Esc closes the dialog (an upload in flight asks first).
    pub guard: Option<DialogGuard>,
    /// Runs whenever Cancel or Esc closes the dialog.
    pub on_close: Option<DialogAction>,
    /// Only Cancel shows (while the work can only be stopped).
    pub hide_primary: bool,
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
            cancel: "Cancel".into(),
            status: None,
            guard: None,
            on_close: None,
            hide_primary: false,
        }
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
    pub fn cancel(mut self, label: impl Into<SharedString>) -> Self {
        self.cancel = label.into();
        self
    }
    pub fn status(mut self, status: Option<AnyElement>) -> Self {
        self.status = status;
        self
    }
    /// Cancel and Esc ask `guard` first, and close only when it returns true.
    pub fn guard_close(mut self, guard: impl Fn(&mut Window, &mut App) -> bool + 'static) -> Self {
        self.guard = Some(Rc::new(guard));
        self
    }
    pub fn on_close(mut self, on_close: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(on_close));
        self
    }
    pub fn hide_primary(mut self, hide: bool) -> Self {
        self.hide_primary = hide;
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
        let guard = spec.guard.clone();
        let closed = spec.on_close.clone();
        let cancel = Button::new("dialog-cancel", spec.cancel.clone()).on_click(move |_, window, cx| {
            if guard.as_ref().is_none_or(|g| g(window, cx)) {
                window.close_dialog(cx);
                if let Some(closed) = &closed {
                    closed(window, cx);
                }
            }
        });
        let status = match (spec.error.clone(), spec.status) {
            (Some(error), _) => div().text_color(p.danger.hsla()).child(error).into_any_element(),
            (None, Some(status)) => status,
            (None, None) => div().into_any_element(),
        };
        let footer = div()
            .flex()
            .items_center()
            .gap(Space::S2.px())
            .w_full()
            .child(div().flex().items_center().gap(Space::S3.px()).flex_1().min_w_0().text_color(p.muted.hsla()).child(status))
            .child(cancel)
            .children((!spec.hide_primary).then_some(primary));
        let guard = spec.guard.clone();
        let closed = spec.on_close.clone();
        dialog
            .w(px(spec.width.px()))
            .close_button(false)
            .on_cancel(move |_, window, cx| guard.as_ref().is_none_or(|g| g(window, cx)))
            .on_close(move |_, window, cx| {
                if let Some(closed) = &closed {
                    closed(window, cx);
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

/// The one shared confirmation: a title, one paragraph, a verb and Cancel. A destructive verb is drawn as Danger.
/// `on_confirm` runs after the dialog closes. Use only for loss the Recycle Bin can't undo.
pub fn confirm(
    window: &mut Window,
    cx: &mut App,
    title: impl Into<SharedString>,
    message: impl Into<SharedString>,
    verb: Verb,
    destructive: bool,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
) {
    let (title, message) = (title.into(), message.into());
    let on_confirm: DialogAction = Rc::new(on_confirm);
    open(window, cx, move |_, _| {
        let on_confirm = on_confirm.clone();
        let spec = DialogSpec::new(title.clone(), text(Text::Body, message.clone()), verb.clone(), move |window, cx| {
            window.close_dialog(cx);
            on_confirm(window, cx);
        });
        if destructive { spec.destructive() } else { spec }
    });
}

/// The one shared message: a title, one paragraph and Close.
pub fn message(window: &mut Window, cx: &mut App, title: impl Into<SharedString>, message: impl Into<SharedString>) {
    let (title, message) = (title.into(), message.into());
    open(window, cx, move |_, _| {
        DialogSpec::new(title.clone(), text(Text::Body, message.clone()), Verb::new("Close"), |window, cx| window.close_dialog(cx))
            .hide_primary(true)
            .cancel("Close")
    });
}

/// A labelled form field: label above, `S2`, the control, then a reserved line for its error or hint.
#[derive(gpui_kit::IntoElement)]
pub struct Field {
    label: SharedString,
    control: AnyElement,
    error: Option<SharedString>,
    hint: Option<SharedString>,
}

impl Field {
    pub fn new(label: impl Into<SharedString>, control: impl IntoElement) -> Self {
        Field { label: label.into(), control: control.into_any_element(), error: None, hint: None }
    }
    pub fn error(mut self, error: Option<impl Into<SharedString>>) -> Self {
        self.error = error.map(Into::into);
        self
    }
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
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
            .child(note.min_h(px(16.)).text_size(size).line_height(line).font_family(face.family()).mt(px(-4.)))
    }
}
