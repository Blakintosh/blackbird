//! L1 primitives: the only layout app code has. They take tokens, never lengths or colours, and they
//! don't expose GPUI's `Styled` surface.

use gpui_kit::{
    AnyElement, App, Div, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    TestSupportExt, Window, div,
};

use crate::theme::{Border, Fg, Surface, Theme};
use crate::tokens::{Radius, Space, Text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
    Stretch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Justify {
    Start,
    Center,
    End,
    Between,
}

/// A flex row or column. Create with [`vstack`] or [`hstack`].
///
/// # Use when
/// Arranging children with a token gap and padding.
/// # Don't use when
/// You need a coloured or bordered region: use [`panel`].
/// # Example
/// ```ignore
/// vstack().gap(Space::S2).pad(Space::S4).child(text(Text::Body, "Hello"))
/// ```
#[derive(IntoElement)]
pub struct Stack {
    vertical: bool,
    gap: Space,
    pad_x: Space,
    pad_y: Space,
    align: Option<Align>,
    justify: Option<Justify>,
    grow: bool,
    fill: bool,
    surface: Option<Surface>,
    border: Option<Border>,
    radius: Option<Radius>,
    width: Option<crate::tokens::Width>,
    id: Option<ElementId>,
    children: Vec<AnyElement>,
}

pub fn vstack() -> Stack {
    Stack::new(true)
}

pub fn hstack() -> Stack {
    Stack::new(false)
}

/// A stack with a surface behind it: cards, wells, bars.
pub fn panel(surface: Surface) -> Stack {
    let mut stack = Stack::new(true);
    stack.surface = Some(surface);
    stack
}

impl Stack {
    fn new(vertical: bool) -> Self {
        Stack {
            vertical,
            gap: Space::S0,
            pad_x: Space::S0,
            pad_y: Space::S0,
            align: None,
            justify: None,
            grow: false,
            fill: false,
            surface: None,
            border: None,
            radius: None,
            width: None,
            id: None,
            children: Vec::new(),
        }
    }

    pub fn gap(mut self, gap: Space) -> Self {
        self.gap = gap;
        self
    }
    pub fn pad(mut self, pad: Space) -> Self {
        self.pad_x = pad;
        self.pad_y = pad;
        self
    }
    pub fn pad_x(mut self, pad: Space) -> Self {
        self.pad_x = pad;
        self
    }
    pub fn pad_y(mut self, pad: Space) -> Self {
        self.pad_y = pad;
        self
    }
    pub fn align(mut self, align: Align) -> Self {
        self.align = Some(align);
        self
    }
    pub fn justify(mut self, justify: Justify) -> Self {
        self.justify = Some(justify);
        self
    }
    /// Take the remaining space along the parent's axis.
    pub fn grow(mut self) -> Self {
        self.grow = true;
        self
    }
    /// Fill the parent in both directions.
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }
    pub fn border(mut self, border: Border) -> Self {
        self.border = Some(border);
        self
    }
    pub fn radius(mut self, radius: Radius) -> Self {
        self.radius = Some(radius);
        self
    }
    /// A fixed width from the `Width` scale (a value column, an icon slot); it doesn't shrink.
    pub fn width(mut self, width: crate::tokens::Width) -> Self {
        self.width = Some(width);
        self
    }
    /// Give the stack an id so Chase can find it (`#id`).
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }
    pub fn children(mut self, children: impl IntoIterator<Item = impl IntoElement>) -> Self {
        self.children.extend(children.into_iter().map(IntoElement::into_any_element));
        self
    }

    fn styled(self, cx: &App) -> (Div, Option<ElementId>, Vec<AnyElement>) {
        let palette = &Theme::get(cx).palette;
        let mut d = div().flex().gap(self.gap.px()).px(self.pad_x.px()).py(self.pad_y.px());
        d = if self.vertical { d.flex_col() } else { d.flex_row() };
        d = match self.align {
            Some(Align::Start) => d.items_start(),
            Some(Align::Center) => d.items_center(),
            Some(Align::End) => d.items_end(),
            Some(Align::Stretch) | None => d,
        };
        d = match self.justify {
            Some(Justify::Start) | None => d,
            Some(Justify::Center) => d.justify_center(),
            Some(Justify::End) => d.justify_end(),
            Some(Justify::Between) => d.justify_between(),
        };
        if self.grow {
            d = d.flex_1().min_w_0().min_h_0();
        }
        if self.fill {
            d = d.size_full();
        }
        if let Some(surface) = self.surface {
            d = d.bg(Theme::hsla(Theme::get(cx).surface_color(surface)));
        }
        if let Some(border) = self.border {
            d = d.border_1().border_color(Theme::hsla(palette.border(border)));
        }
        if let Some(width) = self.width {
            d = d.flex_none().w(gpui_kit::px(width.px()));
        }
        if let Some(radius) = self.radius {
            d = d.rounded(radius.px());
        }
        (d, self.id, self.children)
    }
}

impl RenderOnce for Stack {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let (d, id, children) = self.styled(cx);
        match id {
            Some(id) => d.id(id).test_support().children(children).into_any_element(),
            None => d.children(children).into_any_element(),
        }
    }
}

/// Text in a token style and colour.
#[derive(IntoElement)]
pub struct Label {
    style: Text,
    fg: Fg,
    content: SharedString,
    truncate: bool,
}

pub fn text(style: Text, content: impl Into<SharedString>) -> Label {
    Label { style, fg: Fg::Default, content: content.into(), truncate: false }
}

impl Label {
    pub fn fg(mut self, fg: Fg) -> Self {
        self.fg = fg;
        self
    }
    /// One line, ending in an ellipsis when it doesn't fit.
    pub fn truncate(mut self) -> Self {
        self.truncate = true;
        self
    }
}

impl RenderOnce for Label {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = &Theme::get(cx).palette;
        let (size, line, weight, face) = self.style.metrics();
        let mut d = div()
            .text_size(size)
            .line_height(line)
            .font_weight(weight)
            .font_family(face.family())
            .text_color(Theme::hsla(palette.fg(self.fg)));
        if self.truncate {
            d = d.truncate();
        }
        d.child(self.content)
    }
}

/// A 1 px hairline across a vertical stack.
#[derive(IntoElement)]
pub struct Divider;

pub fn divider() -> Divider {
    Divider
}

impl RenderOnce for Divider {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = &Theme::get(cx).palette;
        div().h(gpui_kit::px(1.)).w_full().bg(Theme::hsla(palette.border(Border::Default)))
    }
}

/// Pushes siblings apart in a stack.
#[derive(IntoElement)]
pub struct Spacer;

pub fn spacer() -> Spacer {
    Spacer
}

impl RenderOnce for Spacer {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div().flex_1()
    }
}

/// A focusable region that receives actions (keyboard shortcuts). It lays out like a filled vertical stack and
/// exposes no styling: only a key context, a focus handle and action handlers.
#[derive(IntoElement)]
pub struct KeyScope {
    inner: Div,
}

pub fn key_scope(context: &'static str, focus: &gpui_kit::FocusHandle) -> KeyScope {
    KeyScope { inner: div().key_context(context).track_focus(focus).size_full().flex().flex_col() }
}

impl KeyScope {
    pub fn on_action<A: gpui_kit::Action>(mut self, handler: impl Fn(&A, &mut Window, &mut App) + 'static) -> Self {
        self.inner = self.inner.on_action(handler);
        self
    }
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.inner = self.inner.child(child);
        self
    }
}

impl RenderOnce for KeyScope {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.inner
    }
}
