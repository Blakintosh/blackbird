//! Rows for tool windows and dialogs: a status `Glyph`, a selectable `ListRow`, and the `Banner` with its `CheckRow`s
//! (Publish preflight, Setup Doctor, Components). Long lists go in `VirtualList`.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window, div, px,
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
    /// An icon in an intent colour; `label` ("" for none) is its tooltip and accessible name.
    pub fn new(icon: Icon, intent: Option<Intent>, label: impl Into<SharedString>) -> Self {
        Glyph { icon, intent, label: label.into() }
    }

    /// A check's outcome: each status has one glyph and one colour.
    pub fn status(status: CheckStatus) -> Self {
        let (icon, intent, label) = match status {
            CheckStatus::Passed => (Icon::Check, Some(Intent::Positive), "Found"),
            CheckStatus::Missing => (Icon::Close, Some(Intent::Danger), "Missing"),
            CheckStatus::Optional => (Icon::Minus, None, "Optional"),
            CheckStatus::Warning => (Icon::Warning, Some(Intent::Caution), "Needs attention"),
            CheckStatus::Unknown => (Icon::Search, None, "Not checked yet"),
        };
        Glyph::new(icon, intent, label)
    }

    /// Says what the glyph means here ("Missing (required)").
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }
}

/// What a check found (Setup Doctor, First Run).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckStatus {
    /// In place (green check).
    Passed,
    /// A required item is missing (rose cross): it blocks.
    Missing,
    /// An optional item is missing (muted dash): it doesn't block.
    Optional,
    /// Found, but something needs attention (amber triangle).
    Warning,
    /// Not checked yet (muted).
    Unknown,
}

impl RenderOnce for Glyph {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = &Theme::get(cx).palette;
        let color = self.intent.map_or(p.subtle, |i| p.intent(i));
        let label = self.label.clone();
        let el = div()
            .id(SharedString::from(format!("glyph-{}", self.label)))
            .role(Role::Image)
            .aria_label(self.label.clone())
            .flex_none()
            .size(px(18.))
            .flex()
            .items_center()
            .justify_center()
            .text_color(color.hsla())
            .child(self.icon.small());
        if label.is_empty() {
            el
        } else {
            el.tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(window, cx))
        }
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
    mono: bool,
    actions: Vec<Button>,
}

impl CheckRow {
    pub fn new(id: impl Into<ElementId>, glyph: Glyph, title: impl Into<SharedString>, detail: impl Into<SharedString>) -> Self {
        CheckRow { id: id.into(), glyph, title: title.into(), detail: detail.into(), tooltip: None, mono: false, actions: Vec::new() }
    }
    /// The detail is a path or a name: mono, one line, cut at the end.
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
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
        let detail_text = if self.mono {
            crate::primitives::text(Text::MonoSmall, self.detail).fg(Fg::Subtle).truncate()
        } else {
            crate::primitives::text(Text::Caption, self.detail).fg(Fg::Muted)
        };
        let mut detail = div().id("detail").min_w_0().child(detail_text);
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
    message: Option<SharedString>,
    rows: Vec<AnyElement>,
    show_rows: bool,
    toggle: Option<(bool, RowClick)>,
}

impl Banner {
    pub fn new(id: impl Into<ElementId>, intent: Intent, icon: Icon, summary: impl Into<SharedString>) -> Self {
        Banner { id: id.into(), intent, icon, summary: summary.into(), message: None, rows: Vec::new(), show_rows: true, toggle: None }
    }
    /// The reason under the summary ("Dragon isn't installed…").
    pub fn message(mut self, message: impl Into<SharedString>) -> Self {
        self.message = Some(message.into());
        self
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
                    .child(
                        div()
                            .flex_1()
                            .py(Space::S2.px())
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(crate::primitives::text(Text::BodyStrong, self.summary))
                            .children(self.message.map(|m| crate::primitives::text(Text::Caption, m).fg(Fg::Muted))),
                    )
                    .children(toggle),
            )
            .children(
                (self.show_rows && !self.rows.is_empty())
                    .then(|| div().flex().flex_col().px(Space::S4.px()).pb(Space::S2.px()).children(self.rows)),
            )
    }
}
