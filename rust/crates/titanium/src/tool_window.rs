//! Modeless tool windows (Project analysis, Export2Rust): `open_tool_window` and the `ToolShell` anatomy, which is
//! the dialog anatomy in a window of its own: header (title, subtitle), body, footer with the status on the left
//! and the buttons on the right.

use gpui_kit::component::TitleBar as KitTitleBar;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, Bounds, Entity, IntoElement, ParentElement, Render, RenderOnce, SharedString,
    Styled, Window, WindowBounds, WindowOptions, div, px, size,
};

use crate::theme::{Fg, Theme};
use crate::tokens::{Space, Text};

/// Opens a resizable tool window of `width` × `height` (never below `min`), centred on the primary display.
pub fn open_tool_window<V: Render>(
    title: impl Into<SharedString>,
    (width, height): (f32, f32),
    min: (f32, f32),
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> anyhow::Result<(AnyWindowHandle, Entity<V>)> {
    let title = title.into();
    let mut options: WindowOptions = KitTitleBar::window_options();
    if let Some(bar) = options.titlebar.as_mut() {
        bar.title = Some(title);
    }
    options.window_bounds = Some(WindowBounds::Windowed(Bounds::centered(None, size(px(width), px(height)), cx)));
    options.window_min_size = Some(size(px(min.0), px(min.1)));
    gpui_kit::open_window(options, cx, build)
}

/// The frame of a tool window.
///
/// # Use when
/// A modeless window that does one job beside the main window.
/// # Don't use when
/// A short form that blocks until done: use a `Dialog`.
/// # Example
/// ```ignore
/// ToolShell::new("Project analysis").subtitle("Castle · 1 warning").body(list).status(text).button(close)
/// ```
#[derive(IntoElement)]
pub struct ToolShell {
    title: SharedString,
    subtitle: Option<SharedString>,
    body: Option<AnyElement>,
    status: Option<AnyElement>,
    buttons: Vec<AnyElement>,
}

impl ToolShell {
    pub fn new(title: impl Into<SharedString>) -> Self {
        ToolShell { title: title.into(), subtitle: None, body: None, status: None, buttons: Vec::new() }
    }
    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        let subtitle = subtitle.into();
        self.subtitle = (!subtitle.is_empty()).then_some(subtitle);
        self
    }
    pub fn body(mut self, body: impl IntoElement) -> Self {
        self.body = Some(body.into_any_element());
        self
    }
    /// The footer's left side: a status line, a progress line, or an error.
    pub fn status(mut self, status: impl IntoElement) -> Self {
        self.status = Some(status.into_any_element());
        self
    }
    /// A footer button, in order (primary first).
    pub fn button(mut self, button: impl IntoElement) -> Self {
        self.buttons.push(button.into_any_element());
        self
    }
}

impl RenderOnce for ToolShell {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = &Theme::get(cx).palette;
        let bar = KitTitleBar::new().bg(p.base.hsla()).border_b_0().child(
            div()
                .flex()
                .items_center()
                .gap(Space::S2.px())
                .pl(px(2.))
                .text_color(p.muted.hsla())
                .child(crate::mark::mark(crate::mark::MarkSize::Small, cx))
                .child(crate::primitives::text(Text::Caption, self.title.clone()).fg(Fg::Muted)),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.overlay.hsla())
            .text_color(p.fg.hsla())
            .child(bar)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .px(Space::S6.px())
                    .pt(Space::S3.px())
                    .pb(Space::S4.px())
                    .child(crate::primitives::text(Text::Title, self.title))
                    .children(self.subtitle.map(|s| crate::primitives::text(Text::Body, s).fg(Fg::Muted).truncate())),
            )
            .child(div().flex().flex_col().flex_1().min_h_0().px(Space::S6.px()).children(self.body))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(Space::S2.px())
                    .mt(Space::S4.px())
                    .px(Space::S6.px())
                    .py(Space::S4.px())
                    .border_t_1()
                    .border_color(p.border.hsla())
                    .child(div().flex().items_center().flex_1().min_w_0().gap(Space::S3.px()).children(self.status))
                    .children(self.buttons),
            )
    }
}
