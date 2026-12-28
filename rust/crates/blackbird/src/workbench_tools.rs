//! The workbench's tools and updates: creating and wiring the `Tools` and `Updates` entities, the boot check after
//! the first frame (BB-BOOT-08), quitting (settings flushed, an update installed on close), Pin a tool, the compiler
//! and linker choices, and About.

use titanium::prelude::*;

use crate::build_session::BuildSession;
use crate::projects::{InstallState, Projects};
use crate::settings_model::SettingsModel;
use crate::tools::{Tools, ToolsEvent};
use crate::updates::{APP_VERSION, Updates, UpdatesEvent};
use crate::workbench::Workbench;

pub const GSCODE_LIBRARY_URL: &str = "https://gscode.net/library";

/// Creates the tools and updates entities and everything that listens to them.
pub(crate) fn create(
    settings: &Entity<SettingsModel>,
    projects: &Entity<Projects>,
    session: &Entity<BuildSession>,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) -> (Entity<Tools>, Entity<Updates>, Vec<Subscription>) {
    let tools = cx.new(|cx| Tools::new(settings.clone(), cx));
    let updates = cx.new(|_| Updates::new(settings.clone()));
    let subscriptions = vec![
        cx.observe(&tools, |_, _, cx| cx.notify()),
        cx.observe(&updates, |_, _, cx| cx.notify()),
        cx.subscribe(&tools, |this, _, event: &ToolsEvent, cx| match event {
            ToolsEvent::Status(text) => {
                this.status = Some(text.clone());
                cx.notify();
            }
        }),
        cx.subscribe(&updates, |this, _, event: &UpdatesEvent, cx| match event {
            UpdatesEvent::Status(text) => {
                this.status = Some(text.clone());
                cx.notify();
            }
            // Install now swapped the files: close, and the new version starts from the exit.
            UpdatesEvent::Restart => cx.quit(),
            // Dragon may have arrived or changed: look again.
            UpdatesEvent::ComponentsInstalled => this.tools.update(cx, |t, cx| t.recheck(cx)),
        }),
        cx.observe(projects, |this, _, cx| this.sync_install(cx)),
        // Component installs wait while a build, a Prepare for publish or an upload runs (BB-COMP-10).
        cx.observe(session, |this, _, cx| this.sync_tools_busy(cx)),
        // Exit (BB-BOOT-09): settings flushed, saved-log writes given up to 2 s, Steam shut down, then a pending
        // update installs. GPUI gives quit futures only a moment, so the waiting happens here.
        cx.on_app_quit(|this, cx| {
            this.settings.read(cx).flush();
            let saves = this.session.update(cx, |s, _| s.take_saves());
            smol::block_on(smol::future::or(
                async move {
                    for save in saves {
                        save.await;
                    }
                },
                async {
                    smol::Timer::after(std::time::Duration::from_secs(2)).await;
                },
            ));
            crate::workshop::shutdown(cx);
            this.updates.update(cx, |u, _| u.exit());
            async {}
        }),
    ];
    let boot = updates.clone();
    cx.on_next_frame(window, move |_, _, cx| boot.update(cx, |u, cx| u.boot_check(cx)));
    (tools, updates, subscriptions)
}

impl Workbench {
    /// The install was found or changed: the tools and the components follow it.
    pub(crate) fn sync_install(&mut self, cx: &mut Context<Self>) {
        if let InstallState::Ready { game, tools } = self.projects.read(cx).install.clone() {
            self.tools.update(cx, |t, cx| t.set_install(game.clone(), tools.clone(), cx));
            self.updates.update(cx, |u, cx| u.set_install(game, tools, cx));
        }
    }

    /// "+" and the palette: straight to the file picker. The name comes from the file; the tool's right-click menu
    /// renames it or sets arguments.
    pub(crate) fn add_tool(&mut self, cx: &mut Context<Self>) {
        let picked = titanium::app::pick_file("Add a tool".into(), cx);
        let tools = self.tools.downgrade();
        // detach: the picker is modal; its answer lands on the tools entity, which outlives it.
        cx.spawn(async move |_, cx| {
            let Some(path) = picked.await else { return };
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
                return;
            }
            tools.update(cx, |t, cx| t.pin(path, cx)).ok();
        })
        .detach();
    }

    /// The linker for every project: saved, and the components registry rewritten (BB-COMP-02).
    pub(crate) fn set_dragon(&mut self, on: bool, cx: &mut Context<Self>) {
        self.settings.update(cx, |s, cx| s.update(cx, |s| s.use_dragon = on));
        self.updates.update(cx, |u, cx| u.write_registry(cx));
        cx.notify();
    }

    /// The compiler for every map: saved; the next compile reads it.
    pub(crate) fn set_crucible(&mut self, on: bool, cx: &mut Context<Self>) {
        self.settings.update(cx, |s, cx| s.update(cx, |s| s.use_crucible = on));
        cx.notify();
    }

    pub(crate) fn about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let message: SharedString = format!("Version {APP_VERSION}\n\nA launcher for the Black Ops III Mod Tools.").into();
        window.defer(cx, move |window, cx| {
            titanium::overlay::open_dialog(window, cx, move |_, _| {
                DialogSpec::message("Blackbird", text(Text::Body, message.clone()), "Close")
            });
        });
    }
}

impl Workbench {
    /// Tells the component installer what's running (BB-COMP-10).
    pub(crate) fn sync_tools_busy(&mut self, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        let preparing = session.state.batch.as_ref().is_some_and(|b| matches!(b.kind, bb_core::build::run::BuildKind::PreparePublish { .. }));
        let building = session.is_running() && !preparing;
        let cancelling = session.state.is_cancelling();
        self.updates.read(cx).busy.set(building, cancelling, preparing, self.uploading);
    }

    /// The publish flow's upload started or ended.
    pub(crate) fn set_uploading(&mut self, uploading: bool, cx: &mut Context<Self>) {
        if self.uploading != uploading {
            self.uploading = uploading;
            self.sync_tools_busy(cx);
        }
    }
}
