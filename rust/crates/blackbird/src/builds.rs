//! Build, Run, Cancel and Close game from any entry point (buttons, Ctrl+B, F5, the palette), and the
//! Build and Run buttons' state. The build itself runs in [`crate::build_session::BuildSession`]; planning reads
//! disk, so it runs in a background task, and what launching depends on is cached in [`LaunchEnv`].

use std::collections::HashMap;

use crate::guard::GuardedSpawn as _;
use bb_core::build::batch;
use bb_core::build::mode::{self, BuildContext, Trigger};
use bb_core::build::plan::StockAnywayQuestion;
use bb_core::build::run::BuildKind;
use bb_core::launch::{self, RunContext, RunTarget, Selected};
use bb_core::runmap::RunMapState;
use bb_services::build_inputs::{self, BatchDecision, Install, LaunchEnv};
use bo3::project::{Project, ProjectKind};
use titanium::prelude::*;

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

/// A build waiting on its plan, kept so "Link with stock linker anyway" can plan it again.
#[derive(Clone)]
struct Request {
    install: Install,
    selected: Vec<Project>,
    run_after: bool,
    ignore_errors: bool,
    /// Prepare for publish rather than a build.
    publish: bool,
}

/// What planning hands back to the UI thread.
enum Planned {
    Decision(BatchDecision),
    /// Prepare for publish, after its XPaks went to the Recycle Bin.
    Publish { plans: Vec<bb_core::build::run::ProjectPlan>, moved_xpaks: usize },
    /// Nothing ran; the status line says why.
    Refused(String),
}

fn step_summary(project: &Project, ps: &bb_settings::ProjectSettings, env: &LaunchEnv) -> String {
    batch::step_summary(&build_inputs::project_steps(project, ps), &build_inputs::effective_language(env, ps))
}

impl Workbench {
    pub(crate) fn install(&self, cx: &App) -> Option<Install> {
        match &self.projects.read(cx).install {
            InstallState::Ready { game, tools } => Some(Install { game: game.clone(), tools: tools.clone() }),
            _ => None,
        }
    }

    /// Re-reads what launching depends on, off the UI thread: after the install, the selection or settings change.
    pub(crate) fn refresh_launch_env(&mut self, cx: &mut Context<Self>) {
        let Some(install) = self.install(cx) else { return };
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
            build_running: session.is_running(),
            ..RunContext::default()
        };
        let Some(project) = self.projects.read(cx).active().cloned() else { return context };
        if self.install(cx).is_none() {
            return context;
        }
        let ps = self.settings.read(cx).snapshot.project_or_default(&project.key().to_string());
        context.has_project = true;
        context.launch_online = ps.launch_online;
        context.can_launch = self.env().can_launch(ps.launch_online);
        context.run_map = self.run_map(&project);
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
        if self.install(cx).is_none() {
            return context;
        }
        let settings = &self.settings.read(cx).snapshot;
        let selected = projects.selected_projects();
        let steps_of = |p: &Project| build_inputs::project_steps(p, &settings.project_or_default(&p.key().to_string()));
        context.has_steps = selected.iter().any(|p| steps_of(p).has_steps());
        let env = self.env();
        if let [project] = selected.as_slice() {
            let ps = settings.project_or_default(&project.key().to_string());
            context.is_map = project.kind == ProjectKind::Map;
            context.link_checked = steps_of(project).link_checked();
            context.launch_online = ps.launch_online;
            context.can_launch = env.can_launch(ps.launch_online);
            context.run_map_missing = self.run_map(project).filter(RunMapState::is_missing).map(|r| r.missing_reason());
        } else {
            // A batch runs the chosen run target (BB-BATCH-03).
            context.can_launch = self.current_run_target(cx).is_some() && (env.offline_exe || env.steam_exe.is_some());
        }
        context
    }

    /// The Build button's face and why it can't start ("" when it can).
    pub(crate) fn build_button(&self, cx: &App) -> (String, String) {
        let count = self.projects.read(cx).selected.len();
        let label = if self.session.read(cx).is_running() {
            "Cancel".to_string()
        } else if count > 1 {
            batch::build_button_text(count, core_mode(self.mode))
        } else {
            self.mode.label().to_string()
        };
        (label, self.build_context(cx).blocked_reason(core_mode(self.mode)))
    }

    /// Each selected project's line in the batch column: its name, then what it builds and in which language.
    pub(crate) fn batch_summaries(&self, cx: &App) -> Vec<(String, String)> {
        let settings = &self.settings.read(cx).snapshot;
        let env = self.env();
        self.projects
            .read(cx)
            .selected_projects()
            .into_iter()
            .map(|p| {
                let ps = settings.project_or_default(&p.key().to_string());
                (p.name.clone(), step_summary(p, &ps, &env))
            })
            .collect()
    }

    pub(crate) fn compare_steps(&self, window: &mut Window, cx: &mut App) {
        let Some(project) = self.projects.read(cx).active() else { return };
        let ps = self.settings.read(cx).snapshot.project_or_default(project.key().as_str());
        let next = step_summary(project, &ps, &self.env());
        let heading = match ps.last_build_steps.as_ref() {
            Some(last) if last == &next => "Next build · Same steps",
            Some(_) => "Next build · Steps changed",
            None => "Next build",
        };
        let previous = ps.last_build_steps.unwrap_or_else(|| "Steps were not recorded for this build.".into());
        let title = format!("Build steps · {}", project.name);
        window.defer(cx, move |window, cx| {
            titanium::overlay::open_dialog(window, cx, move |_, _| {
                let body = vstack()
                    .gap(Space::S2)
                    .child(text(Text::BodyStrong, "Last build · Requested steps"))
                    .child(text(Text::Body, previous.clone()).fg(Fg::Muted))
                    .child(divider())
                    .child(text(Text::BodyStrong, heading))
                    .child(text(Text::Body, next.clone()));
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
        let saved = self.settings.read(cx).snapshot.extra.get(launch::RUN_TARGETS_KEY)?.get(&key)?.as_str()?.to_string();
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

    /// The launch command for a multi-selection's target: the launch config and run options are the target map's
    /// (or the mod's, for its run map).
    fn target_command(&self, install: &Install, target: &RunTarget, cx: &App) -> Command {
        let owner = match target {
            RunTarget::Map { map } | RunTarget::MapWithMod { map, .. } => format!("map:{map}"),
            RunTarget::ModOnRunMap { mod_name, .. } => format!("mod:{mod_name}"),
        };
        let ps = self.settings.read(cx).snapshot.project_or_default(&owner);
        build_inputs::launch_command(install, &self.env(), &ps, target)
    }

    /// The Run button's tooltip and whether it can run.
    pub(crate) fn run_button(&self, cx: &App) -> (bool, String) {
        if self.projects.read(cx).selected.len() > 1 {
            let session = self.session.read(cx);
            return match self.current_run_target(cx) {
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
        let (run_after, ignore_errors) = trigger.request();
        let mode = match (run_after, ignore_errors) {
            (false, _) => BuildMode::Build,
            (true, false) => BuildMode::BuildAndRun,
            (true, true) => BuildMode::BuildAndRunIgnoringErrors,
        };
        let reason = self.build_context(cx).blocked_reason(core_mode(mode));
        if !reason.is_empty() {
            self.set_status(&reason, cx);
            return;
        }
        self.plan_and_start(Request { install, selected, run_after, ignore_errors, publish: false }, false, window, cx);
    }

    /// Prepare for publish (Publish's "Prepare now"): clean generated XPaks to the Recycle Bin, then link all
    /// languages without running the game.
    pub(crate) fn prepare_for_publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session.read(cx).is_running() {
            self.set_status("A build is already running.", cx);
            return;
        }
        let (Some(install), Some(project)) = (self.install(cx), self.projects.read(cx).active().cloned()) else {
            self.set_status("Choose a project first.", cx);
            return;
        };
        let request = Request { install, selected: vec![project], run_after: false, ignore_errors: false, publish: true };
        self.plan_and_start(request, false, window, cx);
    }

    /// Use the build planner for previews too, including the overlay path and batch ordering.
    pub(crate) fn copy_build_commands(&mut self, cx: &mut Context<Self>) {
        let Some(install) = self.install(cx) else { return };
        let settings = self.settings.read(cx).snapshot.clone();
        let projects = self.projects.read(cx);
        let selected: Vec<Project> = projects.selected_projects().into_iter().cloned().collect();
        let tree: Vec<String> = projects.projects.iter().map(|p| p.key().to_string()).collect();
        let env = self.env();
        let (run_after, _) = Trigger::Button(core_mode(self.mode)).request();
        let launch = (run_after && selected.len() > 1).then(|| self.current_run_target(cx)).flatten()
            .map(|t| self.target_command(&install, &t, cx));
        let preview = cx.guarded_spawn(async move {
            build_inputs::plan_selection(&install, &env, &settings, &selected, &tree, run_after, launch, false)
        });
        cx.spawn(async move |this, cx| {
            let decision = preview.await;
            this.update(cx, |b, cx| match decision {
                BatchDecision::Ask(question) => b.set_status(&question.message, cx),
                BatchDecision::Ready { plans, launch } => {
                    let steps = plans.into_iter().flat_map(|p| p.steps).collect();
                    let plan = bb_core::build::BuildPlan { steps, run: launch };
                    if plan.is_empty() {
                        b.set_status(launch::NO_BUILD_COMMANDS, cx);
                    } else {
                        cx.write_to_clipboard(ClipboardItem::new_string(plan.commands_text()));
                        b.set_status(launch::COPIED_BUILD_COMMANDS, cx);
                    }
                }
            }).ok();
        }).detach();
    }

    /// Plans in the background, then starts the build or asks about linking without Dragon.
    fn plan_and_start(&mut self, request: Request, link_stock_anyway: bool, window: &mut Window, cx: &mut Context<Self>) {
        let settings = self.settings.read(cx).snapshot.clone();
        let tree: Vec<String> = self.projects.read(cx).projects.iter().map(|p| p.key().to_string()).collect();
        let env = self.env();
        let batch_launch = (request.run_after && request.selected.len() > 1)
            .then(|| self.current_run_target(cx))
            .flatten()
            .map(|t| self.target_command(&request.install, &t, cx));
        // Capture the settings passed to the planner, even if the user edits them while it runs.
        let summaries = request
            .selected
            .iter()
            .map(|p| {
                let key = p.key().to_string();
                let summary = if request.publish {
                    "Prepare for publish · Link all languages".to_string()
                } else {
                    step_summary(p, &settings.project_or_default(&key), &env)
                };
                (key, summary)
            })
            .collect();
        let planning = {
            let request = request.clone();
            cx.guarded_spawn(async move {
                if !request.publish {
                    return Planned::Decision(build_inputs::plan_selection(
                        &request.install,
                        &env,
                        &settings,
                        &request.selected,
                        &tree,
                        request.run_after,
                        batch_launch,
                        link_stock_anyway,
                    ));
                }
                let Some(project) = request.selected.first() else { return Planned::Refused(String::new()) };
                match build_inputs::plan_publish(&request.install, &settings, project, link_stock_anyway) {
                    Err(why) => Planned::Refused(why),
                    Ok(BatchDecision::Ready { plans, .. }) => {
                        match bb_fsops::clean_xpaks(&project.path, &bb_fsops::ShellRecycleBin) {
                            Ok(Some(moved_xpaks)) => Planned::Publish { plans, moved_xpaks },
                            Ok(None) => {
                                Planned::Refused("The XPaks weren't cleaned, so nothing was built.".to_string())
                            }
                            Err(e) => Planned::Refused(format!("The XPaks weren't cleaned, so nothing was built. {e}")),
                        }
                    }
                    Ok(ask) => Planned::Decision(ask),
                }
            })
        };
        let window_handle = window.window_handle();
        self.plan_task = Some(cx.spawn(async move |this, cx| {
            let decision = planning.await;
            cx.update_window(window_handle, |_, window, cx| {
                this.update(cx, |this, cx| match decision {
                    Planned::Decision(BatchDecision::Ready { plans, launch }) => this.start_planned(request, plans, launch, None, summaries, cx),
                    Planned::Decision(BatchDecision::Ask(question)) => this.ask_stock_anyway(question, request, window, cx),
                    Planned::Publish { plans, moved_xpaks } => this.start_planned(request, plans, None, Some(moved_xpaks), summaries, cx),
                    Planned::Refused(why) if !why.is_empty() => this.set_status(&why, cx),
                    Planned::Refused(_) => {}
                })
                .ok();
            })
            .ok();
        }));
    }

    fn start_planned(
        &mut self,
        request: Request,
        plans: Vec<bb_core::build::run::ProjectPlan>,
        launch: Option<Command>,
        moved_xpaks: Option<usize>,
        summaries: HashMap<String, String>,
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

    fn ask_stock_anyway(&mut self, question: StockAnywayQuestion, request: Request, window: &mut Window, cx: &mut Context<Self>) {
        // Declining is Cancel or Esc: the status says so until a build starts (accepting clears it).
        self.set_status(bb_core::build::plan::STOCK_ANYWAY_DECLINED, cx);
        let this = cx.entity().downgrade();
        let (title, message, action) = (question.title, question.message, question.action);
        window.defer(cx, move |window, cx| {
            titanium::dialog::open(window, cx, move |_, _| {
                let this = this.clone();
                let request = request.clone();
                titanium::dialog::DialogSpec::new(
                    title,
                    text(Text::Body, message.clone()),
                    titanium::dialog::Verb::new(action),
                    move |window, cx| {
                        titanium::dialog::close(window, cx);
                        let request = request.clone();
                        this.update(cx, |b, cx| b.plan_and_start(request, true, window, cx)).ok();
                    },
                )
            });
        });
    }

    /// Run (BB-GAME-01/02/08): the selected project's default target, or the picked target of a multi-selection,
    /// without building.
    pub(crate) fn run_game(&mut self, cx: &mut Context<Self>) {
        let Some(install) = self.install(cx) else { return };
        if self.projects.read(cx).selected.len() > 1 {
            let (can_run, reason) = self.run_button(cx);
            let (Some(target), true) = (self.current_run_target(cx), can_run) else {
                self.set_status(&reason, cx);
                return;
            };
            let command = self.target_command(&install, &target, cx);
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
        let Some(project) = self.projects.read(cx).active().cloned() else { return };
        let ps = self.settings.read(cx).snapshot.project_or_default(&project.key().to_string());
        let command = build_inputs::launch_command(&install, &self.env(), &ps, &build_inputs::default_target(&project, &ps));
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
        let session = self.session.read(cx);
        let running = session.is_running();
        let queued: Vec<String> = session
            .state
            .batch
            .as_ref()
            .map(|b| b.projects.iter().skip(b.current.project + 1).map(|p| p.key.clone()).collect())
            .unwrap_or_default();
        let (locked, was_queued) = {
            let p = self.projects.read(cx);
            (p.locked.is_some(), p.queued.clone())
        };
        if (locked && !running) || queued != was_queued {
            self.projects.update(cx, |p, cx| {
                if !running {
                    p.locked = None;
                }
                p.queued = queued;
                cx.notify();
            });
        }
        cx.notify();
    }
}

use bb_core::build::Command;
