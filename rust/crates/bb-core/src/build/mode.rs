//! Build modes (BB-BUILD-14), what F5 does, and why Build can't start.

/// What the main Build button does. Saved as `BuildModeIndex`: 0 = Build & run, 1 = Build, 2 = Build & run
/// ignoring errors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BuildMode {
    BuildAndRun,
    #[default]
    Build,
    BuildAndRunIgnoringErrors,
}

impl BuildMode {
    pub const ALL: [BuildMode; 3] = [BuildMode::Build, BuildMode::BuildAndRun, BuildMode::BuildAndRunIgnoringErrors];

    /// Any index but 1 and 2 is Build & run (`SetBuildMode` parses with a fallback of 0).
    pub fn from_index(index: i32) -> Self {
        match index {
            1 => BuildMode::Build,
            2 => BuildMode::BuildAndRunIgnoringErrors,
            _ => BuildMode::BuildAndRun,
        }
    }

    pub fn index(self) -> i32 {
        match self {
            BuildMode::BuildAndRun => 0,
            BuildMode::Build => 1,
            BuildMode::BuildAndRunIgnoringErrors => 2,
        }
    }

    /// The choice under "After build".
    pub fn after_build(self) -> &'static str {
        match self {
            BuildMode::Build => "Stop",
            BuildMode::BuildAndRun => "Run the game",
            BuildMode::BuildAndRunIgnoringErrors => "Run the game, even with errors",
        }
    }

    pub fn runs_after(self) -> bool {
        self != BuildMode::Build
    }

    pub fn ignores_errors(self) -> bool {
        self == BuildMode::BuildAndRunIgnoringErrors
    }

    /// The Build button's tooltip when it can start.
    pub fn tooltip(self) -> &'static str {
        match self {
            BuildMode::Build => "Build (Ctrl+B)",
            BuildMode::BuildAndRunIgnoringErrors => {
                "Build, then run even if the build reports errors (F5). Ctrl+B builds without running."
            }
            BuildMode::BuildAndRun => "Build, then run the game (F5). Ctrl+B builds without running.",
        }
    }
}

/// What F5 does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum F5 {
    Run,
    /// Build, then run.
    Build(BuildMode),
}

/// A mod's Link is asked for and has nothing to link.
pub const NO_ZONE: &str = "Tick a zone in the project list to link.";
pub const ALREADY_RUNNING: &str = "A build is already running. Use Cancel to stop it.";
pub const NOTHING_TO_BUILD: &str = "Select a project and at least one build step.";
pub const NO_STEPS_GAME_RUNNING: &str = "No build steps selected, and the game is already running.";
pub const CANCELLING_STATUS: &str = "Cancelling the build…";
pub const BUILDING_STATUS: &str = "Building…";

/// What the steps column knows when deciding whether Build can start.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildContext {
    pub has_project: bool,
    pub is_map: bool,
    /// Link is ticked. A mod with Link ticked and no zones has no steps, and that is a mistake rather than a choice.
    pub link_checked: bool,
    /// Something selected would build.
    pub has_steps: bool,
    pub build_running: bool,
    /// Why nothing may start now: a build being planned, an upload, an install.
    pub busy: Option<String>,
    pub launch_online: bool,
    /// BlackOps3.exe (offline) or Steam (online) was found.
    pub can_launch: bool,
    /// A mod's saved run map that wasn't found (BB-RUNMAP-06): `RunMapMissingReason`.
    pub run_map_missing: Option<String>,
    /// Why the selection's modules can't be linked, when it links.
    pub modules_blocked: Option<String>,
    /// Several projects are selected.
    pub is_batch: bool,
    /// The mod the run target loads, when its Link is ticked with no zone: running would load its last build.
    pub target_without_zones: Option<String>,
    pub game_running: bool,
}

impl BuildContext {
    /// What to tick so there is something to build, or "".
    fn steps_message(&self) -> &'static str {
        if self.has_steps {
            ""
        } else if self.is_batch && !self.link_checked {
            "Tick a step in one of these projects to build."
        } else if self.is_map {
            "Tick Compile, Light or Link to build."
        } else if self.link_checked {
            NO_ZONE
        } else {
            "Tick Link to build this mod."
        }
    }

    /// What a build in `mode` is when it starts now: it never queues a second game. The button says this, so closing
    /// the game before the build ends doesn't start another.
    pub fn effective(&self, mode: BuildMode) -> BuildMode {
        if self.game_running { BuildMode::Build } else { mode }
    }

    /// The Build button's face for one project, or for the `runnable` of several that have something to build. The
    /// count is what will build, never what is ticked.
    pub fn build_label(&self, mode: BuildMode, runnable: usize) -> String {
        let what = if self.is_batch && runnable > 0 { format!("Build {runnable}") } else { "Build".to_string() };
        match mode {
            BuildMode::Build => what,
            _ if self.game_running => format!("{what} only"),
            _ => format!("{what} & run"),
        }
    }

    /// The Build button's tooltip when it can start.
    pub fn build_tooltip(&self, mode: BuildMode) -> &'static str {
        if mode.runs_after() && self.game_running {
            "Build (F5). The game is running, so it isn't started again."
        } else {
            mode.tooltip()
        }
    }

    /// What to know before building in `mode`, said beside the button.
    pub fn note(&self, mode: BuildMode) -> &'static str {
        if mode.runs_after() && self.game_running {
            "The game is running. Close it to run after the build."
        } else if mode.ignores_errors() {
            "Runs the game even if the build reports errors."
        } else {
            ""
        }
    }

    /// Why Build can't start, or empty. A build with nothing ticked never starts, whatever happens after it: Run is
    /// its own button.
    pub fn blocked_reason(&self, mode: BuildMode) -> String {
        if !self.has_project {
            return "Choose a project first.".into();
        }
        if self.build_running {
            return String::new();
        }
        if let Some(busy) = &self.busy {
            return busy.clone();
        }
        if !self.has_steps {
            return self.steps_message().into();
        }
        if let Some(reason) = &self.modules_blocked {
            return reason.clone();
        }
        if self.effective(mode).runs_after() {
            if !self.can_launch {
                return crate::launch::missing_exe(self.launch_online).into();
            }
            if let Some(reason) = &self.run_map_missing {
                return reason.clone();
            }
            if let Some(name) = &self.target_without_zones {
                return format!("{name} has no zone ticked to link. Tick one, or choose another run target.");
            }
        }
        String::new()
    }

    /// F5: Build & run while that mode is chosen, else Run. With no step ticked it runs too, as the stock launcher
    /// does with only Run ticked; but not when Link is ticked and has no zone, which would start stale files.
    pub fn f5(&self, mode: BuildMode) -> F5 {
        let nothing_asked = !self.has_steps && !self.link_checked;
        if mode == BuildMode::Build || nothing_asked { F5::Run } else { F5::Build(mode) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map_ctx() -> BuildContext {
        BuildContext { has_project: true, is_map: true, has_steps: true, can_launch: true, ..BuildContext::default() }
    }

    #[test]
    fn bb_build_14_saved_indices() {
        let saved = [(0, BuildMode::BuildAndRun), (1, BuildMode::Build), (2, BuildMode::BuildAndRunIgnoringErrors)];
        for (index, mode) in saved {
            assert_eq!((BuildMode::from_index(index), mode.index()), (mode, index));
        }
        assert_eq!(BuildMode::from_index(9), BuildMode::BuildAndRun);
    }

    #[test]
    fn bb_build_14_nothing_ticked_never_builds_and_f5_runs() {
        let none = BuildContext { has_steps: false, ..map_ctx() };
        for mode in BuildMode::ALL {
            assert_eq!(none.blocked_reason(mode), "Tick Compile, Light or Link to build.");
            assert_eq!(none.f5(mode), F5::Run);
        }
        assert_eq!(map_ctx().f5(BuildMode::Build), F5::Run);
        assert_eq!(map_ctx().f5(BuildMode::BuildAndRun), F5::Build(BuildMode::BuildAndRun));
    }

    #[test]
    fn bb_build_14_link_without_a_zone_never_starts_the_game() {
        let m = BuildContext { is_map: false, has_steps: false, link_checked: true, ..map_ctx() };
        assert_eq!(m.blocked_reason(BuildMode::BuildAndRun), "Tick a zone in the project list to link.");
        assert_eq!(m.f5(BuildMode::BuildAndRun), F5::Build(BuildMode::BuildAndRun));
    }

    #[test]
    fn bb_batch_03_a_run_target_without_a_zone_blocks_the_run_not_the_build() {
        let batch = BuildContext { is_batch: true, target_without_zones: Some("m".into()), ..map_ctx() };
        assert_eq!(
            batch.blocked_reason(BuildMode::BuildAndRun),
            "m has no zone ticked to link. Tick one, or choose another run target."
        );
        assert_eq!(batch.blocked_reason(BuildMode::Build), "", "the map still builds");
        // Nothing in the batch would build: F5 runs only when no link was asked for.
        let empty = BuildContext { has_steps: false, link_checked: true, ..batch };
        assert_eq!(empty.f5(BuildMode::BuildAndRun), F5::Build(BuildMode::BuildAndRun));
        let unticked = BuildContext { link_checked: false, ..empty };
        assert_eq!(unticked.f5(BuildMode::BuildAndRun), F5::Run);
        assert_eq!(unticked.blocked_reason(BuildMode::Build), "Tick a step in one of these projects to build.");
    }

    #[test]
    fn bb_build_14_the_button_says_what_it_will_do() {
        use BuildMode::*;
        let batch = BuildContext { is_batch: true, ..map_ctx() };
        assert_eq!(
            (map_ctx().build_label(BuildAndRun, 1), batch.build_label(Build, 3)),
            ("Build & run".into(), "Build 3".into())
        );
        let running = BuildContext { game_running: true, ..batch };
        assert_eq!(running.build_label(BuildAndRun, 1), "Build 1 only", "a second game isn't started");
        assert_eq!(running.effective(BuildAndRunIgnoringErrors), Build, "and none is queued for when this one closes");
        assert_eq!(
            (running.note(Build), running.note(BuildAndRun)),
            ("", "The game is running. Close it to run after the build.")
        );
    }

    #[test]
    fn bb_build_14_reasons_in_order() {
        use BuildMode::*;
        assert_eq!(BuildContext::default().blocked_reason(Build), "Choose a project first.");
        let busy = BuildContext { busy: Some("Checking what to build…".into()), ..map_ctx() };
        assert_eq!(busy.blocked_reason(Build), "Checking what to build…");
        assert_eq!(BuildContext { build_running: true, ..busy }.blocked_reason(Build), "", "Cancel is offered instead");
        let gone = BuildContext { can_launch: false, launch_online: true, ..map_ctx() };
        assert_eq!(gone.blocked_reason(BuildAndRun), "Steam.exe wasn't found.");
        assert_eq!(gone.blocked_reason(Build), "");
        let map = BuildContext { run_map_missing: Some("zm_gone wasn't found.".into()), ..map_ctx() };
        assert_eq!(map.blocked_reason(BuildAndRun), "zm_gone wasn't found.");
        assert_eq!(map.blocked_reason(Build), "");
        let running = BuildContext { game_running: true, ..map };
        assert_eq!(running.blocked_reason(BuildAndRun), "", "nothing will be run, so its map doesn't matter");
    }
}
