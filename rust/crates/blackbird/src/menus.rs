//! The title bar's File and Tools menus (`MainWindow.axaml`). Items run catalogue commands, so they match the
//! palette's labels and behaviour.

use titanium::prelude::*;

use crate::commands::Command;
use crate::workbench::Workbench;

fn command(bench: &Entity<Workbench>, command: Command) -> MenuEntry {
    let bench = bench.clone();
    MenuEntry::item(command.spec().label, move |window, cx| {
        bench.update(cx, |b, cx| b.run_command(command, window, cx))
    })
    .keys(crate::keys::action_for(command))
}

/// File: New map or mod…, Command palette…, Theme ▸, Exit.
pub fn file(bench: &Entity<Workbench>, theme: &bb_settings::Theme) -> Vec<MenuEntry> {
    let exit = {
        let bench = bench.clone();
        MenuEntry::item("Exit", move |_, cx| {
            bench.read(cx).settings.read(cx).flush();
            cx.quit();
        })
        .keys(Some(Box::new(crate::keys::Quit)))
    };
    vec![
        command(bench, Command::NewMap),
        command(bench, Command::Palette),
        MenuEntry::Separator,
        crate::appearance::theme_menu(bench, theme),
        MenuEntry::Separator,
        exit,
    ]
}

/// Tools: the converters and references, Link with Dragon, Setup Doctor and Components, and the folders.
pub fn tools(this: &Workbench, bench: &Entity<Workbench>, cx: &App) -> Vec<MenuEntry> {
    let probe = this.tools.read(cx).probe.clone();
    let export2rust = command(bench, Command::Export2Rust).disabled(
        probe.as_ref().filter(|p| !p.export2rust).map(|_| "export2rust.exe isn't in the Mod Tools' bin folder."),
    );
    // On only when Dragon is there and the setting is on, so a missing linker never reads as on.
    let missing = probe.as_ref().and_then(|p| p.dragon_missing.clone());
    let use_dragon = this.settings.read(cx).snapshot.use_dragon;
    let dragon = {
        let bench = bench.clone();
        MenuEntry::item("Link with Dragon", move |_, cx| bench.update(cx, |b, cx| b.toggle_dragon(cx)))
            .checked(missing.is_none() && use_dragon)
            .disabled(missing)
    };
    vec![
        export2rust,
        command(bench, Command::GscodeLibrary),
        command(bench, Command::Bo3SourceExplorer),
        dragon,
        MenuEntry::Separator,
        command(bench, Command::SetupDoctor),
        command(bench, Command::Components),
        MenuEntry::Separator,
        command(bench, Command::OpenGameRoot),
        command(bench, Command::OpenToolsRoot),
        command(bench, Command::OpenLogs),
    ]
}

/// A palette entry that isn't in the command catalogue: a theme or a build preset (C#'s `theme-*` and `preset:*`).
pub struct Extra {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub keywords: String,
    pub priority: u16,
}

impl Workbench {
    /// The themes other than the one in use, and the active project's build presets.
    pub fn palette_extras(&self, cx: &App) -> Vec<Extra> {
        let current = self.settings.read(cx).snapshot.theme.effective();
        let mut extras: Vec<Extra> = crate::appearance::CHOICES
            .iter()
            .filter(|(choice, ..)| *choice != current)
            .map(|(choice, _, title, detail, words)| Extra {
                id: format!("theme-{}", choice.as_str()),
                title: (*title).to_string(),
                detail: (*detail).to_string(),
                keywords: format!("theme appearance colour color dark light mode {words}"),
                priority: 41,
            })
            .collect();
        if let Some(project) = self.projects.read(cx).active() {
            let ps = self.settings.read(cx).snapshot.project_or_default(&project.key().to_string());
            extras.extend(
                crate::presets::palette_entries(&ps).into_iter().map(|(id, title, detail, keywords)| Extra {
                    id,
                    title,
                    detail,
                    keywords,
                    priority: 52,
                }),
            );
        }
        extras
    }

    pub fn run_extra(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(name) = id.strip_prefix("preset:") {
            self.apply_build_preset(name, cx);
        } else if let Some(theme) = id.strip_prefix("theme-") {
            self.set_theme(bb_settings::Theme::from_text(theme), window, cx);
        }
    }
}
