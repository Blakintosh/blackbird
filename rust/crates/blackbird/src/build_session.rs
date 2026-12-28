//! The build session: interprets bb-core's build reducer (architecture.md, "Reducers"). It owns the run's state,
//! performs each effect (processes, the gdtdb gate, Dragon's probe and progress pipe, logs, settings, the game)
//! and feeds results back as events. Every blocking call runs on the background executor; this entity only
//! routes.
//! The game it starts is tracked in `game_run.rs`.

use crate::guard::GuardedSpawn as _;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use bb_core::build::command::{Command, ProgressFlag, StepInput};
use bb_core::build::progress::{self, BatchPosition, LinkerEvent};
use bb_core::build::run::{BuildEffect, BuildEvent, BuildKind, BuildState, ProjectPlan, ProjectResult, RunId, StepKey};
use bb_core::build::{BuildStatus, reduce};
use bb_services::gate::Gate;
use bb_services::linker_progress::Listener;
use bb_services::process::{self, Output, Running, Spec};
use bb_services::settings::{Clock, SystemClock};
use bb_services::writes;
use titanium::prelude::*;

use crate::game_run::GameRun;
use crate::log_model::LogModel;
use crate::settings_model::SettingsModel;
use bb_services::build_inputs::Install;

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
    pub(crate) clock: SystemClock,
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
    /// The step whose process is being created, and whether Cancel came first.
    starting: Option<StepKey>,
    kill_on_start: bool,
    tasks: Vec<Task<()>>,
    ticker: Option<Task<()>>,
    pub game: GameRun,
}

impl EventEmitter<SessionEvent> for BuildSession {}

/// What a running step's pump hears next.
enum Next {
    Progress(LinkerEvent),
    Process(Output),
    Gone,
}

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
            starting: None,
            kill_on_start: false,
            tasks: Vec::new(),
            ticker: None,
            game: GameRun::default(),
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

    /// Whether the running build still starts the game when it ends.
    pub fn run_after(&mut self, wanted: bool, cx: &mut Context<Self>) {
        self.dispatch(BuildEvent::RunAfter(wanted), cx);
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.dispatch(BuildEvent::Cancel, cx);
    }

    pub(crate) fn dispatch(&mut self, event: BuildEvent, cx: &mut Context<Self>) {
        let (next, effects) = reduce(std::mem::take(&mut self.state), event);
        self.state = next;
        for effect in effects {
            self.perform(effect, cx);
        }
        if !self.state.is_running() {
            self.step = None;
            self.starting = None;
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
                let probe = cx.guarded_try(async move { bb_services::dragon_probe::probe_dragon(&exe, &env) });
                self.tasks.push(cx.spawn(async move |this, cx| {
                    let probe = probe.await.unwrap_or_default();
                    this.update(cx, |this, cx| this.dispatch(BuildEvent::DragonProbed { key, probe }, cx)).ok();
                }));
            }
            BuildEffect::CheckGate { key } => {
                let Some(gate) = self.gate.clone() else {
                    return self.later(BuildEvent::GateChecked { key, up_to_date: false }, cx);
                };
                let before = gate.clone();
                // Behind the last build's record, so the check reads the state it left.
                let check = cx.guarded_try(writes::after_saves(move || {
                    let mut gate = gate;
                    let up_to_date = gate.check();
                    (gate, up_to_date)
                }));
                self.tasks.push(cx.spawn(async move |this, cx| {
                    // A check that broke down is no reason to skip the update.
                    let (gate, up_to_date) = check.await.unwrap_or((before, false));
                    this.update(cx, |this, cx| {
                        this.gate = Some(gate);
                        this.dispatch(BuildEvent::GateChecked { key, up_to_date }, cx);
                    })
                    .ok();
                }));
            }
            BuildEffect::RecordGate { clean } => {
                if let Some(gate) = self.gate.clone() {
                    writes::queue(move || if clean { gate.record_clean() } else { gate.forget() });
                }
            }
            BuildEffect::Spawn { key, exe, args, working_dir, env, input, progress } => {
                let spec = Spec {
                    program: exe.into(),
                    args,
                    cwd: (!working_dir.is_empty()).then(|| working_dir.into()),
                    env: env.into_iter().collect(),
                };
                self.spawn(key, spec, input, progress, cx);
            }
            BuildEffect::KillRun { run } => match &self.step {
                Some(step) if step.key.run == run => {
                    let process = step.process.clone();
                    cx.guarded_spawn(async move { process.kill() }).detach();
                }
                // Killed as soon as it's there, and its exit ends the run.
                _ if self.starting.is_some_and(|key| key.run == run) => self.kill_on_start = true,
                _ => {
                    let at_ms = self.now_ms();
                    self.later(BuildEvent::ProcessesGone { run, at_ms }, cx);
                }
            },
            BuildEffect::RecordLink { project, outcome } => cx.emit(SessionEvent::LinkRecorded { project, outcome }),
            BuildEffect::PersistResult { project, result } => self.persist(&project, &result, cx),
            BuildEffect::Launch { command, log_to } => {
                let game = self.install.as_ref().map(|i| i.game.clone()).unwrap_or_default();
                self.launch(&game, command, log_to, cx);
            }
        }
    }

    /// Feeds `event` back after this update ends (an effect can't re-enter the reducer mid-loop).
    fn later(&mut self, event: BuildEvent, cx: &mut Context<Self>) {
        self.tasks.push(cx.spawn(async move |this, cx| {
            this.update(cx, |this, cx| this.dispatch(event, cx)).ok();
        }));
    }

    pub(crate) fn append(&mut self, project: &str, text: &str, cx: &mut Context<Self>) {
        self.texts.entry(project.to_string()).or_default().push_str(text);
        self.log.update(cx, |log, cx| log.append(text, cx));
    }

    /// Creates the step's process off the UI thread, after writing the file it reads.
    fn spawn(
        &mut self,
        key: StepKey,
        mut spec: Spec,
        input: Option<StepInput>,
        progress: Option<ProgressFlag>,
        cx: &mut Context<Self>,
    ) {
        // The step before has ended: from here Cancel means this one.
        self.step = None;
        self.starting = Some(key);
        self.kill_on_start = false;
        let start = cx.guarded_try(async move {
            if let Some(input) = input {
                bb_services::build_inputs::write_input(&input)
                    .map_err(|e| format!("Couldn't write {}: {e}", input.path))?;
            }
            // Only the newest matters: a linker that reports faster than the window draws replaces its own news.
            let (progress_tx, progress_rx) = smol::channel::bounded::<LinkerEvent>(1);
            // Without the pipe the step still runs, just without a percentage.
            let listener = progress.and_then(|flag| {
                let listener = Listener::start(move |event| drop(progress_tx.force_send(event))).ok()?;
                flag.add_to(&mut spec.args, listener.target());
                Some(listener)
            });
            let (tx, rx) = smol::channel::bounded::<Output>(256);
            let process = Arc::new(process::spawn(&spec, tx)?);
            Ok::<_, String>((process, listener, rx, progress_rx))
        });
        self.tasks.push(cx.spawn(async move |this, cx| {
            let started = start.await.unwrap_or_else(|| Err("Starting it stopped unexpectedly.".into()));
            this.update(cx, |this, cx| match started {
                Ok((process, listener, rx, progress_rx)) => {
                    this.starting = None;
                    if this.kill_on_start {
                        let process = process.clone();
                        cx.guarded_spawn(async move { process.kill() }).detach();
                    }
                    let pump = Self::pump(key, rx, progress_rx, cx);
                    this.step = Some(StepRun { key, process, _listener: listener, _pump: pump });
                }
                Err(message) => {
                    this.starting = None;
                    let at_ms = this.now_ms();
                    this.dispatch(BuildEvent::StepFailedToStart { key, message, at_ms }, cx);
                }
            })
            .ok();
        }));
    }

    /// Feeds a running step's output, progress and exit to the reducer.
    fn pump(
        key: StepKey,
        rx: smol::channel::Receiver<Output>,
        progress_rx: smol::channel::Receiver<LinkerEvent>,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn(async move |this, cx| {
            let mut carry = String::new();
            loop {
                // Progress first: it's cheap, and a late event for a finished step is ignored by the reducer.
                let progress = async {
                    match progress_rx.recv().await {
                        Ok(event) => Next::Progress(event),
                        // No pipe, or it closed: only the process is left to hear from.
                        Err(_) => std::future::pending().await,
                    }
                };
                let next =
                    smol::future::or(progress, async { rx.recv().await.map_or(Next::Gone, Next::Process) }).await;
                match next {
                    Next::Progress(event) => {
                        if this.update(cx, |this, cx| this.dispatch(BuildEvent::Progress { key, event }, cx)).is_err() {
                            return;
                        }
                    }
                    Next::Process(Output::Text(text)) => {
                        carry.push_str(&text);
                        let lines = take_lines(&mut carry);
                        if !lines.is_empty()
                            && this.update(cx, |this, cx| this.dispatch(BuildEvent::Output { key, lines }, cx)).is_err()
                        {
                            return;
                        }
                    }
                    Next::Process(Output::Exited { code }) => {
                        let rest = std::mem::take(&mut carry);
                        this.update(cx, |this, cx| {
                            if !rest.is_empty() {
                                this.dispatch(
                                    BuildEvent::Output { key, lines: vec![rest.trim_end_matches('\r').to_string()] },
                                    cx,
                                );
                            }
                            this.step = None;
                            let at_ms = this.now_ms();
                            this.dispatch(BuildEvent::StepExited { key, exit_code: code.unwrap_or(1), at_ms }, cx);
                        })
                        .ok();
                        return;
                    }
                    Next::Process(Output::Failed(message)) => {
                        this.update(cx, |this, cx| {
                            let at_ms = this.now_ms();
                            this.dispatch(BuildEvent::StepFailedToStart { key, message, at_ms }, cx);
                        })
                        .ok();
                        return;
                    }
                    Next::Gone => return,
                }
            }
        })
    }

    fn persist(&mut self, project: &str, result: &ProjectResult, cx: &mut Context<Self>) {
        let now = chrono::Local::now();
        let offset = now.offset().local_minus_utc() / 60;
        let ticks = now.timestamp() * 10_000_000 + i64::from(now.timestamp_subsec_nanos() / 100);
        let stamp = bb_settings::Timestamp::from_unix_ticks(ticks, Some(offset));
        let status = bb_settings::BuildStatus::from_text(result.status.stored());
        let prep = matches!(result.status, BuildStatus::PublishPrepSucceeded | BuildStatus::PublishPrepWithErrors);
        let (errors, warnings) =
            (i32::try_from(result.errors).unwrap_or(i32::MAX), i32::try_from(result.warnings).unwrap_or(i32::MAX));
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
        self.save_log(project);
        let line = self.state.last.as_ref().map(|r| r.summary()).unwrap_or_else(|| {
            bb_core::build::outcome::status_line(Some(result.status), result.linker_note.as_deref()).1
        });
        if !self.state.is_running() || self.state.batch.is_none() {
            cx.emit(SessionEvent::Status(line));
        }
        cx.emit(SessionEvent::Persisted);
    }

    /// Queues a project's log for its saved copy. Best effort: the result itself is in settings.
    pub(crate) fn save_log(&self, project: &str) {
        let text = self.texts.get(project).cloned().unwrap_or_default();
        let key = project.to_string();
        writes::queue(move || bb_services::logs::save_log(&bb_services::logs::data_dir(), &key, &text).ok());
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
