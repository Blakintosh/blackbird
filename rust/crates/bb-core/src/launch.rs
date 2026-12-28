//! Launching the game (BB-GAME-01/02/05/08, BB-RUNMAP-05): the command line, offline or through Steam, the run
//! targets a selection allows, and the texts around a launch. Ported from `MainWindowViewModel`'s
//! `LaunchGameCommand`, `BuildGameLaunchCommand`, `BuildRunArgumentsForSelectedProject`,
//! `SplitCommandLineArguments`, `GetRunCommandText` and `RunToolTip` (with f2f7e07's run map).

use crate::build::command::Command;
use crate::build::mode::BuildMode;
use crate::build::text::join;
use crate::runmap::RunMapState;

/// Black Ops III's Steam app.
pub const STEAM_APP_ID: &str = "311210";
pub const GAME_EXE: &str = "BlackOps3.exe";

/// What the game can't start without.
pub fn missing_exe(online: bool) -> &'static str {
    if online { "Steam.exe wasn't found." } else { "BlackOps3.exe wasn't found." }
}
pub const RUN_GAME_DESCRIPTION: &str = "Run game";

/// How the game starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchVia {
    /// `<game>\BlackOps3.exe …`, in the game folder.
    Offline { game_path: String },
    /// `steam.exe -applaunch 311210 …`. `steam_exe` is the Steam found on this machine, or None for `steam.exe`.
    Online { steam_exe: Option<String> },
}

/// What a launch runs: a map on its own, a map with a mod, or a mod on its saved run map.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RunTarget {
    /// `+set fs_game <map> +devmap <map>`.
    Map { map: String },
    /// `+set fs_game <mod> +devmap <map>` (BB-GAME-08).
    MapWithMod { map: String, mod_name: String },
    /// `+set fs_game <mod> [+devmap <run map>]`; "" runs at the main menu (BB-RUNMAP-05).
    ModOnRunMap { mod_name: String, run_map: String },
}

impl RunTarget {
    /// The map the target loads, if any.
    pub fn map(&self) -> Option<&str> {
        match self {
            RunTarget::Map { map } | RunTarget::MapWithMod { map, .. } => Some(map),
            RunTarget::ModOnRunMap { run_map, .. } => (!run_map.is_empty()).then_some(run_map.as_str()),
        }
    }

    /// The mod the target loads, if any.
    pub fn mod_name(&self) -> Option<&str> {
        match self {
            RunTarget::Map { .. } => None,
            RunTarget::MapWithMod { mod_name, .. } | RunTarget::ModOnRunMap { mod_name, .. } => Some(mod_name),
        }
    }

    /// The target's own arguments.
    pub fn args(&self) -> Vec<String> {
        let (fs_game, map) = match self {
            RunTarget::Map { map } => (map.as_str(), Some(map.as_str())),
            RunTarget::MapWithMod { map, mod_name } => (mod_name.as_str(), Some(map.as_str())),
            RunTarget::ModOnRunMap { mod_name, run_map } => {
                (mod_name.as_str(), (!run_map.is_empty()).then_some(run_map.as_str()))
            }
        };
        let mut args = vec!["+set".to_string(), "fs_game".to_string(), fs_game.to_string()];
        if let Some(map) = map {
            args.extend(["+devmap".to_string(), map.to_string()]);
        }
        args
    }

    /// The run menu's entry: "zm_castle_redux", "zm_castle_redux with castle_weapons", "castle_weapons in zm_castle"
    /// or "castle_weapons at the main menu".
    pub fn label(&self) -> String {
        match self {
            RunTarget::Map { map } => map.clone(),
            RunTarget::MapWithMod { map, mod_name } => format!("{map} with {mod_name}"),
            RunTarget::ModOnRunMap { mod_name, run_map } if run_map.is_empty() => {
                format!("{mod_name} at the main menu")
            }
            RunTarget::ModOnRunMap { mod_name, run_map } => format!("{mod_name} in {run_map}"),
        }
    }
}

/// Where the picked run target of each selection is saved: an extra settings key C# doesn't read.
pub const RUN_TARGETS_KEY: &str = "RunTargets";

impl RunTarget {
    /// The saved form: `map:<map>`, `map:<map>+mod:<mod>` or `mod:<mod>@<run map>`.
    pub fn stored(&self) -> String {
        match self {
            RunTarget::Map { map } => format!("map:{map}"),
            RunTarget::MapWithMod { map, mod_name } => format!("map:{map}+mod:{mod_name}"),
            RunTarget::ModOnRunMap { mod_name, run_map } => format!("mod:{mod_name}@{run_map}"),
        }
    }

    pub fn from_stored(text: &str) -> Option<RunTarget> {
        if let Some(rest) = text.strip_prefix("mod:") {
            let (mod_name, run_map) = rest.split_once('@')?;
            return Some(RunTarget::ModOnRunMap { mod_name: mod_name.into(), run_map: run_map.into() });
        }
        let rest = text.strip_prefix("map:")?;
        Some(match rest.split_once("+mod:") {
            Some((map, mod_name)) => RunTarget::MapWithMod { map: map.into(), mod_name: mod_name.into() },
            None => RunTarget::Map { map: rest.into() },
        })
    }
}

/// The key a selection's run target is saved under: its project keys, sorted, joined by `|`.
pub fn selection_key(project_keys: &[String]) -> String {
    let mut keys = project_keys.to_vec();
    keys.sort_by_key(|k| k.to_lowercase());
    keys.join("|")
}

/// The game's arguments: the launch config's dvars, the target, then the run options.
pub fn run_args(dvar_args: &[String], target: &RunTarget, run_options: &str) -> Vec<String> {
    let mut args = dvar_args.to_vec();
    args.extend(target.args());
    if !run_options.is_empty() {
        args.extend(split_run_options(run_options));
    }
    args
}

/// The launch command (`BuildGameLaunchCommand`).
pub fn game_command(via: &LaunchVia, game_args: Vec<String>) -> Command {
    match via {
        LaunchVia::Offline { game_path } => Command::new(join(&[game_path, GAME_EXE]), game_args, RUN_GAME_DESCRIPTION),
        LaunchVia::Online { steam_exe } => {
            let mut args = vec!["-applaunch".to_string(), STEAM_APP_ID.to_string()];
            args.extend(game_args);
            Command::new(steam_exe.clone().unwrap_or_else(|| "steam.exe".to_string()), args, RUN_GAME_DESCRIPTION)
        }
    }
}

/// Run options, split like a command line (BB-GAME-05): whitespace separates outside quotes, `"` toggles
/// quoting (and makes a token even when empty), `\"` is a literal quote.
pub fn split_run_options(value: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let (mut in_quotes, mut has_token) = (false, false);
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_whitespace() && !in_quotes {
            if has_token {
                args.push(std::mem::take(&mut current));
                has_token = false;
            }
        } else if c == '"' {
            in_quotes = !in_quotes;
            has_token = true;
        } else if c == '\\' && chars.peek() == Some(&'"') {
            current.push('"');
            chars.next();
            has_token = true;
        } else {
            current.push(c);
            has_token = true;
        }
    }
    if has_token {
        args.push(current);
    }
    args
}

pub const COPIED_RUN_COMMAND: &str = "Copied the run command.";
pub const NO_RUN_COMMAND: &str = "There's no run command for this project.";
pub const COPIED_BUILD_COMMANDS: &str = "Copied the build commands.";
pub const NO_BUILD_COMMANDS: &str = "Tick a build step first.";

/// Run refused: the status line.
pub const ALREADY_RUNNING: &str = "Black Ops III is already running.";
pub const WAIT_FOR_BUILD: &str = "Wait for the build to finish before running the game.";
pub const STEAM_DIDNT_START: &str = "Black Ops III didn't start from Steam. Check Steam for a prompt or an update.";
/// How long a Steam launch is waited on for the game's process (BB-GAME-02).
pub const STEAM_LAUNCH_WAIT_SECONDS: u64 = 90;

/// Run pressed with the launcher missing.
pub fn launcher_missing_status(online: bool) -> &'static str {
    if online {
        "Steam.exe wasn't found. Install Steam, or switch Launch config to Offline."
    } else {
        "BlackOps3.exe wasn't found. Open Setup Doctor to check the game path."
    }
}

/// A launch whose executable is gone: the status line (and, after a build, `\n[launcher] <it>\n` in the log).
pub fn executable_missing(exe: &str) -> String {
    format!("Launch executable wasn't found: {exe}")
}

/// The log lines before a launch after a build.
pub fn launch_log_lines(online: bool, command: &Command) -> String {
    if online {
        format!("\n[launcher] Online launch requested.\n[launcher] Handing launch to Steam: {command}\n")
    } else {
        format!("\n[launcher] Offline launch requested.\n[launcher] Starting game: {command}\n")
    }
}

/// How a launch went, for the status line and (after a build) the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchResult {
    HandedToSteam,
    Tracked,
    /// Windows started it but handed back no process.
    Untracked,
    /// `why` is ErrorText's sentence; `message` the exception's own text for the log.
    Failed {
        why: String,
        message: String,
    },
}

/// `(status line, log line)` for a launch result. The status of a tracked offline launch is the game pill's.
pub fn launch_result_texts(online: bool, result: &LaunchResult) -> (Option<String>, String) {
    match result {
        LaunchResult::HandedToSteam => (
            Some("Launch handed to Steam.".into()),
            "[launcher] Steam handoff complete. Waiting for Black Ops III to start.\n".into(),
        ),
        LaunchResult::Tracked => (None, "[launcher] Game process started and is being tracked.\n".into()),
        LaunchResult::Untracked => (
            Some("Black Ops III was started, but Blackbird can't track it. Close it from the game.".into()),
            "[launcher] Game started, but Windows didn't hand back a process to track.\n".into(),
        ),
        LaunchResult::Failed { why, message } if online => (
            Some(format!("Couldn't hand the launch to Steam. {why}")),
            format!("[launcher] Steam launch failed: {message}\n"),
        ),
        LaunchResult::Failed { why, message } => {
            (Some(format!("Couldn't start Black Ops III. {why}")), format!("[launcher] Launch failed: {message}\n"))
        }
    }
}

/// What the Run button knows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunContext {
    pub has_project: bool,
    pub game_running: bool,
    pub build_running: bool,
    pub launch_online: bool,
    pub can_launch: bool,
    /// Set for a mod: its run map and whether it was found.
    pub run_map: Option<RunMapState>,
}

impl RunContext {
    pub fn can_run(&self) -> bool {
        !self.game_running
            && !self.build_running
            && self.has_project
            && self.can_launch
            && !self.run_map.as_ref().is_some_and(RunMapState::is_missing)
    }

    /// Run's tooltip (BB-RUNMAP-01).
    pub fn tooltip(&self, mode: BuildMode) -> String {
        if !self.has_project {
            return "Choose a project first.".into();
        }
        if self.game_running {
            return "Black Ops III is already running. Close it from the status bar.".into();
        }
        if self.build_running {
            return "Wait for the build to finish.".into();
        }
        if !self.can_launch {
            return if self.launch_online {
                "Steam.exe wasn't found. Switch Launch config to Offline, or install Steam."
            } else {
                "BlackOps3.exe wasn't found. Open Setup Doctor from the title bar."
            }
            .into();
        }
        if let Some(missing) = self.run_map.as_ref().filter(|r| r.is_missing()) {
            return missing.missing_reason();
        }
        let target = match &self.run_map {
            None => String::new(),
            Some(r) if r.map.is_empty() => " at the main menu".into(),
            Some(r) => format!(" in {}", r.map),
        };
        let tail = if mode == BuildMode::Build { " (F5)" } else { " without building" };
        format!("Run the game{target}{tail}")
    }
}

/// A selected project, for the run targets (BB-GAME-08).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selected {
    Map(String),
    Mod { name: String, run_map: String },
}

/// The run menu's groups for a selection, in order "Map with a mod", "Map only", "Mod on its run map"; empty
/// groups are left out. One map gives just itself; one mod just its run map.
pub fn run_targets(selection: &[Selected]) -> Vec<(&'static str, Vec<RunTarget>)> {
    let maps: Vec<&str> =
        selection.iter().filter_map(|s| if let Selected::Map(m) = s { Some(m.as_str()) } else { None }).collect();
    let mods: Vec<(&str, &str)> = selection
        .iter()
        .filter_map(|s| {
            if let Selected::Mod { name, run_map } = s { Some((name.as_str(), run_map.as_str())) } else { None }
        })
        .collect();
    let pairs: Vec<RunTarget> = maps
        .iter()
        .flat_map(|m| mods.iter().map(move |(n, _)| RunTarget::MapWithMod { map: (*m).into(), mod_name: (*n).into() }))
        .collect();
    let alone: Vec<RunTarget> = maps.iter().map(|m| RunTarget::Map { map: (*m).into() }).collect();
    let on_run_map: Vec<RunTarget> =
        mods.iter().map(|(n, r)| RunTarget::ModOnRunMap { mod_name: (*n).into(), run_map: (*r).into() }).collect();
    [("Map with a mod", pairs), ("Map only", alone), ("Mod on its run map", on_run_map)]
        .into_iter()
        .filter(|(_, targets)| !targets.is_empty())
        .collect()
}

/// The target Run runs: the one saved for this selection when it's still offered, else the only map on its own,
/// else the first offered.
pub fn default_target(groups: &[(&'static str, Vec<RunTarget>)], saved: Option<&RunTarget>) -> Option<RunTarget> {
    let all: Vec<&RunTarget> = groups.iter().flat_map(|(_, t)| t).collect();
    if let Some(saved) = saved.filter(|s| all.contains(s)) {
        return Some(saved.clone());
    }
    let maps: Vec<&RunTarget> = all.iter().copied().filter(|t| matches!(t, RunTarget::Map { .. })).collect();
    if let [only] = maps.as_slice() {
        return Some((*only).clone());
    }
    all.first().map(|t| (*t).clone())
}

#[cfg(test)]
#[path = "launch_tests.rs"]
mod tests;
