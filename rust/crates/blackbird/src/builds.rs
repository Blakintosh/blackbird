//! Build, Run, Cancel and Close game from any entry point (buttons, Ctrl+B, F5, the palette), and the
//! Build and Run buttons' state. The build itself runs in [`crate::build_session::BuildSession`]; planning reads
//! disk, so it runs in a background task, and what launching depends on is cached in [`LaunchEnv`].

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::guard::GuardedSpawn as _;
use bb_core::build::BuildMode;
use bb_core::build::batch;
use bb_core::build::mode::{self, BuildContext, F5};
use bb_core::build::plan::{STOCK_ANYWAY_ACTION, STOCK_ANYWAY_DECLINED, STOCK_ANYWAY_TITLE, StockAnywayQuestion};
use bb_core::build::run::BuildKind;
use bb_core::launch::{self, RunContext, RunTarget, Selected};
use bb_core::runmap::RunMapState;
use bb_services::build_inputs::{self, BatchDecision, Install, LaunchEnv, Selection};
use bb_services::lease::Work;
use bo3::project::{Project, ProjectKind};
use titanium::prelude::*;

use crate::commands::Command as UserCommand;
use crate::projects::InstallState;
use crate::workbench::{Status, Workbench};

/// What the launch environment was read for: the install, and each mod with the map it runs in.
pub(crate) type LaunchEnvInputs = (Install, Vec<(String, String)>);

/// The selection is locked while a build runs (BB-BUILD-13).
pub const LOCKED_REASON: &str = "Wait for the build to finish.";
pub(crate) const PLANNING: &str = "Getting the build ready…";
const LAUNCH_TAKEN: &str = "This build already has it. Change it after the build.";
const NOT_RUN_AFTER: &str = "This build ends without running the game.";
const MOVED: &str = "The projects changed while the build was getting ready. Check them, then build again.";

/// What a build runs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Each project's own steps.
    Steps,
    /// The same with Link, ticked or not: what Publish needs is what the link makes.
    WithLink,
    /// Prepare for publish.
    Publish,
}

/// A build waiting on its plan, kept so "Link with stock linker anyway" can plan it again.
#[derive(Clone)]
struct Request {
    install: Install,
    selected: Vec<Project>,
    run_after: bool,
    ignore_errors: bool,
    kind: Kind,
    /// The links the user agreed to run without Dragon.
    stock_anyway: Vec<String>,
}

/// The build being planned, until it starts.
pub(crate) struct Planning {
    request: Request,
    cancelled: Arc<AtomicBool>,
}

/// What planning hands back to the UI thread.
enum Planned {
    Decision(BatchDecision),
    /// Prepare for publish, after its XPaks went to the Recycle Bin.
    Publish {
        plans: Vec<bb_core::build::run::ProjectPlan>,
        moved_xpaks: usize,
    },
    /// Cancelled before anything changed.
    Cancelled,
}

impl Planned {
    fn refused(why: impl Into<String>) -> Self {
        Planned::Decision(BatchDecision::Refused(why.into()))
    }

    /// Prepare for publish's first step. Finding the XPaks can take a while, and until they go a cancel leaves the
    /// project as it was.
    fn publish(plans: Vec<bb_core::build::run::ProjectPlan>, folder: &std::path::Path, cancelled: &AtomicBool) -> Self {
        let wanted = || !cancelled.load(Ordering::Acquire);
        match bb_fsops::clean_xpaks(folder, &bb_fsops::ShellRecycleBin, &wanted) {
            Ok(Some(moved_xpaks)) => Planned::Publish { plans, moved_xpaks },
            Ok(None) if !wanted() => Planned::Cancelled,
            Ok(None) => Self::refused("The XPaks weren't cleaned, so nothing was built."),
            Err(e) => Self::refused(format!("The XPaks weren't cleaned, so nothing was built. {e}")),
        }
    }
}

/// What each project's build was asked for, for comparing the next one with.
type Requests = HashMap<String, String>;

fn step_summary(project: &Project, ps: &bb_settings::ProjectSettings, env: &LaunchEnv) -> String {
    batch::step_summary(&build_inputs::project_steps(project, ps), &build_inputs::effective_language(env, ps))
}

/// Whose launch config and run options a target uses: the map's, or the mod's for its run map.
fn target_owner(target: &RunTarget) -> String {
    match target {
        RunTarget::Map { map } | RunTarget::MapWithMod { map, .. } => format!("map:{map}"),
        RunTarget::ModOnRunMap { mod_name, .. } => format!("mod:{mod_name}"),
    }
}

impl Workbench {
    pub(crate) fn install(&self, cx: &App) -> Option<Install> {
        match &self.projects.read(cx).install {
            InstallState::Ready { game, tools } => Some(Install { game: game.clone(), tools: tools.clone() }),
            _ => None,
        }
    }

    /// Re-reads what launching depends on when the projects or settings it's for changed. Most edits change neither.
    pub(crate) fn follow_launch_env(&mut self, cx: &mut Context<Self>) {
        if self.launch_env_inputs(cx) != self.env_inputs {
            self.refresh_launch_env(cx);
        }
    }

    fn launch_env_inputs(&self, cx: &App) -> Option<LaunchEnvInputs> {
        let install = self.install(cx)?;
        let settings = self.settings.read(cx).snapshot.clone();
        let mods: Vec<(String, String)> = self
            .projects
            .read(cx)
            .projects
            .iter()
            .filter(|p| p.kind == ProjectKind::Mod)
            .map(|p| {
                let key = p.key().to_string();
                let map = settings.project_or_default(&key).quick_launch_map;
                (key, map)
            })
            .collect();
        Some((install, mods))
    }

    /// Re-reads what launching depends on, off the UI thread.
    pub(crate) fn refresh_launch_env(&mut self, cx: &mut Context<Self>) {
        let now = self.launch_env_inputs(cx);
        let before = std::mem::replace(&mut self.env_inputs, now);
        let Some((install, mods)) = self.env_inputs.clone() else { return };
        if before.is_some_and(|(old, _)| old != install) {
            // Another install's Dragon, modules and run maps say nothing about this one.
            self.launch_env = None;
        }
        let probe = cx.guarded_spawn(async move { LaunchEnv::probe(&install, &mods) });
        self.env_task = Some(cx.spawn(async move |this, cx| {
            let env = probe.await;
            this.update(cx, |this, cx| {
                if this.launch_env.as_ref() != Some(&env) {
                    this.launch_env = Some(env);
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    fn env(&self) -> LaunchEnv {
        self.launch_env.clone().unwrap_or_default()
    }

    /// Until the first look at the disk, the launcher counts as there; a launch that finds it gone says so.
    fn can_launch(&self, online: bool) -> bool {
        self.launch_env.as_ref().is_none_or(|e| e.can_launch(online))
    }

    fn run_map(&self, project: &Project) -> Option<RunMapState> {
        if project.kind != ProjectKind::Mod {
            return None;
        }
        self.launch_env.as_ref().and_then(|e| e.run_maps.get(&project.key().to_string()).cloned())
    }

    pub(crate) fn run_context(&self, cx: &App) -> RunContext {
        let session = self.session.read(cx);
        let mut context = RunContext {
            has_project: false,
            game_running: session.game.is_running(),
            build_running: session.is_running() || self.planning,
            ..RunContext::default()
        };
        let Some(project) = self.projects.read(cx).active().cloned() else { return context };
        if self.install(cx).is_none() {
            return context;
        }
        let ps = self.settings.read(cx).snapshot.project_or_default(&project.key().to_string());
        context.has_project = true;
        context.launch_online = ps.launch_online;
        context.can_launch = self.can_launch(ps.launch_online);
        context.run_map = self.run_map(&project);
        context
    }

    /// What else is under way that a build can't share the project's files with.
    fn busy_reason(&self, cx: &App) -> Option<String> {
        if self.planning {
            return Some(PLANNING.into());
        }
        self.updates.read(cx).lease.current().map(|w| w.wait().to_string())
    }

    pub(crate) fn f5_command(&self, cx: &App) -> UserCommand {
        match self.build_context(cx).f5(self.mode) {
            F5::Run => UserCommand::Run,
            F5::Build(mode) if mode.ignores_errors() => UserCommand::BuildRunIgnoreErrorsOnce,
            F5::Build(_) => UserCommand::BuildRunOnce,
        }
    }

    pub(crate) fn build_context(&self, cx: &App) -> BuildContext {
        let projects = self.projects.read(cx);
        let session = self.session.read(cx);
        let mut context = BuildContext {
            has_project: !projects.selected.is_empty(),
            build_running: session.is_running(),
            busy: self.busy_reason(cx),
            is_batch: projects.selected.len() > 1,
            game_running: session.game.is_running(),
            ..BuildContext::default()
        };
        if self.install(cx).is_none() {
            return context;
        }
        let settings = &self.settings.read(cx).snapshot;
        let selected = projects.selected_projects();
        let steps_of = |p: &Project| build_inputs::project_steps(p, &settings.project_or_default(&p.key().to_string()));
        context.has_steps = selected.iter().any(|p| steps_of(p).has_steps());
        context.link_checked = selected.iter().any(|p| steps_of(p).link_checked());
        context.modules_blocked = selected.iter().filter(|p| steps_of(p).link_checked()).find_map(|p| {
            let ps = settings.project_or_default(&p.key().to_string());
            let why = self.launch_env.as_ref()?.modules_blocked(p.kind, &ps, settings.use_dragon)?;
            Some(if selected.len() > 1 { format!("{}: {why}", p.name) } else { why })
        });
        if let [project] = selected.as_slice() {
            let ps = settings.project_or_default(&project.key().to_string());
            context.is_map = project.kind == ProjectKind::Map;
            context.launch_online = ps.launch_online;
            context.can_launch = self.can_launch(ps.launch_online);
            context.run_map_missing = self.run_map(project).filter(RunMapState::is_missing).map(|r| r.missing_reason());
        } else {
            // A batch runs the chosen run target (BB-BATCH-03).
            if let Some(target) = self.current_run_target(cx) {
                (context.launch_online, context.run_map_missing) = self.target_launch(&target, cx);
                context.can_launch = self.can_launch(context.launch_online);
                let mod_name = target.mod_name();
                let unlinked = |p: &&&Project| {
                    p.kind == ProjectKind::Mod
                        && Some(p.name.as_str()) == mod_name
                        && steps_of(p).link_checked()
                        && !steps_of(p).has_steps()
                };
                context.target_without_zones = selected.iter().find(unlinked).map(|p| p.name.clone());
            }
        }
        context
    }

    /// What the Build button and the F5 hint call a build in the chosen mode.
    pub(crate) fn build_label(&self, cx: &App) -> String {
        let runnable = self.batch_rows(cx).iter().filter(|r| r.skipped.is_none()).count();
        self.build_context(cx).build_label(self.mode, runnable)
    }

    /// The Build button's face.
    pub(crate) fn build_face(&self, cx: &App) -> crate::steps::BuildFace {
        use crate::steps::BuildFace;
        if self.session.read(cx).is_running() || self.planning {
            return BuildFace::Building { cancelling: self.session.read(cx).state.is_cancelling() };
        }
        let context = self.build_context(cx);
        BuildFace::Ready {
            label: self.build_label(cx),
            tooltip: context.build_tooltip(self.mode),
            note: context.note(self.mode),
            blocked: Some(context.blocked_reason(self.mode)).filter(|r| !r.is_empty()),
        }
    }

    /// Run after build's face. While a build runs it is about that build: unticking it withdraws the launch, and a
    /// build that started without one doesn't get one.
    pub(crate) fn run_after_face(&self, cx: &App) -> crate::steps::RunAfter {
        let checked = self.mode.runs_after();
        let session = self.session.read(cx);
        match session.state.batch.as_ref() {
            Some(batch) if batch.launch.is_none() => {
                crate::steps::RunAfter { checked: false, locked: Some(NOT_RUN_AFTER) }
            }
            Some(batch) => crate::steps::RunAfter { checked: batch.run_after, locked: None },
            None => crate::steps::RunAfter { checked, locked: self.planning.then_some(PLANNING) },
        }
    }

    /// Why what runs after the build can't be chosen now: the running build already has it.
    pub(crate) fn launch_taken(&self, cx: &App) -> Option<&'static str> {
        let batch = self.session.read(cx).state.batch.as_ref();
        (self.planning || batch.is_some_and(|batch| batch.launch.is_some())).then_some(LAUNCH_TAKEN)
    }

    /// Each selected project's line in the batch column, in the order they build; what's left out comes first, so it
    /// is seen before the button is pressed.
    pub(crate) fn batch_rows(&self, cx: &App) -> Vec<crate::steps::BatchRow> {
        let settings = &self.settings.read(cx).snapshot;
        let env = self.env();
        let mut rows: Vec<_> = self
            .projects
            .read(cx)
            .selected_projects()
            .into_iter()
            .map(|p| {
                let ps = settings.project_or_default(&p.key().to_string());
                crate::steps::BatchRow {
                    name: p.name.clone(),
                    what: step_summary(p, &ps, &env),
                    skipped: batch::skipped(&build_inputs::project_steps(p, &ps)),
                }
            })
            .collect();
        rows.sort_by_key(|r| r.skipped.is_none());
        rows
    }

    /// A project's request, a line per step with the program and modules it names.
    fn request(&self, project: &Project, ps: &bb_settings::ProjectSettings, cx: &App) -> String {
        let env = self.env();
        let context = bb_services::modules::context(project.kind, ps);
        let linker = crate::menus::linker_name(self, cx);
        let modules: Vec<String> = env
            .modules
            .states(context)
            .into_iter()
            .filter(bb_modules::ModuleState::is_active)
            .map(|m| m.name)
            .collect();
        let tools = batch::Tools {
            compiler: crate::menus::compiler_name(self, cx),
            linker,
            profile: (linker == "Dragon").then_some(if context.ship { "Ship" } else { "Dev" }),
            modules: &modules,
        };
        let steps = build_inputs::project_steps(project, ps);
        batch::request(&steps, &tools, &build_inputs::effective_language(&env, ps)).join("\n")
    }

    pub(crate) fn compare_steps(&self, window: &mut Window, cx: &mut App) {
        let Some(project) = self.projects.read(cx).active() else { return };
        let ps = self.settings.read(cx).snapshot.project_or_default(project.key().as_str());
        let next = self.request(project, &ps, cx);
        let heading = match ps.last_build_steps.as_ref() {
            Some(last) if last == &next => "Next build · Same request",
            Some(_) => "Next build · Changed",
            None => "Next build",
        };
        let cancelled = matches!(
            ps.last_build_status,
            Some(bb_settings::BuildStatus::Cancelled | bb_settings::BuildStatus::PublishPrepCancelled)
        );
        let last = if cancelled { "Last request · Cancelled" } else { "Last build" };
        let previous = ps.last_build_steps.unwrap_or_else(|| "Its steps weren't recorded.".into());
        // A line that isn't in the other request is one that changed.
        let lines = |of: &str, other: &str| -> Vec<(SharedString, bool)> {
            of.lines().map(|l| (l.to_string().into(), !other.lines().any(|o| o == l))).collect()
        };
        let (previous_lines, next_lines) = (lines(&previous, &next), lines(&next, &previous));
        let title = format!("Build steps · {}", project.name);
        window.defer(cx, move |window, cx| {
            titanium::overlay::open_dialog(window, cx, move |_, _| {
                let list = |lines: &[(SharedString, bool)]| {
                    vstack().gap(Space::S1).children(lines.iter().map(|(line, changed)| {
                        let line = text(Text::Body, line.clone());
                        if *changed { line.intent(Intent::Caution) } else { line.fg(Fg::Muted) }
                    }))
                };
                let body = vstack()
                    .gap(Space::S2)
                    .child(text(Text::BodyStrong, last))
                    .child(list(&previous_lines))
                    .child(divider())
                    .child(text(Text::BodyStrong, heading))
                    .child(list(&next_lines));
                DialogSpec::message(title.clone(), body, "Close")
            });
        });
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
        let saved = self.run_target.clone().or_else(|| self.saved_run_target(cx));
        launch::default_target(&self.run_target_groups(cx), saved.as_ref())
    }

    fn selection_key(&self, cx: &App) -> String {
        let keys: Vec<String> = self.projects.read(cx).selected.iter().map(|k| k.as_str().to_string()).collect();
        launch::selection_key(&keys)
    }

    /// The target picked last time for this selection (BB-GAME-08).
    fn saved_run_target(&self, cx: &App) -> Option<RunTarget> {
        let key = self.selection_key(cx);
        let saved =
            self.settings.read(cx).snapshot.extra.get(launch::RUN_TARGETS_KEY)?.get(&key)?.as_str()?.to_string();
        RunTarget::from_stored(&saved)
    }

    /// The run menu's pick: used now and saved for this selection (BB-GAME-08).
    pub(crate) fn pick_run_target(&mut self, target: RunTarget, cx: &mut Context<Self>) {
        let key = self.selection_key(cx);
        let stored = target.stored();
        self.settings.update(cx, |s, cx| {
            s.update(cx, |s| {
                let entry = s.extra.entry(launch::RUN_TARGETS_KEY).or_insert_with(|| serde_json::json!({}));
                if let Some(map) = entry.as_object_mut() {
                    map.insert(key, serde_json::Value::String(stored));
                }
            })
        });
        self.run_target = Some(target);
        cx.notify();
    }

    /// The launch command for a multi-selection's target.
    fn target_command(&self, install: &Install, target: &RunTarget, cx: &App) -> Command {
        let ps = self.settings.read(cx).snapshot.project_or_default(&target_owner(target));
        build_inputs::launch_command(install, &self.env(), &ps, target)
    }

    /// How a multi-selection's target starts: whether through Steam, and why its run map can't.
    fn target_launch(&self, target: &RunTarget, cx: &App) -> (bool, Option<String>) {
        let owner = target_owner(target);
        let online = self.settings.read(cx).snapshot.project_or_default(&owner).launch_online;
        let map = match target {
            RunTarget::ModOnRunMap { .. } => self.launch_env.as_ref().and_then(|e| e.run_maps.get(&owner)),
            _ => None,
        };
        (online, map.filter(|m| m.is_missing()).map(RunMapState::missing_reason))
    }

    /// The Run button's tooltip and whether it can run.
    pub(crate) fn run_button(&self, cx: &App) -> (bool, String) {
        if self.projects.read(cx).selected.len() > 1 {
            let session = self.session.read(cx);
            return match self.current_run_target(cx) {
                _ if session.game.is_running() => {
                    (false, "Black Ops III is already running. Close it from the status bar.".to_string())
                }
                _ if session.is_running() || self.planning => (false, "Wait for the build to finish.".to_string()),
                Some(t) => match self.target_launch(&t, cx) {
                    (_, Some(missing)) => (false, missing),
                    (online, None) if !self.can_launch(online) => (false, launch::missing_exe(online).to_string()),
                    _ => (true, format!("Run {}", t.label())),
                },
                None => (false, "Select one project to run it.".to_string()),
            };
        }
        let context = self.run_context(cx);
        (context.can_run(), context.tooltip(self.mode))
    }

    /// Build (BB-BUILD-14): the button, Ctrl+B, F5 and the palette.
    pub(crate) fn build(&mut self, mode: BuildMode, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(reason) = self.build_blocked(mode, cx) {
            self.set_status(&reason, cx);
            return;
        }
        let mode = self.build_context(cx).effective(mode);
        let Some(install) = self.install(cx) else { return };
        let selected: Vec<Project> = self.projects.read(cx).selected_projects().into_iter().cloned().collect();
        self.plan_and_start(
            Request {
                install,
                selected,
                run_after: mode.runs_after(),
                ignore_errors: mode.ignores_errors(),
                kind: Kind::Steps,
                stock_anyway: Vec::new(),
            },
            window,
            cx,
        );
    }

    /// Prepare for publish (Publish's "Prepare now"): clean generated XPaks to the Recycle Bin, then link all
    /// languages without running the game.
    pub(crate) fn prepare_for_publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.build_for_publish(Kind::Publish, window, cx);
    }

    /// Publish's "Build now", for a project with nothing linked yet: its steps and a link, whether or not that is
    /// ticked, without running the game.
    pub(crate) fn build_and_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.build_for_publish(Kind::WithLink, window, cx);
    }

    fn build_for_publish(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        if self.session.read(cx).is_running() {
            self.set_status(mode::ALREADY_RUNNING, cx);
            return;
        }
        if let Some(busy) = self.busy_reason(cx) {
            self.set_status(&busy, cx);
            return;
        }
        let (Some(install), Some(project)) = (self.install(cx), self.projects.read(cx).active().cloned()) else {
            self.set_status("Choose a project first.", cx);
            return;
        };
        let request = Request {
            install,
            selected: vec![project],
            run_after: false,
            ignore_errors: false,
            kind,
            stock_anyway: Vec::new(),
        };
        let key = request.selected[0].key().to_string();
        let steps = build_inputs::project_steps(
            &request.selected[0],
            &self.settings_for(&request, cx).project_or_default(&key),
        );
        if kind == Kind::WithLink && !steps.has_steps() {
            return self.set_status(mode::NO_ZONE, cx);
        }
        self.plan_and_start(request, window, cx);
    }

    /// The settings a build is planned from: a copy, so edits made while it runs are for the next one.
    fn settings_for(&self, request: &Request, cx: &App) -> bb_settings::Settings {
        let mut settings = self.settings.read(cx).snapshot.as_ref().clone();
        if request.kind == Kind::WithLink {
            for project in &request.selected {
                settings.projects.entry(project.key().to_string()).or_default().is_link_checked = true;
            }
        }
        settings
    }

    /// Use the build planner for previews too, including the overlay path and batch ordering.
    pub(crate) fn copy_build_commands(&mut self, cx: &mut Context<Self>) {
        let Some(install) = self.install(cx) else { return };
        let settings = self.settings.read(cx).snapshot.clone();
        let projects = self.projects.read(cx);
        let selected: Vec<Project> = projects.selected_projects().into_iter().cloned().collect();
        let tree: Vec<String> = projects.projects.iter().map(|p| p.key().to_string()).collect();
        let env = self.env();
        let run_after = self.mode.runs_after();
        let launch = (run_after && selected.len() > 1)
            .then(|| self.current_run_target(cx))
            .flatten()
            .map(|t| self.target_command(&install, &t, cx));
        let preview = cx.guarded_spawn(async move {
            let what = Selection {
                selected: &selected,
                tree_order: &tree,
                run_after,
                batch_launch: launch,
                stock_anyway: &[],
            };
            let decision = build_inputs::plan_selection(&install, &env, &settings, what);
            // The commands name the module requests, so they have to be there to be run by hand.
            if let BatchDecision::Ready { plans, .. } = &decision {
                for input in plans.iter().flat_map(|p| &p.steps).filter_map(|s| s.input.as_ref()) {
                    build_inputs::write_input(input).map_err(|e| format!("Couldn't write {}: {e}", input.path))?;
                }
            }
            Ok(decision)
        });
        cx.spawn(async move |this, cx| {
            let decision = preview.await;
            this.update(cx, |b, cx| match decision {
                Err(why) | Ok(BatchDecision::Refused(why)) => b.set_status(&why, cx),
                Ok(BatchDecision::Ask(question)) => b.set_status(&question.message(), cx),
                Ok(BatchDecision::Ready { plans, launch }) => {
                    let steps = plans.into_iter().flat_map(|p| p.steps).collect();
                    let plan = bb_core::build::BuildPlan { steps, run: launch };
                    if plan.is_empty() {
                        b.set_status(launch::NO_BUILD_COMMANDS, cx);
                    } else {
                        cx.write_to_clipboard(ClipboardItem::new_string(plan.commands_text()));
                        b.set_status(launch::COPIED_BUILD_COMMANDS, cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Plans in the background, then starts the build or asks about linking without Dragon.
    fn plan_and_start(&mut self, request: Request, window: &mut Window, cx: &mut Context<Self>) {
        // A question can stay open while a rescan finds another install.
        if !self.is_still_there(&request, cx) {
            return self.set_status(MOVED, cx);
        }
        match self.updates.read(cx).lease.take(Work::Build) {
            Ok(held) => self.build_lease = Some(Arc::new(held)),
            Err(work) => return self.set_status(work.wait(), cx),
        }
        let held = self.build_lease.clone();
        let settings = self.settings_for(&request, cx);
        let tree: Vec<String> = self.projects.read(cx).projects.iter().map(|p| p.key().to_string()).collect();
        let env = self.env();
        let batch_launch = (request.run_after && request.selected.len() > 1)
            .then(|| self.current_run_target(cx))
            .flatten()
            .map(|t| self.target_command(&request.install, &t, cx));
        let summaries = request
            .selected
            .iter()
            .map(|p| {
                let key = p.key().to_string();
                let summary = if request.kind == Kind::Publish {
                    "Prepare for publish · Link all languages".to_string()
                } else {
                    self.request(p, &settings.project_or_default(&key), cx)
                };
                (key, summary)
            })
            .collect();
        let cancelled = Arc::new(AtomicBool::new(false));
        let planning = {
            let (request, cancelled) = (request.clone(), cancelled.clone());
            cx.guarded_try(async move {
                // Also held here: a cancel lets go of the window's half, and this may still be cleaning.
                let _held = held;
                if bb_services::modules::is_setup_busy() {
                    return Planned::refused("BO3 Mod Tools Setup is installing something. Wait for it to finish.");
                }
                if request.kind != Kind::Publish {
                    let what = Selection {
                        selected: &request.selected,
                        tree_order: &tree,
                        run_after: request.run_after,
                        batch_launch,
                        stock_anyway: &request.stock_anyway,
                    };
                    return Planned::Decision(build_inputs::plan_selection(&request.install, &env, &settings, what));
                }
                let Some(project) = request.selected.first() else { return Planned::Cancelled };
                match build_inputs::plan_publish(&request.install, &settings, project, &request.stock_anyway) {
                    BatchDecision::Ready { plans, .. } => Planned::publish(plans, &project.path, &cancelled),
                    other => Planned::Decision(other),
                }
            })
        };
        self.plan = Some(Planning { request: request.clone(), cancelled });
        self.set_planning(true, cx);
        let window_handle = window.window_handle();
        self.plan_task = Some(cx.spawn(async move |this, cx| {
            let decision = planning.await;
            cx.update_window(window_handle, |_, window, cx| {
                this.update(cx, |this, cx| {
                    this.set_planning(false, cx);
                    this.plan = None;
                    let decision = match decision {
                        Some(
                            Planned::Decision(BatchDecision::Ready { .. })
                            | Planned::Publish { .. }
                            | Planned::Cancelled,
                        ) if !this.is_still_there(&request, cx) => {
                            Planned::Decision(BatchDecision::Refused(MOVED.into()))
                        }
                        Some(decision) => decision,
                        None => Planned::Decision(BatchDecision::Refused("The build couldn't be prepared.".into())),
                    };
                    match decision {
                        Planned::Decision(BatchDecision::Ready { plans, launch }) => {
                            return this.start_planned(request, plans, launch, None, summaries, cx);
                        }
                        Planned::Publish { plans, moved_xpaks } => {
                            return this.start_planned(request, plans, None, Some(moved_xpaks), summaries, cx);
                        }
                        Planned::Decision(BatchDecision::Ask(question)) => {
                            this.ask_stock_anyway(question, request, window, cx)
                        }
                        Planned::Decision(BatchDecision::Refused(why)) => this.set_status(&why, cx),
                        Planned::Cancelled => {}
                    }
                    this.build_lease = None;
                })
                .ok();
            })
            .ok();
        }));
    }

    /// The projects or the install changed: planning for ones that are gone stops before it touches them.
    pub(crate) fn stop_planning_what_moved(&self, cx: &App) {
        if let Some(plan) = self.plan.as_ref().filter(|plan| !self.is_still_there(&plan.request, cx)) {
            plan.cancelled.store(true, Ordering::Release);
        }
    }

    /// Whether the install and the projects are still the ones the request was planned for: a rescan can find others.
    fn is_still_there(&self, request: &Request, cx: &App) -> bool {
        let projects = &self.projects.read(cx).projects;
        self.install(cx).as_ref() == Some(&request.install)
            && request.selected.iter().all(|p| projects.iter().any(|now| now.path == p.path))
    }

    /// Planning reads the disk and may take a moment: the selection and every other build wait for it, so what
    /// starts is what was asked for.
    fn set_planning(&mut self, planning: bool, cx: &mut Context<Self>) {
        self.planning = planning;
        self.projects.update(cx, |p, cx| {
            p.locked = planning.then(|| PLANNING.into());
            cx.notify();
        });
        cx.notify();
    }

    /// Stops the build, or drops the one being planned.
    pub(crate) fn cancel_build(&mut self, cx: &mut Context<Self>) {
        if self.planning {
            self.plan_task = None;
            if let Some(plan) = self.plan.take() {
                plan.cancelled.store(true, Ordering::Release);
            }
            self.build_lease = None;
            self.set_planning(false, cx);
            self.set_status("Build cancelled.", cx);
        } else {
            self.session.update(cx, |s, cx| s.cancel(cx));
        }
    }

    fn start_planned(
        &mut self,
        request: Request,
        plans: Vec<bb_core::build::run::ProjectPlan>,
        launch: Option<Command>,
        moved_xpaks: Option<usize>,
        summaries: Requests,
        cx: &mut Context<Self>,
    ) {
        if self.session.read(cx).is_running() {
            return;
        }
        self.projects.update(cx, |p, cx| {
            p.locked = Some(LOCKED_REASON.into());
            cx.notify();
        });
        self.status = None;
        let kind = match moved_xpaks {
            Some(moved_xpaks) => BuildKind::PreparePublish { moved_xpaks },
            None => BuildKind::Build { ignore_errors: request.ignore_errors },
        };
        self.session.update(cx, |s, cx| s.start(request.install, kind, plans, launch, summaries, cx));
    }

    fn ask_stock_anyway(
        &mut self,
        question: StockAnywayQuestion,
        mut request: Request,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Declining is Cancel or Esc: the status says so until a build starts (accepting clears it).
        self.set_status(STOCK_ANYWAY_DECLINED, cx);
        let this = cx.entity().downgrade();
        let message = question.message();
        request.stock_anyway = question.links.into_iter().map(|(link, _)| link).collect();
        window.defer(cx, move |window, cx| {
            titanium::dialog::open(window, cx, move |_, _| {
                let this = this.clone();
                let request = request.clone();
                titanium::dialog::DialogSpec::new(
                    STOCK_ANYWAY_TITLE,
                    text(Text::Body, message.clone()),
                    titanium::dialog::Verb::new(STOCK_ANYWAY_ACTION),
                    move |window, cx| {
                        titanium::dialog::close(window, cx);
                        let request = request.clone();
                        this.update(cx, |b, cx| b.plan_and_start(request, window, cx)).ok();
                    },
                )
            });
        });
    }

    /// Run (BB-GAME-01/02/08): the selected project's default target, or the picked target of a multi-selection,
    /// without building.
    pub(crate) fn run_game(&mut self, cx: &mut Context<Self>) {
        if let Some(reason) = self.run_blocked(cx) {
            self.set_status(&reason, cx);
            return;
        }
        let Some(install) = self.install(cx) else { return };
        let command = if self.projects.read(cx).selected.len() > 1 {
            let Some(target) = self.current_run_target(cx) else { return };
            self.target_command(&install, &target, cx)
        } else {
            let Some(project) = self.projects.read(cx).active().cloned() else { return };
            let ps = self.settings.read(cx).snapshot.project_or_default(&project.key().to_string());
            build_inputs::launch_command(&install, &self.env(), &ps, &build_inputs::default_target(&project, &ps))
        };
        self.session.update(cx, |s, cx| s.launch(&install.game, command, None, cx));
    }

    /// Copies the launch command Run uses for the selected project.
    pub(crate) fn copy_run_command(&mut self, cx: &mut Context<Self>) {
        let (Some(install), Some(project)) = (self.install(cx), self.projects.read(cx).active().cloned()) else {
            return;
        };
        let ps = self.settings.read(cx).snapshot.project_or_default(&project.key().to_string());
        let command =
            build_inputs::launch_command(&install, &self.env(), &ps, &build_inputs::default_target(&project, &ps));
        cx.write_to_clipboard(ClipboardItem::new_string(command.to_string()));
        self.set_status(launch::COPIED_RUN_COMMAND, cx);
    }

    /// Why a build in `mode` can't start now.
    pub(crate) fn build_blocked(&self, mode: BuildMode, cx: &App) -> Option<String> {
        if self.session.read(cx).is_running() {
            return Some(mode::ALREADY_RUNNING.into());
        }
        Some(self.build_context(cx).blocked_reason(mode)).filter(|r| !r.is_empty())
    }

    pub(crate) fn run_blocked(&self, cx: &App) -> Option<String> {
        let (can_run, reason) = self.run_button(cx);
        (!can_run).then_some(reason)
    }

    pub(crate) fn close_game(&mut self, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| s.close_game(cx));
    }

    pub(crate) fn set_status(&mut self, text: &str, cx: &mut Context<Self>) {
        self.status = Some(Status::Said(text.to_string().into()));
        cx.notify();
    }

    /// Called when the session changes: unlock the selection once the build ends.
    pub(crate) fn session_changed(&mut self, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        let running = session.is_running();
        let building = session.state.batch.as_ref().map(bb_core::build::run::Batch::places).unwrap_or_default();
        let (locked, moved) = {
            let p = self.projects.read(cx);
            (p.locked.is_some(), p.building != building)
        };
        if (locked && !running && !self.planning) || moved {
            let planning = self.planning;
            self.projects.update(cx, |p, cx| {
                if !running && !planning {
                    p.locked = None;
                }
                p.building = building;
                cx.notify();
            });
        }
        if !running && !self.planning {
            self.build_lease = None;
        }
        cx.notify();
    }
}

use bb_core::build::Command;
