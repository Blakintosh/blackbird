//! The build run as a reducer (architecture.md, "Reducers"): a batch of project plans, each run step by step,
//! with the gdtdb gate, Dragon's probe and fallback, cancel, the outcome rules and the run after the build.
//! Ported from `BuildService.RunBuildAsync` and `MainWindowViewModel.RunBuildAsync`/`RunPublishReadyBuildAsync`.
//!
//! The entity runs each [`BuildEffect`] in order and reports back with a [`BuildEvent`]. Events for a step that
//! isn't the current one ([`StepKey`]) are ignored, so a late result can't touch a newer run.

use super::command::{Command, LinkOutcome, ProgressFlag, Step, StepInput, StepKind};
use super::crucible::Compiler;
use super::dragon::{self, DragonInfo, Next};
use super::gate::SKIPPED_LINE;
use super::outcome::{self, BuildStatus, DiagnosticCounter};
use super::progress::{LinkerEvent, LinkerProgress};
use super::text::Stamp;

/// One batch, chosen by the entity (unique per Start).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RunId(pub u64);

/// A step of a project of a batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StepKey {
    pub run: RunId,
    pub project: usize,
    pub step: usize,
}

/// One project's plan in a batch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectPlan {
    /// The settings key the result is saved against (BB-BUILD-15).
    pub key: String,
    /// The name the batch log and status line show.
    pub name: String,
    pub steps: Vec<Step>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildKind {
    Build {
        ignore_errors: bool,
    },
    /// Prepare for publish: never ignores errors, never runs the game. `moved_xpaks` went to the Recycle Bin first.
    PreparePublish {
        moved_xpaks: usize,
    },
}

/// What Dragon's probe found (`ProbeAsync`, the exe's write time, `SupportsAsync("-progress")`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DragonProbe {
    pub info: Option<DragonInfo>,
    /// The exe's local write time, for the header when Dragon doesn't report its build date.
    pub written: Option<Stamp>,
    /// The exe is the one `BLACKBIRD_DRAGON` names.
    pub dev_build: bool,
    pub supports_progress: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BuildEvent {
    Start {
        run: RunId,
        kind: BuildKind,
        projects: Vec<ProjectPlan>,
        launch: Option<Command>,
        at_ms: u64,
    },
    /// The game started or stopped; read when the build ends, not when it started.
    GameRunning(bool),
    DragonProbed {
        key: StepKey,
        probe: DragonProbe,
    },
    GateChecked {
        key: StepKey,
        up_to_date: bool,
    },
    /// Output lines from the running step, in order.
    Output {
        key: StepKey,
        lines: Vec<String>,
    },
    Progress {
        key: StepKey,
        event: LinkerEvent,
    },
    /// The step's process exited and its pipes drained.
    StepExited {
        key: StepKey,
        exit_code: i32,
        at_ms: u64,
    },
    /// The step's process couldn't start (missing exe, access denied).
    StepFailedToStart {
        key: StepKey,
        message: String,
        at_ms: u64,
    },
    Cancel,
    /// Run after build was ticked or unticked while the build runs. It only matters to a build that has a launch.
    RunAfter(bool),
    /// After [`BuildEffect::KillRun`] when there was no process left to report an exit.
    ProcessesGone {
        run: RunId,
        at_ms: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildEffect {
    /// A transient status line ("No build steps selected, and the game is already running.").
    Status(String),
    /// Clear this project's log; a batch of more than one also starts a section "1 of 3 · zm_x" (BB-BATCH-07).
    BeginLog {
        project: String,
        section: Option<String>,
    },
    Log {
        project: String,
        text: String,
    },
    /// Run `-capabilities`, read the exe's write time and check `-progress` (cached per exe build).
    ProbeDragon {
        key: StepKey,
        exe: String,
        env: Vec<(String, String)>,
    },
    /// Fingerprint the gdtdb inputs and compare with the saved state (BB-BUILD-06).
    CheckGate {
        key: StepKey,
    },
    /// After gdtdb ran: record the clean update, or forget the state when it failed.
    RecordGate {
        clean: bool,
    },
    /// Write `input`, then start the step. `args` are final except for the progress pipe, which `progress` adds.
    Spawn {
        key: StepKey,
        exe: String,
        args: Vec<String>,
        working_dir: String,
        env: Vec<(String, String)>,
        input: Option<StepInput>,
        progress: Option<ProgressFlag>,
    },
    /// Kill the run's whole process tree (its job object).
    KillRun {
        run: RunId,
    },
    /// The component registry's last builds (BB-DRAG-06).
    RecordLink {
        project: String,
        outcome: LinkOutcome,
    },
    /// Save the project's result and log. A Prepare-for-publish success sets the prep timestamp; anything
    /// else clears it.
    PersistResult {
        project: String,
        result: ProjectResult,
    },
    /// Start the game after the build; the launch writes its lines to `log_to`'s log.
    Launch {
        command: Command,
        log_to: Option<String>,
    },
}

/// How one project of a batch ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectResult {
    pub status: BuildStatus,
    pub errors: usize,
    pub warnings: usize,
    pub duration_ms: u64,
    /// "linked with Dragon", for the status line.
    pub linker_note: Option<String>,
    /// The first step that failed ("Link"), for the status line.
    pub failed_step: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchReport {
    pub kind: BuildKind,
    /// Each project in batch order, with its result, or None when it wasn't built (cancelled first).
    pub results: Vec<(String, Option<ProjectResult>)>,
    /// Why the game it was to run didn't start, when the build itself doesn't say.
    pub not_run: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq)]
enum Phase {
    /// Checking whether a carry project's Dragon can carry what it needs, before anything runs.
    Preflight(usize),
    Gate,
    Probing,
    Running,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Current {
    pub project: usize,
    queue: Vec<Step>,
    step: usize,
    phase: Phase,
    all_succeeded: bool,
    /// A step ran to the end but exited non-zero: it reported errors, whether or not it printed any.
    exited_with_errors: bool,
    failed_step: Option<&'static str>,
    /// The errors counted before the running step.
    errors_before: usize,
    pub diagnostics: DiagnosticCounter,
    links: Vec<LinkOutcome>,
    tail: Option<String>,
    pub progress: Option<LinkerProgress>,
    started_ms: u64,
    /// The time of the last step's exit.
    last_ms: u64,
}

impl Current {
    fn reported_errors(&self) -> bool {
        self.exited_with_errors || self.diagnostics.errors > 0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Batch {
    pub run: RunId,
    pub kind: BuildKind,
    pub projects: Vec<ProjectPlan>,
    pub launch: Option<Command>,
    /// The launch is still wanted: Run after build can be unticked while the build runs.
    pub run_after: bool,
    pub results: Vec<(String, Option<ProjectResult>)>,
    pub current: Current,
    pub cancelling: bool,
}

impl Batch {
    /// Where each project still in the build is: the running one's step, and "Queued" for the ones after it.
    pub fn places(&self) -> Vec<(String, String)> {
        let step = self.current.queue.get(self.current.step).map(|s| match s.kind {
            StepKind::GdtDb => "Updating GDTs…",
            StepKind::Compile(_) => "Compiling…",
            StepKind::Light => "Lighting…",
            StepKind::Link(_) => "Linking…",
        });
        let now = if self.cancelling { "Cancelling…" } else { step.unwrap_or("Starting…") };
        let after = self.projects.iter().skip(self.current.project + 1);
        let current = self.projects.get(self.current.project).map(|p| (p.key.clone(), now.to_string()));
        current.into_iter().chain(after.map(|p| (p.key.clone(), super::batch::QUEUED.to_string()))).collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BuildState {
    pub game_running: bool,
    pub batch: Option<Batch>,
    pub last: Option<BatchReport>,
}

impl BuildState {
    pub fn is_running(&self) -> bool {
        self.batch.is_some()
    }

    pub fn is_cancelling(&self) -> bool {
        self.batch.as_ref().is_some_and(|b| b.cancelling)
    }
}

/// The reducer.
pub fn reduce(mut next: BuildState, event: BuildEvent) -> (BuildState, Vec<BuildEffect>) {
    let mut fx = Vec::new();
    match event {
        BuildEvent::GameRunning(running) => next.game_running = running,
        BuildEvent::Start { run, kind, projects, launch, at_ms } => {
            start(&mut next, &mut fx, run, kind, projects, launch, at_ms)
        }
        BuildEvent::RunAfter(wanted) => {
            if let Some(batch) = next.batch.as_mut() {
                batch.run_after = wanted;
            }
        }
        BuildEvent::Cancel => {
            if let Some(batch) = next.batch.as_mut().filter(|b| !b.cancelling) {
                batch.cancelling = true;
                fx.push(BuildEffect::Status(super::mode::CANCELLING_STATUS.to_string()));
                fx.push(BuildEffect::KillRun { run: batch.run });
            }
        }
        BuildEvent::ProcessesGone { run, at_ms } => {
            if next.batch.as_ref().is_some_and(|b| b.run == run && b.cancelling) {
                end_project(&mut next, &mut fx, End::Cancelled, at_ms);
            }
        }
        BuildEvent::DragonProbed { key, .. } | BuildEvent::GateChecked { key, .. }
            if is_current(&next, key) && next.is_cancelling() =>
        {
            let at_ms = next.batch.as_ref().map_or(0, |b| b.current.last_ms);
            end_project(&mut next, &mut fx, End::Cancelled, at_ms);
        }
        BuildEvent::DragonProbed { key, probe } => {
            if is_current(&next, key) {
                dragon_probed(&mut next, &mut fx, &probe);
            }
        }
        BuildEvent::GateChecked { key, up_to_date } => {
            if is_current(&next, key) && phase_is(&next, &Phase::Gate) {
                if up_to_date {
                    log(&mut next, &mut fx, SKIPPED_LINE.to_string());
                    advance(&mut next, &mut fx, key.step + 1);
                } else {
                    begin_process(&mut next, &mut fx);
                }
            }
        }
        BuildEvent::Output { key, lines } => {
            if is_current(&next, key) {
                output(&mut next, &mut fx, lines);
            }
        }
        BuildEvent::Progress { key, event } => {
            if let Some(batch) = next.batch.as_mut().filter(|b| key_matches(b, key) && !b.cancelling) {
                batch.current.progress = match event {
                    LinkerEvent::Progress(p) => Some(p),
                    LinkerEvent::StepEnded => None,
                };
            }
        }
        BuildEvent::StepExited { key, exit_code, at_ms } => {
            if is_current(&next, key) {
                step_exited(&mut next, &mut fx, exit_code, at_ms);
            }
        }
        BuildEvent::StepFailedToStart { key, message, at_ms } => {
            if is_current(&next, key) {
                let end = if next.is_cancelling() { End::Cancelled } else { End::FailedToRun(message) };
                end_project(&mut next, &mut fx, end, at_ms);
            }
        }
    }
    (next, fx)
}

fn key_matches(batch: &Batch, key: StepKey) -> bool {
    batch.run == key.run && batch.current.project == key.project && batch.current.step == key.step
}

fn is_current(state: &BuildState, key: StepKey) -> bool {
    state.batch.as_ref().is_some_and(|b| key_matches(b, key))
}

fn phase_is(state: &BuildState, phase: &Phase) -> bool {
    state.batch.as_ref().is_some_and(|b| &b.current.phase == phase)
}

fn current_key(batch: &Batch) -> StepKey {
    StepKey { run: batch.run, project: batch.current.project, step: batch.current.step }
}

fn project_key(state: &BuildState) -> String {
    state.batch.as_ref().and_then(|b| b.projects.get(b.current.project)).map(|p| p.key.clone()).unwrap_or_default()
}

/// Appends to the current project's log, counting its `^1`/`^3` lines.
fn log(state: &mut BuildState, fx: &mut Vec<BuildEffect>, text: String) {
    let project = project_key(state);
    if let Some(batch) = state.batch.as_mut() {
        batch.current.diagnostics.push(&text);
    }
    fx.push(BuildEffect::Log { project, text });
}

fn start(
    state: &mut BuildState,
    fx: &mut Vec<BuildEffect>,
    run: RunId,
    kind: BuildKind,
    projects: Vec<ProjectPlan>,
    launch: Option<Command>,
    at_ms: u64,
) {
    if state.batch.is_some() {
        fx.push(BuildEffect::Status(super::mode::ALREADY_RUNNING.to_string()));
        return;
    }
    let launch = if matches!(kind, BuildKind::PreparePublish { .. }) { None } else { launch };
    // A project with no steps would record an empty "successful" build: Build & run with nothing ticked is a run.
    let projects: Vec<ProjectPlan> = projects.into_iter().filter(|p| !p.steps.is_empty()).collect();
    if projects.is_empty() {
        match launch {
            None => fx.push(BuildEffect::Status(super::mode::NOTHING_TO_BUILD.to_string())),
            Some(_) if state.game_running => {
                fx.push(BuildEffect::Status(super::mode::NO_STEPS_GAME_RUNNING.to_string()))
            }
            Some(command) => fx.push(BuildEffect::Launch { command, log_to: None }),
        }
        return;
    }
    if matches!(kind, BuildKind::Build { .. }) {
        fx.push(BuildEffect::Status(super::mode::BUILDING_STATUS.to_string()));
    }
    let current = Current {
        project: 0,
        queue: Vec::new(),
        step: 0,
        phase: Phase::Running,
        all_succeeded: true,
        exited_with_errors: false,
        failed_step: None,
        errors_before: 0,
        diagnostics: DiagnosticCounter::default(),
        links: Vec::new(),
        tail: None,
        progress: None,
        started_ms: at_ms,
        last_ms: at_ms,
    };
    state.batch =
        Some(Batch { run, kind, projects, launch, run_after: true, results: Vec::new(), current, cancelling: false });
    start_project(state, fx, 0, at_ms);
}

fn start_project(state: &mut BuildState, fx: &mut Vec<BuildEffect>, index: usize, at_ms: u64) {
    let Some(batch) = state.batch.as_mut() else { return };
    let Some(plan) = batch.projects.get(index) else { return };
    let count = batch.projects.len();
    let section = (count > 1).then(|| crate::log::section_line(index + 1, count, &plan.name));
    fx.push(BuildEffect::BeginLog { project: plan.key.clone(), section });
    batch.current = Current {
        project: index,
        queue: plan.steps.clone(),
        step: 0,
        phase: Phase::Preflight(0),
        all_succeeded: true,
        exited_with_errors: false,
        failed_step: None,
        errors_before: 0,
        diagnostics: DiagnosticCounter::default(),
        links: Vec::new(),
        tail: None,
        progress: None,
        started_ms: at_ms,
        last_ms: at_ms,
    };
    if let BuildKind::PreparePublish { moved_xpaks } = batch.kind {
        log(state, fx, "Prepare for publish\n".to_string());
        log(
            state,
            fx,
            match moved_xpaks {
                0 => "No generated XPaks needed cleanup.\n".to_string(),
                n => format!("Moved {n} generated XPak file{} to the Recycle Bin.\n", if n == 1 { "" } else { "s" }),
            },
        );
        log(state, fx, "Linking all languages without launching the game.\n".to_string());
    }
    preflight(state, fx, 0, at_ms);
}

/// A carry project is never linked by the stock linker: checked before anything runs.
fn preflight(state: &mut BuildState, fx: &mut Vec<BuildEffect>, from: usize, at_ms: u64) {
    let Some(batch) = state.batch.as_mut() else { return };
    for i in from..batch.current.queue.len() {
        let step = &batch.current.queue[i];
        let Some(link) = step.link() else { continue };
        if let Some(reason) = link.blocked.clone() {
            refuse(state, fx, i, &reason, at_ms);
            return;
        }
        if link.carry.is_some() && link.fallback.is_some() {
            batch.current.phase = Phase::Preflight(i);
            batch.current.step = i;
            let key = current_key(batch);
            fx.push(BuildEffect::ProbeDragon { key, exe: step.command.exe.clone(), env: step.environment() });
            return;
        }
    }
    advance(state, fx, 0);
}

fn refuse(state: &mut BuildState, fx: &mut Vec<BuildEffect>, index: usize, reason: &str, at_ms: u64) {
    let Some(batch) = state.batch.as_ref() else { return };
    let Some(step) = batch.current.queue.get(index) else { return };
    let text = format!("\n[launcher] {}: {reason}\n", step.command.description);
    let outcome = step.link().map(|l| LinkOutcome {
        linker: l.linker,
        fell_back: false,
        exit_code: dragon::EXIT_STOCK_CARRY,
        ran: false,
    });
    log(state, fx, text);
    if let Some(outcome) = outcome {
        record_link(state, fx, outcome);
    }
    end_project(state, fx, End::Refused, at_ms);
}

fn record_link(state: &mut BuildState, fx: &mut Vec<BuildEffect>, outcome: LinkOutcome) {
    let Some(batch) = state.batch.as_mut() else { return };
    batch.current.links.push(outcome);
    let project =
        batch.current.queue.get(batch.current.step).and_then(Step::link).map(|l| l.project.clone()).unwrap_or_default();
    fx.push(BuildEffect::RecordLink { project, outcome });
}

fn dragon_probed(state: &mut BuildState, fx: &mut Vec<BuildEffect>, probe: &DragonProbe) {
    let Some(batch) = state.batch.as_ref() else { return };
    match batch.current.phase.clone() {
        Phase::Preflight(i) => {
            let carry = batch.current.queue.get(i).and_then(Step::link).and_then(|l| l.carry.clone());
            let capability = carry.as_ref().map_or(dragon::STOCK_CARRY_CAPABILITY, dragon::StockDependency::capability);
            let has = probe.info.as_ref().is_some_and(|info| info.has(capability));
            let at_ms = batch.current.started_ms;
            match dragon::carry_blocked_reason(true, true, true, has, carry.as_ref()) {
                Some(reason) => refuse(state, fx, i, &reason, at_ms),
                None => preflight(state, fx, i + 1, at_ms),
            }
        }
        Phase::Probing => {
            let Some(step) = batch.current.queue.get(batch.current.step) else { return };
            let header = dragon::header(&step.command.exe, probe.info.as_ref(), probe.dev_build, probe.written);
            log(state, fx, format!("\n{header}\n"));
            spawn(state, fx, probe.supports_progress.then_some(ProgressFlag::Dragon));
        }
        Phase::Gate | Phase::Running => {}
    }
}

/// Runs steps from `index`: the gate for gdtdb, Dragon's probe for a Dragon link, otherwise straight to spawn.
fn advance(state: &mut BuildState, fx: &mut Vec<BuildEffect>, index: usize) {
    let Some(batch) = state.batch.as_mut() else { return };
    batch.current.step = index;
    let Some(step) = batch.current.queue.get(index) else {
        let (success, at_ms) = (batch.current.all_succeeded, batch.current.last_ms);
        end_project(state, fx, End::Steps(success), at_ms);
        return;
    };
    if step.kind == StepKind::GdtDb {
        batch.current.phase = Phase::Gate;
        fx.push(BuildEffect::CheckGate { key: current_key(batch) });
        return;
    }
    begin_process(state, fx);
}

fn begin_process(state: &mut BuildState, fx: &mut Vec<BuildEffect>) {
    let Some(batch) = state.batch.as_mut() else { return };
    let Some(step) = batch.current.queue.get(batch.current.step) else { return };
    if step.is_dragon() {
        batch.current.phase = Phase::Probing;
        fx.push(BuildEffect::ProbeDragon {
            key: current_key(batch),
            exe: step.command.exe.clone(),
            env: step.environment(),
        });
        return;
    }
    let compiler = step.compiler();
    let header = step.link().and_then(|l| l.header.clone()).or_else(|| compiler?.log_header());
    let progress = compiler.and_then(Compiler::progress_flag);
    if let Some(header) = header {
        log(state, fx, format!("\n{header}\n"));
    }
    spawn(state, fx, progress);
}

fn spawn(state: &mut BuildState, fx: &mut Vec<BuildEffect>, progress: Option<ProgressFlag>) {
    let Some(batch) = state.batch.as_ref() else { return };
    let Some(step) = batch.current.queue.get(batch.current.step).cloned() else { return };
    let key = current_key(batch);
    log(state, fx, format!("\n{}\n", step.command));
    if let Some(batch) = state.batch.as_mut() {
        batch.current.phase = Phase::Running;
        batch.current.tail = None;
        batch.current.errors_before = batch.current.diagnostics.errors;
    }
    fx.push(BuildEffect::Spawn {
        key,
        exe: step.command.exe.clone(),
        args: step.command.args.clone(),
        working_dir: step.command.working_dir().to_string(),
        env: step.environment(),
        input: step.input.clone(),
        progress,
    });
}

fn output(state: &mut BuildState, fx: &mut Vec<BuildEffect>, lines: Vec<String>) {
    if lines.is_empty() {
        return;
    }
    if let Some(batch) = state.batch.as_mut()
        && let Some(last) = lines.iter().rev().find(|l| !l.trim().is_empty())
    {
        batch.current.tail = Some(last.clone());
    }
    let mut text = lines.join("\n");
    text.push('\n');
    log(state, fx, text);
}

fn step_exited(state: &mut BuildState, fx: &mut Vec<BuildEffect>, exit_code: i32, at_ms: u64) {
    let Some(batch) = state.batch.as_mut() else { return };
    if batch.current.phase != Phase::Running {
        return;
    }
    batch.current.progress = None;
    batch.current.last_ms = at_ms;
    if batch.cancelling {
        // A cancelled gdtdb leaves the database unknown: the next build runs it (`GdtDbGate.Forget`).
        if batch.current.queue.get(batch.current.step).is_some_and(|s| s.kind == StepKind::GdtDb) {
            fx.push(BuildEffect::RecordGate { clean: false });
        }
        end_project(state, fx, End::Cancelled, at_ms);
        return;
    }
    let ignore = matches!(batch.kind, BuildKind::Build { ignore_errors: true });
    let index = batch.current.step;
    let Some(step) = batch.current.queue.get(index).cloned() else { return };
    let link = step.link();
    let next = match link {
        Some(l) if l.fallback.is_some() => dragon::after_step(exit_code, l.carry.is_some(), l.only_dragon.is_some()),
        _ => Next::Accept,
    };
    if step.kind == StepKind::GdtDb {
        // gdtdb reports errors (duplicate assets, say) in its exit code or its output; those builds keep running it.
        let printed = state.batch.as_ref().is_some_and(|b| b.current.diagnostics.errors > b.current.errors_before);
        fx.push(BuildEffect::RecordGate { clean: exit_code == 0 && !printed });
    }
    if let (Next::UseStockLinker, Some(fallback)) = (next, link.and_then(|l| l.fallback.clone())) {
        let text = format!(
            "\n[launcher] Dragon can't link this yet (exit {}), so the stock linker is linking it.\n",
            dragon::hex_exit(exit_code)
        );
        log(state, fx, text);
        if let Some(batch) = state.batch.as_mut() {
            batch.current.queue.insert(index + 1, *fallback);
        }
        advance(state, fx, index + 1);
        return;
    }
    let outcome = link.map(|l| LinkOutcome { linker: l.linker, fell_back: l.fell_back, exit_code, ran: true });
    let failed = if next == Next::FailStockCarry {
        let carry = link.and_then(|l| l.carry.clone());
        log(state, fx, format!("\n[launcher] {}\n", dragon::carry_failure_message(exit_code, carry.as_ref())));
        true
    } else if next == Next::FailModules {
        let what = link.and_then(|l| l.only_dragon.as_deref()).unwrap_or_default();
        log(state, fx, format!("\n[launcher] {}\n", dragon::modules_failure_message(exit_code, what)));
        true
    } else {
        let tail = state.batch.as_ref().and_then(|b| b.current.tail.clone());
        outcome::step_failed(exit_code, tail.as_deref())
    };
    if let Some(outcome) = outcome {
        record_link(state, fx, outcome);
    }
    if failed && let Some(note) = step.compiler().and_then(|c| c.failure_note(exit_code)) {
        log(state, fx, format!("\n{note}\n"));
    }
    if let Some(batch) = state.batch.as_mut() {
        batch.current.all_succeeded &= !failed;
        if failed {
            batch.current.failed_step.get_or_insert(step.kind.label());
        }
        batch.current.exited_with_errors |= exit_code != 0;
    }
    if failed && !ignore {
        end_project(state, fx, End::Steps(false), at_ms);
        return;
    }
    advance(state, fx, index + 1);
}

enum End {
    /// Whether every step ran to the end.
    Steps(bool),
    /// Refused before any step ran.
    Refused,
    Cancelled,
    FailedToRun(String),
}

#[path = "run_end.rs"]
mod end;
use end::end_project;

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
