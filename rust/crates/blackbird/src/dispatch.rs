//! Running commands from any entry point (palette, menus, buttons, shortcuts) and deciding which can run now.

use bo3::project::ProjectKind;
use titanium::prelude::*;

use crate::commands::Command;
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
        let tools = self.tools.read(cx).probe.as_ref();
        // Until the first check, a tool counts as there; a launch that finds it gone says so.
        let has_tool = |found: fn(&bb_services::tools::ToolsProbe) -> bool| ready && tools.is_none_or(found);
        use Command::*;
        match command {
            ProjectPicker | Palette => false,
            AssetEditor => has_tool(|p| p.asset_editor.is_some()),
            Radiant => has_tool(|p| p.radiant.is_some()),
            Apex => ready && tools.is_some_and(|p| p.apex.is_some()),
            OpenScripts | OpenLui => has_project && tools.is_some_and(|p| p.vscode.is_some()),
            ThemeSystem | ThemeGraphite | ThemeSlate | ThemeLight => true,
            CopyLog | CopyLogErrors | CopyLogWarnings | ExportLog | ClearLog => has_log,
            OpenMapSource | OpenMapSourceFolder | OpenSzc => is_map,
            RunInMap => is_mod,
            CloseGame | Export2Rust | OpenWorkshopPage | CopyWorkshopUrl => false,
            GscodeLibrary | Bo3SourceExplorer | AddTool | CheckUpdates => true,
            NewMap | SetupDoctor | Components | OpenLogs | OpenGameRoot | OpenToolsRoot => ready,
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
            CopyLog => cx.write_to_clipboard(ClipboardItem::new_string(self.log.read(cx).store.plain_text())),
            CopyLogErrors => {
                let text = self.log.read(cx).store.lines_where(bb_core::log::Severity::Errors);
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            CopyLogWarnings => {
                let text = self.log.read(cx).store.lines_where(bb_core::log::Severity::Warnings);
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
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
            OpenLogs => cx.open_with_system(&bb_services::logs::data_dir().join("logs")),
            AssetEditor => self.tools.update(cx, |t, cx| t.open_asset_editor(cx)),
            Radiant => {
                // Radiant opens the selected map's .map.
                let map = active.filter(|p| p.kind == ProjectKind::Map).zip(install.as_ref()).map(|(p, (game, _))| {
                    bb_core::build::plan::map_source_path(game, &p.name)
                });
                self.tools.update(cx, |t, cx| t.open_radiant(map, cx));
            }
            Apex => self.tools.update(cx, |t, cx| t.open_apex(cx)),
            GscodeLibrary => cx.open_url(crate::workbench_tools::GSCODE_LIBRARY_URL),
            Bo3SourceExplorer => cx.open_url(crate::workbench_tools::BO3_SOURCE_EXPLORER_URL),
            AddTool => self.add_tool(cx),
            CheckUpdates => self.updates.update(cx, |u, cx| u.check_now(true, cx)),
            Components => self.open_components(window, cx),
            OpenScripts | OpenLui => {
                if let Some(p) = active {
                    let (folder, label) = if command == OpenScripts { ("scripts", "scripts") } else { ("ui", "ui") };
                    self.tools.update(cx, |t, cx| t.open_in_vscode(p.path.join(folder), label, cx));
                }
            }
            _ => self.pending(command, cx),
        }
    }

    /// Commands whose services are still being ported say so instead of doing nothing.
    fn pending(&mut self, command: Command, cx: &mut Context<Self>) {
        self.status = Some(format!("{} isn't available in this build yet.", command.spec().label.trim_end_matches('…')).into());
        cx.notify();
    }
}
