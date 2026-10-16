//! Tools > Components… (BB-COMP-03/05/13): the Mod Tools apps installed for this game, the "Use directly" verdict,
//! and each component's update. The scan runs off the UI thread; a second open while one is opening is ignored.

use crate::guard::GuardedSpawn as _;
use std::rc::Rc;

use bb_updates::components::ComponentEvent;
use bb_updates::components::scan::{ComponentsReport, RowState};
use titanium::prelude::*;

use crate::updates::{APP_VERSION, Updates};
use crate::workbench::Workbench;

impl Workbench {
    pub(crate) fn open_components(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let updates = self.updates.clone();
        if updates.read(cx).components_scan.is_some() {
            return;
        }
        let Some(io) = updates.read(cx).component_io() else { return };
        let use_dragon = self.settings.read(cx).snapshot.use_dragon;
        let scan = cx.guarded_spawn(async move { io.scan(use_dragon, APP_VERSION) });
        let task = cx.spawn_in(window, {
            let updates = updates.clone();
            async move |_, cx| {
                let report = scan.await;
                cx.update(|window, cx| {
                    updates.update(cx, |u, _| u.components_scan = None);
                    show(Rc::new(report), updates.clone(), window, cx);
                })
                .ok();
            }
        });
        updates.update(cx, |u, _| u.components_scan = Some(task));
    }
}

fn show(report: Rc<ComponentsReport>, updates: Entity<Updates>, window: &mut Window, cx: &mut App) {
    titanium::overlay::open_dialog(window, cx, move |_, cx| {
        let u = updates.read(cx);
        let status = u.components_status();
        let status = if status.is_empty() {
            "Stock Library and Dragon are picked up automatically when they are installed.".to_string()
        } else {
            status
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
            let install = update.as_ref().filter(|u| u.can_install_now()).map(|item| {
                let (updates, id) = (updates.clone(), item.id().to_string());
                Button::new(SharedString::from(format!("update-{}", row.id)), "Update")
                    .kind(ButtonKind::Primary)
                    .size(ControlSize::Compact)
                    .on_click(move |_, _, cx| {
                        let id = Some(id.clone());
                        updates.update(cx, |u, cx| u.comp_event(ComponentEvent::Install { id }, cx));
                    })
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
        let check = updates.clone();
        DialogSpec::message("Components", body, "Close")
            .subtitle(format!("Installed for {}", report.install_path))
            .width(Width::Dialog560)
            .status(text(Text::Caption, status))
            .secondary("Check for updates", move |_, cx| check.update(cx, |u, cx| u.check_components(cx)))
    });
}
