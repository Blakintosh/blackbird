//! L2 buttons. Drawn by Titanium from tokens, so every state comes from the theme and nothing outside
//! can restyle one.

use std::rc::Rc;

use gpui_kit::{
    App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window, div, px,
};

use crate::focus::FocusRing as _;
use crate::icon::Icon;
use crate::theme::{Fg, Intent, Theme};
use crate::tokens::{ControlSize, Radius};

/// The four kinds. A dialog has exactly one `Primary`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    #[default]
    Secondary,
    Ghost,
    Danger,
}

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A text button.
///
/// # Use when
/// The action has a short verb label ("Build", "Rename…", "Copy log").
/// # Don't use when
/// The control is icon-only (use [`IconButton`]) or toggles state (use `ToggleButton`).
/// # Example
/// ```ignore
/// Button::new("build", "Build").kind(ButtonKind::Primary).on_click(|_, _, cx| …)
/// ```
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    kind: ButtonKind,
    size: ControlSize,
    icon: Option<Icon>,
    disabled: Option<SharedString>,
    busy: bool,
    full_width: bool,
    tooltip: Option<SharedString>,
    on_click: Option<ClickHandler>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Button {
            id: id.into(),
            label: label.into(),
            kind: ButtonKind::default(),
            size: ControlSize::default(),
            icon: None,
            disabled: None,
            busy: false,
            full_width: false,
            tooltip: None,
            on_click: None,
        }
    }
    /// Take the row's remaining width (the Build split in the steps column).
    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }
    pub fn kind(mut self, kind: ButtonKind) -> Self {
        self.kind = kind;
        self
    }
    pub(crate) fn current_kind(&self) -> ButtonKind {
        self.kind
    }
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Disables the button. The reason is shown as its tooltip and exposed to accessibility.
    pub fn disabled(mut self, reason: impl Into<SharedString>) -> Self {
        self.disabled = Some(reason.into());
        self
    }
    /// Explains what the button does when that isn't obvious from its label (a disabled reason still wins).
    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }
    /// Work is running: the button ignores clicks and says so.
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }
    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let content = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .children(self.icon.map(|icon| icon.small()))
            .child(self.label.clone());
        let grow = self.full_width;
        let disabled = self.disabled;
        let tip = disabled.clone().or(self.tooltip);
        chrome(self.id, self.label, self.kind, self.size, false, grow, disabled, tip, self.busy, self.on_click, content, window, cx)
    }
}

/// An icon-only button. The label is required: it becomes the tooltip and the accessible name.
///
/// # Use when
/// The action is well known by its glyph (close, more, add) and space is tight.
/// # Don't use when
/// The action needs words to be understood: use [`Button`] with an icon.
/// # Example
/// ```ignore
/// IconButton::new("close", Icon::Close, "Close")
/// ```
#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: Icon,
    label: SharedString,
    kind: ButtonKind,
    size: ControlSize,
    disabled: Option<SharedString>,
    on_click: Option<ClickHandler>,
}

impl IconButton {
    pub fn new(id: impl Into<ElementId>, icon: Icon, label: impl Into<SharedString>) -> Self {
        IconButton {
            id: id.into(),
            icon,
            label: label.into(),
            kind: ButtonKind::Ghost,
            size: ControlSize::default(),
            disabled: None,
            on_click: None,
        }
    }
    pub fn kind(mut self, kind: ButtonKind) -> Self {
        self.kind = kind;
        self
    }
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }
    pub fn disabled(mut self, reason: impl Into<SharedString>) -> Self {
        self.disabled = Some(reason.into());
        self
    }
    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let content = div().flex().items_center().justify_center().child(self.icon.small());
        let tip = self.disabled.clone();
        chrome(self.id, self.label, self.kind, self.size, true, false, self.disabled, tip, false, self.on_click, content, window, cx)
    }
}

/// The shared button frame: colours per kind and state, hit area, focus ring, tooltip, accessibility.
#[allow(clippy::too_many_arguments)]
fn chrome(
    id: ElementId,
    label: SharedString,
    kind: ButtonKind,
    size: ControlSize,
    square: bool,
    grow: bool,
    disabled: Option<SharedString>,
    tip: Option<SharedString>,
    busy: bool,
    on_click: Option<ClickHandler>,
    content: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let focus = crate::focus::handle(&id, disabled.is_none(), window, cx);
    let p = &Theme::get(cx).palette;
    let (bg, fg, border, hover) = match kind {
        ButtonKind::Primary => (Some(p.accent), p.on(Intent::Accent), None, p.accent.with_alpha(0.88)),
        ButtonKind::Danger => (Some(p.danger), p.on(Intent::Danger), None, p.danger.with_alpha(0.88)),
        ButtonKind::Secondary => (Some(p.raised), p.fg(Fg::Default), Some(p.border_strong), p.hover),
        ButtonKind::Ghost => (None, p.fg(Fg::Muted), None, p.hover),
    };
    let (text_size, line, _, face) = size.text().metrics();
    let height = size.height();
    let inert = disabled.is_some() || busy;

    let mut el = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .test_support()
        .track_focus(&focus)
            .focus_ring(cx)
        .flex()
        .items_center()
        .justify_center()
        .h(height)
        .min_w(px(24.))
        .rounded(Radius::Sm.px())
        .text_size(text_size)
        .line_height(line)
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .font_family(face.family())
        .whitespace_nowrap()
        .text_color(Theme::hsla(fg))
                .child(content);

    el = if square { el.w(height) } else { el.px(size.pad_x()) };
    el = if grow { el.flex_1() } else { el.flex_none() };
    if let Some(bg) = bg {
        el = el.bg(Theme::hsla(bg));
    }
    if let Some(border) = border {
        el = el.border_1().border_color(Theme::hsla(border));
    }

    // A disabled control explains itself; an icon-only control names itself.
    let tooltip = tip.or_else(|| square.then(|| label.clone()));
    if let Some(tip) = tooltip {
        el = el.tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx));
    }
    if disabled.is_some() {
        el = el.opacity(0.45);
    } else {
        let hover = Theme::hsla(hover);
        el = el.cursor_pointer().hover(move |s| s.bg(hover));
        if !inert && let Some(handler) = on_click {
            let keyboard = handler.clone();
            el = el.on_click(move |event, window, cx| handler(event, window, cx)).on_key_down(move |event, window, cx| {
                if crate::focus::is_press(event, &["enter", "space"]) {
                    cx.stop_propagation();
                    keyboard(&ClickEvent::default(), window, cx);
                }
            });
        }
    }
    el
}

/// Kinds × sizes × states, for the gallery and the snapshots.
pub fn stories() -> crate::story::Stories {
    use crate::primitives::{hstack, vstack};
    use crate::story::Story;
    use crate::tokens::Space;
    use gpui_kit::IntoElement as _;

    vec![
        Story {
            name: "button/kinds",
            render: |_, _| {
                hstack()
                    .gap(Space::S2)
                    .child(Button::new("primary", "Build").kind(ButtonKind::Primary).icon(Icon::Build))
                    .child(Button::new("secondary", "Rename…"))
                    .child(Button::new("ghost", "Copy log").kind(ButtonKind::Ghost))
                    .child(Button::new("danger", "Delete project").kind(ButtonKind::Danger))
                    .into_any_element()
            },
        },
        Story {
            name: "button/sizes",
            render: |_, _| {
                hstack()
                    .gap(Space::S2)
                    .child(Button::new("compact", "Compact").size(ControlSize::Compact))
                    .child(Button::new("default", "Default"))
                    .child(Button::new("large", "Large").size(ControlSize::Large))
                    .into_any_element()
            },
        },
        Story {
            name: "button/states",
            render: |_, _| {
                hstack()
                    .gap(Space::S2)
                    .child(Button::new("busy", "Creating…").kind(ButtonKind::Primary).busy(true))
                    .child(
                        Button::new("disabled", "Publish update")
                            .kind(ButtonKind::Primary)
                            .disabled("Fix 1 blocker to publish"),
                    )
                    .into_any_element()
            },
        },
        Story {
            name: "button/click-count",
            render: |window, cx| {
                let count = window.use_keyed_state("click-count", cx, |_, _| 0usize);
                let n = *count.read(cx);
                hstack()
                    .gap(Space::S2)
                    .child(Button::new("count", format!("Clicked {n} times")).kind(ButtonKind::Primary).on_click(
                        move |_, _, cx| {
                            count.update(cx, |n, cx| {
                                *n += 1;
                                cx.notify();
                            })
                        },
                    ))
                    .into_any_element()
            },
        },
        Story {
            name: "icon-button/all",
            render: |_, _| {
                vstack()
                    .gap(Space::S2)
                    .child(
                        hstack()
                            .gap(Space::S1)
                            .child(IconButton::new("close", Icon::Close, "Close"))
                            .child(IconButton::new("more", Icon::More, "Project actions"))
                            .child(IconButton::new("add", Icon::Plus, "Pin a program").kind(ButtonKind::Secondary))
                            .child(
                                IconButton::new("search", Icon::Search, "Find in log").disabled("No build output yet"),
                            ),
                    )
                    .into_any_element()
            },
        },
    ]
}
