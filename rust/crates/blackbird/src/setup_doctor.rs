//! Setup Doctor (BB-INST-05, C# `SetupDoctorViewModel` + `SetupDoctorDialog`): where Blackbird finds Black Ops III
//! and the Mod Tools. The twelve checks come from `bo3::validate`; every check, detection and save runs off the UI
//! thread, and each one replaces the last one's task, so a slow answer never replaces a newer one.

use crate::guard::GuardedSpawn as _;
use std::time::Duration;

use bo3::validate::{SetupCheck, SetupCheckKind, SetupValidation};
use titanium::prelude::*;

use crate::projects::Projects;
use crate::settings_model::SettingsModel;

const SAVE_BLOCKED: &str = "Fix the missing items first.";
const PICKER_FAILED: &str = "Couldn't open the folder picker. Something unexpected stopped it.";
const NOT_FOUND: &str = "Couldn't find Black Ops III automatically. Choose the folder.";

/// The footer line for a check's result.
pub fn status_text(validation: &SetupValidation) -> String {
    match validation.required_failures() {
        0 => "Everything Blackbird needs is in place.".to_string(),
        n if n <= 3 => {
            let missing: Vec<&str> = missing(validation).collect();
            format!("Missing: {}.", missing.join(", "))
        }
        n => format!("{n} required items are missing."),
    }
}

/// The required items that aren't there, by name.
pub fn missing(validation: &SetupValidation) -> impl Iterator<Item = &'static str> {
    validation.checks.iter().filter(|c| c.required && !c.passed).map(|c| c.kind.label())
}

/// A check's glyph and what it means (C# `SetupCheck.StatusText`).
pub fn check_status(check: &SetupCheck) -> (CheckStatus, &'static str) {
    match (check.passed, check.required) {
        (true, _) => (CheckStatus::Passed, "Found"),
        (false, true) => (CheckStatus::Missing, "Missing"),
        (false, false) => (CheckStatus::Optional, "Not installed (optional)"),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    Game,
    Tools,
}

pub struct SetupDoctor {
    settings: Entity<SettingsModel>,
    projects: Entity<Projects>,
    pub game: Entity<TextInput>,
    pub tools: Entity<TextInput>,
    /// The folders last shown or checked; an input event with these values is ours, not typing.
    shown: (String, String),
    pub checks: Vec<SetupCheck>,
    /// What needs doing first, decided when a folder is opened or found. Typing doesn't move the rows.
    order: Vec<SetupCheckKind>,
    pub healthy: bool,
    pub status: String,
    pub error: Option<String>,
    pub detecting: bool,
    pub show_detecting: bool,
    pub saving: bool,
    scroll: UniformListScrollHandle,
    check: Option<Task<()>>,
    detect: Option<Task<()>>,
    indicator: Option<Task<()>>,
    picker: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl SetupDoctor {
    fn new(
        settings: Entity<SettingsModel>,
        projects: Entity<Projects>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let s = settings.read(cx).snapshot.clone();
        let game = cx
            .new(|cx| text_input("Folder that contains BlackOps3.exe", window, cx).default_value(s.game_path.clone()));
        let tools = cx.new(|cx| {
            text_input("Usually the same as the Black Ops III folder", window, cx).default_value(s.tools_path.clone())
        });
        let subscriptions = vec![
            cx.subscribe(&game, |this, _, event: &TextInputEvent, cx| this.edited(event, cx)),
            cx.subscribe(&tools, |this, _, event: &TextInputEvent, cx| this.edited(event, cx)),
        ];
        let mut this = SetupDoctor {
            settings,
            projects,
            game,
            tools,
            shown: (s.game_path.clone(), s.tools_path.clone()),
            checks: Vec::new(),
            order: Vec::new(),
            healthy: false,
            status: String::new(),
            error: None,
            detecting: false,
            show_detecting: false,
            saving: false,
            scroll: UniformListScrollHandle::new(),
            check: None,
            detect: None,
            indicator: None,
            picker: None,
            _subscriptions: subscriptions,
        };
        this.recheck(false, cx);
        this
    }

    fn paths(&self, cx: &App) -> (String, String) {
        (self.game.read(cx).value().to_string(), self.tools.read(cx).value().to_string())
    }

    /// Typing re-checks once it pauses for 150 ms; anything still running for the old text is dropped.
    fn edited(&mut self, event: &TextInputEvent, cx: &mut Context<Self>) {
        if !matches!(event, TextInputEvent::Change) || self.paths(cx) == self.shown {
            return;
        }
        self.shown = self.paths(cx);
        self.error = None;
        self.check = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(150)).await;
            this.update(cx, |this, cx| this.recheck(false, cx)).ok();
        }));
    }

    /// Checks the folders as they are now; with `then_save`, saves when everything required is there.
    fn recheck(&mut self, then_save: bool, cx: &mut Context<Self>) {
        let (game, tools) = self.paths(cx);
        let work = cx.guarded_spawn(async move { bo3::validate_setup(&game, &tools, &bo3::FsProbe::new()) });
        self.check = Some(cx.spawn(async move |this, cx| {
            let validation = work.await;
            this.update(cx, |this, cx| {
                this.load(&validation, None, cx);
                if then_save {
                    this.finish_save(cx);
                }
            })
            .ok();
        }));
    }

    /// Shows a check's result, and its folders when they came from a picker or detection.
    fn load(&mut self, validation: &SetupValidation, paths: Option<(String, String)>, cx: &mut Context<Self>) {
        self.healthy = validation.is_healthy();
        self.status = status_text(validation);
        self.checks.clone_from(&validation.checks);
        if self.order.is_empty() || paths.is_some() {
            self.checks.sort_by_key(|c| (c.passed, !c.required));
            self.order = self.checks.iter().map(|c| c.kind).collect();
        } else {
            self.checks.sort_by_key(|c| self.order.iter().position(|kind| *kind == c.kind));
        }
        if let Some((game, tools)) = paths {
            self.shown = (game.clone(), tools.clone());
            // Set after this update so the inputs aren't read while they change.
            let (game_input, tools_input) = (self.game.clone(), self.tools.clone());
            cx.defer(move |cx| {
                if let Some(window) = cx.active_window() {
                    window
                        .update(cx, |_, window, cx| {
                            game_input.update(cx, |i, cx| i.set_value(game, window, cx));
                            tools_input.update(cx, |i, cx| i.set_value(tools, window, cx));
                        })
                        .ok();
                }
            });
        }
        cx.notify();
    }

    /// Browse…: a folder from the picker, shown and checked at once.
    fn browse(&mut self, which: Which, cx: &mut Context<Self>) {
        let prompt = match which {
            Which::Game => "Choose the Black Ops III folder",
            Which::Tools => "Choose the Mod Tools folder",
        };
        let pick = titanium::app::pick_folder(prompt.into(), cx);
        self.picker = Some(cx.spawn(async move |this, cx| {
            let picked = pick.await;
            this.update(cx, |this, cx| match picked {
                Ok(Some(folder)) => {
                    let folder = folder.to_string_lossy().into_owned();
                    let (game, tools) = this.paths(cx);
                    let (game, tools) = match which {
                        Which::Game => (folder, tools),
                        Which::Tools => (game, folder),
                    };
                    this.check_pair(game, tools, cx);
                }
                Ok(None) => {}
                Err(_) => {
                    this.error = Some(PICKER_FAILED.to_string());
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    fn check_pair(&mut self, game: String, tools: String, cx: &mut Context<Self>) {
        let (g, t) = (game.clone(), tools.clone());
        let work = cx.guarded_spawn(async move { bo3::validate_setup(&g, &t, &bo3::FsProbe::new()) });
        self.check = Some(cx.spawn(async move |this, cx| {
            let validation = work.await;
            this.update(cx, |this, cx| this.load(&validation, Some((game, tools)), cx)).ok();
        }));
    }

    /// Auto-detect: Steam's libraries and the environment, then a check of what it found.
    fn detect(&mut self, cx: &mut Context<Self>) {
        if self.detecting || self.saving {
            return;
        }
        self.check = None;
        self.error = None;
        self.detecting = true;
        self.indicator = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(150)).await;
            this.update(cx, |this, cx| {
                this.show_detecting = this.detecting;
                cx.notify();
            })
            .ok();
        }));
        let (current_game, current_tools) = self.paths(cx);
        let work = cx.guarded_spawn(async move {
            let probe = bo3::FsProbe::new();
            let found = bo3::detect_paths(&bo3::DetectInputs::from_system(String::new(), String::new()), &probe);
            let game = found.game_path.as_ref().map_or(current_game, |p| p.to_string_lossy().into_owned());
            let tools = found.tools_path.map_or(current_tools, |p| p.to_string_lossy().into_owned());
            let validation = bo3::validate_setup(&game, &tools, &probe);
            (found.game_path.is_some(), game, tools, validation)
        });
        self.detect = Some(cx.spawn(async move |this, cx| {
            let (found, game, tools, validation) = work.await;
            this.update(cx, |this, cx| {
                this.detecting = false;
                this.show_detecting = false;
                this.indicator = None;
                this.load(&validation, Some((game, tools)), cx);
                if !found {
                    this.status = NOT_FOUND.to_string();
                }
            })
            .ok();
        }));
        cx.notify();
    }

    /// Save: checks once more, then saves the folders and rescans the projects.
    fn save(&mut self, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.saving = true;
        self.recheck(true, cx);
        cx.notify();
    }

    fn finish_save(&mut self, cx: &mut Context<Self>) {
        self.saving = false;
        if !self.healthy {
            cx.notify();
            return;
        }
        let (game, tools) = self.paths(cx);
        self.settings.update(cx, |s, cx| {
            s.update(cx, |s| {
                s.game_path = game;
                s.tools_path = tools;
            })
        });
        self.projects.update(cx, |p, cx| p.rescan(cx));
        cx.emit(Saved);
    }
}

/// The folders were saved; the dialog closes.
pub struct Saved;

impl EventEmitter<Saved> for SetupDoctor {}

/// Opens Setup Doctor over the window and checks the saved folders.
pub fn open(settings: Entity<SettingsModel>, projects: Entity<Projects>, window: &mut Window, cx: &mut App) {
    let model = cx.new(|cx| SetupDoctor::new(settings, projects, window, cx));
    // detach: lives as long as the model, which the dialog owns; closing on save is the only reaction.
    let handle = window.window_handle();
    cx.subscribe(&model, move |_, _: &Saved, cx| {
        handle.update(cx, |_, window, cx| titanium::overlay::close_dialog(window, cx)).ok();
    })
    .detach();
    let focus = model.read(cx).game.clone();
    window.defer(cx, move |window, cx| focus.update(cx, |i, cx| i.focus(window, cx)));
    titanium::overlay::open_dialog(window, cx, move |_, cx| {
        let m = model.read(cx);
        let busy = m.saving;
        let save = model.clone();
        DialogSpec::new("Setup Doctor", body(&model, m, cx), Verb::new("Save"), move |_, cx| {
            save.update(cx, |m, cx| m.save(cx))
        })
        .subtitle("Where Blackbird finds Black Ops III and the Mod Tools. Checks update as you type.")
        .width(Width::Dialog560)
        .busy(busy)
        .blocked((!m.healthy).then(|| SAVE_BLOCKED.into()))
        .error(m.error.clone().map(Into::into))
        .status(text(Text::Caption, m.status.clone()))
    });
}

fn body(model: &Entity<SetupDoctor>, m: &SetupDoctor, cx: &App) -> impl IntoElement {
    let browse = |id: &'static str, which: Which| {
        let model = model.clone();
        Button::new(id, "Browse…").on_click(move |_, _, cx| model.update(cx, |m, cx| m.browse(which, cx)))
    };
    let folder = |label: &'static str, input: &Entity<TextInput>, button: Button| {
        // The box shows a long path's start; which of several installs it is shows at the end.
        let path = input.read(cx).value().to_string();
        let tail = (path.chars().count() > 48)
            .then(|| crate::project_ops::folder_text(Text::MonoSmall, std::path::Path::new(&path)));
        let row = hstack()
            .gap(Space::S2)
            .child(vstack().grow().child(TextField::new(input).accessible_name(label).mono()))
            .child(button);
        Field::new(label, vstack().gap(Space::S1).child(row).children(tail))
    };
    let detect = {
        let model = model.clone();
        let label = if m.show_detecting { "Detecting…" } else { "Auto-detect" };
        let mut b = Button::new("auto-detect", label).on_click(move |_, _, cx| model.update(cx, |m, cx| m.detect(cx)));
        if m.detecting {
            b = b.disabled("Looking for Black Ops III");
        } else if m.saving {
            b = b.disabled("Saving the folders");
        }
        b
    };
    let rows = {
        let model = model.clone();
        move |range: std::ops::Range<usize>, _: &mut Window, cx: &mut App| {
            let m = model.read(cx);
            range
                .filter_map(|i| m.checks.get(i))
                .map(|c| {
                    let (status, meaning) = check_status(c);
                    let row = CheckRow::new(
                        SharedString::from(c.kind.label()),
                        Glyph::status(status).label(meaning),
                        c.kind.label(),
                        short_path(c, &m.shown),
                    )
                    .tooltip(Some(c.detail()))
                    .mono();
                    hstack().pad_x(Space::S3).child(vstack().grow().child(row)).into_any_element()
                })
                .collect()
        }
    };
    vstack()
        .gap(Space::S4)
        .child(folder("Black Ops III folder", &m.game, browse("browse-game", Which::Game)))
        .child(folder("Mod Tools folder", &m.tools, browse("browse-tools", Which::Tools)))
        .child(
            vstack()
                .gap(Space::S2)
                .child(
                    hstack()
                        .justify(Justify::Between)
                        .align(Align::Center)
                        .child(text(Text::BodyStrong, "Checks"))
                        .child(detect),
                )
                .child(panel(Surface::Sunken).border(Border::Default).radius(Radius::Md).child(
                    VirtualList::new("setup-checks", m.checks.len(), &m.scroll, rows).height(ListHeight::Medium),
                )),
        )
}

/// A check's path from its folder on, which is the part that differs. The whole path is in the tooltip.
fn short_path(check: &SetupCheck, folders: &(String, String)) -> String {
    let path = check.path.as_deref();
    [&folders.0, &folders.1]
        .into_iter()
        .filter(|folder| !folder.is_empty())
        .find_map(|folder| path?.strip_prefix(folder).ok())
        .filter(|rest| !rest.as_os_str().is_empty())
        .map_or_else(|| check.detail(), |rest| rest.display().to_string())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use bo3::validate::SetupCheckKind;

    use super::*;

    #[test]
    fn bb_inst_05_setup_doctor_counts_required_and_keeps_optional_quiet() {
        let check = |kind, passed, required| SetupCheck { kind, path: Some(PathBuf::from("x")), passed, required };
        let mut v = SetupValidation {
            game_path: String::new(),
            tools_path: String::new(),
            checks: vec![check(SetupCheckKind::GameExe, true, true), check(SetupCheckKind::ModsFolder, false, false)],
        };
        assert_eq!(status_text(&v), "Everything Blackbird needs is in place.");
        assert_eq!(check_status(&v.checks[1]), (CheckStatus::Optional, "Not installed (optional)"));
        v.checks.push(check(SetupCheckKind::Linker, false, true));
        assert_eq!(status_text(&v), "Missing: Linker.");
        v.checks.push(check(SetupCheckKind::Radiant, false, true));
        assert_eq!(status_text(&v), "Missing: Linker, Radiant.");
        assert_eq!(check_status(&v.checks[2]), (CheckStatus::Missing, "Missing"));
    }
}
