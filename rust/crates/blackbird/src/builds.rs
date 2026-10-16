//! Build, Run, Cancel and Close game from any entry point (buttons, Ctrl+B, F5, the palette), and the
//! Build and Run buttons' state. The build itself runs in [`crate::build_session::BuildSession`].

use bb_core::build::batch;
use bb_core::build::mode::{self, BuildContext, Trigger};
use bb_core::build::plan::{PlanDecision, Purpose};
use bb_core::build::run::{BuildKind, ProjectPlan};
use bb_core::launch::{self, RunContext, RunTarget, Selected};
use bb_core::runmap::RunMapState;
use bo3::project::{Project, ProjectKind};
use titanium::prelude::*;

use crate::build_plan::{self, Install};
use crate::projects::InstallState;
use crate::workbench::{BuildMode, Workbench};

/// The selection is locked while a build runs (BB-BUILD-13).
pub const LOCKED_REASON: &str = "Wait for the build to finish.";

fn core_mode(mode: BuildMode) -> bb_core::build::BuildMode {
    match mode {
        BuildMode::Build => bb_core::build::BuildMode::Build,
        BuildMode::BuildAndRun => bb_core::build::BuildMode::BuildAndRun,
        BuildMode::BuildAndRunIgnoringErrors => bb_core::build::BuildMode::BuildAndRunIgnoringErrors,
    }
}

/// Why a mod's run map can't be used, for `RunContext`/`BuildContext`.
struct MapFiles;
impl bb_core::runmap::MapFiles for MapFiles {
    fn is_dir(&self, path: &str) -> bool {
        std::path::Path::new(path).is_dir()
    }
    fn is_file(&self, path: &str) -> bool {
        std::path::Path::new(path).is_file()
    }
}

impl Workbench {
    pub(crate) fn install(&self, cx: &App) -> Option<Install> {
        match &self.projects.read(cx).install {
            InstallState::Ready { game, tools } => Some(Install { game: game.clone(), tools: tools.clone() }),
            _ => None,
        }
    }

    fn run_map(&self, project: &Project, install: &Install, cx: &App) -> Option<RunMapState> {
        (project.kind == ProjectKind::Mod).then(|| {
            let ps = self.settings.read(cx).snapshot.project_or_default(&project.key().to_string());
            RunMapState::check(&install.game, &ps.quick_launch_map, &MapFiles)
        })
    }

    pub(crate) fn run_context(&self, cx: &App) -> RunContext {
        let session = self.session.read(cx);
        let mut context = RunContext {
            has_project: false,
            game_running: session.game.is_running(),
            build_running: session.is_running(),
            ..RunContext::default()
        };
        let (Some(project), Some(install)) = (self.projects.read(cx).active().cloned(), self.install(cx)) else { return context };
        let ps = self.settings.read(cx).snapshot.project_or_default(&project.key().to_string());
        context.has_project = true;
        context.launch_online = ps.launch_online;
        context.can_launch = build_plan::can_launch(&install, ps.launch_online);
        context.run_map = self.run_map(&project, &install, cx);
        context
    }

    pub(crate) fn build_context(&self, cx: &App) -> BuildContext {
        let projects = self.projects.read(cx);
        let session = self.session.read(cx);
        let mut context = BuildContext {
            has_project: !projects.selected.is_empty(),
            build_running: session.is_running(),
            scanning: false,
            ..BuildContext::default()
        };
        let Some(install) = self.install(cx) else { return context };
        let settings = &self.settings.read(cx).snapshot;
        let selected = projects.selected_projects();
        context.has_steps = selected.iter().any(|p| build_plan::project_steps(p, &settings.project_or_default(&p.key().to_string())).has_steps());
        if let [project] = selected.as_slice() {
            let ps = settings.project_or_default(&project.key().to_string());
            let steps = build_plan::project_steps(project, &ps);
            context.is_map = project.kind == ProjectKind::Map;
            context.link_checked = steps.link_checked();
            context.launch_online = ps.launch_online;
            context.can_launch = build_plan::can_launch(&install, ps.launch_online);
            context.run_map_missing = self.run_map(project, &install, cx).filter(RunMapState::is_missing).map(|r| r.missing_reason());
        } else {
            context.can_launch = false;
        }
        context
    }

    /// The Build button's face and why it can't start ("" when it can).
    pub(crate) fn build_button(&self, cx: &App) -> (String, String) {
        let count = self.projects.read(cx).selected.len();
        let label = if self.session.read(cx).is_running() {
            "Cancel".to_string()
        } else if count > 1 {
            batch::build_button_text(count, core_mode(BuildMode::Build))
        } else {
            self.mode.label().to_string()
        };
        let mode = if count > 1 { BuildMode::Build } else { self.mode };
        (label, self.build_context(cx).blocked_reason(core_mode(mode)))
    }

    /// What Run can start for the selection, grouped (BB-GAME-08).
    pub(crate) fn run_target_groups(&self, cx: &App) -> Vec<(&'static str, Vec<RunTarget>)> {
        let settings = &self.settings.read(cx).snapshot;
        let selection: Vec<Selected> = self
            .projects
            .read(cx)
            .selected_projects()
            .iter()
            .map(|p| match p.kind {
                ProjectKind::Map => Selected::Map(p.name.clone()),
                ProjectKind::Mod => Selected::Mod {
                    name: p.name.clone(),
                    run_map: settings.project_or_default(&p.key().to_string()).quick_launch_map,
                },
            })
            .collect();
        launch::run_targets(&selection)
    }

    /// The target Run starts for a multi-selection: the one picked from the menu while it's offered, else bb-core's
    /// default.
    pub(crate) fn current_run_target(&self, cx: &App) -> Option<RunTarget> {
        launch::default_target(&self.run_target_groups(cx), self.run_target.as_ref())
    }

    pub(crate) fn pick_run_target(&mut self, target: RunTarget, cx: &mut Context<Self>) {
        self.run_target = Some(target);
        cx.notify();
    }

    /// The Run button's tooltip and whether it can run.
    pub(crate) fn run_button(&self, cx: &App) -> (bool, String) {
        if self.projects.read(cx).selected.len() > 1 {
            let session = self.session.read(cx);
            let target = self.current_run_target(cx);
            return match target {
                _ if session.game.is_running() => (false, "Black Ops III is already running. Close it from the status bar.".to_string()),
                _ if session.is_running() => (false, "Wait for the build to finish.".to_string()),
                Some(t) => (true, format!("Run {}", t.label())),
                None => (false, "Select one project to run it.".to_string()),
            };
        }
        let context = self.run_context(cx);
        (context.can_run(), context.tooltip(core_mode(self.mode)))
    }

    /// Build (BB-BUILD-14): the button, Ctrl+B, F5 and the palette. While a build runs, the button cancels it.
    pub(crate) fn build(&mut self, trigger: Trigger, window: &mut Window, cx: &mut Context<Self>) {
        if self.session.read(cx).is_running() {
            if matches!(trigger, Trigger::Button(_)) {
                self.session.update(cx, |s, cx| s.cancel(cx));
            } else {
                self.set_status(mode::ALREADY_RUNNING, cx);
            }
            return;
        }
        let Some(install) = self.install(cx) else { return };
        let selected: Vec<Project> = self.projects.read(cx).selected_projects().into_iter().cloned().collect();
        let batch = selected.len() > 1;
        let (run_after, ignore_errors) = if batch { (false, false) } else { trigger.request() };
        let mode = if run_after { if ignore_errors { BuildMode::BuildAndRunIgnoringErrors } else { BuildMode::BuildAndRun } } else { BuildMode::Build };
        let reason = self.build_context(cx).blocked_reason(core_mode(mode));
        if !reason.is_empty() {
            self.set_status(&reason, cx);
            return;
        }
        self.plan_and_start(install, selected, run_after, ignore_errors, false, window, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn plan_and_start(
        &mut self,
        install: Install,
        selected: Vec<Project>,
        run_after: bool,
        ignore_errors: bool,
        link_stock_anyway: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settings = self.settings.read(cx).snapshot.clone();
        let tree: Vec<String> = self.projects.read(cx).projects.iter().map(|p| p.key().to_string()).collect();
        let keys: Vec<String> = selected.iter().map(|p| p.key().to_string()).collect();
        let ordered = batch::in_tree_order(&keys, &tree);
        let mut plans = Vec::new();
        let mut launch = None;
        for key in &ordered {
            let Some(project) = selected.iter().find(|p| &p.key().to_string() == key) else { continue };
            let ps = settings.project_or_default(key);
            let run = (run_after && ordered.len() == 1).then(|| {
                build_plan::launch_command(&install, &ps, &build_plan::default_target(project, &ps))
            });
            let purpose = Purpose::Build { language: build_plan::effective_language(&install, &ps), run };
            match build_plan::decide(&install, &settings, project, purpose, link_stock_anyway) {
                PlanDecision::Ready(plan) => {
                    launch = launch.or(plan.run);
                    plans.push(ProjectPlan { key: key.clone(), name: project.name.clone(), steps: plan.steps });
                }
                PlanDecision::AskStockAnyway(question) => {
                    self.ask_stock_anyway(question, install, selected, run_after, ignore_errors, window, cx);
                    return;
                }
            }
        }
        self.projects.update(cx, |p, cx| {
            p.locked = Some(LOCKED_REASON.into());
            cx.notify();
        });
        self.status = None;
        self.session.update(cx, |s, cx| s.start(install, BuildKind::Build { ignore_errors }, plans, launch, cx));
    }

    #[allow(clippy::too_many_arguments)]
    fn ask_stock_anyway(
        &mut self,
        question: bb_core::build::plan::StockAnywayQuestion,
        install: Install,
        selected: Vec<Project>,
        run_after: bool,
        ignore_errors: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Declining is Cancel or Esc: the status says so until a build starts (accepting clears it).
        self.set_status(bb_core::build::plan::STOCK_ANYWAY_DECLINED, cx);
        let this = cx.entity().downgrade();
        let (title, message, action) = (question.title, question.message, question.action);
        window.defer(cx, move |window, cx| {
            titanium::dialog::open(window, cx, move |_, _| {
                let this = this.clone();
                let (install, selected) = (install.clone(), selected.clone());
                titanium::dialog::DialogSpec::new(
                    title,
                    text(Text::Body, message.clone()),
                    titanium::dialog::Verb::new(action),
                    move |window, cx| {
                        titanium::dialog::close(window, cx);
                        let (install, selected) = (install.clone(), selected.clone());
                        this.update(cx, |b, cx| b.plan_and_start(install, selected, run_after, ignore_errors, true, window, cx)).ok();
                    },
                )
            });
        });
    }

    /// Run (BB-GAME-01/02/08): the selected project's default target, or the picked target of a multi-selection,
    /// without building.
    pub(crate) fn run_game(&mut self, cx: &mut Context<Self>) {
        if self.projects.read(cx).selected.len() > 1 {
            let (can_run, reason) = self.run_button(cx);
            let (Some(target), Some(install), true) = (self.current_run_target(cx), self.install(cx), can_run) else {
                self.set_status(&reason, cx);
                return;
            };
            // The launch config and run options are the target map's (or the mod's, for its run map).
            let owner = match &target {
                RunTarget::Map { map } | RunTarget::MapWithMod { map, .. } => format!("map:{map}"),
                RunTarget::ModOnRunMap { mod_name, .. } => format!("mod:{mod_name}"),
            };
            let ps = self.settings.read(cx).snapshot.project_or_default(&owner);
            let command = build_plan::launch_command(&install, &ps, &target);
            self.session.update(cx, |s, cx| s.launch(command, None, cx));
            return;
        }
        let context = self.run_context(cx);
        if !context.can_run() {
            let reason = if context.game_running {
                launch::ALREADY_RUNNING.to_string()
            } else if context.build_running {
                launch::WAIT_FOR_BUILD.to_string()
            } else if !context.can_launch && context.has_project {
                launch::launcher_missing_status(context.launch_online).to_string()
            } else {
                context.tooltip(core_mode(self.mode))
            };
            self.set_status(&reason, cx);
            return;
        }
        let (Some(project), Some(install)) = (self.projects.read(cx).active().cloned(), self.install(cx)) else { return };
        let ps = self.settings.read(cx).snapshot.project_or_default(&project.key().to_string());
        let command = build_plan::launch_command(&install, &ps, &build_plan::default_target(&project, &ps));
        self.session.update(cx, |s, cx| s.launch(command, None, cx));
    }

    pub(crate) fn close_game(&mut self, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| s.close_game(cx));
    }

    pub(crate) fn set_status(&mut self, text: &str, cx: &mut Context<Self>) {
        self.status = Some(text.to_string().into());
        cx.notify();
    }

    /// Called when the session changes: unlock the selection once the build ends.
    pub(crate) fn session_changed(&mut self, cx: &mut Context<Self>) {
        let running = self.session.read(cx).is_running();
        let locked = self.projects.read(cx).locked.is_some();
        if locked && !running {
            self.projects.update(cx, |p, cx| {
                p.locked = None;
                cx.notify();
            });
        }
        cx.notify();
    }
}
