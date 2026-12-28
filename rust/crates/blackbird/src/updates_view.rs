//! The title bar's two update chips and their flyouts (BB-UPD-03, BB-COMP-11), and Help > Updates (BB-COMP-12).
//! Every word comes from the bb-updates reducers, which hold the C# copy.

use bb_updates::app::{UpdateEvent, UpdateState};
use bb_updates::components::ComponentEvent;
use titanium::prelude::*;

use crate::settings_model::SettingsModel;
use crate::updates::{Updates, UpdatesEvent};

/// A click handler that sends `event` to Blackbird's updater.
fn on_app<E: ?Sized>(
    updates: &Entity<Updates>,
    event: fn() -> UpdateEvent,
) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    let updates = updates.clone();
    move |_, _, cx| updates.update(cx, |u, cx| u.app_event(event(), cx))
}

/// A click handler that sends `event` to the components' updater.
fn on_comp<E: ?Sized>(
    updates: &Entity<Updates>,
    event: fn() -> ComponentEvent,
) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    let updates = updates.clone();
    move |_, _, cx| updates.update(cx, |u, cx| u.comp_event(event(), cx))
}

#[allow(clippy::cast_possible_truncation)]
fn fraction(value: f64) -> f32 {
    value as f32
}

/// Blackbird's own update chip, while there is an update for the user.
pub fn app_chip(updates: &Entity<Updates>, cx: &App) -> Option<UpdateChip> {
    let u = updates.read(cx);
    let app = &u.app;
    if !app.is_shown() {
        return None;
    }
    let glyph = if app.is_failed() {
        (Icon::Warning, Some(Intent::Caution))
    } else {
        (Icon::Download, app.is_pending().then_some(Intent::Accent))
    };
    let (open_handle, content_handle) = (updates.clone(), updates.clone());
    Some(
        UpdateChip::new("update-chip", app.chip_text())
            .glyph(glyph.0, glyph.1)
            .tooltip(app.title())
            .open(u.app_open)
            .on_open_change(move |open, _, cx| open_handle.update(cx, |u, cx| u.set_app_open(open, cx)))
            .content(move |_, cx| app_flyout(&content_handle, cx).into_any_element()),
    )
}

fn app_flyout(updates: &Entity<Updates>, cx: &mut App) -> impl IntoElement {
    let app = updates.read(cx).app.clone();
    let send = |event: fn() -> UpdateEvent| on_app(updates, event);
    let state = app.state();
    let header = hstack()
        .gap(Space::S2)
        .children(app.is_failed().then(|| Glyph::new(Icon::Warning, Some(Intent::Caution), "Failed")))
        .child(
            vstack()
                .gap(Space::S0_5)
                .child(text(Text::Subhead, app.title()))
                .children((!app.detail().is_empty()).then(|| text(Text::Caption, app.detail()).fg(Fg::Muted))),
        );
    let progress = (state == UpdateState::Downloading).then(|| ProgressLine::new(app.progress().map(fraction)));
    let notes = app.has_release_link().then(|| {
        let page = app.release().map(|r| r.page_url.clone()).unwrap_or_default();
        vstack()
            .gap(Space::S0_5)
            .children((!app.notes().is_empty()).then(|| text(Text::Caption, app.notes().to_string()).fg(Fg::Muted)))
            .child(
                hstack().child(
                    Button::new("update-notes", "Release notes")
                        .kind(ButtonKind::Ghost)
                        .size(ControlSize::Compact)
                        .on_click(move |_, _, cx| cx.open_url(&page)),
                ),
            )
    });
    let blocked = app
        .is_install_blocked()
        .then(|| text(Text::Caption, app.blocked_reason().unwrap_or("").to_string()).fg(Fg::Muted));
    let actions = app.has_actions().then(|| {
        let installer = app.has_installer_link().then(|| {
            let url = app.installer_url().unwrap_or("").to_string();
            Button::new("update-installer", app.installer_link_text())
                .kind(ButtonKind::Ghost)
                .size(ControlSize::Compact)
                .on_click(move |_, _, cx| cx.open_url(&url))
        });
        let why = app.blocked_reason().map(str::to_string);
        let gate = |b: Button| match (&why, app.install_enabled()) {
            (_, true) => b,
            (Some(reason), false) => b.disabled(reason.clone()),
            (None, false) => b.busy(true),
        };
        let restart = {
            let updates = updates.clone();
            move |_: &_, _: &mut Window, cx: &mut App| updates.update(cx, |_, cx| cx.emit(UpdatesEvent::Restart))
        };
        hstack()
            .gap(Space::S2)
            .align(Align::Center)
            .children(installer)
            .child(spacer())
            .children(
                app.can_retry().then(|| Button::new("update-retry", "Retry").on_click(send(|| UpdateEvent::Retry))),
            )
            .children((state == UpdateState::Ready).then(|| {
                gate(Button::new("update-on-close", "Install on close"))
                    .on_click(send(|| UpdateEvent::InstallOnClose(true)))
            }))
            .children((state == UpdateState::InstallOnClose).then(|| {
                Button::new("update-not-on-close", "Don't install on close")
                    .on_click(send(|| UpdateEvent::InstallOnClose(false)))
            }))
            .children(matches!(state, UpdateState::Ready | UpdateState::InstallOnClose).then(|| {
                gate(Button::new("update-install", "Install now").kind(ButtonKind::Primary))
                    .on_click(send(|| UpdateEvent::InstallNow))
            }))
            .children(
                (state == UpdateState::Installed)
                    .then(|| Button::new("update-restart", "Restart now").kind(ButtonKind::Primary).on_click(restart)),
            )
    });
    vstack().gap(Space::S3).child(header).children(progress).children(notes).children(blocked).children(actions)
}

/// The components' chip (Dragon, Stock Library, Ultrasound), separate from Blackbird's own.
pub fn component_chip(updates: &Entity<Updates>, cx: &App) -> Option<UpdateChip> {
    let u = updates.read(cx);
    let comps = &u.comps;
    if !comps.is_shown() {
        return None;
    }
    let glyph = if comps.is_failed() {
        (Icon::Warning, Some(Intent::Caution))
    } else {
        (Icon::Download, comps.is_pending().then_some(Intent::Accent))
    };
    let (open_handle, content_handle) = (updates.clone(), updates.clone());
    Some(
        UpdateChip::new("component-chip", comps.chip_text())
            .glyph(glyph.0, glyph.1)
            .tooltip(comps.title())
            .open(u.comp_open)
            .on_open_change(move |open, _, cx| open_handle.update(cx, |u, cx| u.set_comp_open(open, cx)))
            .content(move |_, cx| component_flyout(&content_handle, cx).into_any_element()),
    )
}

fn component_flyout(updates: &Entity<Updates>, cx: &mut App) -> impl IntoElement {
    let comps = updates.read(cx).comps.clone();
    let send = |event: fn() -> ComponentEvent| on_comp(updates, event);
    let header = hstack()
        .gap(Space::S2)
        .children(comps.is_failed().then(|| Glyph::new(Icon::Warning, Some(Intent::Caution), "Failed")))
        .child(
            vstack()
                .gap(Space::S0_5)
                .child(text(Text::Subhead, comps.title()))
                .children((!comps.detail().is_empty()).then(|| text(Text::Caption, comps.detail()).fg(Fg::Muted))),
        );
    let progress = comps
        .shows_progress()
        .then(|| ProgressLine::new((!comps.is_progress_indeterminate()).then(|| fraction(comps.progress()))));
    let notes = comps.shows_notes().then(|| {
        vstack().gap(Space::S2).children(comps.items().iter().filter(|i| !i.is_installed()).map(|item| {
            let link = item.notes_link().map(str::to_string);
            vstack()
                .gap(Space::S0_5)
                .child(text(Text::BodyStrong, item.title()))
                .children(
                    item.has_notes().then(|| text(Text::Caption, item.notes.clone().unwrap_or_default()).fg(Fg::Muted)),
                )
                .children(link.map(|url| {
                    hstack().child(
                        Button::new(SharedString::from(format!("notes-{}", item.id())), "Release notes")
                            .kind(ButtonKind::Ghost)
                            .size(ControlSize::Compact)
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
                }))
        }))
    });
    let install = comps.shows_install().then(|| {
        let mut b = Button::new("component-install", comps.install_text()).kind(ButtonKind::Primary);
        if !comps.can_install() {
            b = b.disabled("Every update here is installed.");
        }
        b.on_click(send(|| ComponentEvent::Install { id: None }))
    });
    let later = comps
        .shows_later()
        .then(|| Button::new("component-later", comps.later_text()).on_click(send(|| ComponentEvent::Later)));
    vstack()
        .gap(Space::S3)
        .child(header)
        .children(progress)
        .children(notes)
        .children(comps.install_tip().map(|tip| text(Text::Caption, tip.to_string()).fg(Fg::Muted)))
        .child(hstack().gap(Space::S2).child(spacer()).children(later).children(install))
}

/// Help > Updates: how the last check went, Check now (or Retry), and the components switch (BB-COMP-12).
pub fn updates_menu(updates: &Entity<Updates>, settings: &Entity<SettingsModel>, cx: &App) -> MenuEntry {
    let app = &updates.read(cx).app;
    let mut entries = Vec::new();
    let status = {
        let updates = updates.clone();
        let shown = app.is_shown();
        MenuEntry::item(app.menu_status(), move |_, cx| {
            // The line names the update the chip holds; clicking it opens the chip's flyout.
            if shown {
                updates.update(cx, |u, cx| u.set_app_open(true, cx));
            }
        })
        .checked(app.state() == UpdateState::UpToDate)
    };
    entries.push(status);
    if app.shows_check_now() {
        let updates = updates.clone();
        let item =
            MenuEntry::item(app.check_now_text(), move |_, cx| updates.update(cx, |u, cx| u.check_now(false, cx)));
        entries.push(item.disabled((!app.check_now_enabled()).then_some("Checking…")));
    }
    entries.push(MenuEntry::Separator);
    let on = settings.read(cx).snapshot.check_component_updates;
    let settings = settings.clone();
    entries.push(
        MenuEntry::item("Update Dragon, Stock Library and Ultrasound", move |_, cx| {
            settings.update(cx, |s, cx| s.update(cx, |s| s.check_component_updates = !on));
        })
        .checked(on),
    );
    MenuEntry::submenu("Updates", entries)
}
