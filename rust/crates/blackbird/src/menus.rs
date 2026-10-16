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
}

/// File: New map or mod…, Command palette…, Theme ▸, Exit.
pub fn file(bench: &Entity<Workbench>, theme: &bb_settings::Theme) -> Vec<MenuEntry> {
    let exit = {
        let bench = bench.clone();
        MenuEntry::item("Exit", move |_, cx| {
            bench.read(cx).settings.read(cx).flush();
            cx.quit();
        })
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

/// Tools: the converters and references, Setup Doctor and Components, and the folders.
pub fn tools(bench: &Entity<Workbench>) -> Vec<MenuEntry> {
    vec![
        command(bench, Command::Export2Rust),
        command(bench, Command::GscodeLibrary),
        command(bench, Command::Bo3SourceExplorer),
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
