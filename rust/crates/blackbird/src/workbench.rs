//! The main window in the familiar layout (CLAUDE.md "Where things go"): project tree on the left, steps
//! column on the right, the log full width below, toolbar and status bar around them.

use bb_core::build::BuildMode;
use bb_core::log::Severity;
use bo3::project::ProjectKind;
use titanium::actions::{FocusHandle, Focusable};
use titanium::prelude::*;

use crate::build_session::{BuildSession, SessionEvent};
use crate::commands::Command;
use crate::keys;
use crate::log_model::LogModel;
use crate::palette::PaletteModel;
use crate::project_ops::{OpsEvent, ProjectOps};
use crate::projects::{InstallState, Projects, ProjectsEvent};
use crate::settings_model::SettingsModel;

/// Per-project step choices, read from and written to `ProjectSettings` (BB-SET-02).
#[derive(Clone, Debug)]
pub struct Steps {
    pub compile: bool,
    pub compile_full: bool,
    pub light: bool,
    pub light_quality: usize,
    pub link: bool,
}

impl Default for Steps {
    fn default() -> Self {
        Steps { compile: true, compile_full: true, light: true, light_quality: 1, link: true }
    }
}

pub struct Workbench {
    pub(crate) settings: Entity<SettingsModel>,
    /// The title bar's menus, owned here so Alt+F and F10 can open them.
    pub(crate) menu_bar: Entity<MenuBarState>,
    pub(crate) focus: FocusHandle,
    pub(crate) palette: Entity<PaletteModel>,
    pub(crate) projects: Entity<Projects>,
    pub(crate) ops: Entity<ProjectOps>,
    pub(crate) log: Entity<LogModel>,
    pub(crate) session: Entity<BuildSession>,
    tree_scroll: UniformListScrollHandle,
    pub(crate) output_expanded: bool,
    pub(crate) filter_input: Entity<TextInput>,
    pub(crate) find_input: Entity<TextInput>,
    pub(crate) mode: BuildMode,
    pub(crate) status: Option<SharedString>,
    pub(crate) tools: Entity<crate::tools::Tools>,
    pub(crate) updates: Entity<crate::updates::Updates>,
    /// The run target picked for a multi-selection (BB-GAME-08).
    pub(crate) run_target: Option<bb_core::launch::RunTarget>,
    /// What launching depends on, read off the UI thread (see `builds::refresh_launch_env`).
    pub(crate) launch_env: Option<bb_services::build_inputs::LaunchEnv>,
    pub(crate) env_task: Option<Task<()>>,
    pub(crate) env_inputs: Option<crate::builds::LaunchEnvInputs>,
    pub(crate) plan_task: Option<Task<()>>,
    /// Set to stop a Prepare for publish before it changes anything.
    pub(crate) plan_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// The Mod Tools, held from planning a build to its end, and for an upload.
    pub(crate) build_lease: Option<bb_services::lease::Held>,
    pub(crate) upload_lease: Option<bb_services::lease::Held>,
    pub(crate) run_map_task: Option<Task<()>>,
    /// Looks for a file or folder, then opens it.
    pub(crate) open_task: Option<Task<()>>,
    /// A build is being planned: nothing else may start, and the selection holds still.
    pub(crate) planning: bool,
    /// A Workshop upload is running (BB-COMP-10).
    pub(crate) uploading: bool,
    /// Renders since the last `chase set stats renders` (debug: idle must not render).
    pub(crate) renders: u64,
    pub(crate) launch: crate::launch_config::LaunchState,
    /// First Run opens by itself once, when the first scan finds no install.
    pub(crate) first_run_offered: bool,
    _subscriptions: Vec<Subscription>,
    filter_delay: Option<Task<()>>,
    find_delay: Option<Task<()>>,
    /// Export log…'s picker and write (BB-LOG-07).
    pub(crate) log_task: Option<Task<()>>,
    save_failures: Option<Task<()>>,
}

impl Workbench {
    pub fn new(settings: SettingsModel, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = cx.new(|_| settings);
        crate::appearance::share(settings.clone(), cx);
        let projects = cx.new(|cx| Projects::new(settings.clone(), cx));
        let ops = cx.new(|cx| ProjectOps::new(settings.clone(), projects.clone(), cx));
        crate::project_ops::attach_row_menu(&projects, &ops, cx);
        let log = cx.new(|_| LogModel::new());
        let session = cx.new(|_| BuildSession::new(settings.clone(), log.clone()));
        let filter_input = cx.new(|cx| text_input("Filter projects", window, cx));
        let find_input = cx.new(|cx| text_input("Find in log", window, cx));
        let (tools, updates, chrome_subscriptions) = crate::workbench_tools::create(&settings, &projects, window, cx);
        let weak = cx.entity().downgrade();
        let palette = cx.new(|_| PaletteModel::new(weak));
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut this = Workbench {
            menu_bar: MenuBarState::new(cx),
            settings,
            tools,
            updates,
            focus,
            palette,
            projects,
            ops,
            log,
            session,
            tree_scroll: UniformListScrollHandle::new(),
            output_expanded: false,
            filter_input,
            find_input,
            mode: BuildMode::default(),
            status: None,
            run_target: None,
            launch_env: None,
            env_task: None,
            env_inputs: None,
            plan_task: None,
            plan_cancel: None,
            build_lease: None,
            upload_lease: None,
            run_map_task: None,
            planning: false,
            uploading: false,
            renders: 0,
            open_task: None,
            launch: Default::default(),
            first_run_offered: false,
            _subscriptions: chrome_subscriptions,
            filter_delay: None,
            find_delay: None,
            log_task: None,
            save_failures: None,
        };
        this.follow_models(window, cx);
        this.follow_window(window, cx);
        this.sync_install(cx);
        // An action's background work that fails unexpectedly says so here (BB-BOOT-04).
        crate::guard::report_failures(window, cx).detach();
        // A damaged or locked settings file says so once, over the window (BB-SET-05).
        if let Some(message) = this.settings.read(cx).load_message.clone() {
            window.defer(cx, move |window, cx| titanium::overlay::message(window, cx, "Blackbird's settings", message));
        }
        if let Some(failures) = this.settings.update(cx, |s, _| s.failures.take()) {
            this.save_failures = Some(cx.spawn(async move |this, cx| {
                while let Ok(error) = failures.recv().await {
                    let said = this.update(cx, |b, cx| {
                        b.set_status(&format!("Couldn't save your settings: {error}. The next change tries again."), cx)
                    });
                    if said.is_err() {
                        break;
                    }
                }
            }));
        }
        this
    }

    /// What the models tell the window.
    fn follow_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let search = Self::search_subscriptions(&self.filter_input, &self.find_input, cx);
        self._subscriptions.extend(search);
        self._subscriptions.extend([
            crate::appearance::follow_windows(window, cx),
            cx.observe_in(&self.projects, window, |this, projects, window, cx| {
                this.install_changed(&projects, window, cx)
            }),
            cx.subscribe(&self.session, |this, _, event: &SessionEvent, cx| match event {
                SessionEvent::Status(text) => this.set_status(text, cx),
                // A build may have made the map a mod runs in.
                SessionEvent::Persisted => {
                    this.refresh_launch_env(cx);
                    cx.notify();
                }
                SessionEvent::LinkRecorded { project, outcome } => {
                    let (project, outcome) = (project.clone(), *outcome);
                    this.updates.update(cx, |u, cx| u.record_link(project, outcome, cx));
                }
            }),
            cx.observe(&self.session, |this, _, cx| this.session_changed(cx)),
            cx.observe(&self.settings, |this, _, cx| this.follow_launch_env(cx)),
            cx.subscribe_in(&self.ops, window, |this, _, event: &OpsEvent, window, cx| match event {
                OpsEvent::Status(text) => {
                    this.status = Some(text.clone());
                    cx.notify();
                }
                OpsEvent::Run(command) => this.run_command(*command, window, cx),
            }),
            cx.subscribe(&self.projects, |this, _, event: &ProjectsEvent, cx| match event {
                ProjectsEvent::SelectionChanged { reveal } => this.selection_changed(*reveal, cx),
            }),
        ]);
    }

    /// The window's focus, activation and placement.
    fn follow_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A focused control that goes away (a closed menu, Cancel once the build ends) hands focus back, so shortcuts
        // keep working.
        let focus_lost = cx.on_focus_lost(window, |this, window, cx| {
            if !titanium::overlay::is_dialog_open(window, cx) {
                this.focus.focus(window, cx);
            }
        });
        // Coming back to the window looks for Dragon and the tools again, and re-reads what launching needs
        // (BB-BUILD-08: Dragon may have been installed or removed meanwhile).
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.tools.update(cx, |t, cx| t.recheck(cx));
                this.refresh_launch_env(cx);
                // A second start with `--install-module` brings this window forward with its ZIP.
                this.show_handoff(window, cx);
            }
        });
        self._subscriptions.extend([focus_lost, activation, Self::save_placement(window, cx)]);
    }

    fn search_subscriptions(
        filter_input: &Entity<TextInput>,
        find_input: &Entity<TextInput>,
        cx: &mut Context<Self>,
    ) -> [Subscription; 2] {
        [
            cx.subscribe(filter_input, |this, input, event: &TextInputEvent, cx| {
                // Enter opens the best match (BB-PROJ-07), filtering for what's typed now, not the last pause.
                if matches!(event, TextInputEvent::PressEnter { .. }) {
                    let value = input.read(cx).value().to_string();
                    this.filter_delay = None;
                    this.projects.update(cx, |p, cx| {
                        p.set_filter(value.clone(), cx);
                        if let Some(key) = p.best_match(&value, cx) {
                            p.select_key(&key, cx);
                        }
                    });
                }
                if matches!(event, TextInputEvent::Change) {
                    let value = input.read(cx).value().to_string();
                    this.filter_delay = Some(Self::debounced(cx, move |this, cx| {
                        this.projects.update(cx, |m, cx| m.set_filter(value, cx))
                    }));
                }
            }),
            cx.subscribe(find_input, |this, input, event: &TextInputEvent, cx| {
                if matches!(event, TextInputEvent::Change) {
                    let value = input.read(cx).value().to_string();
                    this.find_delay =
                        Some(Self::debounced(cx, move |this, cx| this.log.update(cx, |m, cx| m.set_query(value, cx))));
                }
            }),
        ]
    }

    /// Typing drives work through a 150 ms debounce (blackbird-craft); replacing the task cancels the last one.
    fn debounced(cx: &mut Context<Self>, apply: impl FnOnce(&mut Self, &mut Context<Self>) + 'static) -> Task<()> {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
            this.update(cx, |this, cx| apply(this, cx)).ok();
        })
    }

    fn selection_changed(&mut self, reveal: bool, cx: &mut Context<Self>) {
        // Each selection has its own saved run target (BB-GAME-08).
        self.run_target = None;
        self.output_expanded = false;
        let key = self.projects.read(cx).active().map(|p| p.key().to_string());
        self.status = None;
        if let Some(key) = &key {
            self.mode =
                BuildMode::from_index(self.settings.read(cx).snapshot.project_or_default(key).build_mode.index());
        }
        if !self.session.read(cx).is_running() {
            self.log.update(cx, |log, cx| log.load_saved(key, cx));
        }
        // Bring the selection into view when it changed from outside the tree (restore, palette).
        let projects = self.projects.read(cx);
        if reveal && let Some(row) = projects.selected.first().and_then(|k| projects.row_of(k)) {
            self.tree_scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
        cx.notify();
    }

    fn active_steps(&self, cx: &App) -> Option<(String, ProjectKind, Steps)> {
        let project = self.projects.read(cx).active()?;
        let key = project.key().to_string();
        let ps = self.settings.read(cx).snapshot.project_or_default(&key);
        let steps = Steps {
            compile: ps.is_compile_checked,
            compile_full: ps.compile_mode == bb_settings::CompileMode::Full,
            light: ps.is_light_checked,
            light_quality: match ps.light_quality {
                bb_settings::LightQuality::Low => 0,
                bb_settings::LightQuality::High => 2,
                _ => 1,
            },
            link: ps.is_link_checked,
        };
        Some((key, project.kind, steps))
    }

    pub(crate) fn set_steps(&mut self, key: &str, cx: &mut Context<Self>, f: impl FnOnce(&mut Steps)) {
        let Some((_, _, mut steps)) = self.active_steps(cx) else { return };
        f(&mut steps);
        self.settings.update(cx, |s, cx| {
            s.update_project(key, cx, |p| {
                p.is_compile_checked = steps.compile;
                p.compile_mode = if steps.compile_full {
                    bb_settings::CompileMode::Full
                } else {
                    bb_settings::CompileMode::EntsOnly
                };
                p.is_light_checked = steps.light;
                p.light_quality = match steps.light_quality {
                    0 => bb_settings::LightQuality::Low,
                    2 => bb_settings::LightQuality::High,
                    _ => bb_settings::LightQuality::Medium,
                };
                p.is_link_checked = steps.link;
            })
        });
        cx.notify();
    }

    pub(crate) fn set_mode(&mut self, mode: BuildMode, cx: &mut Context<Self>) {
        self.mode = mode;
        if let Some(key) = self.projects.read(cx).active().map(|p| p.key().to_string()) {
            let saved = bb_settings::BuildMode::from_index(mode.index());
            self.settings.update(cx, |s, cx| s.update_project(&key, cx, |p| p.build_mode = saved));
        }
        cx.notify();
    }
}

impl Focusable for Workbench {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        let body = self.render_panes(window, cx);
        let (file_menu, tools_menu) = {
            let bench = cx.entity();
            let theme = self.settings.read(cx).snapshot.theme.clone();
            (crate::menus::file(self, &bench, &theme, cx), crate::menus::tools(self, &bench, cx))
        };
        let content = panel(Surface::Base)
            .fill()
            .child(crate::chrome::title_bar(self, file_menu, tools_menu, cx))
            .child(crate::packages_dialog::drop_target(
                vstack()
                    .fill()
                    .child(crate::chrome::toolbar(self, cx))
                    .child(vstack().grow().pad_x(Space::S1_5).child(body))
                    .child(crate::chrome::status_bar(self, cx)),
                cx.entity(),
            ));
        let this = cx.entity();
        let run = move |command: Command| {
            let this = this.clone();
            move |window: &mut Window, cx: &mut App| this.update(cx, |b, cx| b.run_command(command, window, cx))
        };
        let (build, palette, picker, find, new_item, ape, radiant, publish, dismiss) = (
            run(Command::Build),
            run(Command::Palette),
            run(Command::ProjectPicker),
            run(Command::FindInLog),
            run(Command::NewMap),
            run(Command::AssetEditor),
            run(Command::Radiant),
            run(Command::Publish),
            {
                let this = cx.entity();
                move |window: &mut Window, cx: &mut App| this.update(cx, |b, cx| b.dismiss(window, cx))
            },
        );
        let scope = key_scope("Workbench", &self.focus)
            .on_action(move |_: &keys::Build, w, cx| build(w, cx))
            .on_action({
                let this = cx.entity();
                move |_: &keys::BuildByMode, w, cx| {
                    this.update(cx, |b, cx| {
                        let command = b.f5_command(cx);
                        b.run_command(command, w, cx);
                    })
                }
            })
            .on_action(move |_: &keys::Palette, w, cx| palette(w, cx))
            .on_action(move |_: &keys::ProjectPicker, w, cx| picker(w, cx))
            .on_action(move |_: &keys::FindInLog, w, cx| find(w, cx))
            .on_action(move |_: &keys::NewItem, w, cx| new_item(w, cx))
            .on_action(move |_: &keys::AssetEditor, w, cx| ape(w, cx))
            .on_action(move |_: &keys::Radiant, w, cx| radiant(w, cx))
            .on_action(move |_: &keys::Publish, w, cx| publish(w, cx))
            .on_action({
                let p = self.projects.clone();
                move |_: &keys::SelectPrevious, _, cx| p.update(cx, |p, cx| p.step(-1, false, cx))
            })
            .on_action({
                let p = self.projects.clone();
                move |_: &keys::SelectNext, _, cx| p.update(cx, |p, cx| p.step(1, false, cx))
            })
            .on_action({
                let p = self.projects.clone();
                move |_: &keys::ExtendPrevious, _, cx| p.update(cx, |p, cx| p.step(-1, true, cx))
            })
            .on_action({
                let p = self.projects.clone();
                move |_: &keys::ExtendNext, _, cx| p.update(cx, |p, cx| p.step(1, true, cx))
            })
            .on_action({
                let p = self.projects.clone();
                move |_: &keys::SelectAll, _, cx| p.update(cx, |p, cx| p.select_all(cx))
            })
            .on_action(move |_: &keys::Dismiss, w, cx| dismiss(w, cx));
        self.window_keys(scope).child(content)
    }
}

/// Rows a page of the project tree holds (rows are 28–30 px), for Page Up and Page Down.
fn page(scroll: &UniformListScrollHandle) -> isize {
    isize::try_from(rows_per_page(scroll, 30.)).unwrap_or(1).saturating_sub(1).max(1)
}

impl Workbench {
    /// Keys any Windows window has (BB-WIN-02, BB-WIN-06): list navigation by the end and the page, the menu bar's
    /// access keys, and Alt+F4.
    fn window_keys(&self, scope: KeyScope) -> KeyScope {
        scope
            .on_action({
                let p = self.projects.clone();
                move |_: &keys::SelectFirst, _, cx| p.update(cx, |p, cx| p.step(isize::MIN, false, cx))
            })
            .on_action({
                let p = self.projects.clone();
                move |_: &keys::SelectLast, _, cx| p.update(cx, |p, cx| p.step(isize::MAX, false, cx))
            })
            .on_action({
                let (p, scroll) = (self.projects.clone(), self.tree_scroll.clone());
                move |_: &keys::PagePrevious, _, cx| p.update(cx, |p, cx| p.step(-page(&scroll), false, cx))
            })
            .on_action({
                let (p, scroll) = (self.projects.clone(), self.tree_scroll.clone());
                move |_: &keys::PageNext, _, cx| p.update(cx, |p, cx| p.step(page(&scroll), false, cx))
            })
            .on_action(self.open_menu::<keys::OpenFileMenu>(0))
            .on_action(self.open_menu::<keys::OpenEditMenu>(1))
            .on_action(self.open_menu::<keys::OpenToolsMenu>(2))
            .on_action(self.open_menu::<keys::OpenHelpMenu>(3))
            .on_action({
                // Alt+F4, as File > Exit: settings flushed, then the normal quit hooks.
                let settings = self.settings.clone();
                move |_: &keys::Quit, _, cx| {
                    settings.read(cx).flush();
                    cx.quit();
                }
            })
    }

    /// The window reopens where it was (BB-SET-09): every move and resize goes to the settings, whose writes are
    /// debounced.
    fn save_placement(window: &mut Window, cx: &mut Context<Self>) -> Subscription {
        cx.observe_window_bounds(window, |this, window, cx| {
            let now = placement(window);
            this.settings.update(cx, |m, cx| {
                m.update(cx, |s| {
                    s.window_maximized = now.maximized;
                    s.window_width = now.width;
                    s.window_height = now.height;
                    s.window_x = now.x;
                    s.window_y = now.y;
                });
            });
        })
    }

    /// A handler for an Alt+<letter> action that opens the title bar's menu at `index`.
    fn open_menu<A: 'static>(&self, index: usize) -> impl Fn(&A, &mut Window, &mut App) + 'static {
        let menu_bar = self.menu_bar.clone();
        move |_, window, cx| menu_bar.update(cx, |m, cx| m.open(index, window, cx))
    }

    fn render_panes(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let viewport = window.viewport_size();
        let install = self.projects.read(cx).install.clone();
        match install {
            InstallState::Searching | InstallState::NotFound => {
                Card::new().grow().child(crate::empty_states::install(&install, cx.entity())).into_any_element()
            }
            InstallState::Ready { .. } => {
                let bench = cx.entity();
                let empty = crate::empty_states::projects(self.projects.read(cx), bench)
                    .map(|empty| Card::new().grow().child(empty).into_any_element());
                if empty.is_some() {
                    self.output_expanded = false;
                }
                let bottom = match empty {
                    Some(empty) => empty,
                    None => self.render_log(cx).into_any_element(),
                };
                if self.output_expanded {
                    bottom
                } else {
                    let top = hstack()
                        .gap(Space::S1_5)
                        .fill()
                        .child(self.render_tree(f32::from(viewport.width), cx))
                        .child(self.render_steps(f32::from(viewport.height) < 580., cx));
                    VerticalSplit::new("main-split", top, vstack().fill().pad_y(Space::S1).child(bottom), 300.)
                        .weights(58., 42.)
                        .range(192., 1400.)
                        .into_any_element()
                }
            }
        }
    }

    fn render_tree(&mut self, width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let projects = self.projects.clone();
        // Keep room for map names when docked beside Radiant. Time is the last cell.
        let mut columns = vec![("Workshop".into(), 106.), ("Last build".into(), 115.)];
        if width >= 960. {
            columns.push(("Time".into(), 68.));
        }
        let state = projects.read(cx);
        let hidden = state.hidden_selected;
        let reveal = (hidden > 0).then(|| {
            let this = cx.entity();
            FilterChip::new("show-selection", format!("Show hidden selection ({hidden})"), Intent::Caution)
                .active(true)
                .on_toggle(move |window, cx| {
                    this.update(cx, |b, cx| {
                        b.filter_delay = None;
                        b.filter_input.update(cx, |input, cx| input.set_value("", window, cx));
                        b.projects.update(cx, |p, cx| p.show_selection(cx));
                        let projects = b.projects.read(cx);
                        if let Some(row) = projects.selected.first().and_then(|k| projects.row_of(k)) {
                            b.tree_scroll.scroll_to_item(row, ScrollStrategy::Center);
                        }
                    })
                })
        });
        Card::new()
            .grow()
            .child(
                hstack()
                    .gap(Space::S1_5)
                    .pad(Space::S2)
                    .align(Align::Center)
                    .child(
                        vstack()
                            .grow()
                            .child(SearchField::new(&self.filter_input).shortcut("Ctrl P").clear_on_escape()),
                    )
                    .child(
                        MenuButton::new(
                            "filter",
                            "Filter projects",
                            crate::project_ops::filter_entries(&self.projects, cx),
                        )
                        .icon(Icon::Filter),
                    ),
            )
            .child(
                hstack()
                    .align(Align::Center)
                    .gap(Space::S2)
                    .pad_x(Space::S2)
                    .children(self.project_filter_chip(cx))
                    .children(reveal),
            )
            .children(self.picker_empty_text(cx))
            .child(
                TreeTable::new(
                    "projects",
                    "Projects",
                    &self.projects,
                    &self.tree_scroll,
                    Columns { first: "Name".into(), rest: columns },
                )
                .on_event(move |event, _, cx| projects.update(cx, |p, cx| p.handle(event, cx))),
            )
            .into_any_element()
    }

    fn render_steps(&mut self, compact: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let faces = crate::steps::Faces { mode: self.mode, build: self.build_face(cx), run: self.run_button(cx) };
        let compiler = crate::menus::compiler(self, &cx.entity(), cx);
        let linker = crate::menus::linker(self, &cx.entity(), cx);
        if self.projects.read(cx).selected.len() > 1 {
            let batch = crate::steps::Batch {
                rows: self.batch_rows(cx),
                targets: self.run_target_groups(cx),
                current: self.current_run_target(cx),
                compiler,
                linker,
            };
            return crate::steps::batch_column(cx.entity(), batch, faces).into_any_element();
        }
        let Some((key, kind, steps)) = self.active_steps(cx) else {
            return crate::steps::empty_column().into_any_element();
        };
        let menus = self.column_menus(cx);
        let run_map = self.mod_run_map(cx);
        let target = self.projects.read(cx).active().map(|p| crate::steps::Target {
            actions: self.project_actions_button(cx).map(|b| b.size(ControlSize::Compact)),
            compact,
            compiler,
            linker,
            modules: crate::menus::modules(self, &cx.entity(), &key, kind, cx),
            name: p.name.clone(),
            link_scope: self.projects.read(cx).link_scope(p, cx),
        });
        let Some(target) = target else { return crate::steps::empty_column().into_any_element() };
        let ps = self.settings.read(cx).snapshot.project_or_default(&key);
        let controls = self
            .launch_env
            .as_ref()
            .map(|env| {
                let mut modules = env.modules.clone();
                if !self.settings.read(cx).snapshot.use_dragon {
                    modules.capabilities.clear();
                }
                modules.controls(bb_services::modules::context(kind, &ps), true)
            })
            .unwrap_or_default();
        crate::steps::column(cx.entity(), key, kind, target, steps, menus, faces, run_map, controls).into_any_element()
    }

    /// The output. While it's filtered, a line's number shows that line among the others.
    fn log_view(&self, cx: &App) -> LogView<LogModel> {
        let log = self.log.read(cx);
        let view = LogView::new("log", &self.log, &log.scroll);
        if !log.is_filtered() {
            return view;
        }
        let (log, find) = (self.log.clone(), self.find_input.clone());
        view.on_number(move |line, window, cx| {
            find.update(cx, |input, cx| input.set_value("", window, cx));
            log.update(cx, |l, cx| l.show_line(line, cx));
        })
    }

    fn render_log(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let log = self.log.read(cx);
        let summary = log.store.summary();
        let errors = log.store.errors();
        let warnings = log.store.warnings();
        let severity = log.store.filter().severity;
        let toggle = |severity: Severity, log: Entity<LogModel>| {
            move |_: &mut Window, cx: &mut App| log.update(cx, |l, cx| l.toggle_severity(severity, cx))
        };
        Card::new()
            .grow()
            .child(
                hstack()
                    .gap(Space::S1_5)
                    .pad_x(Space::S3)
                    .pad_y(Space::S1_5)
                    .align(Align::Center)
                    .child(text(Text::BodyStrong, "Output"))
                    // Always there, so the filters beside it don't move when a build starts or ends.
                    .child({
                        let this = cx.entity();
                        let built = self
                            .projects
                            .read(cx)
                            .active()
                            .and_then(|p| self.settings.read(cx).snapshot.project(p.key().as_str()))
                            .is_some_and(|ps| ps.last_build_status.is_some());
                        let button = IconButton::new("compare-steps", Icon::Compare, "Compare build steps")
                            .size(ControlSize::Compact)
                            .on_click(move |_, window, cx| this.update(cx, |b, cx| b.compare_steps(window, cx)));
                        if self.session.read(cx).is_running() {
                            button.disabled("Wait for the build to finish.")
                        } else if !built {
                            button.disabled("There's no build to compare with yet.")
                        } else {
                            button
                        }
                    })
                    .child(divider_vertical())
                    .child(
                        FilterChip::new("errors", summary.errors, Intent::Danger)
                            .active(severity == Severity::Errors)
                            .enabled(errors > 0 || severity == Severity::Errors)
                            .on_toggle(toggle(Severity::Errors, self.log.clone())),
                    )
                    .child(
                        FilterChip::new("warnings", summary.warnings, Intent::Caution)
                            .active(severity == Severity::Warnings)
                            .enabled(warnings > 0 || severity == Severity::Warnings)
                            .on_toggle(toggle(Severity::Warnings, self.log.clone())),
                    )
                    .children(summary.matches.map(|m| text(Text::Caption, m).fg(Fg::Subtle)))
                    .child(spacer())
                    .children((self.output_expanded && self.session.read(cx).is_running()).then(|| {
                        let session = self.session.clone();
                        Button::new("cancel-output", "Cancel")
                            .icon(Icon::Stop)
                            .size(ControlSize::Compact)
                            .on_click(move |_, _, cx| session.update(cx, |s, cx| s.cancel(cx)))
                    }))
                    .child(SearchField::new(&self.find_input).shortcut("Ctrl F").width(Width::FieldMedium))
                    .child({
                        let this = cx.entity();
                        let copy = IconButton::new("copy-log", Icon::Copy, "Copy log")
                            .size(ControlSize::Compact)
                            .on_click(move |_, window, cx| {
                                this.update(cx, |b, cx| b.run_command(Command::CopyLog, window, cx))
                            });
                        if log.store.is_empty() { copy.disabled("The output is empty.") } else { copy }
                    })
                    .child({
                        let this = cx.entity();
                        let (icon, label) = if self.output_expanded {
                            (Icon::Restore, "Restore panes")
                        } else {
                            (Icon::Maximize, "Expand output")
                        };
                        IconButton::new("expand-output", icon, label).size(ControlSize::Compact).on_click(
                            move |_, _, cx| {
                                this.update(cx, |b, cx| {
                                    b.output_expanded = !b.output_expanded;
                                    cx.notify();
                                })
                            },
                        )
                    })
                    .child(self.log_menu(cx.entity(), cx)),
            )
            .child(divider())
            .child(panel(Surface::Sunken).grow().child(self.log_view(cx)))
    }
}
