//! Running commands from any entry point (palette, menus, buttons, shortcuts) and deciding which can run now.

use bo3::project::ProjectKind;
use titanium::prelude::*;

use bb_core::build::mode::Trigger;

use crate::commands::Command;
use crate::project_ops::ProjectOps;
use crate::log_actions::LogExport;
use crate::projects::InstallState;
use crate::workbench::{BuildMode, Workbench};

impl Workbench {
    /// Whether a command can run right now (the palette lists only these, BB-PAL-02).
    pub fn can_run(&self, command: Command, cx: &App) -> bool {
        let projects = self.projects.read(cx);
        let active = projects.active();
        let has_project = active.is_some();
        let is_map = active.is_some_and(|p| p.kind == ProjectKind::Map);
        let is_mod = active.is_some_and(|p| p.kind == ProjectKind::Mod);
        let has_log = !self.log.read(cx).store.is_empty();
        let ready = matches!(projects.install, InstallState::Ready { .. });
        // The files can't change while a build uses them (C# `CanModifyProject`).
        let can_modify = has_project && projects.locked.is_none();
        use Command::*;
        match command {
            RenameProject | DuplicateProject | DeleteProject | CleanXpaks => can_modify,
            ProjectPicker | Palette => false,
            CopyLog | CopyLogErrors | CopyLogWarnings => has_log,
            ExportLog | ClearLog => has_project,
            OpenMapSource | OpenMapSourceFolder | OpenSzc => is_map,
            RunInMap => is_mod,
            CloseGame => self.session.read(cx).game.is_running(),
            Apex | OpenWorkshopPage | CopyWorkshopUrl | OpenScripts | OpenLui => false,
            SetupDoctor => true,
            NewMap | Components | AssetEditor | Radiant | GscodeLibrary | Bo3SourceExplorer | AddTool
            | OpenLogs | OpenGameRoot | OpenToolsRoot | CheckUpdates | Export2Rust => ready,
            _ => has_project,
        }
    }

    /// Projects for the palette: (key, name, badge).
    pub fn palette_projects(&self, cx: &App) -> Vec<(String, String, &'static str)> {
        self.projects
            .read(cx)
            .projects
            .iter()
            .map(|p| (p.key().to_string(), p.name.clone(), if p.kind == ProjectKind::Map { "MAP" } else { "MOD" }))
            .collect()
    }

    pub fn select_project(&mut self, key: &str, cx: &mut Context<Self>) {
        self.projects.update(cx, |p, cx| p.select_key(key, cx));
    }

    /// Esc resets find and filters (BB-LOG-05).
    pub(crate) fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find_input.update(cx, |i, cx| i.set_value("", window, cx));
        self.log.update(cx, |l, cx| {
            l.set_query(String::new(), cx);
            let severity = l.store.filter().severity;
            if severity != bb_core::log::Severity::All {
                l.toggle_severity(severity, cx);
            }
        });
    }

    pub fn run_command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.projects.read(cx).active().cloned();
        let install = match &self.projects.read(cx).install {
            InstallState::Ready { game, tools } => Some((game.clone(), tools.clone())),
            _ => None,
        };
        use Command::*;
        match command {
            Palette => {
                // The palette reads this entity to rank commands, so open it after this update ends.
                let palette = self.palette.clone();
                window.defer(cx, move |window, cx| titanium::overlay::open_palette(palette, window, cx));
            }
            ProjectPicker => self.filter_input.update(cx, |i, cx| i.focus(window, cx)),
            FindInLog => self.find_input.update(cx, |i, cx| i.focus(window, cx)),
            SetBuildModeBuild => self.set_mode(BuildMode::Build, cx),
            SetBuildModeBuildRun => self.set_mode(BuildMode::BuildAndRun, cx),
            SetBuildModeIgnoreErrors => self.set_mode(BuildMode::BuildAndRunIgnoringErrors, cx),
            CopyProjectName => {
                if let Some(p) = active {
                    cx.write_to_clipboard(ClipboardItem::new_string(p.name));
                }
            }
            CopyProjectFolder => {
                if let Some(p) = active {
                    cx.write_to_clipboard(ClipboardItem::new_string(p.path.to_string_lossy().into_owned()));
                }
            }
            CopyLog => self.copy_log(LogExport::Full, cx),
            CopyLogErrors => self.copy_log(LogExport::Errors, cx),
            CopyLogWarnings => self.copy_log(LogExport::Warnings, cx),
            ExportLog => self.export_log(LogExport::Full, window, cx),
            ClearLog => self.confirm_clear_log(window, cx),
            AnalyzeProject => self.open_analysis(cx),
            Export2Rust => self.open_export2rust(cx),
            Publish => self.open_publish(window, cx),
            OpenFolder => {
                if let Some(p) = active {
                    cx.open_with_system(&p.path);
                }
            }
            OpenZoneSourceFolder => {
                if let Some(p) = active {
                    cx.open_with_system(&p.path.join("zone_source"));
                }
            }
            OpenGameRoot => {
                if let Some((game, _)) = install {
                    cx.open_with_system(std::path::Path::new(&game));
                }
            }
            OpenToolsRoot => {
                if let Some((_, tools)) = install {
                    cx.open_with_system(std::path::Path::new(&tools));
                }
            }
            Build => self.build(Trigger::BuildOnly, window, cx),
            BuildRunOnce => self.build(Trigger::BuildAndRun, window, cx),
            BuildRunIgnoreErrorsOnce => self.build(Trigger::BuildAndRunIgnoringErrors, window, cx),
            Run => self.run_game(cx),
            CloseGame => self.close_game(cx),
            OpenLogs => cx.open_with_system(&bb_services::logs::data_dir().join("logs")),
            SetupDoctor => {
                let (settings, projects) = (self.settings.clone(), self.projects.clone());
                window.defer(cx, move |window, cx| crate::setup_doctor::open(settings, projects, window, cx));
            }
            SelectAllBuildSteps => self.select_all_build_steps(cx),
            SaveBuildPreset => self.prompt_save_build_preset(window, cx),
            SetLaunchDev => self.set_launch_config(bb_core::dvars::LaunchConfig::Dev, cx),
            SetLaunchShip => self.set_launch_config(bb_core::dvars::LaunchConfig::Ship, cx),
            SetLaunchOffline => self.set_launch_online(false, cx),
            SetLaunchOnline => self.set_launch_online(true, cx),
            LaunchSettings => self.edit_launch_config(window, cx),
            NewMap if install.is_some() => ProjectOps::new_item(self.ops.clone(), window, cx),
            RenameProject => ProjectOps::rename(self.ops.clone(), window, cx),
            DuplicateProject => ProjectOps::duplicate(self.ops.clone(), window, cx),
            ProjectDetails => self.ops.update(cx, |ops, cx| ops.details(window, cx)),
            DeleteProject => self.ops.update(cx, |ops, cx| ops.delete(window, cx)),
            CleanXpaks => self.ops.update(cx, |ops, cx| ops.clean_xpaks(window, cx)),
            ToggleFavorite => self.ops.update(cx, |ops, cx| ops.toggle_favorite(cx)),
            _ => self.pending(command, cx),
        }
    }

    /// Commands whose services are still being ported say so instead of doing nothing.
    fn pending(&mut self, command: Command, cx: &mut Context<Self>) {
        self.status = Some(format!("{} isn't available in this build yet.", command.spec().label.trim_end_matches('…')).into());
        cx.notify();
    }
}
