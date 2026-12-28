//! The command catalogue: one entry per user action, read by the palette, menus and shortcuts (BB-PAL-01/02,
//! BB-KEY-01). Labels, details, keywords and priorities are the C# palette's, word for word.

/// Every built-in action. Dynamic entries (pinned tools, themes, build presets) are added by the palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Command {
    NewMap,
    SetupDoctor,
    Components,
    Modules,
    Packages,
    AssetEditor,
    Radiant,
    Apex,
    Export2Rust,
    GscodeLibrary,
    AddTool,
    OpenLogs,
    OpenGameRoot,
    OpenToolsRoot,
    CheckUpdates,
    CloseGame,
    CopyLog,
    CopyLogErrors,
    CopyLogWarnings,
    ExportLog,
    ClearLog,
    Build,
    BuildRunOnce,
    BuildRunIgnoreErrorsOnce,
    Run,
    RunInMap,
    FindInLog,
    Publish,
    DuplicateProject,
    AnalyzeProject,
    RenameProject,
    DeleteProject,
    SelectAllBuildSteps,
    SaveBuildPreset,
    SetBuildModeBuild,
    SetBuildModeBuildRun,
    SetBuildModeIgnoreErrors,
    SetLaunchDev,
    SetLaunchShip,
    SetLaunchOffline,
    SetLaunchOnline,
    LaunchSettings,
    ProjectDetails,
    CopyProjectName,
    CopyProjectFolder,
    ToggleFavorite,
    OpenFolder,
    OpenZone,
    OpenZoneSourceFolder,
    OpenMapSource,
    OpenMapSourceFolder,
    OpenSzc,
    OpenWorkshopContentFolder,
    OpenWorkshopJson,
    OpenWorkshopPage,
    CopyWorkshopUrl,
    CopyRunLine,
    CopyBuildCommands,
    OpenScripts,
    OpenLui,
    CleanXpaks,
    ProjectPicker,
    Palette,
}

/// Static facts about a command.
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    /// The C# palette key, kept for recents in settings.json.
    pub id: &'static str,
    pub label: &'static str,
    pub detail: &'static str,
    pub keywords: &'static str,
    /// Browse order when nothing is typed (lower first); recents come before everything.
    pub priority: u16,
    pub shortcut: &'static str,
    /// Shown in the palette (the picker and palette themselves aren't).
    pub in_palette: bool,
}

macro_rules! spec {
    ($id:literal, $label:literal, $detail:literal, $keywords:literal, $priority:literal) => {
        Spec {
            id: $id,
            label: $label,
            detail: $detail,
            keywords: $keywords,
            priority: $priority,
            shortcut: "",
            in_palette: true,
        }
    };
    ($id:literal, $label:literal, $detail:literal, $keywords:literal, $priority:literal, $shortcut:literal) => {
        Spec {
            id: $id,
            label: $label,
            detail: $detail,
            keywords: $keywords,
            priority: $priority,
            shortcut: $shortcut,
            in_palette: true,
        }
    };
}

impl Command {
    pub const ALL: [Command; 63] = [
        Command::NewMap,
        Command::SetupDoctor,
        Command::Components,
        Command::Modules,
        Command::Packages,
        Command::AssetEditor,
        Command::Radiant,
        Command::Apex,
        Command::Export2Rust,
        Command::GscodeLibrary,
        Command::AddTool,
        Command::OpenLogs,
        Command::OpenGameRoot,
        Command::OpenToolsRoot,
        Command::CheckUpdates,
        Command::CloseGame,
        Command::CopyLog,
        Command::CopyLogErrors,
        Command::CopyLogWarnings,
        Command::ExportLog,
        Command::ClearLog,
        Command::Build,
        Command::BuildRunOnce,
        Command::BuildRunIgnoreErrorsOnce,
        Command::Run,
        Command::RunInMap,
        Command::FindInLog,
        Command::Publish,
        Command::DuplicateProject,
        Command::AnalyzeProject,
        Command::RenameProject,
        Command::DeleteProject,
        Command::SelectAllBuildSteps,
        Command::SaveBuildPreset,
        Command::SetBuildModeBuild,
        Command::SetBuildModeBuildRun,
        Command::SetBuildModeIgnoreErrors,
        Command::SetLaunchDev,
        Command::SetLaunchShip,
        Command::SetLaunchOffline,
        Command::SetLaunchOnline,
        Command::LaunchSettings,
        Command::ProjectDetails,
        Command::CopyProjectName,
        Command::CopyProjectFolder,
        Command::ToggleFavorite,
        Command::OpenFolder,
        Command::OpenZone,
        Command::OpenZoneSourceFolder,
        Command::OpenMapSource,
        Command::OpenMapSourceFolder,
        Command::OpenSzc,
        Command::OpenWorkshopContentFolder,
        Command::OpenWorkshopJson,
        Command::OpenWorkshopPage,
        Command::CopyWorkshopUrl,
        Command::CopyRunLine,
        Command::CopyBuildCommands,
        Command::OpenScripts,
        Command::OpenLui,
        Command::CleanXpaks,
        Command::ProjectPicker,
        Command::Palette,
    ];

    // One table: splitting it would hide a command from the others it must not clash with.
    #[allow(clippy::too_many_lines)]
    pub fn spec(self) -> Spec {
        use Command::*;
        match self {
            NewMap => spec!(
                "new-map",
                "New map or mod…",
                "Create a map from a template, or a mod with the zones you pick",
                "new create map mod template zone add",
                10,
                "Ctrl+N"
            ),
            SetupDoctor => spec!(
                "setup-doctor",
                "Setup Doctor…",
                "Check the game and Mod Tools folders",
                "setup doctor paths tools health fix diagnose",
                20
            ),
            Components => spec!(
                "components",
                "Components…",
                "The Mod Tools apps installed for this game, and what they unlock",
                "components apex dragon stock library ultrasound radiant plugins mtplugins Dragon linker carry installed",
                21
            ),
            Modules => spec!(
                "modules",
                "Modules…",
                "Install, update and remove the modules Dragon can add to a map or mod",
                "modules runtime dll weapon tech livewire engine fixes render improvements hot reload install remove zip",
                22
            ),
            Packages => spec!(
                "packages",
                "Packages…",
                "Install asset packages, and remove installed ones",
                "packages zip harvest install asset pack harvester remove uninstall",
                22
            ),
            AssetEditor => spec!(
                "asset-editor",
                "Asset Editor",
                "Open AssetEditor_modtools.exe",
                "ape asset editor tools gdt gdtdb",
                30,
                "Ctrl+Shift+A"
            ),
            Radiant => spec!(
                "radiant",
                "Radiant",
                "Open the Radiant level editor",
                "radiant level editor tools map edit",
                31,
                "Ctrl+Shift+R"
            ),
            Apex => spec!("apex", "Apex", "Open the Apex asset editor", "apex asset property editor ape gdt tools", 31),
            Export2Rust => spec!(
                "export2rust",
                "Export2Rust…",
                "Open the batch converter",
                "export rust converter batch convert",
                32
            ),
            GscodeLibrary => spec!(
                "gscode-library",
                "GSCode Library",
                "Open the BO3 scripting reference",
                "gscode script reference library gsc csc docs api",
                33
            ),
            AddTool => spec!(
                "add-tool",
                "Pin a tool…",
                "Pin a program to the title bar",
                "add custom tool shortcut executable exe toolbar pin external",
                35
            ),
            OpenLogs => spec!(
                "open-logs",
                "Open logs folder",
                "Open the folder Blackbird saves build logs in",
                "logs build output folder explorer",
                36
            ),
            OpenGameRoot => spec!(
                "open-game-root",
                "Open game folder",
                "Open the Black Ops III install folder",
                "root game folder blackops3 explorer",
                37
            ),
            OpenToolsRoot => spec!(
                "open-tools-root",
                "Open Mod Tools folder",
                "Open the BO3 Mod Tools folder",
                "root tools modtools folder explorer",
                38
            ),
            CheckUpdates => spec!(
                "check-updates",
                "Check for updates",
                "Look for a newer Blackbird release on GitHub",
                "update updates github release version latest",
                40
            ),
            CloseGame => spec!(
                "close-game",
                "Close Black Ops III",
                "Close the running game",
                "close stop kill quit game blackops3 running",
                41
            ),
            CopyLog => {
                spec!("copy-log", "Copy log", "Copy the whole build log", "copy build log output console clipboard", 47)
            }
            CopyLogErrors => spec!(
                "copy-log-errors",
                "Copy errors",
                "Copy the build log's error lines",
                "copy errors log output console clipboard",
                48
            ),
            CopyLogWarnings => spec!(
                "copy-log-warnings",
                "Copy warnings",
                "Copy the build log's warning lines",
                "copy warnings log output console clipboard",
                49
            ),
            ExportLog => spec!(
                "export-log",
                "Export log…",
                "Save the build log to a file",
                "export save build log output file",
                50
            ),
            ClearLog => spec!(
                "clear-log",
                "Clear log…",
                "Delete the saved log and last build result",
                "clear delete build log output reset",
                51
            ),
            Build => spec!(
                "build",
                "Build only",
                "Build without running the game",
                "compile light link build make only",
                40,
                "Ctrl+B"
            ),
            BuildRunOnce => {
                spec!("build-run-once", "Build & run", "Build, then run the game", "build run launch play", 42)
            }
            BuildRunIgnoreErrorsOnce => spec!(
                "build-run-ignore-errors-once",
                "Build & run (ignore errors)",
                "Build, then run even if the build reports errors",
                "build run ignore errors launch",
                43
            ),
            Run => spec!("run", "Run", "Run the game without building", "run game launch play", 44),
            RunInMap => spec!(
                "run-in-map",
                "Run in map…",
                "Pick the map this mod runs into",
                "run map pick mod devmap level",
                44
            ),
            FindInLog => spec!(
                "find-in-log",
                "Find in log",
                "Search the build log",
                "find search filter log output",
                46,
                "Ctrl+F"
            ),
            Publish => spec!(
                "publish",
                "Publish to Workshop…",
                "Workshop versions, checks and upload",
                "publish workshop steam upload ws version prepare",
                45,
                "Ctrl+Shift+U"
            ),
            DuplicateProject => spec!(
                "duplicate-project",
                "Duplicate project…",
                "Copy this map or mod under a new name",
                "duplicate copy clone project map mod",
                46
            ),
            AnalyzeProject => spec!(
                "analyze-project",
                "Analyze project…",
                "Check zone references and script #using paths",
                "analyze diagnose inspect zone script using references",
                47
            ),
            RenameProject => spec!(
                "rename-project",
                "Rename project folder…",
                "Rename the project on disk and update its references",
                "rename project folder files references",
                49
            ),
            DeleteProject => spec!(
                "delete-project",
                "Delete project",
                "Move the project to the Recycle Bin",
                "delete remove trash recycle project",
                69
            ),
            SelectAllBuildSteps => spec!(
                "select-all-build-steps",
                "All build steps",
                "Tick every build step or mod zone",
                "select all build steps compile light link zones preset",
                47
            ),
            SaveBuildPreset => spec!(
                "save-build-preset",
                "Save steps as build preset…",
                "Save the ticked steps as a build preset",
                "build preset save steps",
                52
            ),
            SetBuildModeBuild => spec!(
                "set-build-mode-build",
                "Build button: Build",
                "The Build button builds only",
                "build mode only compile link no run",
                49
            ),
            SetBuildModeBuildRun => spec!(
                "set-build-mode-build-run",
                "Build button: Build & run",
                "The Build button builds, then runs the game",
                "build mode run after launch",
                48
            ),
            SetBuildModeIgnoreErrors => spec!(
                "set-build-mode-ignore-errors",
                "Build button: Build & run (ignore errors)",
                "The Build button runs the game even if the build reports errors",
                "build mode ignore errors run after failed",
                50
            ),
            SetLaunchDev => spec!(
                "set-launch-dev",
                "Launch config: Dev",
                "Developer dvars on",
                "launch config dev developer dvars",
                51
            ),
            SetLaunchShip => spec!(
                "set-launch-ship",
                "Launch config: Ship",
                "Developer dvars off, all languages",
                "launch config ship release dvars",
                51
            ),
            SetLaunchOffline => spec!(
                "set-launch-offline",
                "Launch offline",
                "Start BlackOps3.exe directly for local iteration",
                "launch mode offline direct blackops3 exe",
                51
            ),
            SetLaunchOnline => spec!(
                "set-launch-online",
                "Launch online",
                "Start through Steam so online services work",
                "launch mode online steam handoff applaunch",
                52
            ),
            LaunchSettings => spec!(
                "launch-settings",
                "Edit launch config…",
                "Run options and dvars for the launch config",
                "launch settings config dvars run options language dev ship preferences",
                51
            ),
            ProjectDetails => spec!(
                "project-details",
                "Project info…",
                "Display name, category, notes and folder",
                "details info metadata notes category display name rename",
                47
            ),
            CopyProjectName => spec!(
                "copy-project-name",
                "Copy project name",
                "Copy the internal folder and build name",
                "copy project name internal folder build clipboard",
                48
            ),
            CopyProjectFolder => spec!(
                "copy-project-folder",
                "Copy folder path",
                "Copy the project's folder path",
                "copy project folder path explorer clipboard",
                49
            ),
            ToggleFavorite => spec!(
                "toggle-favorite",
                "Add to favorites",
                "Favorites sort first and have their own filter",
                "favorite star pin project toggle favorites",
                50
            ),
            OpenFolder => spec!(
                "open-folder",
                "Open project folder",
                "Open the project in File Explorer",
                "folder explorer files",
                53
            ),
            OpenZone => {
                spec!("open-zone", "Open zone file", "Open the project's zone file", "zone source edit file", 54)
            }
            OpenZoneSourceFolder => spec!(
                "open-zone-source-folder",
                "Open zone source folder",
                "Open the project's zone_source folder",
                "zone_source source folder explorer files",
                55
            ),
            OpenMapSource => spec!(
                "open-map-source",
                "Open map source file",
                "Open the map's .map file",
                "map source radiant file edit",
                56
            ),
            OpenMapSourceFolder => spec!(
                "open-map-source-folder",
                "Open map source folder",
                "Open the map's map_source folder",
                "map source folder radiant explorer files",
                57
            ),
            OpenSzc => spec!(
                "open-szc",
                "Open sound zone config (SZC)",
                "Open the map's .szc file",
                "sound zone config szc audio file edit",
                58
            ),
            OpenWorkshopContentFolder => spec!(
                "open-workshop-content-folder",
                "Open Workshop content folder",
                "Open the project's zone folder that gets uploaded",
                "workshop content zone folder publish explorer",
                59
            ),
            OpenWorkshopJson => spec!(
                "open-workshop-json",
                "Open workshop.json",
                "Open the project's Workshop metadata file",
                "workshop metadata json publish steam file edit",
                61
            ),
            OpenWorkshopPage => spec!(
                "open-workshop-page",
                "Open Workshop page",
                "Open the project's Steam Workshop page",
                "workshop steam page browser published file id",
                62
            ),
            CopyWorkshopUrl => spec!(
                "copy-workshop-url",
                "Copy Workshop URL",
                "Copy the project's Steam Workshop link",
                "copy workshop steam url link clipboard published file id",
                63
            ),
            CopyRunLine => spec!(
                "copy-run-command",
                "Copy run command",
                "Copy the exact Black Ops III launch command",
                "copy run command launch args blackops3 troubleshoot",
                64
            ),
            CopyBuildCommands => spec!(
                "copy-build-commands",
                "Copy build commands",
                "Copy the planned build, link and run commands",
                "copy build commands compile light link run troubleshoot clipboard",
                65
            ),
            OpenScripts => spec!(
                "open-scripts",
                "Open scripts in VS Code",
                "Open the scripts folder",
                "scripts gsc csc vscode code",
                66
            ),
            OpenLui => spec!("open-lui", "Open LUI in VS Code", "Open the ui folder", "lui ui menu vscode code", 67),
            CleanXpaks => spec!(
                "clean-xpaks",
                "Clean XPaks",
                "Move generated .xpak files to the Recycle Bin",
                "clean xpaks delete recycle",
                68
            ),
            ProjectPicker => Spec {
                in_palette: false,
                ..spec!("project-picker", "Find project", "Focus the project filter", "", 0, "Ctrl+P")
            },
            Palette => Spec {
                in_palette: false,
                ..spec!("palette", "Command palette…", "Run a command or switch project", "", 0, "Ctrl+K")
            },
        }
    }

    #[cfg(test)]
    pub fn from_id(id: &str) -> Option<Command> {
        Command::ALL.into_iter().find(|c| c.spec().id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_pal_01_ids_are_unique_and_round_trip() {
        let mut ids: Vec<&str> = Command::ALL.iter().map(|c| c.spec().id).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        assert_eq!(before, ids.len(), "duplicate command ids");
        for c in Command::ALL {
            assert_eq!(Command::from_id(c.spec().id), Some(c));
        }
    }

    #[test]
    fn bb_key_01_shortcuts_dont_clash() {
        let mut keys: Vec<&str> = Command::ALL.iter().map(|c| c.spec().shortcut).filter(|s| !s.is_empty()).collect();
        let before = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(before, keys.len(), "two commands share a shortcut");
    }
}
