//! The title bar's File and Tools menus (`MainWindow.axaml`). Items run catalogue commands, so they match the
//! palette's labels and behaviour.

use bo3::project::ProjectKind;
use titanium::prelude::*;

use crate::commands::Command;
use crate::steps::Choice;
use crate::workbench::Workbench;

impl Workbench {
    /// A menu line from the command catalogue: the palette's label and shortcut, disabled with the reason it can't
    /// run now, so no menu, button and palette entry disagree.
    pub(crate) fn menu_item(&self, bench: &Entity<Workbench>, command: Command, cx: &App) -> MenuEntry {
        let keys = if command == self.f5_command(cx) {
            Some(Box::new(crate::keys::BuildByMode) as Box<dyn titanium::actions::Action>)
        } else {
            crate::keys::action_for(command)
        };
        let bench = bench.clone();
        MenuEntry::item(command.spec().label, move |window, cx| {
            bench.update(cx, |b, cx| b.run_command(command, window, cx))
        })
        .keys(keys)
        .disabled(self.blocked(command, cx))
    }
}

/// File: New map or mod…, Command palette…, Theme ▸, Exit.
pub fn file(this: &Workbench, bench: &Entity<Workbench>, theme: &bb_settings::Theme, cx: &App) -> Vec<MenuEntry> {
    let command = |c| this.menu_item(bench, c, cx);
    let exit = {
        let bench = bench.clone();
        MenuEntry::item("Exit", move |_, cx| {
            bench.read(cx).settings.read(cx).flush();
            cx.quit();
        })
        .keys(Some(Box::new(crate::keys::Quit)))
    };
    vec![
        command(Command::NewMap),
        command(Command::Palette),
        MenuEntry::Separator,
        crate::appearance::theme_menu(bench, theme),
        MenuEntry::Separator,
        exit,
    ]
}

/// One of two programs for a step, saved for every project: "Compiler for all projects", the choice ticked.
fn choice(
    bench: &Entity<Workbench>,
    heading: &'static str,
    options: [(&'static str, bool, Option<String>); 2],
    set: fn(&mut Workbench, bool, &mut Context<Workbench>),
) -> Vec<MenuEntry> {
    let mut entries = vec![MenuEntry::Header(heading.into())];
    entries.extend(options.into_iter().enumerate().map(|(i, (label, current, missing))| {
        let bench = bench.clone();
        MenuEntry::item(label, move |_, cx| bench.update(cx, |b, cx| set(b, i == 1, cx)))
            .radio(current)
            .disabled(missing)
    }));
    entries
}

/// The compiler builds use now.
pub fn compiler_name(this: &Workbench, cx: &App) -> &'static str {
    let there = this.tools.read(cx).probe.as_ref().is_none_or(|p| p.crucible_missing.is_none());
    if there && this.settings.read(cx).snapshot.use_crucible {
        "Crucible"
    } else {
        bb_core::build::crucible::STOCK_NAME
    }
}

/// The linker builds use now. Dragon only when it is there and chosen, so a missing linker never reads as on.
pub fn linker_name(this: &Workbench, cx: &App) -> &'static str {
    let there = this.tools.read(cx).probe.as_ref().is_some_and(|p| p.dragon_missing.is_none());
    if there && this.settings.read(cx).snapshot.use_dragon { "Dragon" } else { "Stock" }
}

/// The Compile step's program. Offered only where Crucible is (or was) in use: it isn't released, and nobody is shown
/// a tool they can't get.
pub fn compiler(this: &Workbench, bench: &Entity<Workbench>, cx: &App) -> Option<Choice> {
    let missing = this.tools.read(cx).probe.as_ref().and_then(|p| p.crucible_missing.clone());
    let chosen = this.settings.read(cx).snapshot.use_crucible;
    if !chosen && missing.is_some() {
        return None;
    }
    let face = compiler_name(this, cx);
    let on = face == "Crucible";
    let options = [(bb_core::build::crucible::STOCK_NAME, !on, None), ("Crucible", on, missing)];
    Some((face.to_string(), choice(bench, "Compiler for all projects", options, Workbench::set_crucible)))
}

/// The Link step's program.
pub fn linker(this: &Workbench, bench: &Entity<Workbench>, cx: &App) -> Choice {
    let missing = match this.tools.read(cx).probe.as_ref() {
        Some(p) => p.dragon_missing.clone(),
        None => Some("Checking the tools folder…".to_string()),
    };
    let face = linker_name(this, cx);
    let on = face == "Dragon";
    let mut entries = choice(
        bench,
        "Linker for all projects",
        [("Stock linker", !on, None), ("Dragon", on, missing)],
        Workbench::set_dragon,
    );
    entries.extend([
        MenuEntry::Separator,
        this.menu_item(bench, Command::Components, cx),
        this.menu_item(bench, Command::SetupDoctor, cx),
    ]);
    (face.to_string(), entries)
}

/// The modules a project's link includes: a switch each, or a group of them. None when there's nothing to choose.
pub fn modules(this: &Workbench, bench: &Entity<Workbench>, key: &str, kind: ProjectKind, cx: &App) -> Option<Choice> {
    let env = this.launch_env.as_ref()?;
    let ps = this.settings.read(cx).snapshot.project_or_default(key);
    let states = env.modules.states(bb_services::modules::context(kind, &ps));
    if states.is_empty() {
        return None;
    }
    let on: Vec<&str> = states.iter().filter(|m| m.is_active()).map(|m| m.name.as_str()).collect();
    let face = match on.as_slice() {
        [] => "None".to_string(),
        [one] => (*one).to_string(),
        many => format!("{} on", many.len()),
    };
    let mut entries = vec![MenuEntry::Header("Add when linking".into())];
    let single = |m: &bb_modules::ModuleState| m.switches.len() == 1;
    let (ones, groups): (Vec<_>, Vec<_>) = states.iter().partition(|m| single(m));
    for module in ones.into_iter().chain(groups) {
        if !single(module) {
            let why = module.sits_out.map(|why| format!(" · {why}")).unwrap_or_default();
            entries.push(MenuEntry::Header(format!("{}{why}", module.name).into()));
        }
        for switch in &module.switches {
            let label = if single(module) { module.name.clone() } else { switch.setting.label.clone() };
            let checked = switch.value == true;
            let (bench, key) = (bench.clone(), key.to_string());
            let (id, setting) = (module.id.clone(), switch.setting.id.clone());
            let entry = MenuEntry::item(label, move |_, cx| {
                bench.update(cx, |b, cx| b.set_module(&key, &id, &setting, (!checked).into(), cx))
            });
            entries.push(entry.checked(checked).disabled(module.sits_out));
        }
    }
    entries.push(MenuEntry::Separator);
    if states.iter().any(|m| m.has_options) {
        entries.push(this.menu_item(bench, Command::ProjectDetails, cx));
    }
    entries.push(this.menu_item(bench, Command::Modules, cx));
    Some((face, entries))
}

/// Tools: the converters and references, Setup Doctor and Components, and the folders.
pub fn tools(this: &Workbench, bench: &Entity<Workbench>, cx: &App) -> Vec<MenuEntry> {
    let command = |c| this.menu_item(bench, c, cx);
    vec![
        command(Command::Export2Rust),
        command(Command::GscodeLibrary),
        MenuEntry::Separator,
        command(Command::SetupDoctor),
        command(Command::Components),
        command(Command::Modules),
        command(Command::Packages),
        MenuEntry::Separator,
        command(Command::OpenGameRoot),
        command(Command::OpenToolsRoot),
        command(Command::OpenLogs),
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
    /// The themes other than the one in use, the compiler and linker that aren't, and the active project's build presets.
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
        let tools = self.tools.read(cx).probe.as_ref();
        let settings = &self.settings.read(cx).snapshot;
        let mut offer = |id: &str, title: String, detail: &str, keywords: &str| {
            extras.push(Extra { id: id.into(), title, detail: detail.into(), keywords: keywords.into(), priority: 39 });
        };
        if tools.is_some_and(|p| p.dragon_missing.is_none()) {
            let (id, name) =
                if settings.use_dragon { ("linker-stock", "Stock linker") } else { ("linker-dragon", "Dragon") };
            offer(
                id,
                format!("Linker: {name}"),
                "Link every project with it",
                "linker link dragon stock toolchain switch",
            );
        }
        if tools.is_some_and(|p| p.crucible_missing.is_none()) {
            let stock = bb_core::build::crucible::STOCK_NAME;
            let (id, name) =
                if settings.use_crucible { ("compiler-stock", stock) } else { ("compiler-crucible", "Crucible") };
            offer(
                id,
                format!("Compiler: {name}"),
                "Compile every map with it",
                "compiler compile crucible cod2map64 stock toolchain switch",
            );
        }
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
        } else if let Some(linker) = id.strip_prefix("linker-") {
            self.set_dragon(linker == "dragon", cx);
        } else if let Some(compiler) = id.strip_prefix("compiler-") {
            self.set_crucible(compiler == "crucible", cx);
        }
    }
}
