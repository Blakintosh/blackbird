//! L3 `VirtualList`: a list that renders only its visible rows, for collections over 100 items.

use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::scroll::{Scrollbar, ScrollbarHandle as _, ScrollbarMode};
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, StatefulInteractiveElement, ParentElement, RenderOnce, Role, SharedString, Styled,
    TestSupportExt, UniformListScrollHandle, Window, div, px, uniform_list,
};

use crate::theme::Theme;
use crate::tokens::Text;

/// Frames a virtualised list with the vertical scrollbar every scrolling list in Titanium shows. It stays visible
/// while the rows overflow (Windows lists don't hide theirs), and drags or pages like any scrollbar.
///
/// The track is also an accessible scroll bar whose value says where the list is ("fits", or "120 of 1840 px"),
/// which screen readers announce and Chase scenarios check.
pub(crate) fn with_scrollbar(list: impl IntoElement, scroll: &UniformListScrollHandle) -> gpui_kit::Div {
    div()
        .relative()
        .size_full()
        .flex_1()
        .min_h(px(0.))
        .child(list)
        .child(
            div()
                .id("scrollbar")
                .absolute()
                .top_0()
                .right_0()
                .bottom_0()
                .w(px(10.))
                .role(Role::ScrollBar)
                .aria_label("Vertical scroll bar")
                .aria_value(scroll_position(scroll))
                .test_support(),
        )
        .child(Scrollbar::vertical(scroll).mode(ScrollbarMode::Always))
}

/// How many rows of `row_height` the list shows at once, at least 1: Page Up and Page Down move by this.
pub fn rows_per_page(scroll: &UniformListScrollHandle, row_height: f32) -> usize {
    let visible = f32::from(scroll.viewport_bounds().size.height);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let rows = (visible / row_height.max(1.)).floor() as usize;
    rows.max(1)
}

/// "fits" when every row is visible, otherwise how far down the list is: "120 of 1840 px". It reads the last
/// frame's layout, which is what is on screen.
fn scroll_position(scroll: &UniformListScrollHandle) -> SharedString {
    let viewport = scroll.viewport_bounds().size.height;
    let content = scroll.content_size().height;
    let range = content - viewport;
    if range <= px(0.5) {
        return "fits".into();
    }
    let down = -scroll.offset().y;
    format!("{:.0} of {:.0} px", f32::from(down.max(px(0.))), f32::from(range)).into()
}

type RowBuilder = Rc<dyn Fn(Range<usize>, &mut Window, &mut App) -> Vec<AnyElement>>;

/// How tall a list inside a dialog is. Lists in panels fill their parent instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListHeight {
    /// Fill the parent.
    Fill,
    /// 240 px: a short list in a dialog (Setup Doctor's checks).
    Short,
    /// 320 px: the main list of a dialog (the launch config's dvars).
    Medium,
}

impl ListHeight {
    fn px(self) -> Option<f32> {
        match self {
            ListHeight::Fill => None,
            ListHeight::Short => Some(240.),
            ListHeight::Medium => Some(320.),
        }
    }
}

/// A fixed height for every row, when rows shouldn't take the first row's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowHeight {
    /// 32 px: a title only.
    Single,
    /// 44 px: a title and a detail line.
    Double,
}

/// A virtualised list of rows of one height (the first row's). Rows come from a builder called with the visible
/// range, so a list of 10,000 rows costs what its visible rows cost.
///
/// # Use when
/// A collection can pass 100 items: search results, a dvar catalogue, asset lists.
/// # Don't use when
/// The list is short and fixed (use a `vstack`), it needs columns (use `DataTable`), or it's a tree (use `TreeTable`).
/// # Example
/// ```ignore
/// VirtualList::new("dvars", rows.len(), &scroll, move |range, _, cx| range.map(|i| row(i, cx)).collect())
///     .empty("No dvars set. Search above to add one.")
/// ```
#[derive(IntoElement)]
pub struct VirtualList {
    id: ElementId,
    count: usize,
    scroll: UniformListScrollHandle,
    rows: RowBuilder,
    height: ListHeight,
    empty: Option<SharedString>,
    label: Option<SharedString>,
    row_height: Option<RowHeight>,
}

impl VirtualList {
    pub fn new(
        id: impl Into<ElementId>,
        count: usize,
        scroll: &UniformListScrollHandle,
        rows: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<AnyElement> + 'static,
    ) -> Self {
        VirtualList {
            id: id.into(),
            count,
            scroll: scroll.clone(),
            rows: Rc::new(rows),
            height: ListHeight::Fill,
            empty: None,
            label: None,
            row_height: None,
        }
    }

    pub fn height(mut self, height: ListHeight) -> Self {
        self.height = height;
        self
    }

    /// The list's accessible name ("Export queue").
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn row_height(mut self, height: RowHeight) -> Self {
        self.row_height = Some(height);
        self
    }

    /// What the list says when it has no rows: one plain sentence, centred.
    pub fn empty(mut self, message: impl Into<SharedString>) -> Self {
        self.empty = Some(message.into());
        self
    }
}

impl RenderOnce for VirtualList {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = &Theme::get(cx).palette;
        let mut frame = div().w_full().flex().flex_col().overflow_hidden();
        frame = match self.height.px() {
            Some(h) => frame.h(px(h)),
            None => frame.size_full(),
        };
        if self.count == 0 {
            let (size, line, _, face) = Text::Body.metrics();
            return frame
                .items_center()
                .justify_center()
                .text_size(size)
                .line_height(line)
                .font_family(face.family())
                .text_color(p.subtle.hsla())
                .children(self.empty)
                .into_any_element();
        }
        let rows = self.rows.clone();
        let row_height = self.row_height.map(|h| match h {
            RowHeight::Single => px(32.),
            RowHeight::Double => px(44.),
        });
        let list = frame
            .child(with_scrollbar(
                uniform_list(self.id, self.count, move |range, window, cx| {
                    // Every row spans the list, so columns inside rows line up.
                    rows(range, window, cx)
                        .into_iter()
                        .map(|row| {
                            let cell = div().w_full();
                            match row_height {
                                Some(h) => cell.h(h).child(row).into_any_element(),
                                None => cell.child(row).into_any_element(),
                            }
                        })
                        .collect::<Vec<_>>()
                })
                .size_full()
                .track_scroll(&self.scroll),
                &self.scroll,
            ))
            .into_any_element();
        // A label makes the list a named list for accessibility and Chase ("Export queue").
        match self.label {
            Some(label) => div()
                .id(SharedString::from(format!("{label}-list")))
                .role(Role::List)
                .aria_label(label)
                .test_support()
                .size_full()
                .child(list)
                .into_any_element(),
            None => list,
        }
    }
}

pub fn stories() -> crate::story::Stories {
    use crate::primitives::{panel, text, vstack};
    use crate::story::Story;
    use crate::theme::{Fg, Surface};
    use crate::tokens::Space;

    vec![
        Story {
            name: "list/virtual-10k",
            render: |window, cx| {
                let scroll =
                    window.use_keyed_state("virtual-10k", cx, |_, _| UniformListScrollHandle::new()).read(cx).clone();
                panel(Surface::Card)
                    .fill()
                    .child(VirtualList::new("rows", 10_000, &scroll, |range, _, _| {
                        range
                            .map(|i| {
                                vstack()
                                    .pad_x(Space::S3)
                                    .pad_y(Space::S1_5)
                                    .child(text(Text::Mono, format!("dvar_{i:05}")))
                                    .child(text(Text::Caption, "A description in the subtle face").fg(Fg::Subtle))
                                    .into_any_element()
                            })
                            .collect()
                    }))
                    .into_any_element()
            },
        },
        Story {
            name: "list/empty",
            render: |window, cx| {
                let scroll =
                    window.use_keyed_state("virtual-empty", cx, |_, _| UniformListScrollHandle::new()).read(cx).clone();
                panel(Surface::Card)
                    .fill()
                    .child(
                        VirtualList::new("rows", 0, &scroll, |_, _, _| Vec::new())
                            .height(ListHeight::Medium)
                            .empty("No dvars set. Search above to add one."),
                    )
                    .into_any_element()
            },
        },
    ]
}
