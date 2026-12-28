//! Running commands from any entry point (palette, menus, buttons, shortcuts) and deciding which can run now.

use std::path::PathBuf;

use bb_core::build::BuildMode;
use bb_services::launchers::ToolsProbe;
use bo3::project::{Project, ProjectKind};
use titanium::prelude::*;

use crate::commands::Command;
use crate::guard::GuardedSpawn;
use crate::log_actions::LogExport;
use crate::project_ops::ProjectOps;
use crate::projects::InstallState;
use crate::workbench::{Status, Workbench};

impl Workbench {
    /// Why a command can't run right now, or `None` when it can. The one answer for the palette (which lists only what
    /// can run, BB-PAL-02), the menus, the toolbar and the shortcuts.
    pub fn blocked(&self, command: Command, cx: &App) -> Option<String> {
        self.blocked_for(command, self.projects.read(cx).active(), cx)
    }

    /// [`Self::blocked`] for a project the menu is about, which may not be the selected one yet (a row's right-click).
    pub(crate) fn blocked_for(&self, command: Command, project: Option<&Project>, cx: &App) -> Option<String> {
        let projects = self.projects.read(cx);
        let tools = self.tools.read(cx).probe.as_ref();
        let need = |ok: bool, why: &str| (!ok).then(|| why.to_string());
        let one = || {
            need(
                project.is_some(),
                if projects.selected.len() > 1 { "Select one project for this." } else { "Choose a project first." },
            )
        };
        let any = || need(!projects.selected.is_empty(), "Choose a project first.");
        let ready = || {
            need(
                matches!(projects.install, InstallState::Ready { .. }),
                "Blackbird needs your Black Ops III folder first.",
            )
        };
        let kind = |kind, why| one().or_else(|| need(project.is_some_and(|p| p.kind == kind), why));
        let modify = || one().or_else(|| projects.locked.as_ref().map(ToString::to_string));
        // Until the first check, a tool counts as there; a launch that finds it gone says so.
        let tool = |found: fn(&ToolsProbe) -> bool, what: &str| {
            ready().or_else(|| {
                need(
                    tools.is_none_or(found),
                    &format!("{what} wasn't found. Open Setup Doctor to check the tools folder."),
                )
            })
        };
        let published = || {
            one().or_else(|| {
                need(
                    project.is_some_and(|p| projects.is_published(&p.key())),
                    "This project isn't on the Workshop yet.",
                )
            })
        };
        let log = |lines: usize, why| need(lines > 0, why);
        let launch_taken = || self.launch_taken(cx).map(str::to_owned);
        use Command::*;
        match command {
            SetupDoctor | GscodeLibrary | AddTool | CheckUpdates | Export2Rust | Palette | ProjectPicker
            | FindInLog => None,
            NewMap | Components | Modules | Packages | OpenLogs | OpenGameRoot | OpenToolsRoot => ready(),
            AssetEditor => tool(|p| p.asset_editor.is_some(), "Asset Editor"),
            Radiant => tool(|p| p.radiant.is_some(), "Radiant"),
            Apex => tool(|p| p.apex.is_some(), "Apex"),
            OpenScripts | OpenLui => one().or_else(|| tool(|p| p.vscode.is_some(), "Visual Studio Code")),
            Build => self.build_blocked(BuildMode::Build, cx),
            BuildRunOnce => self.build_blocked(BuildMode::BuildAndRun, cx),
            BuildRunIgnoreErrorsOnce => self.build_blocked(BuildMode::BuildAndRunIgnoringErrors, cx),
            Run => self.run_blocked(cx),
            CloseGame => need(self.session.read(cx).game.is_running(), "Black Ops III isn't running."),
            CopyLog => log(self.log.read(cx).store.total(), "The output is empty."),
            CopyLogErrors => log(self.log.read(cx).store.errors(), "The output has no errors."),
            CopyLogWarnings => log(self.log.read(cx).store.warnings(), "The output has no warnings."),
            ExportLog | ClearLog => one().or_else(|| log(self.log.read(cx).store.total(), "The output is empty.")),
            RenameProject | DuplicateProject | DeleteProject | CleanXpaks => modify(),
            OpenMapSource | OpenMapSourceFolder | OpenSzc => kind(ProjectKind::Map, "Only a map has this."),
            RunInMap => kind(ProjectKind::Mod, "A map runs in itself.").or_else(launch_taken),
            OpenWorkshopPage | CopyWorkshopUrl => published(),
            CopyBuildCommands | SetBuildModeBuild | SetBuildModeBuildRun | SetBuildModeIgnoreErrors => any(),
            Publish
            | AnalyzeProject
            | SelectAllBuildSteps
            | SaveBuildPreset
            | ProjectDetails
            | CopyProjectName
            | CopyProjectFolder
            | ToggleFavorite
            | OpenFolder
            | OpenZone
            | OpenZoneSourceFolder
            | OpenWorkshopContentFolder
            | OpenWorkshopJson
            | CopyRunLine => one(),
            SetLaunchDev | SetLaunchShip | SetLaunchOffline | SetLaunchOnline | LaunchSettings => {
                one().or_else(launch_taken)
            }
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
        if let Some(query) = self.log.update(cx, |l, cx| l.back_to_matches(cx)) {
            self.find_input.update(cx, |i, cx| i.set_value(query, window, cx));
            return;
        }
        if self.output_expanded
            && self.find_input.read(cx).value().is_empty()
            && self.log.read(cx).store.filter().severity == bb_core::log::Severity::All
        {
            self.expand_output(false, cx);
            return;
        }
        self.find_input.update(cx, |i, cx| i.set_value("", window, cx));
        self.log.update(cx, |l, cx| {
            l.set_query(String::new(), cx);
            let severity = l.store.filter().severity;
            if severity != bb_core::log::Severity::All {
                l.toggle_severity(severity, cx);
            }
        });
    }

    fn focus_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.expand_output(false, cx);
        self.filter_input.update(cx, |i, cx| i.focus(window, cx));
        cx.notify();
    }

    // One arm per command.
    #[allow(clippy::too_many_lines)]
    pub fn run_command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(command, cx).is_some() {
            // A key press on something that can't run is answered until it can.
            self.status = Some(Status::Blocked(command));
            cx.notify();
            return;
        }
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
            ProjectPicker => self.focus_picker(window, cx),
            FindInLog => self.find_input.update(cx, |i, cx| i.focus(window, cx)),
            SetBuildModeBuild => self.set_mode(BuildMode::Build, cx),
            SetBuildModeBuildRun => self.set_mode(BuildMode::BuildAndRun, cx),
            SetBuildModeIgnoreErrors => self.set_mode(BuildMode::BuildAndRunIgnoringErrors, cx),
            CopyBuildCommands => self.copy_build_commands(cx),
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
            OpenFolder
            | OpenZone
            | OpenZoneSourceFolder
            | OpenMapSource
            | OpenMapSourceFolder
            | OpenSzc
            | OpenWorkshopContentFolder
            | OpenWorkshopJson
            | OpenWorkshopPage
            | CopyWorkshopUrl => {
                if let Some((project, (game, _))) = active.zip(install) {
                    self.project_place(command, &project, &game, cx);
                }
            }
            CopyRunLine => self.copy_run_command(cx),
            OpenGameRoot | OpenToolsRoot => {
                if let Some((game, tools)) = install {
                    let root = if command == OpenGameRoot { game } else { tools };
                    cx.open_with_system(std::path::Path::new(&root));
                }
            }
            RunInMap => self.open_run_map_picker(window, cx),
            Build => self.build(BuildMode::Build, window, cx),
            BuildRunOnce => self.build(BuildMode::BuildAndRun, window, cx),
            BuildRunIgnoreErrorsOnce => self.build(BuildMode::BuildAndRunIgnoringErrors, window, cx),
            Run => self.run_game(cx),
            CloseGame => self.close_game(cx),
            OpenLogs => cx.open_with_system(&bb_services::logs::data_dir().join("logs")),
            AssetEditor => self.tools.update(cx, |t, cx| t.open_asset_editor(cx)),
            Radiant => {
                // Radiant opens the selected map's .map.
                let map = active
                    .filter(|p| p.kind == ProjectKind::Map)
                    .zip(install.as_ref())
                    .map(|(p, (game, _))| bb_core::build::plan::map_source_path(game, &p.name));
                self.tools.update(cx, |t, cx| t.open_radiant(map, cx));
            }
            Apex => self.tools.update(cx, |t, cx| t.open_apex(cx)),
            GscodeLibrary => cx.open_url(crate::workbench_tools::GSCODE_LIBRARY_URL),
            AddTool => self.add_tool(cx),
            CheckUpdates => self.updates.update(cx, |u, cx| u.check_now(true, cx)),
            Components => self.open_components(window, cx),
            Modules => self.open_modules(None, window, cx),
            Packages => self.open_packages(None, window, cx),
            OpenScripts | OpenLui => {
                if let Some(p) = active {
                    let (folder, label) = if command == OpenScripts { ("scripts", "scripts") } else { ("ui", "ui") };
                    self.tools.update(cx, |t, cx| t.open_in_vscode(p.path.join(folder), label, cx));
                }
            }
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
            NewMap => ProjectOps::new_item(self.ops.clone(), window, cx),
            RenameProject => ProjectOps::rename(self.ops.clone(), window, cx),
            DuplicateProject => ProjectOps::duplicate(self.ops.clone(), window, cx),
            ProjectDetails => self.ops.update(cx, |ops, cx| ops.details(window, cx)),
            DeleteProject => self.ops.update(cx, |ops, cx| ops.delete(window, cx)),
            CleanXpaks => self.ops.update(cx, |ops, cx| ops.clean_xpaks(window, cx)),
            ToggleFavorite => self.ops.update(cx, |ops, cx| ops.toggle_favorite(cx)),
        }
    }

    /// Opens a file or folder of the project in its program, or says it isn't there.
    fn open_path(&mut self, path: PathBuf, what: &'static str, cx: &mut Context<Self>) {
        let look = cx.guarded_spawn(async move { bb_services::tools::is_there(&path).then_some(path) });
        self.open_task = Some(cx.spawn(async move |this, cx| {
            let found = look.await;
            this.update(cx, |this, cx| match found {
                Some(path) => cx.open_with_system(&path),
                None => this.set_status(&format!("This project has no {what}."), cx),
            })
            .ok();
        }));
    }

    /// Opens or copies a place that belongs to the project.
    fn project_place(&mut self, command: Command, project: &Project, game: &str, cx: &mut Context<Self>) {
        use Command::*;
        let map_source = PathBuf::from(bb_core::build::plan::map_source_path(game, &project.name));
        let zone_source = project.path.join("zone_source");
        match command {
            OpenFolder => self.open_path(project.path.clone(), "folder", cx),
            OpenZoneSourceFolder => self.open_path(zone_source, "zone_source folder", cx),
            OpenZone => {
                let zone = project.zones.first().map_or(project.name.as_str(), |z| z.name.as_str());
                self.open_path(zone_source.join(format!("{zone}.zone")), "zone file", cx);
            }
            OpenMapSource => self.open_path(map_source, "map source file", cx),
            OpenMapSourceFolder => {
                self.open_path(map_source.parent().unwrap_or(&map_source).to_path_buf(), "map source folder", cx)
            }
            OpenSzc => {
                let szc = project.path.join("sound").join("zoneconfig").join(format!("{}.szc", project.name));
                self.open_path(szc, "sound zone config", cx);
            }
            OpenWorkshopContentFolder => {
                self.open_path(project.path.join("zone"), "Workshop content folder yet. Build it first", cx)
            }
            OpenWorkshopJson => self.open_path(
                project.path.join("zone").join("workshop.json"),
                "workshop.json yet. Publish writes it",
                cx,
            ),
            OpenWorkshopPage | CopyWorkshopUrl => {
                self.workshop_page(project.path.clone(), command == CopyWorkshopUrl, cx)
            }
            _ => {}
        }
    }

    /// Opens the project's Workshop page, or copies its link.
    fn workshop_page(&mut self, folder: PathBuf, copy: bool, cx: &mut Context<Self>) {
        let look = cx.guarded_spawn(async move { bb_workshop::files::published_file_id(&folder) });
        self.open_task = Some(cx.spawn(async move |this, cx| {
            let url = look.await.map(bb_workshop::files::page_url);
            this.update(cx, |this, cx| match url {
                Some(url) if copy => {
                    cx.write_to_clipboard(ClipboardItem::new_string(url));
                    this.set_status("Copied the Workshop URL.", cx);
                }
                Some(url) => cx.open_url(&url),
                None => this.set_status("This project isn't on the Workshop yet.", cx),
            })
            .ok();
        }));
    }
}
