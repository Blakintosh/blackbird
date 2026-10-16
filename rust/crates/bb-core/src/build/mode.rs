//! Build modes (BB-BUILD-14) and why Build can't start. Ported from `MainWindowViewModel`'s build-mode half.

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

    pub fn label(self) -> &'static str {
        match self {
            BuildMode::BuildAndRun => "Build & run",
            BuildMode::Build => "Build",
            BuildMode::BuildAndRunIgnoringErrors => "Build & run (ignore errors)",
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
            BuildMode::BuildAndRunIgnoringErrors => "Build, then run even if the build reports errors (F5)",
            BuildMode::BuildAndRun => "Build, then run the game (F5). Ctrl+B builds without running.",
        }
    }
}

/// What asked for a build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// The Build button: whatever the mode says.
    Button(BuildMode),
    /// Ctrl+B and the palette's Build: build only, whatever the mode.
    BuildOnly,
    /// The palette's Build & run.
    BuildAndRun,
    /// The palette's Build & run (ignore errors).
    BuildAndRunIgnoringErrors,
}

impl Trigger {
    /// `(run after build, ignore errors)`.
    pub fn request(self) -> (bool, bool) {
        match self {
            Trigger::Button(mode) => (mode.runs_after(), mode.ignores_errors()),
            Trigger::BuildOnly => (false, false),
            Trigger::BuildAndRun => (true, false),
            Trigger::BuildAndRunIgnoringErrors => (true, true),
        }
    }
}

/// What F5 does: in Build mode it runs the game, otherwise it presses Build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum F5 {
    Run,
    Build(Trigger),
}

pub fn f5(mode: BuildMode) -> F5 {
    if mode == BuildMode::Build { F5::Run } else { F5::Build(Trigger::Button(mode)) }
}

pub const ALREADY_RUNNING: &str = "A build is already running. Use Cancel to stop it.";
pub const NOTHING_TO_BUILD: &str = "Select a project and at least one build step.";
pub const NO_STEPS_GAME_RUNNING: &str = "No build steps selected, and the game is already running.";
pub const CANCELLING_STATUS: &str = "Cancelling the build…";
pub const BUILDING_STATUS: &str = "Building…";

/// What the build bar knows when deciding whether Build can start.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildContext {
    pub has_project: bool,
    pub is_map: bool,
    pub link_checked: bool,
    pub has_steps: bool,
    pub setup_issues: bool,
    pub scanning: bool,
    pub publishing: bool,
    pub preparing_publish: bool,
    pub build_running: bool,
    pub launch_online: bool,
    /// BlackOps3.exe (offline) or Steam (online) was found.
    pub can_launch: bool,
    /// A mod's saved run map that wasn't found (BB-RUNMAP-06): `RunMapMissingReason`.
    pub run_map_missing: Option<String>,
}

impl BuildContext {
    fn launcher_missing(&self) -> &'static str {
        if self.launch_online { "Steam.exe wasn't found." } else { "BlackOps3.exe wasn't found." }
    }

    /// Only problems the steps row itself can fix.
    pub fn steps_message(&self) -> &'static str {
        if self.has_steps || !self.has_project {
            ""
        } else if self.is_map {
            "Select Compile, Light or Link to build."
        } else if self.link_checked {
            "Select at least one zone to build."
        } else {
            "Select Link and at least one zone to build."
        }
    }

    /// `HasValidBuildRequest`.
    pub fn is_valid(&self, mode: BuildMode) -> bool {
        if !self.has_project || self.setup_issues {
            return false;
        }
        if mode.runs_after() {
            return self.can_launch && self.run_map_missing.is_none();
        }
        self.has_steps
    }

    /// `BuildValidationMessage`: what's wrong with the chosen steps or launch target.
    pub fn validation_message(&self, mode: BuildMode) -> String {
        if !self.has_project || self.setup_issues || self.is_valid(mode) {
            return String::new();
        }
        if mode.runs_after() && !self.can_launch {
            return self.launcher_missing().to_string();
        }
        if let (true, Some(reason)) = (mode.runs_after(), &self.run_map_missing) {
            return reason.clone();
        }
        self.steps_message().to_string()
    }

    /// `BuildBlockedReason`: why Build can't start, or empty.
    pub fn blocked_reason(&self, mode: BuildMode) -> String {
        if !self.has_project {
            "Choose a project first.".to_string()
        } else if self.build_running {
            String::new()
        } else if self.preparing_publish {
            "Preparing for publish…".to_string()
        } else if self.scanning {
            "Scanning projects…".to_string()
        } else if self.publishing {
            "Wait for the Workshop upload to finish.".to_string()
        } else if self.setup_issues {
            "Setup needs attention. Open Setup Doctor from the Tools menu.".to_string()
        } else {
            self.validation_message(mode)
        }
    }

    /// `CanStartBuildOnly`: Ctrl+B.
    pub fn can_build_only(&self) -> bool {
        !self.scanning && !self.build_running && !self.preparing_publish && !self.publishing && self.has_project && !self.setup_issues && self.has_steps
    }

    /// `CanStartBuildAndRun`: the palette's Build & run.
    pub fn can_build_and_run(&self) -> bool {
        self.can_build_only() && self.can_launch && self.run_map_missing.is_none()
    }

    /// The status line when Ctrl+B can't build.
    pub fn build_only_refusal(&self, mode: BuildMode) -> String {
        if self.build_running {
            return ALREADY_RUNNING.to_string();
        }
        let blocked = self.blocked_reason(mode);
        if blocked.is_empty() { self.steps_message().to_string() } else { blocked }
    }

    /// The status line when the palette's Build & run can't start.
    pub fn build_and_run_refusal(&self, mode: BuildMode) -> String {
        if self.build_running {
            return ALREADY_RUNNING.to_string();
        }
        if !self.can_launch {
            return self.launcher_missing().to_string();
        }
        let blocked = self.blocked_reason(mode);
        if blocked.is_empty() { self.steps_message().to_string() } else { blocked }
    }

    /// The Build button's tooltip.
    pub fn build_tooltip(&self, mode: BuildMode, cancelling: bool) -> String {
        if self.build_running {
            return if cancelling { "Cancelling the build" } else { "Cancel the build" }.to_string();
        }
        let blocked = self.blocked_reason(mode);
        if blocked.is_empty() { mode.tooltip().to_string() } else { blocked }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map_ctx() -> BuildContext {
        BuildContext { has_project: true, is_map: true, has_steps: true, can_launch: true, ..BuildContext::default() }
    }

    #[test]
    fn bb_build_14_modes() {
        assert_eq!(BuildMode::from_index(0), BuildMode::BuildAndRun);
        assert_eq!(BuildMode::from_index(1), BuildMode::Build);
        assert_eq!(BuildMode::from_index(2), BuildMode::BuildAndRunIgnoringErrors);
        assert_eq!(BuildMode::from_index(9), BuildMode::BuildAndRun);
        assert_eq!(BuildMode::default().index(), 1);
        assert_eq!(BuildMode::BuildAndRunIgnoringErrors.label(), "Build & run (ignore errors)");
        assert_eq!(Trigger::Button(BuildMode::BuildAndRun).request(), (true, false));
        assert_eq!(Trigger::Button(BuildMode::BuildAndRunIgnoringErrors).request(), (true, true));
        assert_eq!(Trigger::Button(BuildMode::Build).request(), (false, false));
        assert_eq!(Trigger::BuildOnly.request(), (false, false));
        assert_eq!(f5(BuildMode::Build), F5::Run);
        assert_eq!(f5(BuildMode::BuildAndRun), F5::Build(Trigger::Button(BuildMode::BuildAndRun)));
    }

    #[test]
    fn bb_build_14_build_and_run_with_no_steps_is_valid_build_alone_is_not() {
        let ctx = BuildContext { has_steps: false, ..map_ctx() };
        assert!(ctx.is_valid(BuildMode::BuildAndRun));
        assert!(!ctx.is_valid(BuildMode::Build));
        assert_eq!(ctx.blocked_reason(BuildMode::Build), "Select Compile, Light or Link to build.");
        let m = BuildContext { is_map: false, ..ctx.clone() };
        assert_eq!(m.validation_message(BuildMode::Build), "Select Link and at least one zone to build.");
        let m = BuildContext { link_checked: true, ..m };
        assert_eq!(m.validation_message(BuildMode::Build), "Select at least one zone to build.");
        let offline = BuildContext { can_launch: false, ..map_ctx() };
        assert_eq!(offline.validation_message(BuildMode::BuildAndRun), "BlackOps3.exe wasn't found.");
        assert_eq!(BuildContext { launch_online: true, ..offline.clone() }.build_and_run_refusal(BuildMode::Build), "Steam.exe wasn't found.");
        let missing = BuildContext { run_map_missing: Some("zm_gone wasn't found. Pick another map to run.".into()), ..map_ctx() };
        assert_eq!(missing.validation_message(BuildMode::BuildAndRun), "zm_gone wasn't found. Pick another map to run.");
        assert!(!missing.can_build_and_run());
        assert!(missing.can_build_only());
        assert_eq!(BuildContext::default().blocked_reason(BuildMode::Build), "Choose a project first.");
        assert_eq!(BuildContext { setup_issues: true, ..map_ctx() }.blocked_reason(BuildMode::Build), "Setup needs attention. Open Setup Doctor from the Tools menu.");
        assert_eq!(BuildContext { scanning: true, ..map_ctx() }.blocked_reason(BuildMode::Build), "Scanning projects…");
        assert_eq!(BuildContext { preparing_publish: true, ..map_ctx() }.blocked_reason(BuildMode::Build), "Preparing for publish…");
        assert_eq!(BuildContext { publishing: true, ..map_ctx() }.blocked_reason(BuildMode::Build), "Wait for the Workshop upload to finish.");
        assert_eq!(map_ctx().build_tooltip(BuildMode::BuildAndRun, false), "Build, then run the game (F5). Ctrl+B builds without running.");
        assert_eq!(BuildContext { build_running: true, ..map_ctx() }.build_tooltip(BuildMode::Build, true), "Cancelling the build");
        assert_eq!(BuildContext { build_running: true, ..map_ctx() }.build_only_refusal(BuildMode::Build), ALREADY_RUNNING);
    }
}
