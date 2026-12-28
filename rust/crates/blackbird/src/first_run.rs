//! First Run (BB-INST-06, C# `FirstRunViewModel` + `FirstRunDialog`): finds Black Ops III and the Mod Tools without
//! asking, then says what it found in one line with one next step. Each search or check replaces the last one's
//! task, so a slow auto-detect never replaces the folder the user chose meanwhile.

use crate::guard::GuardedSpawn as _;
use std::time::Duration;

use bo3::validate::{SetupCheckKind, SetupValidation};
use titanium::prelude::*;

use crate::projects::Projects;
use crate::settings_model::SettingsModel;

/// What the search found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Searching,
    Ready,
    ToolsMissing,
    ToolsIncomplete,
    NotFound,
}

/// Ready when every required check passed; ToolsMissing when the game is there but none of the Mod Tools are, and
/// ToolsIncomplete when some are.
pub fn state_of(validation: &SetupValidation) -> State {
    let has_game = validation.checks.iter().any(|c| c.kind == SetupCheckKind::GameExe && c.passed);
    let has_tools = validation.checks.iter().any(|c| c.passed && c.kind.is_mod_tool());
    if validation.is_healthy() {
        State::Ready
    } else if has_game && has_tools {
        State::ToolsIncomplete
    } else if has_game {
        State::ToolsMissing
    } else {
        State::NotFound
    }
}

pub fn headline(state: State) -> &'static str {
    match state {
        State::Ready => "Black Ops III and the Mod Tools are ready",
        State::ToolsMissing => "Black Ops III found, but not the Mod Tools",
        State::ToolsIncomplete => "Some of the Mod Tools are missing",
        State::NotFound => "Blackbird couldn't find Black Ops III",
        State::Searching => "",
    }
}

pub fn detail(state: State) -> &'static str {
    match state {
        State::ToolsMissing => {
            "In Steam, open Library > Tools and install Call of Duty: Black Ops III - Mod Tools, then check again."
        }
        State::ToolsIncomplete => {
            "In Steam, open the Mod Tools' properties and verify the installed files, then check again."
        }
        State::NotFound => "Choose the folder that contains BlackOps3.exe.",
        State::Ready | State::Searching => "",
    }
}

const CONTINUE_BLOCKED: &str = "Blackbird needs Black Ops III and the Mod Tools to continue.";
const PICKER_FAILED: &str = "Couldn't open the folder picker. Something unexpected stopped it.";

pub struct FirstRun {
    settings: Entity<SettingsModel>,
    projects: Entity<Projects>,
    pub state: State,
    pub game: String,
    pub tools: String,
    /// The required items that aren't there.
    missing: String,
    /// Why the last step failed (the folder picker); shown in place of the hint.
    pub problem: Option<String>,
    /// The searching line, shown only once a search passes 150 ms.
    pub show_searching: bool,
    check: Option<Task<()>>,
    indicator: Option<Task<()>>,
    picker: Option<Task<()>>,
}

impl FirstRun {
    pub fn new(settings: Entity<SettingsModel>, projects: Entity<Projects>) -> Self {
        FirstRun {
            settings,
            projects,
            state: State::Searching,
            game: String::new(),
            tools: String::new(),
            missing: String::new(),
            problem: None,
            show_searching: false,
            check: None,
            indicator: None,
            picker: None,
        }
    }

    pub fn has_folder(&self) -> bool {
        matches!(self.state, State::Ready | State::ToolsMissing | State::ToolsIncomplete)
    }

    fn begin(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        self.state = State::Searching;
        self.indicator = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(150)).await;
            this.update(cx, |this, cx| {
                this.show_searching = this.state == State::Searching;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Auto-detects from the saved settings, Steam and the environment.
    pub fn detect(&mut self, cx: &mut Context<Self>) {
        self.begin(cx);
        let s = self.settings.read(cx).snapshot.clone();
        let (saved_game, saved_tools) = (s.game_path.clone(), s.tools_path.clone());
        let work = cx.guarded_spawn(async move {
            let probe = bo3::FsProbe::new();
            let found = bo3::detect_paths(&bo3::DetectInputs::from_system(saved_game, saved_tools), &probe);
            let game = found.game_path.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            // The Mod Tools install into the game folder; look there when detection didn't say.
            let tools = found.tools_path.map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| game.clone());
            let validation = bo3::validate_setup(&game, &tools, &probe);
            (game, tools, validation)
        });
        self.check = Some(cx.spawn(async move |this, cx| {
            let (game, tools, validation) = work.await;
            this.update(cx, |this, cx| this.apply(game, tools, &validation, cx)).ok();
        }));
    }

    /// Checks a pair of folders (a picked folder is both).
    fn check(&mut self, game: String, tools: String, cx: &mut Context<Self>) {
        self.begin(cx);
        let work = cx.guarded_spawn(async move {
            let validation = bo3::validate_setup(&game, &tools, &bo3::FsProbe::new());
            (game, tools, validation)
        });
        self.check = Some(cx.spawn(async move |this, cx| {
            let (game, tools, validation) = work.await;
            this.update(cx, |this, cx| this.apply(game, tools, &validation, cx)).ok();
        }));
    }

    fn apply(&mut self, game: String, tools: String, validation: &SetupValidation, cx: &mut Context<Self>) {
        self.game = game;
        self.tools = tools;
        self.state = state_of(validation);
        self.missing = crate::setup_doctor::missing(validation).collect::<Vec<_>>().join(", ");
        self.show_searching = false;
        self.indicator = None;
        cx.notify();
    }

    /// Checks the folders found so far again (the Mod Tools may have been installed since).
    pub fn recheck(&mut self, cx: &mut Context<Self>) {
        if self.has_folder() {
            self.check(self.game.clone(), self.tools.clone(), cx);
        } else {
            self.detect(cx);
        }
    }

    /// Change… and Choose folder…: the native folder picker, then a check of what it returns.
    pub fn choose_folder(&mut self, cx: &mut Context<Self>) {
        let pick = titanium::app::pick_folder("Choose the Black Ops III folder".into(), cx);
        self.picker = Some(cx.spawn(async move |this, cx| {
            let picked = pick.await;
            this.update(cx, |this, cx| match picked {
                Ok(Some(folder)) => {
                    let folder = folder.to_string_lossy().into_owned();
                    this.check(folder.clone(), folder, cx);
                }
                Ok(None) => {}
                Err(_) => {
                    this.problem = Some(PICKER_FAILED.to_string());
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    /// Saves the folders and rescans the projects.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        let (game, tools) = (self.game.clone(), self.tools.clone());
        self.settings.update(cx, |s, cx| {
            s.update(cx, |s| {
                s.game_path = game;
                s.tools_path = tools;
            })
        });
        self.projects.update(cx, |p, cx| p.rescan(cx));
    }
}

impl crate::workbench::Workbench {
    /// "Find Black Ops III…" in the empty state.
    pub(crate) fn open_first_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (settings, projects) = (self.settings.clone(), self.projects.clone());
        window.defer(cx, move |window, cx| open(settings, projects, window, cx));
    }

    /// The scan finished or the install changed: offer First Run once when nothing was found (C# shows it at
    /// startup when setup has problems), and read the game's language for the launch config.
    pub(crate) fn install_changed(&mut self, projects: &Entity<Projects>, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_planning_what_moved(cx);
        match projects.read(cx).install.clone() {
            crate::projects::InstallState::NotFound if !self.first_run_offered => {
                self.first_run_offered = true;
                self.open_first_run(window, cx);
            }
            crate::projects::InstallState::Ready { game, .. } => {
                // Filtering and selecting come here too. Only another install is worth reading again.
                let new = self.env_inputs.as_ref().is_none_or(|(install, _)| install.game != game);
                self.follow_launch_env(cx);
                if new {
                    self.detect_game_language(&game, cx);
                    // A ZIP setup handed over waits for the install; deferred so the updater has it too.
                    let bench = cx.entity();
                    window.defer(cx, move |window, cx| bench.update(cx, |b, cx| b.show_handoff(window, cx)));
                }
            }
            _ => {}
        }
    }
}

/// Opens First Run over the window and starts the search.
pub fn open(settings: Entity<SettingsModel>, projects: Entity<Projects>, window: &mut Window, cx: &mut App) {
    let model = cx.new(|cx| {
        let mut model = FirstRun::new(settings.clone(), projects.clone());
        model.detect(cx);
        model
    });
    titanium::overlay::open_dialog(window, cx, move |_, cx| {
        let m = model.read(cx);
        let body = card(&model, m);
        let ready = m.state == State::Ready;
        let save = model.clone();
        let doctor = {
            let (settings, projects) = (settings.clone(), projects.clone());
            move |window: &mut Window, cx: &mut App| {
                titanium::overlay::close_dialog(window, cx);
                let (settings, projects) = (settings.clone(), projects.clone());
                window.defer(cx, move |window, cx| crate::setup_doctor::open(settings, projects, window, cx));
            }
        };
        DialogSpec::new("Find your Black Ops III install", body, Verb::new("Continue"), move |window, cx| {
            if save.read(cx).state == State::Ready {
                save.update(cx, |m, cx| m.save(cx));
                titanium::overlay::close_dialog(window, cx);
            }
        })
        .subtitle("Blackbird builds and launches your maps and mods with Treyarch's Mod Tools.")
        .width(Width::Dialog560)
        .blocked((!ready).then(|| CONTINUE_BLOCKED.into()))
        .status(
            hstack()
                .gap(Space::S1)
                .align(Align::Center)
                .child(text(Text::Caption, "Mod Tools somewhere else?").fg(Fg::Muted))
                .child(
                    Button::new("open-setup-doctor", "Open Setup Doctor…")
                        .kind(ButtonKind::Ghost)
                        .size(ControlSize::Compact)
                        .on_click(move |_, window, cx| doctor(window, cx)),
                ),
        )
    });
}

fn card(model: &Entity<FirstRun>, m: &FirstRun) -> impl IntoElement {
    let well = panel(Surface::Sunken).border(Border::Default).radius(Radius::Md).pad(Space::S4);
    if m.state == State::Searching {
        let mut searching = vstack().gap(Space::S2);
        if m.show_searching {
            searching = searching
                .child(text(Text::Body, "Looking for Black Ops III…").fg(Fg::Muted))
                .child(ProgressLine::new(None));
        }
        return well.child(searching);
    }
    let glyph = match m.state {
        State::Ready => CheckStatus::Passed,
        State::ToolsMissing | State::ToolsIncomplete => CheckStatus::Warning,
        State::NotFound | State::Searching => CheckStatus::Unknown,
    };
    let action = |id: &'static str, label: &'static str, f: fn(&mut FirstRun, &mut Context<FirstRun>)| {
        let model = model.clone();
        Button::new(id, label).on_click(move |_, _, cx| model.update(cx, f))
    };
    let mut lines = vstack().gap(Space::S2).grow().child(text(Text::BodyStrong, headline(m.state)));
    if m.has_folder() {
        lines = lines.child(
            hstack()
                .gap(Space::S3)
                .align(Align::Center)
                .child(
                    vstack().grow().child(crate::project_ops::folder_text(Text::Mono, std::path::Path::new(&m.game))),
                )
                .child(action("change-folder", "Change…", FirstRun::choose_folder)),
        );
    }
    if m.state == State::ToolsIncomplete {
        lines = lines.child(text(Text::Body, format!("Not found: {}.", m.missing)));
    }
    let hint = m.problem.clone().unwrap_or_else(|| detail(m.state).to_string());
    if !hint.is_empty() {
        lines = lines.child(text(Text::Caption, hint).fg(if m.problem.is_some() { Fg::Default } else { Fg::Subtle }));
    }
    if m.state != State::Ready {
        let mut row = hstack().gap(Space::S2);
        if m.state == State::NotFound {
            row = row.child(action("choose-folder", "Choose folder…", FirstRun::choose_folder));
        }
        lines = lines.child(row.child(action("check-again", "Check again", FirstRun::recheck)));
    }
    well.child(hstack().gap(Space::S4).align(Align::Start).child(Glyph::status(glyph)).child(lines))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use bo3::validate::SetupCheck;

    use super::*;

    fn validation(game_exe: bool, tools: bool) -> SetupValidation {
        let check = |kind, passed, required| SetupCheck { kind, path: Some(PathBuf::from("x")), passed, required };
        SetupValidation {
            game_path: "C:\\BO3".into(),
            tools_path: "C:\\BO3".into(),
            checks: vec![
                check(SetupCheckKind::GameFolder, game_exe, true),
                check(SetupCheckKind::GameExe, game_exe, true),
                check(SetupCheckKind::UsermapsFolder, false, false),
                check(SetupCheckKind::Linker, tools, true),
            ],
        }
    }

    #[test]
    fn bb_inst_06_first_run_states() {
        assert_eq!(state_of(&validation(true, true)), State::Ready);
        assert_eq!(state_of(&validation(true, false)), State::ToolsMissing);
        assert_eq!(state_of(&validation(false, false)), State::NotFound);
        let mut partial = validation(true, false);
        partial.checks.push(SetupCheck { kind: SetupCheckKind::Radiant, path: None, passed: true, required: true });
        assert_eq!(state_of(&partial), State::ToolsIncomplete);
    }
}
