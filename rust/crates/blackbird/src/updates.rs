//! The updates entity: Blackbird's own update (BB-UPD-*) and the Mod Tools components' (BB-COMP-10..16), each a
//! bb-updates reducer whose effects run here as owned background tasks. The views are in `updates_view.rs`.

use crate::guard::GuardedSpawn as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use bb_updates::app::{AppUpdateIo, AppUpdateOptions, AppUpdater, UpdateEffect, UpdateEvent, UpdateState};
use bb_updates::components::registry::RegistryPaths;
use bb_updates::components::{
    ComponentEffect, ComponentEvent, ComponentIo, ComponentPhase, ComponentUpdates, PollIntervals, ProbePurpose, ProcessInUse,
    Wait, tools_busy_reason,
};
use bb_services::settings::Clock as _;
use titanium::prelude::*;

use crate::settings_model::SettingsModel;

/// Blackbird's version, as the updater, the About box and the components registry say it.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Whether a build, a publish build or an upload is running: component installs wait for it (BB-COMP-10). The
/// build and publish slices hold a clone and call [`ToolsBusy::set`]; the watcher reads it off the UI thread.
#[derive(Clone, Default)]
pub struct ToolsBusy(Arc<AtomicU8>);

impl ToolsBusy {
    pub fn set(&self, building: bool, cancelling: bool, preparing_publish: bool, uploading: bool) {
        let value = match tools_busy_reason(building, cancelling, preparing_publish, uploading) {
            Some("a build is running") => 1,
            Some(_) => 2,
            None => 0,
        };
        self.0.store(value, Ordering::Relaxed);
    }

    pub fn reason(&self) -> Option<String> {
        match self.0.load(Ordering::Relaxed) {
            1 => tools_busy_reason(true, false, false, false),
            2 => tools_busy_reason(false, false, false, true),
            _ => None,
        }
        .map(str::to_string)
    }
}

/// The watcher's timers are GPUI's (`run_component` awaits `after`), so the IO never waits itself.
struct NoWait;

impl Wait for NoWait {
    fn wait(&self, _: Duration) {}
}

pub enum UpdatesEvent {
    /// A line for the status bar (the palette's Check for updates).
    Status(SharedString),
    /// Install now worked: close, and the new version starts.
    Restart,
    /// Components were replaced: look for Dragon again.
    ComponentsInstalled,
}

impl EventEmitter<UpdatesEvent> for Updates {}

pub struct Updates {
    settings: Entity<SettingsModel>,
    pub(crate) app: AppUpdater,
    app_io: Arc<AppUpdateIo>,
    app_task: Option<Task<()>>,
    report: Option<Task<()>>,
    reporting: bool,
    pub(crate) app_open: bool,
    pub(crate) comps: ComponentUpdates,
    comp_io: Option<Arc<ComponentIo>>,
    comp_task: Option<Task<()>>,
    comp_watch: Option<Task<()>>,
    pub(crate) comp_open: bool,
    install: Option<(String, String)>,
    pub busy: ToolsBusy,
    /// The last registry write; each waits for the one before.
    registry: Option<Task<()>>,
    /// Tools > Components… is reading the install; its dialog shows a loader until `components_report` lands.
    pub(crate) components_scan: Option<Task<()>>,
    pub(crate) components_report: Option<std::rc::Rc<bb_updates::components::scan::ComponentsReport>>,
}

impl Updates {
    /// The game folder Tools > Components reads, before its scan answers.
    pub(crate) fn install_game(&self) -> Option<&str> {
        self.install.as_ref().map(|(game, _)| game.as_str())
    }

    pub fn new(settings: Entity<SettingsModel>) -> Self {
        let data = bb_services::logs::data_dir();
        let io = AppUpdateIo::new(AppUpdateOptions::blackbird(APP_VERSION, &data));
        let blocked = io.blocked_reason();
        Updates {
            settings,
            app: AppUpdater::new("Blackbird", APP_VERSION, blocked),
            app_io: Arc::new(io),
            app_task: None,
            report: None,
            reporting: false,
            app_open: false,
            comps: ComponentUpdates::new(PollIntervals::default()),
            comp_io: None,
            comp_task: None,
            comp_watch: None,
            comp_open: false,
            install: None,
            busy: ToolsBusy::default(),
            registry: None,
            components_scan: None,
            components_report: None,
        }
    }

    /// The install the components live in. Rebuilds the component IO and rewrites `blackbird.json`.
    pub fn set_install(&mut self, game: String, tools: String, cx: &mut Context<Self>) {
        if self.install.as_ref() == Some(&(game.clone(), tools.clone())) {
            return;
        }
        let busy = self.busy.clone();
        self.comp_io = Some(Arc::new(ComponentIo {
            game_path: game.clone(),
            tools_path: tools.clone(),
            registry: RegistryPaths::from_env(),
            download_folder: std::env::temp_dir().join("gscode-updates"),
            log_file: Some(bb_services::logs::data_dir().join("updates.log")),
            feed_override: bb_updates::feed::feed_override(),
            dragon_override: std::env::var(bb_core::build::dragon::OVERRIDE_VARIABLE).ok().filter(|v| !v.is_empty()),
            user_agent: format!("blackbird/{APP_VERSION}"),
            runner: Arc::new(bb_updates::runner::StdToolRunner),
            busy: Arc::new(move || busy.reason()),
            in_use: Arc::new(ProcessInUse),
            waiter: Arc::new(NoWait),
        }));
        self.install = Some((game, tools));
        self.write_registry(cx);
    }

    pub fn component_io(&self) -> Option<Arc<ComponentIo>> {
        self.comp_io.clone()
    }

    /// Once a day, after the first frame, both checks run together (BB-BOOT-08).
    pub fn boot_check(&mut self, cx: &mut Context<Self>) {
        // A dev or test copy (its own data folder) never reaches the real feed by itself: it checks only a test feed
        // (`BO3MT_UPDATE_FEED` (legacy `GSCODE_UPDATE_FEED`)), and Check now still works by hand.
        let overridden = std::env::var_os("BLACKBIRD_DATA_DIR").is_some_and(|d| !d.is_empty());
        let test_feed = bb_updates::feed::feed_override().is_some();
        if overridden && !test_feed {
            return;
        }
        let snapshot = self.settings.read(cx).snapshot.clone();
        let last = snapshot
            .last_update_check_utc
            .as_ref()
            .and_then(|t| t.unix_ticks())
            .and_then(|ticks| chrono::DateTime::<chrono::Utc>::from_timestamp(ticks.div_euclid(10_000_000), 0));
        let now = chrono::DateTime::<chrono::Utc>::from(bb_services::settings::SystemClock.now());
        let checks = bb_updates::app::boot_checks(last, now, snapshot.check_component_updates);
        if let Some(at) = checks.record {
            let ticks = at.timestamp() * 10_000_000 + i64::from(at.timestamp_subsec_nanos() / 100);
            self.settings.update(cx, |s, cx| {
                s.update(cx, |s| s.last_update_check_utc = Some(bb_settings::Timestamp::from_unix_ticks(ticks, None)));
            });
        }
        if checks.app {
            self.app_event(UpdateEvent::Check { user_asked: false }, cx);
        }
        if checks.components {
            self.comp_event(ComponentEvent::Check { user_asked: false, enabled: true }, cx);
        }
    }

    /// Help > Updates' Check now, and the palette's Check for updates (`report`: the outcome goes to the status bar).
    /// Both always include the components (BB-COMP-12).
    pub fn check_now(&mut self, report: bool, cx: &mut Context<Self>) {
        self.comp_event(ComponentEvent::Check { user_asked: true, enabled: true }, cx);
        self.app_event(UpdateEvent::Check { user_asked: true }, cx);
        if report {
            self.reporting = true;
            if self.app.state() != UpdateState::Checking {
                self.finish_report(cx);
            } else {
                // Only a check that takes a while says it's checking.
                self.report = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(150)).await;
                    this.update(cx, |this, cx| {
                        if this.reporting && this.app.state() == UpdateState::Checking {
                            cx.emit(UpdatesEvent::Status(this.app.result_text().into()));
                        }
                    })
                    .ok();
                }));
            }
        }
    }

    /// Tools > Components' Check for updates: the components only.
    pub fn check_components(&mut self, cx: &mut Context<Self>) {
        self.comp_event(ComponentEvent::Check { user_asked: true, enabled: true }, cx);
    }

    fn finish_report(&mut self, cx: &mut Context<Self>) {
        self.reporting = false;
        self.report = None;
        let text = self.app.result_text();
        if !text.is_empty() {
            cx.emit(UpdatesEvent::Status(text.into()));
        }
    }

    pub fn set_app_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.app_open = open;
        if !open {
            self.app_event(UpdateEvent::Dismiss, cx);
        }
        cx.notify();
    }

    pub fn set_comp_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.comp_open = open;
        if !open {
            self.comp_event(ComponentEvent::Dismiss, cx);
        }
        cx.notify();
    }

    // ── Blackbird's own update ──────────────────────────────────────────────

    pub fn app_event(&mut self, event: UpdateEvent, cx: &mut Context<Self>) {
        let was_checking = self.app.state() == UpdateState::Checking;
        let (next, effects) = self.app.reduce(event);
        self.app = next;
        for effect in effects {
            self.run_app(effect, cx);
        }
        if self.reporting && was_checking && self.app.state() != UpdateState::Checking {
            self.finish_report(cx);
        }
        cx.notify();
    }

    fn run_app(&mut self, effect: UpdateEffect, cx: &mut Context<Self>) {
        let io = self.app_io.clone();
        match effect {
            UpdateEffect::RequestRestart => cx.emit(UpdatesEvent::Restart),
            // Exit effects run in `exit`, synchronously.
            UpdateEffect::SwapOnExit(_) | UpdateEffect::Relaunch => {}
            UpdateEffect::Log(line) => {
                // detach: one line appended to updates.log; nothing waits for it.
                cx.guarded_spawn(async move { io.log(&line) }).detach();
            }
            effect @ (UpdateEffect::Fetch | UpdateEffect::Download(_) | UpdateEffect::Swap(_)) => {
                let (tx, rx) = smol::channel::unbounded();
                let work = cx.guarded_spawn(async move {
                    io.run(effect, &mut |event| {
                        tx.send_blocking(event).ok();
                    });
                });
                self.app_task = Some(cx.spawn(async move |this, cx| {
                    while let Ok(event) = rx.recv().await {
                        if this.update(cx, |this, cx| this.app_event(event, cx)).is_err() {
                            break;
                        }
                    }
                    work.await;
                }));
            }
        }
    }

    /// At exit: an update set to install on close is swapped in, or the new version started after Install now.
    pub fn exit(&mut self) {
        let (next, effects) = self.app.reduce(UpdateEvent::Exit);
        self.app = next;
        for effect in effects {
            self.app_io.run(effect, &mut |_| {});
        }
    }

    // ── Components ──────────────────────────────────────────────────────────

    pub fn comp_event(&mut self, event: ComponentEvent, cx: &mut Context<Self>) {
        // An automatic check honours Help > Updates' setting; one the user asked for always runs.
        let event = match event {
            ComponentEvent::Check { user_asked: false, .. } => {
                ComponentEvent::Check { user_asked: false, enabled: self.settings.read(cx).snapshot.check_component_updates }
            }
            other => other,
        };
        let (next, effects) = self.comps.reduce(event);
        self.comps = next;
        for effect in effects {
            self.run_component(effect, cx);
        }
        cx.notify();
    }

    fn run_component(&mut self, effect: ComponentEffect, cx: &mut Context<Self>) {
        let Some(io) = self.comp_io.clone() else { return };
        let after = match &effect {
            ComponentEffect::NotifyInstalled => {
                cx.emit(UpdatesEvent::ComponentsInstalled);
                self.write_registry(cx);
                return;
            }
            ComponentEffect::Log(line) => {
                let line = line.clone();
                // detach: one line appended to updates.log; nothing waits for it.
                cx.guarded_spawn(async move { io.log(&line) }).detach();
                return;
            }
            ComponentEffect::ProbeBusy { after } | ComponentEffect::ProbeBlocker { after, .. } => *after,
            _ => Duration::ZERO,
        };
        let watch = matches!(&effect, ComponentEffect::ProbeBlocker { purpose: ProbePurpose::Watch, .. });
        let timer = cx.background_executor().timer(after);
        let (tx, rx) = smol::channel::unbounded();
        let task = cx.spawn(async move |this, cx| {
            timer.await;
            let work = cx.guarded_spawn(async move {
                io.run(effect, &mut |event| {
                    tx.send_blocking(event).ok();
                });
            });
            while let Ok(event) = rx.recv().await {
                if this.update(cx, |this, cx| this.comp_event(event, cx)).is_err() {
                    break;
                }
            }
            work.await;
        });
        if watch {
            self.comp_watch = Some(task);
        } else {
            self.comp_task = Some(task);
        }
    }

    /// Rewrites Blackbird's entry in the components registry (BB-COMP-02): at start and on a changed install, on the
    /// Dragon toggle, and after a component install.
    pub fn write_registry(&mut self, cx: &mut Context<Self>) {
        let Some(io) = self.comp_io.clone() else { return };
        let use_dragon = self.settings.read(cx).snapshot.use_dragon;
        self.queue_registry(move || io.write_blackbird_entry(APP_VERSION, use_dragon), cx);
    }

    /// A link finished: record it in the registry (BB-DRAG-06).
    pub fn record_link(&mut self, project: String, outcome: bb_core::build::command::LinkOutcome, cx: &mut Context<Self>) {
        let Some(io) = self.comp_io.clone() else { return };
        let use_dragon = self.settings.read(cx).snapshot.use_dragon;
        self.queue_registry(move || io.record_link(APP_VERSION, use_dragon, &project, &outcome), cx);
    }

    /// Registry writes in order. They ask Dragon for its version first, so they have their own line.
    fn queue_registry(&mut self, write: impl FnOnce() + Send + 'static, cx: &mut Context<Self>) {
        let previous = self.registry.take();
        self.registry = Some(cx.guarded_spawn(async move {
            if let Some(previous) = previous {
                previous.await;
            }
            write();
        }));
    }

    /// The components' phase, for the dialog's status line.
    pub fn components_status(&self) -> String {
        if self.comps.phase() == ComponentPhase::Checking {
            "Checking for updates…".into()
        } else {
            self.comps.status_text().to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ToolsBusy;

    #[test]
    fn bb_comp_10_component_installs_wait_for_a_build_or_upload() {
        let busy = ToolsBusy::default();
        assert_eq!(busy.reason(), None);
        busy.set(true, false, false, false);
        assert_eq!(busy.reason().as_deref(), Some("a build is running"));
        busy.set(false, false, false, true);
        assert_eq!(busy.reason().as_deref(), Some("a Workshop upload is running"));
        busy.set(false, false, false, false);
        assert_eq!(busy.reason(), None);
    }
}
