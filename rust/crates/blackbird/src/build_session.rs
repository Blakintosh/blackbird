//! The build session: interprets bb-core's build reducer (architecture.md, "Reducers"). It owns the run's state,
//! performs each effect (processes, the gdtdb gate, Dragon's probe and progress pipe, logs, settings, the game)
//! and feeds results back as events. Every blocking call runs on the background executor; this entity only
//! routes.
//!
//! Also tracks the game (BB-GAME-01..03): launched after a build or by Run, closed from the status bar.

use crate::guard::GuardedSpawn as _;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use bb_core::build::command::{Command, ProgressFlag};
use bb_core::build::progress::{self, BatchPosition, LinkerEvent};
use bb_core::build::run::{BuildEffect, BuildEvent, BuildKind, BuildState, ProjectPlan, ProjectResult, RunId, StepKey};
use bb_core::build::{BuildStatus, reduce};
use bb_core::launch::{self, LaunchResult};
use bb_services::game::{self, Game};
use bb_services::gate::Gate;
use bb_services::linker_progress::Listener;
use bb_services::process::{self, Output, Running, Spec};
use bb_services::settings::{Clock, SystemClock};
use titanium::prelude::*;

use bb_services::build_inputs::Install;
use crate::log_model::LogModel;
use crate::settings_model::SettingsModel;

/// The game, as the status bar shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum GameState {
    #[default]
    Idle,
    /// Handed to Steam; waiting for `BlackOps3` to appear.
    Starting,
    Running { pid: u32 },
    Stopping,
}

impl GameState {
    pub fn is_running(&self) -> bool {
        *self != GameState::Idle
    }
}

pub enum SessionEvent {
    /// A status line for the status bar.
    Status(String),
    /// A project's saved result changed.
    Persisted,
    /// A link finished, for the components registry (BB-DRAG-06).
    LinkRecorded { project: String, outcome: bb_core::build::command::LinkOutcome },
}

struct StepRun {
    key: StepKey,
    process: Arc<Running>,
    _listener: Option<Listener>,
    _pump: Task<()>,
}

pub struct BuildSession {
    pub state: BuildState,
    settings: Entity<SettingsModel>,
    log: Entity<LogModel>,
    next_run: u64,
    clock: SystemClock,
    epoch: SystemTime,
    started: Option<SystemTime>,
    install: Option<Install>,
    /// The gate for this run; a check hands back the gate with the inputs it saw, for `RecordGate`.
    gate: Option<Gate>,
    /// Each project's log text in this run, saved with its result.
    texts: HashMap<String, String>,
    /// Planned with the request, saved only for projects that receive a result.
    requested_steps: HashMap<String, String>,
    /// Whether the view has been cleared for this run yet.
    view_claimed: bool,
    step: Option<StepRun>,
    tasks: Vec<Task<()>>,
    /// Saved-log writes still in flight; exit waits up to 2 s for them (BB-BOOT-09).
    saves: Vec<Task<()>>,
    ticker: Option<Task<()>>,
    pub game: GameState,
    game_handle: Option<Arc<Game>>,
    game_task: Option<Task<()>>,
    steam_wait: u64,
}

impl EventEmitter<SessionEvent> for BuildSession {}

impl BuildSession {
    pub fn new(settings: Entity<SettingsModel>, log: Entity<LogModel>) -> Self {
        BuildSession {
            state: BuildState::default(),
            settings,
            log,
            next_run: 1,
            clock: SystemClock,
            epoch: SystemClock.now(),
            started: None,
            install: None,
            gate: None,
            texts: HashMap::new(),
            requested_steps: HashMap::new(),
            view_claimed: false,
            step: None,
            tasks: Vec::new(),
            saves: Vec::new(),
            ticker: None,
            game: GameState::Idle,
            game_handle: None,
            game_task: None,
            steam_wait: 0,
        }
    }

    pub fn is_running(&self) -> bool {
        self.state.is_running()
    }

    fn since(&self, from: SystemTime) -> u64 {
        self.clock.now().duration_since(from).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
    }

    fn now_ms(&self) -> u64 {
        self.since(self.epoch)
    }

    /// The status line while a build runs (BB-BUILD-10, BB-BATCH-08), or None when idle.
    pub fn activity(&self) -> Option<String> {
        let batch = self.state.batch.as_ref()?;
        let elapsed = self.started.map_or(0, |s| self.since(s));
        let position = batch.projects.get(batch.current.project).map(|p| BatchPosition {
            index: batch.current.project + 1,
            count: batch.projects.len(),
            project: &p.name,
        });
        Some(progress::activity_text(batch.cancelling, batch.current.progress.as_ref(), elapsed, position))
    }

    /// The linker's progress, 0-100, while a step reports it.
    pub fn percent(&self) -> Option<f32> {
        #[allow(clippy::cast_possible_truncation)]
        self.state.batch.as_ref()?.current.progress.as_ref().map(|p| p.percent as f32)
    }

    /// Starts a build of `projects` (already planned), then `launch` when the build allows it.
    pub fn start(
        &mut self,
        install: Install,
        kind: BuildKind,
        projects: Vec<ProjectPlan>,
        launch: Option<Command>,
        requested_steps: HashMap<String, String>,
        cx: &mut Context<Self>,
    ) {
        let data = bb_services::logs::data_dir();
        self.gate = Some(Gate::new(&install.game, &install.tools, &data));
        self.install = Some(install);
        let run = RunId(self.next_run);
        self.next_run += 1;
        self.view_claimed = false;
        self.texts.clear();
        self.requested_steps = requested_steps;
        self.started = Some(self.clock.now());
        let at_ms = self.now_ms();
        self.dispatch(BuildEvent::Start { run, kind, projects, launch, at_ms }, cx);
        if self.state.is_running() {
            self.ticker = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_millis(500)).await;
                    let alive = this.update(cx, |this, cx| {
                        cx.notify();
                        this.state.is_running()
                    });
                    if !matches!(alive, Ok(true)) {
                        break;
                    }
                }
            }));
        }
    }

    /// The saved-log writes still running, for exit to wait on.
    pub fn take_saves(&mut self) -> Vec<Task<()>> {
        std::mem::take(&mut self.saves)
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.dispatch(BuildEvent::Cancel, cx);
    }

    fn dispatch(&mut self, event: BuildEvent, cx: &mut Context<Self>) {
        let (next, effects) = reduce(&self.state, event);
        self.state = next;
        for effect in effects {
            self.perform(effect, cx);
        }
        if !self.state.is_running() {
            self.step = None;
            self.ticker = None;
            self.tasks.clear();
        }
        cx.notify();
    }

    fn perform(&mut self, effect: BuildEffect, cx: &mut Context<Self>) {
        match effect {
            BuildEffect::Status(text) => cx.emit(SessionEvent::Status(text)),
            BuildEffect::BeginLog { project, section } => {
                self.texts.insert(project.clone(), String::new());
                if !self.view_claimed {
                    self.view_claimed = true;
                    self.log.update(cx, |log, cx| log.clear(cx));
                }
                if let Some(section) = section {
                    self.append(&project, &format!("\n^5{section}\n"), cx);
                }
            }
            BuildEffect::Log { project, text } => self.append(&project, &text, cx),
            BuildEffect::ProbeDragon { key, exe, env } => {
                let probe = cx.guarded_spawn(async move { bb_services::dragon_probe::probe_dragon(&exe, &env) });
                self.tasks.push(cx.spawn(async move |this, cx| {
                    let probe = probe.await;
                    this.update(cx, |this, cx| this.dispatch(BuildEvent::DragonProbed { key, probe }, cx)).ok();
                }));
            }
            BuildEffect::CheckGate { key } => {
                let Some(gate) = self.gate.clone() else { return };
                let check = cx.guarded_spawn(async move {
                    let mut gate = gate;
                    let up_to_date = gate.check();
                    (gate, up_to_date)
                });
                self.tasks.push(cx.spawn(async move |this, cx| {
                    let (gate, up_to_date) = check.await;
                    this.update(cx, |this, cx| {
                        this.gate = Some(gate);
                        this.dispatch(BuildEvent::GateChecked { key, up_to_date }, cx);
                    })
                    .ok();
                }));
            }
            BuildEffect::RecordGate { clean } => {
                if let Some(gate) = self.gate.clone() {
                    cx.guarded_spawn(async move { if clean { gate.record_clean() } else { gate.forget() } }).detach();
                }
            }
            BuildEffect::Spawn { key, exe, args, working_dir, env, progress } => {
                self.spawn(key, exe, args, working_dir, env, progress, cx);
            }
            BuildEffect::KillRun { run } => match &self.step {
                Some(step) if step.key.run == run => {
                    let process = step.process.clone();
                    cx.guarded_spawn(async move { process.kill() }).detach();
                }
                _ => {
                    let at_ms = self.now_ms();
                    self.later(BuildEvent::ProcessesGone { run, at_ms }, cx);
                }
            },
            BuildEffect::RecordLink { project, outcome } => cx.emit(SessionEvent::LinkRecorded { project, outcome }),
            BuildEffect::PersistResult { project, result } => self.persist(&project, &result, cx),
            BuildEffect::Launch { command, log_to } => self.launch(command, log_to, cx),
        }
    }

    /// Feeds `event` back after this update ends (an effect can't re-enter the reducer mid-loop).
    fn later(&mut self, event: BuildEvent, cx: &mut Context<Self>) {
        self.tasks.push(cx.spawn(async move |this, cx| {
            this.update(cx, |this, cx| this.dispatch(event, cx)).ok();
        }));
    }

    fn append(&mut self, project: &str, text: &str, cx: &mut Context<Self>) {
        self.texts.entry(project.to_string()).or_default().push_str(text);
        self.log.update(cx, |log, cx| log.append(text, cx));
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn(
        &mut self,
        key: StepKey,
        exe: String,
        mut args: Vec<String>,
        working_dir: String,
        env: Vec<(String, String)>,
        progress: Option<ProgressFlag>,
        cx: &mut Context<Self>,
    ) {
        let (progress_tx, progress_rx) = smol::channel::unbounded::<LinkerEvent>();
        let listener = if let Some(flag) = progress {
            match Listener::start(move |event| progress_tx.send_blocking(event).is_ok()) {
                Ok(listener) => {
                    flag.add_to(&mut args, listener.target());
                    Some(listener)
                }
                Err(_) => None,
            }
        } else {
            None
        };
        let spec = Spec {
            program: exe.into(),
            args,
            cwd: (!working_dir.is_empty()).then(|| working_dir.into()),
            env: env.into_iter().collect(),
        };
        let (tx, rx) = smol::channel::unbounded::<Output>();
        let process = match process::spawn(&spec, tx) {
            Ok(p) => Arc::new(p),
            Err(message) => {
                let at_ms = self.now_ms();
                self.later(BuildEvent::StepFailedToStart { key, message, at_ms }, cx);
                return;
            }
        };
        let pump = cx.spawn(async move |this, cx| {
            let mut carry = String::new();
            loop {
                // Progress first: it's cheap, and a late event for a finished step is ignored by the reducer.
                while let Ok(event) = progress_rx.try_recv() {
                    if this.update(cx, |this, cx| this.dispatch(BuildEvent::Progress { key, event }, cx)).is_err() {
                        return;
                    }
                }
                let next = smol::future::or(async { Some(rx.recv().await) }, async {
                    smol::Timer::after(Duration::from_millis(100)).await;
                    None
                })
                .await;
                match next {
                    None => {}
                    Some(Ok(Output::Text(text))) => {
                        carry.push_str(&text);
                        let lines = take_lines(&mut carry);
                        if !lines.is_empty() && this.update(cx, |this, cx| this.dispatch(BuildEvent::Output { key, lines }, cx)).is_err() {
                            return;
                        }
                    }
                    Some(Ok(Output::Exited { code })) => {
                        let rest = std::mem::take(&mut carry);
                        this.update(cx, |this, cx| {
                            if !rest.is_empty() {
                                this.dispatch(BuildEvent::Output { key, lines: vec![rest.trim_end_matches('\r').to_string()] }, cx);
                            }
                            let at_ms = this.now_ms();
                            this.dispatch(BuildEvent::StepExited { key, exit_code: code.unwrap_or(1), at_ms }, cx);
                        })
                        .ok();
                        return;
                    }
                    Some(Ok(Output::Failed(message))) => {
                        this.update(cx, |this, cx| {
                            let at_ms = this.now_ms();
                            this.dispatch(BuildEvent::StepFailedToStart { key, message, at_ms }, cx);
                        })
                        .ok();
                        return;
                    }
                    Some(Err(_)) => return,
                }
            }
        });
        self.step = Some(StepRun { key, process, _listener: listener, _pump: pump });
    }

    fn persist(&mut self, project: &str, result: &ProjectResult, cx: &mut Context<Self>) {
        let now = chrono::Local::now();
        let offset = now.offset().local_minus_utc() / 60;
        let ticks = now.timestamp() * 10_000_000 + i64::from(now.timestamp_subsec_nanos() / 100);
        let stamp = bb_settings::Timestamp::from_unix_ticks(ticks, Some(offset));
        let status = bb_settings::BuildStatus::from_text(result.status.stored());
        let prep = result.status == BuildStatus::PublishPrepSucceeded;
        let (errors, warnings) = (i32::try_from(result.errors).unwrap_or(i32::MAX), i32::try_from(result.warnings).unwrap_or(i32::MAX));
        let requested = self.requested_steps.remove(project);
        let duration = i64::try_from(result.duration_ms).unwrap_or(i64::MAX);
        self.settings.update(cx, |s, cx| {
            s.update_project(project, cx, |p| {
                p.last_build_status = Some(status);
                p.last_build_error_count = errors;
                p.last_build_warning_count = warnings;
                p.last_build_timestamp = Some(stamp.clone());
                p.last_build_duration_ms = duration;
                p.last_build_steps = requested;
                p.last_publish_prep_timestamp = prep.then_some(stamp);
            });
        });
        let text = self.texts.get(project).cloned().unwrap_or_default();
        let key = project.to_string();
        // Older writes have long finished; keep the recent ones so exit can wait for them.
        if self.saves.len() > 16 {
            self.saves.drain(..8);
        }
        self.saves.push(cx.guarded_spawn(async move {
            bb_services::logs::save_log(&bb_services::logs::data_dir(), &key, &text).ok();
        }));
        let line = self.state.last.as_ref().map(|r| r.summary()).unwrap_or_else(|| {
            bb_core::build::outcome::status_line(Some(result.status), result.linker_note.as_deref()).1
        });
        if !self.state.is_running() || self.state.batch.is_none() {
            cx.emit(SessionEvent::Status(line));
        }
        cx.emit(SessionEvent::Persisted);
    }

    /// Run: starts the game with `command` (BB-GAME-01/02). `log_to` writes the launch lines to that project's log.
    pub fn launch(&mut self, command: Command, log_to: Option<String>, cx: &mut Context<Self>) {
        if self.game.is_running() {
            cx.emit(SessionEvent::Status(launch::ALREADY_RUNNING.to_string()));
            return;
        }
        if self.state.is_running() {
            cx.emit(SessionEvent::Status(launch::WAIT_FOR_BUILD.to_string()));
            return;
        }
        let online = command.args.first().is_some_and(|a| a == "-applaunch");
        if let Some(project) = &log_to {
            let text = launch::launch_log_lines(online, &command);
            self.append(project, &text, cx);
        }
        let requested = self.clock.now();
        self.game = GameState::Starting;
        let start = cx.guarded_spawn({
            let command = command.clone();
            async move {
                // Err((missing, message)): a missing exe only sets the status, as `LaunchGameCommand` does.
                if online {
                    game::hand_to_steam(&command).map(|()| None).map_err(|e| (false, e))
                } else if !game::exists(&command.exe) {
                    Err((true, launch::executable_missing(&command.exe)))
                } else {
                    game::launch_tracked(&command).map(Some).map_err(|e| (false, e))
                }
            }
        });
        self.steam_wait += 1;
        let wait_id = self.steam_wait;
        self.game_task = Some(cx.spawn(async move |this, cx| {
            let started = start.await;
            let result = match &started {
                Ok(Some(_)) => LaunchResult::Tracked,
                Ok(None) => LaunchResult::HandedToSteam,
                Err((_, message)) => LaunchResult::Failed { why: message.clone(), message: message.clone() },
            };
            let tracked = this.update(cx, |this, cx| {
                let (status, line) = match &started {
                    Err((true, missing)) => (Some(missing.clone()), String::new()),
                    _ => launch::launch_result_texts(online, &result),
                };
                if let Some(project) = log_to.as_ref().filter(|_| !line.is_empty()) {
                    this.append(project, &line, cx);
                }
                if let Some(status) = status {
                    cx.emit(SessionEvent::Status(status));
                }
                match started {
                    Ok(Some(game)) => Some(this.track(game, cx)),
                    Ok(None) => None,
                    Err(_) => {
                        this.game = GameState::Idle;
                        cx.notify();
                        None
                    }
                }
            });
            if !online || tracked.is_err() {
                if let Ok(Some(wait)) = tracked {
                    wait.await;
                }
                return;
            }
            let found = cx
                .guarded_spawn(async move { game::wait_for_steam_game(requested, game::steam_wait(), || false) })
                .await;
            let wait = this.update(cx, |this, cx| {
                if this.steam_wait != wait_id || this.game != GameState::Starting {
                    // Closed while Steam was starting it: close it now it's here.
                    if let Some(game) = found {
                        cx.guarded_spawn(async move { game.close().ok() }).detach();
                    }
                    return None;
                }
                match found {
                    Some(game) => Some(this.track(game, cx)),
                    None => {
                        this.game = GameState::Idle;
                        cx.emit(SessionEvent::Status(launch::STEAM_DIDNT_START.to_string()));
                        cx.notify();
                        None
                    }
                }
            });
            if let Ok(Some(wait)) = wait {
                wait.await;
            }
        }));
        cx.notify();
    }

    /// Tracks a started game until it exits; the returned task ends when it does.
    fn track(&mut self, game: Game, cx: &mut Context<Self>) -> Task<()> {
        let game = Arc::new(game);
        self.game = GameState::Running { pid: game.pid() };
        self.game_handle = Some(game.clone());
        self.dispatch(BuildEvent::GameRunning(true), cx);
        let exited = cx.guarded_spawn(async move { game.wait() });
        cx.spawn(async move |this, cx| {
            exited.await;
            this.update(cx, |this, cx| {
                this.game = GameState::Idle;
                this.game_handle = None;
                this.dispatch(BuildEvent::GameRunning(false), cx);
            })
            .ok();
        })
    }

    /// Close game (BB-GAME-03): kills its tree; while Steam is still starting it, closes it when it appears.
    pub fn close_game(&mut self, cx: &mut Context<Self>) {
        match (&self.game, self.game_handle.clone()) {
            (GameState::Starting, _) => {
                self.game = GameState::Idle;
                cx.notify();
            }
            (GameState::Running { .. }, Some(game)) => {
                self.game = GameState::Stopping;
                let close = cx.guarded_spawn(async move { game.close() });
                cx.spawn(async move |this, cx| {
                    if close.await.is_err() {
                        this.update(cx, |this, cx| {
                            this.game = GameState::Running { pid: this.game_handle.as_ref().map_or(0, |g| g.pid()) };
                            cx.emit(SessionEvent::Status("Couldn't close the game.".to_string()));
                            cx.notify();
                        })
                        .ok();
                    }
                })
                .detach();
                cx.notify();
            }
            _ => {}
        }
    }
}

/// Takes the complete lines from `carry` (dropping `\r`), leaving a partial last line.
fn take_lines(carry: &mut String) -> Vec<String> {
    let Some(end) = carry.rfind('\n') else { return Vec::new() };
    let rest = carry.split_off(end + 1);
    let lines = carry.lines().map(|l| l.trim_end_matches('\r').to_string()).collect();
    *carry = rest;
    lines
}

#[cfg(test)]
mod tests {
    use super::take_lines;

    #[test]
    fn partial_lines_wait_for_the_rest() {
        let mut carry = "one\r\ntwo\nthr".to_string();
        assert_eq!(take_lines(&mut carry), vec!["one", "two"]);
        assert_eq!(carry, "thr");
        carry.push_str("ee\n");
        assert_eq!(take_lines(&mut carry), vec!["three"]);
        assert!(carry.is_empty());
    }
}
