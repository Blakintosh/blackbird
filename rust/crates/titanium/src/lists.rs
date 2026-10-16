//! Rows for tool windows and dialogs: a status `Glyph`, a selectable `ListRow`, the virtualised `VirtualRows`, and
//! the preflight `Banner` with its `CheckRow`s.

use std::ops::Range;
use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, UniformListScrollHandle, Window, div, px, uniform_list,
};

use crate::button::Button;
use crate::icon::Icon;
use crate::theme::{Fg, Intent, Theme};
use crate::tokens::{Radius, Space, Text};

type RowClick = Rc<dyn Fn(&mut Window, &mut App)>;

/// An icon in an intent colour that says a state: a finding's severity, a job's status.
///
/// # Use when
/// A row or label needs its state at a glance; the label is the tooltip and the accessible name.
/// # Don't use when
/// The state is the only colour on a large surface: use a `Banner` or `StatusPill`.
/// # Example
/// ```ignore
/// Glyph::new(Icon::Error, Some(Intent::Danger), "Blocker")
/// ```
#[derive(IntoElement)]
pub struct Glyph {
    icon: Icon,
    intent: Option<Intent>,
    label: SharedString,
}

impl Glyph {
    pub fn new(icon: Icon, intent: Option<Intent>, label: impl Into<SharedString>) -> Self {
        Glyph { icon, intent, label: label.into() }
    }
}

impl RenderOnce for Glyph {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = &Theme::get(cx).palette;
        let color = self.intent.map_or(p.subtle, |i| p.intent(i));
        let label = self.label.clone();
        div()
            .id(SharedString::from(format!("glyph-{}", self.label)))
            .role(Role::Image)
            .aria_label(self.label)
            .flex_none()
            .size(px(18.))
            .flex()
            .items_center()
            .justify_center()
            .text_color(color.hsla())
            .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(window, cx))
            .child(self.icon.small())
    }
}

/// One row of a list: a leading glyph, a title, a dim detail line, and trailing cells or buttons. Selected rows
/// take the accent tint.
///
/// # Use when
/// A list of items the user picks or acts on (export queue, findings, gallery images).
/// # Don't use when
/// The list is a tree with columns: use `TreeTable`.
/// # Example
/// ```ignore
/// ListRow::new(("job", i), "a.xmodel_bin").detail("C:\\exports").leading(glyph).selected(true)
/// ```
#[derive(IntoElement)]
pub struct ListRow {
    id: ElementId,
    title: SharedString,
    mono: bool,
    detail: Option<SharedString>,
    leading: Option<AnyElement>,
    trailing: Vec<AnyElement>,
    selected: bool,
    on_click: Option<RowClick>,
}

impl ListRow {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        ListRow {
            id: id.into(),
            title: title.into(),
            mono: false,
            detail: None,
            leading: None,
            trailing: Vec::new(),
            selected: false,
            on_click: None,
        }
    }
    /// The title in the data face (file names).
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }
    pub fn leading(mut self, leading: impl IntoElement) -> Self {
        self.leading = Some(leading.into_any_element());
        self
    }
    /// A trailing cell: a dim value ("3.4 KB"), or a button.
    pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing.push(trailing.into_any_element());
        self
    }
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    pub fn on_click(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ListRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = &Theme::get(cx).palette;
        let title_style = if self.mono { Text::Mono } else { Text::Body };
        let hover = p.hover.hsla();
        let mut row = div()
            .id(self.id)
            .role(Role::ListItem)
            .aria_label(self.title.clone())
            .aria_selected(self.selected)
            .test_support()
            .flex()
            .items_center()
            .gap(Space::S3.px())
            .w_full()
            .h_full()
            .px(Space::S3.px())
            .rounded(Radius::Sm.px())
            .children(self.leading)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(1.))
                    .child(crate::primitives::text(title_style, self.title).truncate())
                    .children(self.detail.map(|d| crate::primitives::text(Text::Caption, d).fg(Fg::Muted).truncate())),
            )
            .children(self.trailing);
        if self.selected {
            row = row.bg(p.accent.with_alpha(0.16).hsla());
        } else {
            row = row.hover(move |s| s.bg(hover));
        }
        if let Some(handler) = self.on_click {
            row = row.cursor_pointer().on_click(move |_, window, cx| handler(window, cx));
        }
        row
    }
}

/// How tall each row of a `VirtualRows` is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowHeight {
    /// 32 px: a title only.
    Single,
    /// 44 px: a title and a detail line.
    Double,
}

type RowsBuilder = Rc<dyn Fn(Range<usize>, &mut Window, &mut App) -> Vec<AnyElement>>;

/// A virtualised list of fixed-height rows: only the visible rows are built.
///
/// # Use when
/// A list that can grow past a screenful (findings, an export queue); usually of `ListRow`s.
/// # Don't use when
/// A handful of fixed items: compose them in a `vstack`.
/// # Example
/// ```ignore
/// VirtualRows::new("jobs", "Export queue", jobs.len(), RowHeight::Double, &scroll, move |range, _, cx| …)
/// ```
#[derive(IntoElement)]
pub struct VirtualRows {
    id: SharedString,
    label: SharedString,
    count: usize,
    height: RowHeight,
    scroll: UniformListScrollHandle,
    build: RowsBuilder,
}

impl VirtualRows {
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        count: usize,
        height: RowHeight,
        scroll: &UniformListScrollHandle,
        build: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<AnyElement> + 'static,
    ) -> Self {
        VirtualRows { id: id.into(), label: label.into(), count, height, scroll: scroll.clone(), build: Rc::new(build) }
    }
}

impl RenderOnce for VirtualRows {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let row_height = match self.height {
            RowHeight::Single => px(32.),
            RowHeight::Double => px(44.),
        };
        let build = self.build.clone();
        div()
            .id(self.id.clone())
            .role(Role::List)
            .aria_label(self.label)
            .test_support()
            .size_full()
            .p(Space::S1.px())
            .child(
                uniform_list(SharedString::from(format!("{}-rows", self.id)), self.count, move |range, window, cx| {
                    build(range, window, cx).into_iter().map(|row| div().h(row_height).child(row).into_any_element()).collect::<Vec<_>>()
                })
                .size_full()
                .track_scroll(&self.scroll),
            )
    }
}

/// One preflight row: severity glyph, a bold title, the sentence, and up to two fix buttons.
///
/// # Use when
/// A checklist row with a fix (Publish preflight, Setup Doctor).
/// # Don't use when
/// The row only reports: use `ListRow`.
/// # Example
/// ```ignore
/// CheckRow::new(("check", i), glyph, "Steam", "Steam isn't running.").action(Button::new("retry", "Try again"))
/// ```
#[derive(IntoElement)]
pub struct CheckRow {
    id: ElementId,
    glyph: Glyph,
    title: SharedString,
    detail: SharedString,
    tooltip: Option<SharedString>,
    actions: Vec<Button>,
}

impl CheckRow {
    pub fn new(id: impl Into<ElementId>, glyph: Glyph, title: impl Into<SharedString>, detail: impl Into<SharedString>) -> Self {
        CheckRow { id: id.into(), glyph, title: title.into(), detail: detail.into(), tooltip: None, actions: Vec::new() }
    }
    /// The technical detail (a path, Steam's words), on hover over the sentence.
    pub fn tooltip(mut self, tooltip: Option<impl Into<SharedString>>) -> Self {
        self.tooltip = tooltip.map(Into::into);
        self
    }
    pub fn action(mut self, button: Button) -> Self {
        self.actions.push(button);
        self
    }
}

impl RenderOnce for CheckRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = &Theme::get(cx).palette;
        let mut detail = div().id("detail").child(crate::primitives::text(Text::Caption, self.detail).fg(Fg::Muted));
        if let Some(tip) = self.tooltip {
            detail = detail.tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx));
        }
        div()
            .id(self.id)
            .role(Role::ListItem)
            .aria_label(self.title.clone())
            .test_support()
            .flex()
            .items_center()
            .gap(Space::S3.px())
            .py(Space::S2.px())
            .border_t_1()
            .border_color(p.border.hsla())
            .child(self.glyph)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(crate::primitives::text(Text::BodyStrong, self.title))
                    .child(detail),
            )
            .children(self.actions)
    }
}

/// A tinted summary over a list of `CheckRow`s, collapsible when nothing in it needs action.
///
/// # Use when
/// A dialog's preflight: one line that says whether the work can go ahead, with the rows that say why.
/// # Don't use when
/// A single transient message: use the dialog's inline status.
/// # Example
/// ```ignore
/// Banner::new("preflight", Intent::Danger, Icon::Error, "Can't publish · 1 issue to fix").rows(rows)
/// ```
#[derive(IntoElement)]
pub struct Banner {
    id: ElementId,
    intent: Intent,
    icon: Icon,
    summary: SharedString,
    rows: Vec<AnyElement>,
    show_rows: bool,
    toggle: Option<(bool, RowClick)>,
}

impl Banner {
    pub fn new(id: impl Into<ElementId>, intent: Intent, icon: Icon, summary: impl Into<SharedString>) -> Self {
        Banner { id: id.into(), intent, icon, summary: summary.into(), rows: Vec::new(), show_rows: true, toggle: None }
    }
    pub fn rows(mut self, rows: Vec<AnyElement>, show: bool) -> Self {
        self.rows = rows;
        self.show_rows = show;
        self
    }
    /// A Show/Hide details toggle; `expanded` says which way it points.
    pub fn toggle(mut self, expanded: bool, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.toggle = Some((expanded, Rc::new(handler)));
        self
    }
}

impl RenderOnce for Banner {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = &Theme::get(cx).palette;
        let color = p.intent(self.intent);
        let toggle = self.toggle.map(|(expanded, handler)| {
            let (icon, label) = if expanded { (Icon::ChevronDown, "Hide details") } else { (Icon::ChevronRight, "Show details") };
            crate::button::IconButton::new("banner-toggle", icon, label)
                .kind(crate::button::ButtonKind::Ghost)
                .on_click(move |_, window, cx| handler(window, cx))
        });
        div()
            .id(self.id)
            .role(Role::Group)
            .aria_label(self.summary.clone())
            .test_support()
            .flex()
            .flex_col()
            .rounded(Radius::Md.px())
            .border_1()
            .border_color(color.with_alpha(0.45).hsla())
            .bg(color.with_alpha(0.08).hsla())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(Space::S3.px())
                    .min_h(px(40.))
                    .pl(Space::S4.px())
                    .pr(Space::S2.px())
                    .child(div().text_color(color.hsla()).child(self.icon.kit()))
                    .child(div().flex_1().child(crate::primitives::text(Text::BodyStrong, self.summary)))
                    .children(toggle),
            )
            .children(
                (self.show_rows && !self.rows.is_empty())
                    .then(|| div().flex().flex_col().px(Space::S4.px()).pb(Space::S2.px()).children(self.rows)),
            )
    }
}
