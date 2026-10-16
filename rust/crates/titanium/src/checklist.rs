//! L3 `Checklist` rows: a status glyph, a title, a detail line and at most one action. Setup Doctor, First Run and
//! Workshop preflight use them.

use gpui_kit::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window, div, px,
};

use crate::button::Button;
use crate::icon::Icon;
use crate::primitives::text;
use crate::theme::{Fg, Theme};
use crate::tokens::{Space, Text};

/// What a check found. Each status has one glyph and one colour.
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
    /// Not checked yet (muted dot).
    Unknown,
}

impl CheckStatus {
    fn glyph(self) -> Icon {
        match self {
            CheckStatus::Passed => Icon::Check,
            CheckStatus::Missing => Icon::Close,
            CheckStatus::Optional => Icon::Minus,
            CheckStatus::Warning => Icon::Warning,
            CheckStatus::Unknown => Icon::Search,
        }
    }
}

/// A status glyph on its own, for a headline ("Black Ops III and the Mod Tools are ready").
///
/// # Use when
/// One line states an outcome and needs its colour cue.
/// # Don't use when
/// The status sits in a list of checks: use [`ChecklistRow`].
/// # Example
/// ```ignore
/// hstack().child(StatusGlyph::new(CheckStatus::Passed)).child(text(Text::BodyStrong, "Ready"))
/// ```
#[derive(IntoElement)]
pub struct StatusGlyph {
    status: CheckStatus,
}

impl StatusGlyph {
    pub fn new(status: CheckStatus) -> Self {
        StatusGlyph { status }
    }
}

impl RenderOnce for StatusGlyph {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = &Theme::get(cx).palette;
        let color = match self.status {
            CheckStatus::Passed => p.positive,
            CheckStatus::Missing => p.danger,
            CheckStatus::Warning => p.caution,
            CheckStatus::Optional | CheckStatus::Unknown => p.subtle,
        };
        div()
            .flex_none()
            .size(px(18.))
            .flex()
            .items_center()
            .justify_center()
            .text_color(color.hsla())
            .child(self.status.glyph().small())
    }
}

/// One check: glyph, title, a detail line (mono, trimmed, the full text in its tooltip) and an optional action.
///
/// # Use when
/// A list of checks with one fix each: Setup Doctor, Workshop preflight.
/// # Don't use when
/// The rows are data to pick from: use `VirtualList` or `DataTable`.
/// # Example
/// ```ignore
/// ChecklistRow::new("check-linker", CheckStatus::Missing, "Linker").detail("C:\\BO3\\bin\\linker_modtools.exe")
/// ```
#[derive(IntoElement)]
pub struct ChecklistRow {
    id: ElementId,
    status: CheckStatus,
    title: SharedString,
    detail: Option<SharedString>,
    status_text: Option<SharedString>,
    action: Option<Button>,
}

impl ChecklistRow {
    pub fn new(id: impl Into<ElementId>, status: CheckStatus, title: impl Into<SharedString>) -> Self {
        ChecklistRow { id: id.into(), status, title: title.into(), detail: None, status_text: None, action: None }
    }
    /// The second line: usually the path checked.
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }
    /// What the glyph means for this row ("Missing (required)"), its accessible value and tooltip.
    pub fn status_text(mut self, text: impl Into<SharedString>) -> Self {
        self.status_text = Some(text.into());
        self
    }
    pub fn action(mut self, button: Button) -> Self {
        self.action = Some(button);
        self
    }
}

impl RenderOnce for ChecklistRow {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let label = match &self.status_text {
            Some(s) => SharedString::from(format!("{}: {s}", self.title)),
            None => self.title.clone(),
        };
        let mut row = div()
            .id(self.id)
            .role(Role::ListItem)
            .aria_label(label)
            .test_support()
            .flex()
            .items_start()
            .gap(Space::S2.px())
            .px(Space::S2.px())
            .py(Space::S2.px())
            .child(div().pt(px(1.)).child(StatusGlyph::new(self.status)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(text(Text::Body, self.title))
                    .children(self.detail.map(|d| text(Text::MonoSmall, d).fg(Fg::Subtle).truncate())),
            )
            .children(self.action);
        if let Some(tip) = self.status_text {
            row = row
                .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx));
        }
        row
    }
}

pub fn stories() -> crate::story::Stories {
    use crate::primitives::{panel, vstack};
    use crate::story::Story;
    use crate::theme::Surface;

    vec![Story {
        name: "checklist/setup",
        render: |_, _| {
            panel(Surface::Card)
                .fill()
                .child(
                    vstack()
                        .pad(Space::S2)
                        .child(
                            ChecklistRow::new("c1", CheckStatus::Passed, "Game folder")
                                .detail("C:\\Steam\\steamapps\\common\\Call of Duty Black Ops III"),
                        )
                        .child(
                            ChecklistRow::new("c2", CheckStatus::Missing, "Linker")
                                .detail("C:\\BO3\\bin\\linker_modtools.exe")
                                .status_text("Missing (required)"),
                        )
                        .child(
                            ChecklistRow::new("c3", CheckStatus::Optional, "Export2Rust")
                                .detail("No path configured")
                                .status_text("Missing (optional)"),
                        )
                        .child(
                            ChecklistRow::new("c4", CheckStatus::Warning, "mods folder")
                                .action(Button::new("fix", "Browse…")),
                        ),
                )
                .into_any_element()
        },
    }]
}
