//! Tools > Components… (BB-COMP-03/05/13): the Mod Tools apps installed for this game, the "Use directly" verdict,
//! and each component's update. The dialog opens at once with a loader; the scan runs off the UI thread and fills it.
//! Runtime modules have their own dialog (`modules_dialog`).

use crate::guard::GuardedSpawn as _;
use std::rc::Rc;

use bb_updates::components::ComponentEvent;
use bb_updates::components::scan::RowState;
use titanium::prelude::*;

use crate::updates::{APP_VERSION, Updates};
use crate::workbench::Workbench;

impl Workbench {
    pub(crate) fn open_components(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let updates = self.updates.clone();
        let Some(io) = updates.read(cx).component_io() else { return };
        let (use_dragon, use_crucible) = {
            let settings = &self.settings.read(cx).snapshot;
            (settings.use_dragon, settings.use_crucible)
        };
        let scan = cx.guarded_spawn(async move {
            let crucible = bb_services::crucible_probe::component(&io.tools_path, use_crucible);
            io.scan(use_dragon, crucible.as_ref(), APP_VERSION)
        });
        let task = cx.spawn({
            let updates = updates.clone();
            async move |_, cx| {
                let report = scan.await;
                updates.update(cx, |u, cx| {
                    u.components_scan = None;
                    u.components_report = Some(Rc::new(report));
                    cx.notify();
                });
            }
        });
        updates.update(cx, |u, _| {
            u.components_scan = Some(task);
            u.components_report = None;
        });
        window.defer(cx, move |window, cx| show(updates, window, cx));
    }
}

/// While the scan runs: one line and the indeterminate progress line, in the card the rows will fill.
fn loading() -> Card {
    Card::new().child(
        vstack()
            .gap(Space::S2)
            .pad_x(Space::S3)
            .pad_y(Space::S4)
            .child(text(Text::Caption, "Checking what's installed…").fg(Fg::Muted))
            .child(ProgressLine::new(None)),
    )
}

fn show(updates: Entity<Updates>, window: &mut Window, cx: &mut App) {
    titanium::overlay::open_dialog(window, cx, move |_, cx| {
        let u = updates.read(cx);
        let check = updates.clone();
        let Some(report) = u.components_report.clone() else {
            return DialogSpec::message("Components", loading(), "Close")
                .subtitle(u.install_game().map(|g| format!("Installed for {g}")).unwrap_or_default())
                .width(Width::Dialog560)
                .secondary("Check for updates", move |_, cx| check.update(cx, |u, cx| u.check_components(cx)));
        };
        let status = u.comps.status_text();
        let status = if status.is_empty() {
            format!("Linker in use: {}.", if report.use_dragon { "Dragon" } else { "Stock" })
        } else {
            status.to_string()
        };
        let (title, intent) = if report.use_directly {
            ("Use directly is on", Intent::Positive)
        } else {
            ("Use directly is off", Intent::Caution)
        };
        let mut rows = vstack().gap(Space::S0);
        for (i, row) in report.rows.iter().enumerate() {
            let update = u.comps.find(row.id).cloned();
            let glyph = match row.state {
                RowState::Ready => Glyph::new(Icon::CircleCheck, Some(Intent::Positive), ""),
                RowState::Attention => Glyph::new(Icon::Warning, Some(Intent::Caution), ""),
                RowState::Missing => Glyph::new(Icon::CircleDashed, None, ""),
            };
            let install = update.as_ref().and_then(|item| item.install_text()).map(|label| {
                let (updates, id) = (updates.clone(), row.id);
                let button = Button::new(SharedString::from(format!("update-{id}")), label)
                    .kind(ButtonKind::Primary)
                    .size(ControlSize::Compact);
                match u.comps.row_blocked() {
                    Some(reason) => button.disabled(reason).show_reason(),
                    None => button.on_click(move |_, _, cx| {
                        let id = Some(id.to_string());
                        updates.update(cx, |u, cx| u.comp_event(ComponentEvent::Install { id }, cx));
                    }),
                }
            });
            // Get is hidden while an update shows.
            let get = row.action.filter(|_| update.is_none()).map(|(label, url)| {
                Button::new(SharedString::from(format!("get-{}", row.id)), label)
                    .kind(ButtonKind::Ghost)
                    .size(ControlSize::Compact)
                    .on_click(move |_, _, cx| cx.open_url(url))
            });
            if i > 0 {
                rows = rows.child(divider());
            }
            rows = rows.child(
                hstack()
                    .id(SharedString::from(format!("component-{}", row.id)))
                    .gap(Space::S3)
                    .pad_x(Space::S3)
                    .pad_y(Space::S2)
                    .child(glyph)
                    .child(
                        vstack()
                            .grow()
                            .gap(Space::S0_5)
                            .child(text(Text::BodyStrong, row.name))
                            .child(text(Text::MonoSmall, row.state_text.clone()).fg(Fg::Muted))
                            .children(update.as_ref().map(|item| text(Text::Caption, item.state_text())))
                            .child(text(Text::Caption, row.detail.clone()).fg(Fg::Muted)),
                    )
                    .child(vstack().gap(Space::S1).children(install).children(get)),
            );
        }
        let body = vstack()
            .gap(Space::S3)
            .child({
                let icon = match intent {
                    Intent::Positive => Icon::CircleCheck,
                    Intent::Caution => Icon::Warning,
                    Intent::Danger => Icon::Error,
                    _ => Icon::Info,
                };
                Banner::new("use-directly", intent, icon, title).message(report.use_directly_reason.clone())
            })
            .child(Card::new().child(rows));
        let scroll = vstack().max_height(ListHeight::Tall).scroll("components-scroll").child(body);
        DialogSpec::message("Components", scroll, "Close")
            .subtitle(format!("Installed for {}", report.install_path))
            .width(Width::Dialog560)
            .status(text(Text::Caption, status))
            .secondary("Check for updates", move |_, cx| check.update(cx, |u, cx| u.check_components(cx)))
    });
}
