//! Stories for rows, the preflight banner, thumbnails, the drop zone and the tool window frame.

use gpui_kit::IntoElement as _;

use crate::button::{Button, ButtonKind};
use crate::icon::Icon;
use crate::lists::{Banner, CheckRow, Glyph, ListRow};
use crate::media::{DropZone, ThumbSize, Thumbnail};
use crate::primitives::{text, vstack};
use crate::story::{Stories, Story};
use crate::theme::Intent;
use crate::tokens::{ControlSize, Space, Text};
use crate::tool_window::ToolShell;

pub fn stories() -> Stories {
    vec![
        Story {
            name: "lists/rows",
            render: |_, _| {
                vstack()
                    .gap(Space::S1)
                    .child(
                        ListRow::new("r1", "zm_castle_banner.xmodel_bin")
                            .mono()
                            .detail("C:\\exports\\castle")
                            .leading(Glyph::new(Icon::Check, Some(Intent::Positive), "Exported"))
                            .trailing(text(Text::Caption, "3.4 KB"))
                            .selected(true),
                    )
                    .child(
                        ListRow::new("r2", "Duplicate GDT asset")
                            .detail("Asset 'p7_banner' is defined again in castle.gdt")
                            .leading(Glyph::new(Icon::Warning, Some(Intent::Caution), "Warning"))
                            .trailing(Button::new("open", "Open").size(ControlSize::Compact)),
                    )
                    .child(ListRow::new("r3", "Queued file.bin").detail("C:\\exports").leading(Glyph::new(Icon::Minus, None, "Queued")))
                    .into_any_element()
            },
        },
        Story {
            name: "lists/banner",
            render: |_, _| {
                let rows = vec![
                    CheckRow::new("c1", Glyph::new(Icon::Error, Some(Intent::Danger), "Blocker"), "Steam", "Steam isn't running.")
                        .action(Button::new("retry", "Try again").size(ControlSize::Compact))
                        .into_any_element(),
                    CheckRow::new("c2", Glyph::new(Icon::Warning, Some(Intent::Caution), "Warning"), "Thumbnail", "No thumbnail is set.")
                        .into_any_element(),
                ];
                vstack()
                    .gap(Space::S3)
                    .child(Banner::new("b1", Intent::Danger, Icon::Error, "Can't publish \u{00B7} 1 issue to fix \u{00B7} 1 warning").rows(rows, true))
                    .child(Banner::new("b2", Intent::Caution, Icon::Warning, "Ready to publish \u{00B7} 1 warning").toggle(false, |_, _| {}))
                    .into_any_element()
            },
        },
        Story {
            name: "media/drop-and-thumbnail",
            render: |_, _| {
                vstack()
                    .gap(Space::S3)
                    .child(DropZone::new("drop", "Drop files here to queue them").action(Button::new("add", "Add files…")).on_drop(|_, _, _| {}))
                    .child(Thumbnail::new("thumb", None, ThumbSize::Large, "No thumbnail"))
                    .into_any_element()
            },
        },
        Story {
            name: "window/tool-shell",
            render: |_, _| {
                ToolShell::new("Project analysis")
                    .subtitle("Castle \u{00B7} 1 warning")
                    .body(text(Text::Body, "Findings go here."))
                    .status(text(Text::Caption, "Report copied"))
                    .button(Button::new("copy", "Copy report"))
                    .button(Button::new("close", "Close").kind(ButtonKind::Primary))
                    .into_any_element()
            },
        },
    ]
}
