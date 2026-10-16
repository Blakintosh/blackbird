//! L3 shell pieces: `TitleBar`, `Toolbar`, `StatusBar`, `Card`, and the resizable `VerticalSplit`.

use gpui_kit::component::TitleBar as KitTitleBar;
use gpui_kit::component::resizable::{ResizableState, resizable_panel, v_resizable};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, DragMoveEvent, ElementId, Entity, InteractiveElement as _, IntoElement, MouseButton,
    Bounds, ParentElement, Pixels, Render, RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _,
    Window, WindowOptions, div, px,
};

use crate::controls::ProgressLine;
use crate::theme::Theme;
use crate::tokens::{Radius, Space};

/// Window options for a Titanium window: our own title bar, Mica-friendly background.
/// The main window's options. With `mica` the window asks Windows for the Mica backdrop (only pass it when
/// Windows will grant it, so the window never shows as black glass; see `Theme::set_backdrop`).
pub fn window_options(mica: bool, placement: Option<WindowPlacement>, cx: &App) -> WindowOptions {
    let mut options = KitTitleBar::window_options();
    if mica {
        options.window_background = gpui_kit::WindowBackgroundAppearance::MicaBackdrop;
    }
    options.window_min_size = Some(gpui_kit::size(px(MIN_WINDOW.0), px(MIN_WINDOW.1)));
    let displays: Vec<Bounds<Pixels>> = cx.displays().iter().map(|d| d.visible_bounds()).collect();
    options.window_bounds = placement.and_then(|p| restore_bounds(p, &displays));
    options
}

/// The smallest the main window goes, as in the C# app.
pub const MIN_WINDOW: (f32, f32) = (880., 520.);

/// Where the main window was, as the settings file keeps it (`WindowWidth`, `WindowHeight`, `WindowX`, `WindowY`,
/// `WindowMaximized`), in GPUI's logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowPlacement {
    pub width: f64,
    pub height: f64,
    pub x: f64,
    pub y: f64,
    pub maximized: bool,
}

/// Where `window` is now. A maximized window reports the size and place it restores to (BB-SET-09).
pub fn placement(window: &Window) -> WindowPlacement {
    let (bounds, maximized) = match window.window_bounds() {
        gpui_kit::WindowBounds::Windowed(b) => (b, false),
        gpui_kit::WindowBounds::Maximized(b) | gpui_kit::WindowBounds::Fullscreen(b) => (b, true),
    };
    WindowPlacement {
        width: f64::from(f32::from(bounds.size.width)),
        height: f64::from(f32::from(bounds.size.height)),
        x: f64::from(f32::from(bounds.origin.x)),
        y: f64::from(f32::from(bounds.origin.y)),
        maximized,
    }
}

/// Where to reopen (BB-SET-09): the saved size if it's at least the minimum; the saved place only where the title
/// bar could still be grabbed (a point just inside its top-left) on some display, otherwise centred on the first
/// display; maximized if it closed maximized. `None` leaves it to Windows.
fn restore_bounds(p: WindowPlacement, displays: &[Bounds<Pixels>]) -> Option<gpui_kit::WindowBounds> {
    #[allow(clippy::cast_possible_truncation)]
    let (w, h, x, y) = (p.width as f32, p.height as f32, p.x as f32, p.y as f32);
    if w < MIN_WINDOW.0 || h < MIN_WINDOW.1 || !w.is_finite() || !h.is_finite() {
        return None;
    }
    let size = gpui_kit::size(px(w), px(h));
    let grab = gpui_kit::point(px(x + 120.), px(y + 16.));
    let origin = if x.is_finite() && y.is_finite() && displays.iter().any(|d| d.contains(&grab)) {
        gpui_kit::point(px(x), px(y))
    } else {
        let screen = displays.first()?;
        gpui_kit::point(screen.center().x - size.width / 2., screen.center().y - size.height / 2.)
    };
    let bounds = Bounds { origin, size };
    Some(if p.maximized { gpui_kit::WindowBounds::Maximized(bounds) } else { gpui_kit::WindowBounds::Windowed(bounds) })
}

#[cfg(test)]
mod placement_tests {
    use super::*;

    fn screen(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds { origin: gpui_kit::point(px(x), px(y)), size: gpui_kit::size(px(w), px(h)) }
    }

    fn at(x: f64, y: f64) -> WindowPlacement {
        WindowPlacement { width: 1200., height: 800., x, y, maximized: false }
    }

    fn origin(b: Option<gpui_kit::WindowBounds>) -> (f32, f32) {
        let Some(gpui_kit::WindowBounds::Windowed(b) | gpui_kit::WindowBounds::Maximized(b)) = b else { return (f32::NAN, f32::NAN) };
        (f32::from(b.origin.x), f32::from(b.origin.y))
    }

    #[test]
    fn bb_set_09_restores_where_the_title_bar_can_be_grabbed() {
        let one = [screen(0., 0., 1920., 1040.)];
        assert_eq!(origin(restore_bounds(at(300., 200.), &one)), (300., 200.));
        // A monitor left of the primary has negative coordinates and is still a place to restore to.
        let two = [screen(0., 0., 1920., 1040.), screen(-1600., 0., 1600., 860.)];
        assert_eq!(origin(restore_bounds(at(-1500., 100.), &two)), (-1500., 100.));
    }

    #[test]
    fn bb_set_09_centres_when_the_saved_place_is_gone() {
        // The monitor it was on has been unplugged: centred on what's left.
        let one = [screen(0., 0., 1920., 1040.)];
        assert_eq!(origin(restore_bounds(at(-1500., 100.), &one)), (360., 120.));
        // Only the very edge visible isn't enough to grab it.
        assert_eq!(origin(restore_bounds(at(1900., 100.), &one)), (360., 120.));
    }

    #[test]
    fn bb_set_09_keeps_maximized_and_ignores_impossible_sizes() {
        let one = [screen(0., 0., 1920., 1040.)];
        let max = WindowPlacement { maximized: true, ..at(100., 100.) };
        assert!(matches!(restore_bounds(max, &one), Some(gpui_kit::WindowBounds::Maximized(_))));
        assert!(restore_bounds(WindowPlacement { width: 300., ..at(100., 100.) }, &one).is_none());
        assert!(restore_bounds(WindowPlacement { height: f64::NAN, ..at(100., 100.) }, &one).is_none());
    }
}

/// The 32 px title bar: app mark, menus, then right-aligned slots, with caption buttons drawn by the platform
/// layer. The drag region is everything that isn't a control.
#[derive(IntoElement, Default)]
pub struct TitleBar {
    left: Vec<AnyElement>,
    right: Vec<AnyElement>,
}

impl TitleBar {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn left(mut self, child: impl IntoElement) -> Self {
        self.left.push(child.into_any_element());
        self
    }
    pub fn right(mut self, child: impl IntoElement) -> Self {
        self.right.push(child.into_any_element());
        self
    }
}

impl RenderOnce for TitleBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = &Theme::get(cx).palette;
        KitTitleBar::new().bg(p.base.hsla()).border_b_0().child(
            div()
                .flex()
                .items_center()
                .w_full()
                .h_full()
                .gap(px(2.))
                .pl(px(2.))
                .child(div().mr(px(6.)).text_color(p.fg.hsla()).child(crate::mark::mark(crate::mark::MarkSize::Small, cx)))
                .children(self.left)
                .child(div().flex_1())
                .children(self.right),
        )
    }
}

/// A row of ghost buttons under the title bar, with an optional divider between groups.
#[derive(IntoElement, Default)]
pub struct Toolbar {
    groups: Vec<Vec<AnyElement>>,
}

impl Toolbar {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn group(mut self, children: Vec<AnyElement>) -> Self {
        self.groups.push(children);
        self
    }
}

impl RenderOnce for Toolbar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = &Theme::get(cx).palette;
        let border = p.border_strong.hsla();
        let mut row = div().flex().flex_none().items_center().h(px(38.)).px(px(8.)).gap(px(2.));
        for (i, group) in self.groups.into_iter().enumerate() {
            if i > 0 {
                row = row.child(div().w(px(1.)).h(px(18.)).mx(px(6.)).bg(border));
            }
            row = row.children(group);
        }
        row
    }
}

/// A raised content region with a hairline border (`Surface::Card`, `Radius::Xl`).
#[derive(IntoElement)]
pub struct Card {
    children: Vec<AnyElement>,
    grow: bool,
    width: Option<f32>,
    pad: Option<Space>,
}

impl Card {
    pub fn new() -> Self {
        Card { children: Vec::new(), grow: false, width: None, pad: None }
    }
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }
    pub fn grow(mut self) -> Self {
        self.grow = true;
        self
    }
    pub fn width(mut self, width: crate::tokens::Width) -> Self {
        self.width = Some(width.px());
        self
    }
    pub fn pad(mut self, pad: Space) -> Self {
        self.pad = Some(pad);
        self
    }
}

impl Default for Card {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for Card {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = &Theme::get(cx).palette;
        let mut d = div()
            .flex()
            .flex_col()
            .min_w_0()
            .min_h_0()
            .bg(p.card.hsla())
            .border_1()
            .border_color(p.border.hsla())
            .rounded(Radius::Xl.px())
            .overflow_hidden();
        if self.grow {
            d = d.flex_1();
        }
        if let Some(w) = self.width {
            d = d.flex_none().w(px(w));
        }
        if let Some(pad) = self.pad {
            d = d.p(pad.px()).gap(Space::S2_5.px());
        }
        d.children(self.children)
    }
}

/// Two panes stacked with a hairline drag handle; the split is remembered by GPUI Kit's resizable state.
///
/// GPUI Kit's handle can be grabbed 4 px either side of its line. The split adds `SPLIT_REACH` more on each side,
/// so the seam is easy to catch; a drag there moves the same split the handle does.
#[derive(IntoElement)]
pub struct VerticalSplit {
    id: ElementId,
    top: AnyElement,
    bottom: AnyElement,
    top_height: f32,
}

impl VerticalSplit {
    pub fn new(id: impl Into<ElementId>, top: impl IntoElement, bottom: impl IntoElement, top_height: f32) -> Self {
        VerticalSplit { id: id.into(), top: top.into_any_element(), bottom: bottom.into_any_element(), top_height }
    }
}

/// The extra grab band on each side of the split's handle.
const SPLIT_REACH: f32 = 5.;
/// GPUI Kit's own band: its 1 px line with 4 px either side, starting 4 px above the seam.
const HANDLE_ABOVE: f32 = 4.;
const HANDLE_BAND: f32 = 9.;

/// A drag that started in one of the split's extra grab bands.
#[derive(Clone, Copy)]
struct SplitDrag;

/// Dragging the split shows nothing under the pointer; the panes move instead.
struct NoPreview;

impl Render for NoPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl RenderOnce for VerticalSplit {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = SharedString::from(format!("{:?}", self.id));
        let state = window.use_keyed_state(ElementId::from(SharedString::from(format!("{key}-split"))), cx, |_, _| ResizableState::default());
        // Where the pointer and the seam were when a band was pressed. GPUI starts the drag a few pixels later, so
        // the seam follows the pointer's movement from the press rather than from the drag's start.
        let pressed: Entity<(Pixels, Pixels)> =
            window.use_keyed_state(ElementId::from(SharedString::from(format!("{key}-pressed"))), cx, |_, _| (px(0.), px(0.)));
        let seam = state.read(cx).sizes().first().copied().unwrap_or(px(self.top_height));
        let band = |id: &'static str, from_seam: f32| {
            let (state, pressed) = (state.clone(), pressed.clone());
            div()
                .id(id)
                .test_support()
                .absolute()
                .left_0()
                .right_0()
                .top(seam + px(from_seam))
                .h(px(SPLIT_REACH))
                .occlude()
                .cursor_row_resize()
                .on_mouse_down(MouseButton::Left, move |e, _, cx| {
                    let seam = state.read(cx).sizes().first().copied().unwrap_or(seam);
                    pressed.update(cx, |p, _| *p = (e.position.y, seam));
                })
                .on_drag(SplitDrag, |_, _, _, cx| cx.new(|_| NoPreview))
        };
        let resize = {
            let (state, pressed) = (state.clone(), pressed.clone());
            move |e: &DragMoveEvent<SplitDrag>, window: &mut Window, cx: &mut App| {
                let (pointer, seam) = *pressed.read(cx);
                let top = seam + (e.event.position.y - pointer);
                state.update(cx, |s, cx| s.resize_panel(0, top, window, cx));
            }
        };
        div()
            .id(self.id.clone())
            .relative()
            .size_full()
            .on_drag_move(resize)
            .child(
                v_resizable(self.id)
                    .with_state(&state)
                    .child(resizable_panel().size(px(self.top_height)).size_range(px(160.)..px(900.)).child(self.top))
                    .child(resizable_panel().child(self.bottom)),
            )
            .child(band("split-reach-above", -HANDLE_ABOVE - SPLIT_REACH))
            .child(band("split-reach-below", HANDLE_BAND - HANDLE_ABOVE))
            // The seam itself, for screen readers and Chase: a splitter whose value is the top pane's height.
            .child(
                div()
                    .id("split-seam")
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(seam)
                    .h(px(1.))
                    .role(Role::Splitter)
                    .aria_label("Resize the panes")
                    .aria_value(format!("{:.0} px", f32::from(seam)))
                    .test_support(),
            )
    }
}

/// The 34 px status bar: progress line on top, live status on the left, last result on the right.
#[derive(IntoElement)]
pub struct StatusBar {
    progress: Option<Option<f32>>,
    left: Vec<AnyElement>,
    message: Option<SharedString>,
    right: Option<SharedString>,
}

impl StatusBar {
    pub fn new() -> Self {
        StatusBar { progress: None, left: Vec::new(), message: None, right: None }
    }
    /// `Some(None)` = indeterminate, `Some(Some(f))` = determinate, `None` = idle (the line's space is kept).
    pub fn progress(mut self, progress: Option<Option<f32>>) -> Self {
        self.progress = progress;
        self
    }
    pub fn left(mut self, child: impl IntoElement) -> Self {
        self.left.push(child.into_any_element());
        self
    }
    /// The live status line ("Ready", "Building · 0:12"), after any `left` items. It's the bar's accessible value,
    /// so screen readers and Chase read it.
    pub fn message(mut self, text: impl Into<SharedString>) -> Self {
        self.message = Some(text.into());
        self
    }
    pub fn right(mut self, text: impl Into<SharedString>) -> Self {
        self.right = Some(text.into());
        self
    }
}

impl Default for StatusBar {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for StatusBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = &Theme::get(cx).palette;
        let line = match self.progress {
            Some(fraction) => ProgressLine::new(fraction).into_any_element(),
            None => div().h(px(2.)).into_any_element(),
        };
        let message = self.message.clone();
        div()
            .id("status-bar")
            .role(Role::Status)
            .aria_label("Status")
            .aria_value(self.message.unwrap_or_default())
            .test_support()
            .flex()
            .flex_col()
            .flex_none()
            .border_t_1()
            .border_color(p.border.hsla())
            .child(line)
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(32.))
                    .px(px(12.))
                    .gap(px(10.))
                    .children(self.left)
                    .children(message.map(|m| crate::primitives::text(crate::tokens::Text::Body, m)))
                    .child(div().flex_1())
                    .children(self.right.map(|r| div().text_color(p.muted.hsla()).child(r))),
            )
    }
}
