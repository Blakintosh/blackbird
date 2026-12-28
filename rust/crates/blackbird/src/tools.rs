//! The tools entity: Asset Editor, Radiant and Apex with their icons (BB-TOOL-01), the programs pinned to the title
//! bar (BB-TOOL-02), VS Code (BB-TOOL-03) and the Setup Doctor chip's facts (BB-TOOL-04). Disk work runs in owned
//! background tasks; starting a program goes through `bb_services::process::launch_detached`.

use crate::guard::GuardedSpawn as _;
use std::path::{Path, PathBuf};

use bb_services::launchers::{ToolsProbe, VsCodeError, asset_editor_exe, radiant_exe};
use bb_services::process::{Launch, LaunchError, launch_detached};
use bb_settings::ToolShortcut;
use titanium::prelude::*;

use crate::settings_model::SettingsModel;

/// A program pinned to the title bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pinned {
    pub name: String,
    pub exe: PathBuf,
    pub arguments: String,
    pub icon: Option<PathBuf>,
}

/// The built-in tools' icons, once extracted.
#[derive(Clone, Debug, Default)]
pub struct ToolIcons {
    pub asset_editor: Option<PathBuf>,
    pub radiant: Option<PathBuf>,
    pub apex: Option<PathBuf>,
}

pub enum ToolsEvent {
    /// A line for the status bar: a tool that couldn't start, a program already pinned.
    Status(SharedString),
}

impl EventEmitter<ToolsEvent> for Tools {}

pub struct Tools {
    settings: Entity<SettingsModel>,
    /// None until the install has been checked once (the Setup Doctor chip waits for it).
    pub probe: Option<ToolsProbe>,
    pub icons: ToolIcons,
    /// `asseteditor_modtools.exe` is Apex (installed in place of the Asset Editor): the Apex button starts it and
    /// the Asset Editor's goes, since both would open the same program.
    pub ape_is_apex: bool,
    pub pinned: Vec<Pinned>,
    install: Option<(String, String)>,
    check: Option<Task<()>>,
    pinned_icons: Option<Task<()>>,
}

/// Why Open scripts / Open LUI in VS Code can't run (`VsCodeMissingReason`).
pub const VSCODE_MISSING: &str = "VS Code's code command isn't on PATH.";

fn icons_dir() -> PathBuf {
    bb_services::logs::data_dir().join("icons")
}

impl Tools {
    pub fn new(settings: Entity<SettingsModel>, cx: &mut Context<Self>) -> Self {
        let pinned = settings
            .read(cx)
            .snapshot
            .tool_shortcuts
            .iter()
            .map(|s| Pinned {
                name: s.name.clone(),
                exe: PathBuf::from(&s.exe_path),
                arguments: s.arguments.clone(),
                icon: None,
            })
            .collect();
        let mut this = Tools {
            settings,
            probe: None,
            icons: ToolIcons::default(),
            ape_is_apex: false,
            pinned,
            install: None,
            check: None,
            pinned_icons: None,
        };
        this.load_pinned_icons(cx);
        this
    }

    /// The install changed (or was found): check the tools again.
    pub fn set_install(&mut self, game: String, tools: String, cx: &mut Context<Self>) {
        if self.install.as_ref() == Some(&(game.clone(), tools.clone())) {
            return;
        }
        self.install = Some((game, tools));
        self.recheck(cx);
    }

    /// Looks for the tools and their icons again: on every return to the window, after a launch found something
    /// missing, after a component install. A tool installed or updated meanwhile shows with its own icon at once.
    pub fn recheck(&mut self, cx: &mut Context<Self>) {
        let Some((game, tools)) = self.install.clone() else { return };
        let task = cx.guarded_spawn(async move {
            let mut probe = bb_services::launchers::probe(&game, &tools);
            let ape_is_apex = probe.asset_editor.as_deref().is_some_and(|exe| {
                bb_updates::win32::version_info(exe)
                    .and_then(|v| v.product_name)
                    .is_some_and(|n| n.to_lowercase().contains("apex"))
            });
            if ape_is_apex && probe.apex.is_none() {
                probe.apex.clone_from(&probe.asset_editor);
            }
            let dir = icons_dir();
            let icon = |p: &Option<PathBuf>| p.as_deref().and_then(|e| bb_services::launchers::tool_icon_png(&dir, e));
            let found = ToolIcons {
                asset_editor: icon(&probe.asset_editor),
                radiant: icon(&probe.radiant),
                apex: icon(&probe.apex),
            };
            (probe, found, ape_is_apex)
        });
        self.check = Some(cx.spawn(async move |this, cx| {
            let (probe, found, ape_is_apex) = task.await;
            this.update(cx, |this, cx| {
                this.icons = found;
                this.ape_is_apex = ape_is_apex;
                this.probe = Some(probe);
                cx.notify();
            })
            .ok();
        }));
    }

    fn load_pinned_icons(&mut self, cx: &mut Context<Self>) {
        let exes: Vec<PathBuf> = self.pinned.iter().filter(|p| p.icon.is_none()).map(|p| p.exe.clone()).collect();
        if exes.is_empty() {
            return;
        }
        let task = cx.guarded_spawn(async move {
            let dir = icons_dir();
            exes.into_iter().map(|exe| (bb_services::launchers::icon_png(&dir, &exe), exe)).collect::<Vec<_>>()
        });
        self.pinned_icons = Some(cx.spawn(async move |this, cx| {
            let icons = task.await;
            this.update(cx, |this, cx| {
                // A tool removed meanwhile gets none.
                for (icon, exe) in icons {
                    if let Some(p) = this.pinned.iter_mut().find(|p| p.exe == exe) {
                        p.icon = icon;
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    pub fn tool_issues(&self) -> Option<String> {
        self.probe.as_ref().filter(|p| p.has_tool_issues()).map(ToolsProbe::health_message)
    }

    fn status(&self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        cx.emit(ToolsEvent::Status(text.into()));
    }

    /// Starts a program detached. `missing` is said when it isn't there any more (and the tools are checked again).
    pub fn launch(&mut self, launch: Launch, label: String, missing: Option<String>, cx: &mut Context<Self>) {
        let task = cx.guarded_spawn(async move { launch_detached(&launch) });
        // detach: a launch answers in milliseconds, and reports back through a weak handle.
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| match result {
                Ok(_) => {}
                Err(LaunchError::Missing) => {
                    if let Some(missing) = missing {
                        this.status(missing, cx);
                    }
                    this.recheck(cx);
                }
                Err(LaunchError::Failed(error)) => this.status(format!("Couldn't open {label}: {error}"), cx),
            })
            .ok();
        })
        .detach();
    }

    pub fn open_asset_editor(&mut self, cx: &mut Context<Self>) {
        let Some((_, tools)) = &self.install else { return };
        let missing = "Asset Editor wasn't found. Open Setup Doctor to check Mod Tools.".to_string();
        self.launch(Launch::in_own_folder(asset_editor_exe(tools), ""), "Asset Editor".into(), Some(missing), cx);
    }

    /// Radiant opens the selected map's `.map` when there is one.
    pub fn open_radiant(&mut self, map_source: Option<String>, cx: &mut Context<Self>) {
        let Some((_, tools)) = &self.install else { return };
        let args = map_source.map(|m| format!("\"{m}\"")).unwrap_or_default();
        let missing = "Radiant wasn't found. Open Setup Doctor to check Mod Tools.".to_string();
        self.launch(Launch::in_own_folder(radiant_exe(tools), args), "Radiant".into(), Some(missing), cx);
    }

    /// Apex.exe, or the Asset Editor's exe when Apex was installed in its place.
    pub fn open_apex(&mut self, cx: &mut Context<Self>) {
        let Some(exe) = self.probe.as_ref().and_then(|p| p.apex.clone()) else { return };
        let missing = "Apex isn't in the Mod Tools' bin folder any more.".to_string();
        self.launch(Launch::in_own_folder(exe, ""), "Apex".into(), Some(missing), cx);
    }

    pub fn launch_pinned(&mut self, exe: &Path, cx: &mut Context<Self>) {
        let Some(tool) = self.pinned.iter().find(|p| p.exe == exe).cloned() else { return };
        let missing = format!("{} isn't at {} any more. Right-click it to remove it.", tool.name, tool.exe.display());
        self.launch(Launch::in_own_folder(&tool.exe, tool.arguments.clone()), tool.name.clone(), Some(missing), cx);
    }

    /// Opens a project folder in VS Code (`scripts` or `ui`).
    pub fn open_in_vscode(&mut self, folder: PathBuf, label: &'static str, cx: &mut Context<Self>) {
        let code = self.probe.as_ref().and_then(|p| p.vscode.clone());
        let task = cx.guarded_spawn(async move { bb_services::launchers::open_in_vscode(code.as_deref(), &folder) });
        // detach: a launch answers in milliseconds, and reports back through a weak handle.
        cx.spawn(async move |this, cx| {
            let text = match task.await {
                Ok(()) => return,
                Err(VsCodeError::NoFolder) => format!("Couldn't find the {label} folder."),
                Err(VsCodeError::NoCode) => VSCODE_MISSING.to_string(),
                Err(VsCodeError::Failed(e)) => format!("Couldn't open the {label} folder in VS Code: {e}"),
            };
            this.update(cx, |this, cx| {
                this.status(text, cx);
                this.recheck(cx);
            })
            .ok();
        })
        .detach();
    }

    // ── Pinned tools ────────────────────────────────────────────────────────

    /// Pins a program, from the picker or a drop. A program already there says so instead.
    pub fn pin(&mut self, exe: PathBuf, cx: &mut Context<Self>) {
        let key = exe.to_string_lossy().to_lowercase();
        if self.pinned.iter().any(|p| p.exe.to_string_lossy().to_lowercase() == key) {
            let name = exe.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            self.status(format!("{name} is already in the title bar."), cx);
            return;
        }
        let name = exe.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        self.pinned.push(Pinned { name, exe, arguments: String::new(), icon: None });
        self.save(cx);
        self.load_pinned_icons(cx);
        cx.notify();
    }

    pub fn rename(&mut self, exe: &Path, name: String, cx: &mut Context<Self>) {
        if let Some(p) = self.pinned.iter_mut().find(|p| p.exe == exe) {
            p.name = name;
        }
        self.save(cx);
        cx.notify();
    }

    pub fn set_arguments(&mut self, exe: &Path, arguments: String, cx: &mut Context<Self>) {
        if let Some(p) = self.pinned.iter_mut().find(|p| p.exe == exe) {
            p.arguments = arguments;
        }
        self.save(cx);
        cx.notify();
    }

    /// Nothing to confirm: only the shortcut goes, and dropping the .exe on the title bar brings it back.
    pub fn remove(&mut self, exe: &Path, cx: &mut Context<Self>) {
        self.pinned.retain(|p| p.exe != exe);
        let exe = exe.to_path_buf();
        // detach: deletes one cached PNG; nothing waits for it.
        cx.guarded_spawn(async move { bb_services::launchers::delete_icon(&icons_dir(), &exe) }).detach();
        self.save(cx);
        cx.notify();
    }

    /// Writes the pinned tools to `ToolShortcuts`, keeping anything else a shortcut carried.
    fn save(&mut self, cx: &mut Context<Self>) {
        let pinned = self.pinned.clone();
        self.settings.update(cx, |s, cx| {
            s.update(cx, |settings| {
                let old = std::mem::take(&mut settings.tool_shortcuts);
                settings.tool_shortcuts = pinned
                    .iter()
                    .map(|p| {
                        let exe = p.exe.to_string_lossy().into_owned();
                        let mut shortcut =
                            old.iter().find(|s| s.exe_path.eq_ignore_ascii_case(&exe)).cloned().unwrap_or_else(|| {
                                ToolShortcut {
                                    icon_cache_path: p.icon.as_ref().map(|i| i.to_string_lossy().into_owned()),
                                    ..ToolShortcut::default()
                                }
                            });
                        shortcut.name.clone_from(&p.name);
                        shortcut.exe_path = exe;
                        shortcut.arguments.clone_from(&p.arguments);
                        shortcut
                    })
                    .collect();
            });
        });
    }
}
