//! The setup checks behind the Setup Doctor (C# `ValidateSetup`).

use std::path::{Path, PathBuf};

use crate::probe::{Probe, normalize_path};

/// One of the twelve setup checks, in the order they are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupCheckKind {
    /// The game folder exists.
    GameFolder,
    /// `BlackOps3.exe`.
    GameExe,
    /// `usermaps` (optional).
    UsermapsFolder,
    /// `mods` (optional).
    ModsFolder,
    /// The Mod Tools folder exists.
    ToolsFolder,
    /// `bin\AssetEditor_modtools.exe`.
    AssetEditor,
    /// `bin\radiant_modtools.exe`.
    Radiant,
    /// `bin\cod2map64.exe`.
    Compiler,
    /// `bin\linker_modtools.exe`.
    Linker,
    /// `gdtdb\gdtdb.exe`.
    GdtDatabaseUpdater,
    /// `rex\templates`.
    MapTemplates,
}

/// Which folder a check is relative to, what it looks for, and whether it is a file.
struct CheckSpec {
    kind: SetupCheckKind,
    under_tools: bool,
    relative: &'static [&'static str],
    is_file: bool,
    required: bool,
}

const CHECKS: [CheckSpec; 11] = [
    spec(SetupCheckKind::GameFolder, false, &[], false, true),
    spec(SetupCheckKind::GameExe, false, &["BlackOps3.exe"], true, true),
    spec(SetupCheckKind::UsermapsFolder, false, &["usermaps"], false, false),
    spec(SetupCheckKind::ModsFolder, false, &["mods"], false, false),
    spec(SetupCheckKind::ToolsFolder, true, &[], false, true),
    spec(SetupCheckKind::AssetEditor, true, &["bin", "AssetEditor_modtools.exe"], true, true),
    spec(SetupCheckKind::Radiant, true, &["bin", "radiant_modtools.exe"], true, true),
    spec(SetupCheckKind::Compiler, true, &["bin", "cod2map64.exe"], true, true),
    spec(SetupCheckKind::Linker, true, &["bin", "linker_modtools.exe"], true, true),
    spec(SetupCheckKind::GdtDatabaseUpdater, true, &["gdtdb", "gdtdb.exe"], true, true),
    spec(SetupCheckKind::MapTemplates, true, &["rex", "templates"], false, true),
];

const fn spec(
    kind: SetupCheckKind,
    under_tools: bool,
    relative: &'static [&'static str],
    is_file: bool,
    required: bool,
) -> CheckSpec {
    CheckSpec { kind, under_tools, relative, is_file, required }
}

impl SetupCheckKind {
    /// The name the Setup Doctor shows.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::GameFolder => "Game folder",
            Self::GameExe => "BlackOps3.exe",
            Self::UsermapsFolder => "usermaps folder",
            Self::ModsFolder => "mods folder",
            Self::ToolsFolder => "Tools folder",
            Self::AssetEditor => "Asset Editor",
            Self::Radiant => "Radiant",
            Self::Compiler => "Compiler",
            Self::Linker => "Linker",
            Self::GdtDatabaseUpdater => "GDT database updater",
            Self::MapTemplates => "Map templates",
        }
    }
}

impl SetupCheckKind {
    /// Part of Treyarch's Mod Tools, not the game or a folder that's there without them.
    #[must_use]
    pub fn is_mod_tool(self) -> bool {
        matches!(
            self,
            Self::AssetEditor
                | Self::Radiant
                | Self::Compiler
                | Self::Linker
                | Self::GdtDatabaseUpdater
                | Self::MapTemplates
        )
    }
}

/// One check's outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupCheck {
    /// Which check.
    pub kind: SetupCheckKind,
    /// The path checked, or `None` when its folder isn't configured ("No path configured").
    pub path: Option<PathBuf>,
    /// Whether the folder or file exists.
    pub passed: bool,
    /// Whether a failure makes the setup unhealthy.
    pub required: bool,
}

impl SetupCheck {
    /// The detail line: the path, or "No path configured".
    #[must_use]
    pub fn detail(&self) -> String {
        self.path.as_ref().map_or_else(|| "No path configured".to_owned(), |p| p.to_string_lossy().into_owned())
    }
}

/// All twelve checks for one pair of folders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupValidation {
    /// The normalised game folder (`""` when blank).
    pub game_path: String,
    /// The normalised Mod Tools folder (`""` when blank).
    pub tools_path: String,
    /// The checks, in display order.
    pub checks: Vec<SetupCheck>,
}

impl SetupValidation {
    /// Every required check passed.
    #[must_use]
    pub fn is_healthy(&self) -> bool {
        self.required_failures() == 0
    }

    /// How many required checks failed.
    #[must_use]
    pub fn required_failures(&self) -> usize {
        self.checks.iter().filter(|c| c.required && !c.passed).count()
    }
}

/// Runs the twelve setup checks on a game and a Mod Tools folder.
///
/// A blank folder fails its own check and every check under it with "No path configured". (The
/// C# probed paths relative to the working directory in that case.)
#[must_use]
pub fn validate_setup(game_path: &str, tools_path: &str, probe: &dyn Probe) -> SetupValidation {
    let game = normalize_path(game_path, probe);
    let tools = normalize_path(tools_path, probe);
    let checks = CHECKS
        .iter()
        .map(|spec| {
            let base = if spec.under_tools { &tools } else { &game };
            let path =
                (!base.is_empty()).then(|| spec.relative.iter().fold(PathBuf::from(base), |p, part| p.join(part)));
            let passed =
                path.as_deref().is_some_and(|p: &Path| if spec.is_file { probe.is_file(p) } else { probe.is_dir(p) });
            SetupCheck { kind: spec.kind, path, passed, required: spec.required }
        })
        .collect();
    SetupValidation { game_path: game, tools_path: tools, checks }
}
