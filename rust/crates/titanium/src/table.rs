//! Phase 0 spike: GPUI Kit's DataTable over 125,000 asset rows, the size of a full BO3 asset index.
//! It becomes Titanium's `DataTable` wrapper once the spike's numbers are in (docs/rust/plan.md 0.7).

use std::sync::OnceLock;

use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::{App, Context, IntoElement, SharedString, Window};

use crate::primitives::text;
use crate::theme::Fg;
use crate::tokens::Text;

pub const SPIKE_ROWS: usize = 125_000;

struct AssetRow {
    name: SharedString,
    kind: &'static str,
    gdt: SharedString,
    modified: SharedString,
}

/// Deterministic rows that look like a real asset index: `zm_castle_banner_c_04217`, `xmodel`, `zm_castle.gdt`.
fn rows() -> &'static [AssetRow] {
    static ROWS: OnceLock<Vec<AssetRow>> = OnceLock::new();
    ROWS.get_or_init(|| {
        const PREFIX: [&str; 6] = ["zm", "mp", "cp", "wpn", "fx", "p7"];
        const WORDS: [&str; 12] =
            ["castle", "banner", "bell", "torch", "crate", "door", "ray_gun", "lantern", "barrier", "statue", "gate", "pillar"];
        const KINDS: [&str; 8] = ["xmodel", "material", "image", "sound", "weapon", "fx", "xanim", "localize"];
        const GDTS: [&str; 5] = ["zm_castle.gdt", "zm_castle_props.gdt", "weapons_zm.gdt", "fx_castle.gdt", "sounds_zm.gdt"];
        (0..SPIKE_ROWS)
            .map(|i| AssetRow {
                name: format!("{}_{}_{}_{:05}", PREFIX[i % 6], WORDS[(i / 6) % 12], WORDS[(i / 72) % 12], i).into(),
                kind: KINDS[(i * 7) % 8],
                gdt: GDTS[(i * 3) % 5].into(),
                modified: format!("2026-{:02}-{:02}", 1 + (i % 12), 1 + (i % 28)).into(),
            })
            .collect()
    })
}

pub struct AssetTable;

impl TableDelegate for AssetTable {
    fn columns_count(&self, _: &App) -> usize {
        4
    }

    fn rows_count(&self, _: &App) -> usize {
        SPIKE_ROWS
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        match col_ix {
            0 => Column::new("name", "Asset").width(gpui_kit::px(360.)),
            1 => Column::new("kind", "Type").width(gpui_kit::px(110.)),
            2 => Column::new("gdt", "GDT").width(gpui_kit::px(200.)),
            _ => Column::new("modified", "Modified").width(gpui_kit::px(120.)),
        }
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(row) = rows().get(row_ix) else { return text(Text::Body, "") };
        match col_ix {
            0 => text(Text::Mono, row.name.clone()).truncate(),
            1 => text(Text::Body, row.kind).fg(Fg::Muted),
            2 => text(Text::Mono, row.gdt.clone()).fg(Fg::Muted).truncate(),
            _ => text(Text::Mono, row.modified.clone()).fg(Fg::Subtle),
        }
    }
}

pub fn stories() -> crate::story::Stories {
    use crate::primitives::panel;
    use crate::story::Story;
    use crate::theme::Surface;
    use gpui_kit::IntoElement as _;

    vec![Story {
        name: "table/assets-125k",
        render: |window, cx| {
            let state = window.use_keyed_state("assets-125k", cx, |window, cx| {
                TableState::new(AssetTable, window, cx).row_selectable(true).col_resizable(true)
            });
            panel(Surface::Card).id("assets").fill().child(DataTable::new(&state)).into_any_element()
        },
    }]
}
