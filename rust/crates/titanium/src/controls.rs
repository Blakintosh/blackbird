//! L2 controls drawn from tokens: Checkbox, Segmented, Badge, FilterChip, StatusPill, Kbd, ProgressLine,
//! EmptyState.

use std::rc::Rc;

use gpui_kit::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Toggled, Window, div, px, relative,
};

use crate::focus::FocusRing as _;
use crate::icon::Icon;
use crate::theme::{Fg, Intent, Theme};
use crate::tokens::{Radius, Space, Text};

type ToggleHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type PickHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// A labelled checkbox.
///
/// # Use when
/// A choice inside a form or a list (build steps, mod zones).
/// # Don't use when
/// The setting applies immediately app-wide: use `Switch`.
#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    label: SharedString,
    checked: bool,
    disabled: Option<SharedString>,
    mono: bool,
    label_hidden: bool,
    on_toggle: Option<ToggleHandler>,
}

impl Checkbox {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Self {
        Checkbox { id: id.into(), label: label.into(), checked, disabled: None, mono: false, label_hidden: false, on_toggle: None }
    }
    /// The box alone, in a row that already shows what it's for (a dvar's value cell). The label stays its
    /// accessible name.
    pub fn label_hidden(mut self) -> Self {
        self.label_hidden = true;
        self
    }
    /// Show the label in the data face (zone names, file names).
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }
    pub fn disabled(mut self, reason: impl Into<SharedString>) -> Self {
        self.disabled = Some(reason.into());
        self
    }
    pub fn on_toggle(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let can_toggle = self.disabled.is_none() && self.on_toggle.is_some();
        let focus = crate::focus::handle(&self.id, can_toggle, window, cx);
        let p = &Theme::get(cx).palette;
        let (size, line, weight, face) = if self.mono { Text::Mono.metrics() } else { Text::Body.metrics() };
        let mut boxed = div().size(px(14.)).rounded(px(3.)).flex().items_center().justify_center();
        boxed = if self.checked {
            boxed.bg(p.accent.hsla()).text_color(p.on(Intent::Accent).hsla()).child(Icon::Check.xsmall())
        } else {
            boxed.border_1().border_color(p.border_strong.hsla()).bg(p.raised.hsla())
        };
        let checked = self.checked;
        let mut el = div()
            .id(self.id)
            .role(Role::CheckBox)
            .aria_label(self.label.clone())
            .aria_toggled(if checked { Toggled::True } else { Toggled::False })
            .test_support()
            .track_focus(&focus)
            .focus_ring(cx)
                        .rounded(px(3.))
            .flex()
            .items_center()
            .gap(Space::S2.px())
            .min_h(px(24.))
            .text_size(size)
            .line_height(line)
            .font_weight(weight)
            .font_family(face.family())
            .text_color(p.fg.hsla())
            .child(boxed)
            .children((!self.label_hidden).then_some(self.label));
        if let Some(reason) = self.disabled {
            el = el.opacity(0.45).tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(reason.clone()).build(window, cx)
            });
        } else if let Some(handler) = self.on_toggle {
            let keyboard = handler.clone();
            el = el.cursor_pointer().on_click(move |_, window, cx| handler(!checked, window, cx)).on_key_down(
                move |event, window, cx| {
                    // Space toggles a checkbox; Enter is left to the dialog's default button.
                    if crate::focus::is_press(event, &["space"]) {
                        cx.stop_propagation();
                        keyboard(!checked, window, cx);
                    }
                },
            );
        }
        el
    }
}

/// Mutually exclusive options in one row (Ents / Full, Low / Medium / High).
#[derive(IntoElement)]
pub struct Segmented {
    id: ElementId,
    label: SharedString,
    options: Vec<SharedString>,
    selected: usize,
    compact: bool,
    on_pick: Option<PickHandler>,
}

impl Segmented {
    /// `label` names the choice for accessibility ("Compile mode").
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, options: Vec<SharedString>, selected: usize) -> Self {
        Segmented { id: id.into(), label: label.into(), options, selected, compact: false, on_pick: None }
    }
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }
    pub fn on_pick(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Segmented {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (selected, count, keys) = (self.selected, self.options.len(), self.on_pick.clone());
        let focus = crate::focus::handle(&self.id, keys.is_some(), window, cx);
        let p = Theme::get(cx).palette;
        let height = if self.compact { px(24.) } else { px(28.) };
        let (size, line, _, face) = if self.compact { Text::Caption.metrics() } else { Text::Body.metrics() };
        let options = self.options.into_iter().enumerate().map(|(i, option)| {
            let selected = i == self.selected;
            let handler = self.on_pick.clone();
            let mut seg = div()
                .id(i)
                .role(Role::RadioButton)
                .aria_label(option.clone())
                .aria_selected(selected)
                .test_support()
                .h_full()
                .px(px(if self.compact { 8. } else { 10. }))
                .flex()
                .items_center()
                .text_color(if selected { p.accent.hsla() } else { p.muted.hsla() })
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .child(option);
            if i > 0 {
                seg = seg.border_l_1().border_color(p.border.hsla());
            }
            if selected {
                seg = seg.bg(p.accent.with_alpha(0.15).hsla());
            } else if let Some(handler) = handler {
                seg = seg.cursor_pointer().hover(move |s| s.bg(p.hover.hsla())).on_click(move |_, w, cx| handler(i, w, cx));
            }
            seg
        });
        div()
            .id(self.id)
            .role(Role::RadioGroup)
            .aria_label(self.label)
            .test_support()
            .track_focus(&focus)
            .focus_ring(cx)
                        // A radio group is one tab stop; the arrows pick within it, as in any Windows dialog.
            .on_key_down(move |event, window, cx| {
                let Some(pick) = &keys else { return };
                let next = match event.keystroke.key.as_str() {
                    "left" | "up" => selected.checked_sub(1),
                    "right" | "down" => (selected + 1 < count).then_some(selected + 1),
                    _ => return,
                };
                cx.stop_propagation();
                if let Some(next) = next {
                    pick(next, window, cx);
                }
            })
            .flex()
            .h(height)
            .rounded(Radius::Sm.px())
            .border_1()
            .border_color(p.border_strong.hsla())
            .bg(p.raised.hsla())
            .overflow_hidden()
            .text_size(size)
            .line_height(line)
            .font_family(face.family())
            .children(options)
    }
}

/// A small label: `MAP`, `MOD`, `Published`, `Active`.
#[derive(IntoElement)]
pub struct Badge {
    text: SharedString,
    intent: Option<Intent>,
}

impl Badge {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Badge { text: text.into(), intent: None }
    }
    pub fn intent(mut self, intent: Intent) -> Self {
        self.intent = Some(intent);
        self
    }
}

impl RenderOnce for Badge {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = &Theme::get(cx).palette;
        let (bg, fg) = match self.intent {
            Some(i) => (p.intent(i).with_alpha(0.16), p.intent(i)),
            None => (p.hover, p.muted),
        };
        let (_, _, _, face) = Text::MonoSmall.metrics();
        div()
            .flex_none()
            .self_center()
            .h(px(18.))
            .flex()
            .items_center()
            .px(px(5.))
            .rounded(Radius::Xs.px())
            .bg(bg.hsla())
            .text_color(fg.hsla())
            .text_size(px(10.5))
            .line_height(px(14.))
            .font_weight(gpui_kit::FontWeight::MEDIUM)
            .font_family(face.family())
            .child(self.text)
    }
}

/// A count that toggles a filter: "● 2 errors".
#[derive(IntoElement)]
pub struct FilterChip {
    id: ElementId,
    text: SharedString,
    intent: Intent,
    active: bool,
    enabled: bool,
    on_toggle: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}

impl FilterChip {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>, intent: Intent) -> Self {
        FilterChip { id: id.into(), text: text.into(), intent, active: false, enabled: true, on_toggle: None }
    }
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }
    /// An empty chip can't filter to anything unless it's the active filter (so it can be switched off).
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    pub fn on_toggle(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for FilterChip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let can_toggle = self.enabled && self.on_toggle.is_some();
        let focus = crate::focus::handle(&self.id, can_toggle, window, cx);
        let p = Theme::get(cx).palette;
        let color = p.intent(self.intent);
        let (size, line, _, face) = Text::Body.metrics();
        let mut el = div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.text.clone())
            .aria_toggled(if self.active { Toggled::True } else { Toggled::False })
            .test_support()
            .track_focus(&focus)
            .focus_ring(cx)
                        .h(px(24.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(Radius::Xs.px())
            .text_size(size)
            .line_height(line)
            .font_family(face.family())
            .font_weight(gpui_kit::FontWeight::MEDIUM)
            .text_color(if self.active { color.hsla() } else { p.fg.hsla() })
            .child(div().size(px(6.)).rounded_full().bg(color.hsla()))
            .child(self.text);
        if self.active {
            el = el.bg(color.with_alpha(0.15).hsla());
        }
        if !self.enabled {
            el = el.opacity(0.45);
        } else if let Some(handler) = self.on_toggle {
            let keyboard = handler.clone();
            el = el.cursor_pointer().hover(move |s| s.bg(p.hover.hsla())).on_click(move |_, w, cx| handler(w, cx)).on_key_down(
                move |event, window, cx| {
                    if crate::focus::is_press(event, &["enter", "space"]) {
                        cx.stop_propagation();
                        keyboard(window, cx);
                    }
                },
            );
        }
        el
    }
}

/// A live state with an action: "● Game running · Close".
#[derive(IntoElement)]
pub struct StatusPill {
    text: SharedString,
    intent: Intent,
    action: Option<crate::button::Button>,
}

impl StatusPill {
    pub fn new(text: impl Into<SharedString>, intent: Intent) -> Self {
        StatusPill { text: text.into(), intent, action: None }
    }
    pub fn action(mut self, button: crate::button::Button) -> Self {
        self.action = Some(button);
        self
    }
}

impl RenderOnce for StatusPill {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = &Theme::get(cx).palette;
        let color = p.intent(self.intent);
        let (size, line, _, face) = Text::Caption.metrics();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .h(px(22.))
            .pl(px(8.))
            .pr(px(if self.action.is_some() { 2. } else { 8. }))
            .rounded_full()
            .bg(color.with_alpha(0.15).hsla())
            .text_color(color.hsla())
            .text_size(size)
            .line_height(line)
            .font_family(face.family())
            .font_weight(gpui_kit::FontWeight::MEDIUM)
            .child(div().size(px(6.)).rounded_full().bg(color.hsla()))
            .child(self.text)
            .children(self.action)
    }
}

/// A keyboard shortcut, e.g. `Ctrl B`.
#[derive(IntoElement)]
pub struct Kbd {
    keys: SharedString,
}

impl Kbd {
    pub fn new(keys: impl Into<SharedString>) -> Self {
        Kbd { keys: keys.into() }
    }
}

impl RenderOnce for Kbd {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = &Theme::get(cx).palette;
        let (_, _, _, face) = Text::MonoSmall.metrics();
        div()
            .flex_none()
            .self_center()
            .h(px(18.))
            .flex()
            .items_center()
            .px(px(5.))
            .rounded(Radius::Xs.px())
            .border_1()
            .border_color(p.border_strong.hsla())
            .bg(p.card.hsla())
            .text_color(p.muted.hsla())
            .text_size(px(10.5))
            .line_height(px(14.))
            .font_family(face.family())
            .child(self.keys)
    }
}

/// The 2 px progress line along the top of the status bar. `None` is indeterminate (a short segment).
#[derive(IntoElement)]
pub struct ProgressLine {
    fraction: Option<f32>,
}

impl ProgressLine {
    pub fn new(fraction: Option<f32>) -> Self {
        ProgressLine { fraction }
    }
}

impl RenderOnce for ProgressLine {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = &Theme::get(cx).palette;
        let fill = div().h_full().bg(p.accent.hsla());
        let fill = match self.fraction {
            Some(f) => fill.w(relative(f.clamp(0.0, 1.0))),
            None => fill.w(relative(0.18)),
        };
        div().h(px(2.)).w_full().child(fill)
    }
}

/// A designed empty state: mark, title, one sentence, at most one action.
#[derive(IntoElement)]
pub struct EmptyState {
    id: ElementId,
    title: SharedString,
    message: Option<SharedString>,
    action: Option<crate::button::Button>,
}

impl EmptyState {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        EmptyState { id: id.into(), title: title.into(), message: None, action: None }
    }
    pub fn message(mut self, message: impl Into<SharedString>) -> Self {
        self.message = Some(message.into());
        self
    }
    pub fn action(mut self, button: crate::button::Button) -> Self {
        self.action = Some(button);
        self
    }
}

impl RenderOnce for EmptyState {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = &Theme::get(cx).palette;
        let mark = div()
            .size(px(96.))
            .rounded_full()
            .bg(p.sunken.hsla())
            .border_1()
            .border_color(p.border.hsla())
            .flex()
            .items_center()
            .justify_center()
            .text_color(p.muted.hsla())
            .child(crate::mark::mark(crate::mark::MarkSize::Large, cx));
        div()
            .id(self.id)
            .role(Role::Group)
            .aria_label(self.title.clone())
            .test_support()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(Space::S3.px())
            .child(mark)
            .child(crate::primitives::text(Text::Display, self.title))
            .children(self.message.map(|m| div().max_w(px(460.)).child(crate::primitives::text(Text::Body, m).fg(Fg::Muted))))
            .children(self.action)
    }
}
