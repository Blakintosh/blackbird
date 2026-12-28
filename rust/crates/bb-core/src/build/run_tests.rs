use super::*;
use crate::build::crucible::Compiler;
use crate::build::dragon::{EXIT_INTERNAL, EXIT_OUTPUTS_HELD, EXIT_STOCK_CARRY, EXIT_UNSUPPORTED, StockDependency};
use crate::build::plan::{DragonSetup, PlanInputs, Purpose, plan};
use crate::build::steps::{MapSteps, ProjectSteps};
use crate::dvars::LaunchConfig;

const RUN: RunId = RunId(7);

fn map_plan(name: &str, dragon: bool, carry: bool, compile: bool) -> ProjectPlan {
    let project =
        ProjectSteps::Map { name: name.into(), steps: MapSteps { compile, link: true, ..MapSteps::default() } };
    let carry_of =
        move |_: &str, _: &str| carry.then(|| StockDependency { marker: "m".into(), assets: 2, sound_aliases: 0 });
    let inputs = PlanInputs {
        modules: Default::default(),
        game_path: "C:\\BO3",
        tools_path: "C:\\BO3",
        project: &project,
        purpose: Purpose::Build { language: "english".into(), run: None },
        config: LaunchConfig::Dev,
        dragon: DragonSetup {
            use_dragon: dragon,
            exe: dragon.then_some("C:\\BO3\\bin\\dragon.exe"),
            runtime_modules: true,
        },
        compiler: Compiler::default(),
        stock_carry: &carry_of,
        stock_anyway: &[],
    };
    ProjectPlan { key: format!("map:{name}"), name: name.into(), steps: plan(&inputs).steps }
}

fn game() -> Command {
    Command::new("C:\\BO3\\BlackOps3.exe", vec!["+set".into(), "fs_game".into(), "zm_a".into()], "Run game")
}

fn key(project: usize, step: usize) -> StepKey {
    StepKey { run: RUN, project, step }
}

struct Sim {
    state: BuildState,
    effects: Vec<BuildEffect>,
}

impl Sim {
    fn start(kind: BuildKind, projects: Vec<ProjectPlan>, launch: Option<Command>) -> Sim {
        let mut sim = Sim { state: BuildState::default(), effects: Vec::new() };
        sim.send(BuildEvent::Start { run: RUN, kind, projects, launch, at_ms: 1_000 });
        sim
    }

    fn send(&mut self, event: BuildEvent) -> Vec<BuildEffect> {
        let (next, fx) = reduce(self.state.clone(), event);
        self.state = next;
        self.effects.extend(fx.iter().cloned());
        fx
    }

    fn exit(&mut self, project: usize, step: usize, code: i32, lines: &[&str]) -> Vec<BuildEffect> {
        let lines = lines.iter().map(|l| (*l).to_string()).collect();
        self.send(BuildEvent::Output { key: key(project, step), lines });
        self.send(BuildEvent::StepExited { key: key(project, step), exit_code: code, at_ms: 5_000 })
    }

    fn log(&self, project: &str) -> String {
        self.effects
            .iter()
            .filter_map(|e| match e {
                BuildEffect::Log { project: p, text } if p == project => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn spawns(&self) -> Vec<(String, bool)> {
        self.effects
            .iter()
            .filter_map(|e| match e {
                BuildEffect::Spawn { exe, progress, .. } => Some((exe.clone(), progress.is_some())),
                _ => None,
            })
            .collect()
    }

    fn results(&self) -> Vec<(String, BuildStatus)> {
        self.effects
            .iter()
            .filter_map(|e| match e {
                BuildEffect::PersistResult { project, result } => Some((project.clone(), result.status)),
                _ => None,
            })
            .collect()
    }

    fn launched(&self) -> bool {
        self.effects.iter().any(|e| matches!(e, BuildEffect::Launch { .. }))
    }
}

fn build(ignore: bool) -> BuildKind {
    BuildKind::Build { ignore_errors: ignore }
}

#[test]
fn bb_build_06_gate_skips_or_runs_gdtdb() {
    let mut sim = Sim::start(build(false), vec![map_plan("zm_a", false, false, false)], None);
    assert!(sim.effects.contains(&BuildEffect::CheckGate { key: key(0, 0) }));
    sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: true });
    assert!(
        sim.log("map:zm_a").contains("\n[launcher] No GDT changes since the last gdtdb update, so it was skipped.\n")
    );
    assert_eq!(sim.spawns(), vec![("C:\\BO3\\bin\\linker_modtools.exe".to_string(), false)]);
    // The stock link names its linker, then its command line.
    assert!(sim.log("map:zm_a").ends_with(
        "\n[launcher] Linking with the stock linker (linker_modtools.exe).\n\nC:\\BO3\\bin\\linker_modtools.exe -language english -modsource zm_a\n"
    ));
    sim.exit(0, 1, 0, &["linking", "done: 0m1.00s"]);
    assert_eq!(sim.results(), vec![("map:zm_a".to_string(), BuildStatus::Succeeded)]);
    assert!(sim.log("map:zm_a").ends_with("\nBuild completed successfully.\n"));
    assert!(!sim.state.is_running());

    // A gdtdb that runs records a clean update, or forgets the state when it fails.
    let mut sim = Sim::start(build(true), vec![map_plan("zm_a", false, false, false)], None);
    sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: false });
    assert_eq!(sim.spawns()[0].0, "C:\\BO3\\gdtdb\\gdtdb.exe");
    let fx = sim.exit(0, 0, 1, &["^1duplicate asset"]);
    assert!(fx.contains(&BuildEffect::RecordGate { clean: false }));

    // Errors it printed count even when it exits 0.
    let mut sim = Sim::start(build(false), vec![map_plan("zm_a", false, false, false)], None);
    sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: false });
    assert!(sim.exit(0, 0, 0, &["^1duplicate asset"]).contains(&BuildEffect::RecordGate { clean: false }));

    // Cancelled mid-update: forgotten too.
    let mut sim = Sim::start(build(false), vec![map_plan("zm_a", false, false, false)], None);
    sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: false });
    sim.send(BuildEvent::Cancel);
    let fx = sim.send(BuildEvent::StepExited { key: key(0, 0), exit_code: 1, at_ms: 10 });
    assert!(fx.contains(&BuildEffect::RecordGate { clean: false }));
    assert_eq!(sim.results()[0].1, BuildStatus::Cancelled);
}

#[test]
fn bb_build_09_dragon_unsupported_inserts_the_stock_linker() {
    for code in [EXIT_UNSUPPORTED, EXIT_INTERNAL] {
        let mut sim = Sim::start(build(false), vec![map_plan("zm_a", true, false, false)], None);
        sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: true });
        assert!(matches!(sim.effects.last(), Some(BuildEffect::ProbeDragon { .. })));
        let info =
            crate::build::dragon::parse_capabilities(r#"{"version":"1.0.0","commit":"abc","build_date":"1 Oct 2026"}"#);
        let probe = DragonProbe { info, written: None, dev_build: false, supports_progress: true };
        sim.send(BuildEvent::DragonProbed { key: key(0, 1), probe });
        assert!(sim.log("map:zm_a").contains("\n^4Dragon 1.0.0 (abc, built 1 Oct 2026)\n\nC:\\BO3\\bin\\dragon.exe -language english -modsource zm_a -debug -env dev\n"));
        assert_eq!(sim.spawns(), vec![("C:\\BO3\\bin\\dragon.exe".to_string(), true)]);
        sim.exit(0, 1, code, &[]);
        assert!(sim.log("map:zm_a").contains(&format!(
            "\n[launcher] Dragon can't link this yet (exit 0x{code:08X}), so the stock linker is linking it.\n"
        )));
        // The fallback has no header of its own.
        assert!(
            sim.log("map:zm_a").ends_with("\nC:\\BO3\\bin\\linker_modtools.exe -language english -modsource zm_a\n")
        );
        sim.exit(0, 2, 0, &[]);
        assert_eq!(sim.results(), vec![("map:zm_a".to_string(), BuildStatus::Succeeded)]);
        let links: Vec<LinkOutcome> = sim
            .effects
            .iter()
            .filter_map(|e| match e {
                BuildEffect::RecordLink { outcome, .. } => Some(*outcome),
                _ => None,
            })
            .collect();
        assert_eq!(
            links,
            vec![LinkOutcome { linker: crate::build::Linker::Stock, fell_back: true, exit_code: 0, ran: true }]
        );
        let BuildEffect::PersistResult { result, .. } =
            sim.effects.iter().rev().find(|e| matches!(e, BuildEffect::PersistResult { .. })).unwrap()
        else {
            unreachable!()
        };
        assert_eq!(result.linker_note.as_deref(), Some("linked with the stock linker (Dragon fell back)"));
        assert_eq!(result.duration_ms, 4_000);
    }
}

#[test]
fn bb_build_09_carry_project_fails_instead_of_falling_back() {
    let mut sim = Sim::start(build(false), vec![map_plan("zm_a", true, true, false)], None);
    // Preflight: the carry project's Dragon must be able to carry.
    assert!(matches!(sim.effects.last(), Some(BuildEffect::ProbeDragon { key: k, .. }) if *k == key(0, 1)));
    let carrying = DragonProbe {
        info: crate::build::dragon::parse_capabilities(r#"{"capabilities":["stock-carry"]}"#),
        ..DragonProbe::default()
    };
    sim.send(BuildEvent::DragonProbed { key: key(0, 1), probe: carrying.clone() });
    assert!(sim.effects.contains(&BuildEffect::CheckGate { key: key(0, 0) }));
    sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: true });
    sim.send(BuildEvent::DragonProbed { key: key(0, 1), probe: carrying });
    sim.exit(0, 1, EXIT_UNSUPPORTED, &[]);
    assert!(sim.log("map:zm_a").contains("\n[launcher] Dragon couldn't link this project (exit 0x0BB10001), and it uses stock assets only Dragon can link, so the stock linker wasn't used. Create a local copy in Apex, or choose Dragon as the linker.\n"));
    assert_eq!(sim.results(), vec![("map:zm_a".to_string(), BuildStatus::Failed)]);
    assert_eq!(sim.spawns().len(), 1);

    // 0x0BB10003 always fails, even without a marker.
    let mut sim = Sim::start(build(false), vec![map_plan("zm_a", true, false, false)], None);
    sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: true });
    sim.send(BuildEvent::DragonProbed { key: key(0, 1), probe: DragonProbe::default() });
    sim.exit(0, 1, EXIT_STOCK_CARRY, &[]);
    assert!(
        sim.log("map:zm_a").contains("Dragon couldn't carry every stock asset this project uses (exit 0x0BB10003).")
    );
    assert_eq!(sim.results()[0].1, BuildStatus::Failed);

    // 0x0BB10004: Dragon's own failed build, no fallback.
    let mut sim = Sim::start(build(false), vec![map_plan("zm_a", true, false, false)], None);
    sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: true });
    sim.send(BuildEvent::DragonProbed { key: key(0, 1), probe: DragonProbe::default() });
    sim.exit(0, 1, EXIT_OUTPUTS_HELD, &["^1ERROR: the game holds zm_a.ff"]);
    assert_eq!(sim.spawns().len(), 1);
    assert_eq!(sim.results()[0].1, BuildStatus::Failed);
}

#[test]
fn bb_drag_03_preflight_refuses_a_dragon_without_stock_carry() {
    let mut sim = Sim::start(build(false), vec![map_plan("zm_a", true, true, true)], None);
    sim.send(BuildEvent::DragonProbed { key: key(0, 2), probe: DragonProbe::default() });
    assert!(sim.log("map:zm_a").contains("\n[launcher] Link zm_a (Dragon): This project uses stock assets that only Dragon can link, and this Dragon can't carry stock assets, so the stock linker would drop them. Create a local copy in Apex, or choose Dragon as the linker.\n"));
    assert!(sim.spawns().is_empty());
    assert_eq!(sim.results()[0].1, BuildStatus::Failed);
    assert!(sim.effects.iter().any(|e| matches!(e, BuildEffect::RecordLink { outcome, .. } if !outcome.ran && outcome.exit_code == EXIT_STOCK_CARRY)));
    // Ignoring errors doesn't make a refusal a build: the game would run what's left of the last one.
    let mut sim = Sim::start(build(true), vec![map_plan("zm_a", true, true, true)], Some(game()));
    sim.send(BuildEvent::DragonProbed { key: key(0, 2), probe: DragonProbe::default() });
    assert_eq!(sim.results()[0].1, BuildStatus::Failed);
    assert!(!sim.launched());
}

#[test]
fn bb_build_13_outcomes_from_exit_codes_and_error_lines() {
    // Non-zero after "done:": completed with errors (the ^1 line counted).
    let mut sim = Sim::start(build(false), vec![map_plan("zm_a", false, false, false)], Some(game()));
    sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: true });
    sim.exit(0, 1, 1, &["^1ERROR: bad asset", "done: 0m46.40s", "  "]);
    assert_eq!(sim.results()[0].1, BuildStatus::CompletedWithErrors);
    // Errors block the run.
    assert!(sim.log("map:zm_a").ends_with(
        "\nGame not launched because the build reported errors. Use Build & run (ignore errors) to launch anyway.\n"
    ));
    assert!(!sim.launched());
    // Exit 0 with a ^1 line: completed with errors; ignoring errors launches.
    let mut sim = Sim::start(build(true), vec![map_plan("zm_a", false, false, false)], Some(game()));
    sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: true });
    sim.exit(0, 1, 0, &["^1ERROR: bad asset"]);
    assert_eq!(sim.results()[0].1, BuildStatus::CompletedWithErrors);
    assert!(sim.effects.contains(&BuildEffect::Launch { command: game(), log_to: Some("map:zm_a".into()) }));
    // Non-zero after "done:" with nothing printed in red still reported errors.
    let mut sim = Sim::start(build(false), vec![map_plan("zm_a", false, false, false)], Some(game()));
    sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: true });
    sim.exit(0, 1, 1, &["done: 0m1s"]);
    assert_eq!(sim.results()[0].1, BuildStatus::CompletedWithErrors);
    assert!(!sim.launched());
    // Non-zero without "done:": failed, and nothing runs.
    let mut sim = Sim::start(build(false), vec![map_plan("zm_a", false, false, true)], Some(game()));
    sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: true });
    sim.exit(0, 1, 3, &["crash"]);
    assert_eq!(sim.spawns().len(), 1);
    assert_eq!(sim.results()[0].1, BuildStatus::Failed);
    assert!(!sim.launched());
    // A tool that can't start fails the build.
    let mut sim = Sim::start(build(true), vec![map_plan("zm_a", false, false, false)], Some(game()));
    sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: true });
    sim.send(BuildEvent::StepFailedToStart { key: key(0, 1), message: "Access is denied.".into(), at_ms: 2_000 });
    assert!(sim.log("map:zm_a").ends_with("\nBuild failed to run: Access is denied.\n"));
    assert_eq!(sim.results()[0].1, BuildStatus::Failed);
    assert!(!sim.launched());
}

#[test]
fn bb_build_14_run_after_build_and_just_run() {
    let mut sim = Sim::start(build(false), vec![map_plan("zm_a", false, false, false)], Some(game()));
    sim.send(BuildEvent::GameRunning(true));
    sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: true });
    sim.exit(0, 1, 0, &[]);
    assert!(
        sim.log("map:zm_a")
            .ends_with("\nBuild completed successfully.\n\nGame is already running; skipped launch step.\n")
    );
    let said = sim.state.last.as_ref().unwrap().summary();
    assert!(said.ends_with(" · Game was already running"), "{said}");
    // Unticking Run after build while it runs withdraws the launch, and ticking it again brings it back.
    for (wanted, last) in [(false, true), (true, false)] {
        let mut sim = Sim::start(build(false), vec![map_plan("zm_a", false, false, false)], Some(game()));
        sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: true });
        sim.send(BuildEvent::RunAfter(last));
        sim.send(BuildEvent::RunAfter(wanted));
        sim.exit(0, 1, 0, &[]);
        assert_eq!(sim.launched(), wanted);
    }
    // No steps + Build & run is just a run.
    let empty = ProjectPlan { key: "map:zm_a".into(), name: "zm_a".into(), steps: vec![] };
    let sim = Sim::start(build(false), vec![empty.clone()], Some(game()));
    assert_eq!(sim.effects, vec![BuildEffect::Launch { command: game(), log_to: None }]);
    let sim = Sim::start(build(false), vec![empty.clone()], None);
    assert_eq!(sim.effects, vec![BuildEffect::Status("Select a project and at least one build step.".into())]);
    let mut running = Sim { state: BuildState { game_running: true, ..BuildState::default() }, effects: vec![] };
    running.send(BuildEvent::Start {
        run: RUN,
        kind: build(false),
        projects: vec![empty],
        launch: Some(game()),
        at_ms: 0,
    });
    assert_eq!(
        running.effects,
        vec![BuildEffect::Status("No build steps selected, and the game is already running.".into())]
    );
}

#[test]
fn bb_build_12_cancel_kills_and_marks_the_rest_not_built() {
    let projects = vec![
        map_plan("zm_a", false, false, false),
        map_plan("zm_b", false, false, false),
        map_plan("zm_c", false, false, false),
    ];
    let mut sim = Sim::start(build(false), projects, Some(game()));
    sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: true });
    sim.exit(0, 1, 0, &[]);
    sim.send(BuildEvent::GateChecked { key: key(1, 0), up_to_date: true });
    let fx = sim.send(BuildEvent::Cancel);
    assert_eq!(fx, vec![BuildEffect::Status("Cancelling the build…".into()), BuildEffect::KillRun { run: RUN }]);
    assert!(sim.state.is_cancelling());
    assert!(sim.send(BuildEvent::Cancel).is_empty());
    sim.send(BuildEvent::StepExited { key: key(1, 1), exit_code: -1, at_ms: 9_000 });
    assert!(sim.log("map:zm_b").ends_with("\nBuild cancelled.\n"));
    assert!(!sim.launched());
    let report = sim.state.last.clone().unwrap();
    assert_eq!(
        report.results.iter().map(|(k, r)| (k.as_str(), r.as_ref().map(|r| r.status))).collect::<Vec<_>>(),
        vec![
            ("map:zm_a", Some(BuildStatus::Succeeded)),
            ("map:zm_b", Some(BuildStatus::Cancelled)),
            ("map:zm_c", None),
        ]
    );
    assert_eq!(report.summary(), "Cancelled · finished 1 of 3 projects · 1 succeeded");
    // A late event for the old run changes nothing.
    let before = sim.state.clone();
    sim.send(BuildEvent::StepExited { key: key(1, 1), exit_code: 0, at_ms: 9_500 });
    assert_eq!(sim.state, before);

    // Cancel while the gate is being checked: no process, the run ends when the check returns.
    let mut sim = Sim::start(build(false), vec![map_plan("zm_a", false, false, false)], None);
    sim.send(BuildEvent::Cancel);
    sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: false });
    assert!(sim.spawns().is_empty());
    assert_eq!(sim.results()[0].1, BuildStatus::Cancelled);
}

#[test]
fn bb_batch_05_batch_continues_past_failures_in_order() {
    let projects = vec![
        map_plan("zm_a", false, false, false),
        map_plan("zm_b", false, false, false),
        map_plan("zm_c", false, false, false),
    ];
    let mut sim = Sim::start(build(false), projects, Some(game()));
    assert!(
        sim.effects
            .contains(&BuildEffect::BeginLog { project: "map:zm_a".into(), section: Some("1 of 3 · zm_a".into()) })
    );
    sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: true });
    sim.exit(0, 1, 5, &["crash"]);
    assert!(
        sim.effects
            .contains(&BuildEffect::BeginLog { project: "map:zm_b".into(), section: Some("2 of 3 · zm_b".into()) })
    );
    sim.send(BuildEvent::GateChecked { key: key(1, 0), up_to_date: true });
    sim.exit(1, 1, 0, &["^1ERROR"]);
    sim.send(BuildEvent::GateChecked { key: key(2, 0), up_to_date: true });
    sim.exit(2, 1, 0, &[]);
    assert_eq!(
        sim.results(),
        vec![
            ("map:zm_a".to_string(), BuildStatus::Failed),
            ("map:zm_b".to_string(), BuildStatus::CompletedWithErrors),
            ("map:zm_c".to_string(), BuildStatus::Succeeded),
        ]
    );
    // Each project's diagnostics are its own.
    assert_eq!(sim.state.last.as_ref().unwrap().results[2].1.as_ref().unwrap().errors, 0);
    // Without ignoring errors, a failed project keeps the game from running.
    assert!(!sim.launched());
    assert_eq!(
        sim.state.last.as_ref().unwrap().summary(),
        "Built 3 projects · 1 succeeded · 1 with errors · 1 failed · zm_a · Link failed · Game not started"
    );
}

#[test]
fn bb_batch_03_run_after_a_batch_needs_every_project_clean() {
    let two = || vec![map_plan("zm_a", false, false, false), map_plan("zm_b", false, false, false)];
    let finish = |sim: &mut Sim, errors: bool| {
        sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: true });
        sim.exit(0, 1, 0, if errors { &["^1ERROR"] } else { &[] });
        sim.send(BuildEvent::GateChecked { key: key(1, 0), up_to_date: true });
        sim.exit(1, 1, 0, &[]);
    };
    let mut clean = Sim::start(build(false), two(), Some(game()));
    finish(&mut clean, false);
    assert!(clean.effects.contains(&BuildEffect::Launch { command: game(), log_to: Some("map:zm_b".into()) }));
    assert_eq!(clean.state.last.as_ref().unwrap().summary(), "Built 2 projects · 2 succeeded");
    let mut errors = Sim::start(build(false), two(), Some(game()));
    finish(&mut errors, true);
    assert!(!errors.launched());
    assert!(errors.log("map:zm_b").ends_with("Use Build & run (ignore errors) to launch anyway.\n"));
    let mut ignoring = Sim::start(build(true), two(), Some(game()));
    finish(&mut ignoring, true);
    assert!(ignoring.launched());
}

#[test]
fn bb_drag_04_prepare_for_publish_run() {
    let mut sim = Sim::start(
        BuildKind::PreparePublish { moved_xpaks: 2 },
        vec![map_plan("zm_a", false, false, false)],
        Some(game()),
    );
    assert!(sim.log("map:zm_a").starts_with("Prepare for publish\nMoved 2 generated XPak files to the Recycle Bin.\nLinking all languages without launching the game.\n"));
    assert!(!sim.effects.iter().any(|e| matches!(e, BuildEffect::Status(_))));
    sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: true });
    sim.exit(0, 1, 0, &["^1ERROR"]);
    assert_eq!(sim.results()[0].1, BuildStatus::PublishPrepWithErrors);
    assert!(sim.log("map:zm_a").ends_with("\nPrepare for publish completed, but errors were reported in the log.\n"));
    assert!(!sim.launched());
    assert_eq!(
        sim.state.last.as_ref().unwrap().summary(),
        "Prepare for publish completed with errors · linked with the stock linker"
    );
}

#[test]
fn bb_build_17_progress_follows_the_current_step() {
    let mut sim = Sim::start(build(false), vec![map_plan("zm_a", true, false, false)], None);
    sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: true });
    sim.send(BuildEvent::DragonProbed {
        key: key(0, 1),
        probe: DragonProbe { supports_progress: true, ..DragonProbe::default() },
    });
    let mut parser = crate::build::progress::ProgressParser::default();
    let event = parser.apply(r#"{"event":"progress","pct":50,"label":"Linking"}"#).unwrap();
    sim.send(BuildEvent::Progress { key: key(0, 0), event: event.clone() });
    assert!(sim.state.batch.as_ref().unwrap().current.progress.is_none());
    sim.send(BuildEvent::Progress { key: key(0, 1), event });
    assert_eq!(sim.state.batch.as_ref().unwrap().current.progress.as_ref().unwrap().describe(), "50% · Linking");
    sim.send(BuildEvent::Progress { key: key(0, 1), event: LinkerEvent::StepEnded });
    assert!(sim.state.batch.as_ref().unwrap().current.progress.is_none());
}

fn crucible_sim(progress: bool) -> Sim {
    let mut plan = map_plan("zm_a", false, false, true);
    plan.steps.truncate(2);
    plan.steps[1].kind =
        StepKind::Compile(Compiler::Crucible { exe: String::new(), header: "^4Crucible 0.1.0".into(), progress });
    let mut sim = Sim::start(build(false), vec![plan], None);
    sim.send(BuildEvent::GateChecked { key: key(0, 0), up_to_date: true });
    sim
}

#[test]
fn bb_cru_03_a_crucible_compile_opens_with_its_header_and_reports_progress_when_it_can() {
    for (can, flag) in [(true, Some(ProgressFlag::Crucible)), (false, None)] {
        let mut sim = crucible_sim(can);
        assert!(sim.log("map:zm_a").contains("\n^4Crucible 0.1.0\n"));
        let progress = sim.effects.iter().find_map(|e| match e {
            BuildEffect::Spawn { progress, .. } => Some(*progress),
            _ => None,
        });
        assert_eq!(progress, Some(flag));
        sim.exit(0, 1, 0, &["Writing zm_a.d3dbsp"]);
        assert_eq!(sim.results(), vec![("map:zm_a".to_string(), BuildStatus::Succeeded)]);
    }
}

#[test]
fn bb_cru_04_a_failed_crucible_compile_stands_and_says_how_to_switch() {
    let mut sim = crucible_sim(true);
    sim.exit(0, 1, 3, &["^1ERROR: something"]);
    assert!(
        sim.log("map:zm_a")
            .contains("Crucible stopped (exit 3). To use the stock compiler, choose cod2map64 beside Compile.")
    );
    assert_eq!(sim.spawns().len(), 1, "cod2map64 doesn't run in its place");
    assert_eq!(sim.results(), vec![("map:zm_a".to_string(), BuildStatus::Failed)]);
}
