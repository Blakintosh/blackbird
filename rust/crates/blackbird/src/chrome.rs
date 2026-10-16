//! Title bar, toolbar and status bar.

use titanium::prelude::*;

use crate::commands::Command;
use crate::log_model::LogModel;
use crate::workbench::Workbench;

/// A handler that runs `command` on the workbench.
fn run(bench: &Entity<Workbench>, command: Command) -> impl Fn(&mut Window, &mut App) + 'static {
    let bench = bench.clone();
    move |window, cx| bench.update(cx, |b, cx| b.run_command(command, window, cx))
}

/// A menu line from the command catalogue: the palette's label, so the two never disagree.
fn item(bench: &Entity<Workbench>, command: Command) -> MenuEntry {
    MenuEntry::item(command.spec().label, run(bench, command))
}

fn file_menu(bench: &Entity<Workbench>) -> Vec<MenuEntry> {
    let theme = |label: &'static str, command: Command| MenuEntry::item(label, run(bench, command));
    vec![
        item(bench, Command::NewMap),
        item(bench, Command::Palette),
        MenuEntry::Separator,
        MenuEntry::submenu(
            "Theme",
            vec![
                theme("Match Windows", Command::ThemeSystem),
                MenuEntry::Separator,
                theme("Graphite", Command::ThemeGraphite),
                theme("Slate", Command::ThemeSlate),
                theme("Light", Command::ThemeLight),
            ],
        ),
        MenuEntry::Separator,
        MenuEntry::item("Exit", |_, cx| cx.quit()),
    ]
}

fn edit_menu(bench: &Entity<Workbench>) -> Vec<MenuEntry> {
    vec![
        item(bench, Command::Build),
        item(bench, Command::BuildRunOnce),
        item(bench, Command::Run),
        MenuEntry::Separator,
        item(bench, Command::Publish),
        MenuEntry::Separator,
        item(bench, Command::FindInLog),
        item(bench, Command::CopyLog),
        item(bench, Command::ClearLog),
    ]
}

fn tools_menu(bench: &Workbench, this: &Entity<Workbench>, cx: &App) -> Vec<MenuEntry> {
    let probe = bench.tools.read(cx).probe.clone();
    let export2rust = item(this, Command::Export2Rust).disabled(
        probe.as_ref().filter(|p| !p.export2rust).map(|_| "export2rust.exe isn't in the Mod Tools' bin folder."),
    );
    // On only when Dragon is there and the setting is on, so a missing linker never reads as on.
    let missing = probe.as_ref().and_then(|p| p.dragon_missing.clone());
    let use_dragon = bench.settings.read(cx).snapshot.use_dragon;
    let dragon = {
        let this = this.clone();
        MenuEntry::item("Link with Dragon", move |_, cx| this.update(cx, |b, cx| b.toggle_dragon(cx)))
            .checked(missing.is_none() && use_dragon)
            .disabled(missing)
    };
    vec![
        export2rust,
        item(this, Command::GscodeLibrary),
        item(this, Command::Bo3SourceExplorer),
        dragon,
        MenuEntry::Separator,
        item(this, Command::SetupDoctor),
        item(this, Command::Components),
        MenuEntry::Separator,
        item(this, Command::OpenGameRoot),
        item(this, Command::OpenToolsRoot),
        item(this, Command::OpenLogs),
    ]
}

fn help_menu(bench: &Workbench, this: &Entity<Workbench>, cx: &App) -> Vec<MenuEntry> {
    let about = {
        let this = this.clone();
        MenuEntry::item("About Blackbird", move |window, cx| this.update(cx, |b, cx| b.about(window, cx)))
    };
    vec![crate::updates_view::updates_menu(&bench.updates, &bench.settings, cx), MenuEntry::Separator, about]
}

pub fn title_bar(bench: &Workbench, cx: &mut Context<Workbench>) -> impl IntoElement {
    let this = cx.entity();
    let menu = |id: &'static str, label: &'static str, entries: Vec<MenuEntry>| {
        MenuButton::new(id, label, entries).plain().size(ControlSize::Compact)
    };
    let doctor = bench.tools.read(cx).tool_issues().map(|message| {
        UpdateChip::new("setup-doctor-chip", "Setup Doctor")
            .glyph(Icon::Warning, Some(Intent::Caution))
            .tooltip(message)
            .on_click(run(&this, Command::SetupDoctor))
    });
    let bar = TitleBar::new()
        .left(menu("menu-file", "File", file_menu(&this)))
        .left(menu("menu-edit", "Edit", edit_menu(&this)))
        .left(menu("menu-tools", "Tools", tools_menu(bench, &this, cx)))
        .left(menu("menu-help", "Help", help_menu(bench, &this, cx)))
        .right(hstack().gap(Space::S1).children(crate::updates_view::app_chip(&bench.updates, cx)).children(
            crate::updates_view::component_chip(&bench.updates, cx),
        ).children(doctor));
    let tools = bench.tools.clone();
    DropZone::new("pin-drop", "Drop to pin this program to the title bar", bar)
        .accept(|path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
        .on_drop(move |paths, _, cx| {
            tools.update(cx, |t, cx| {
                for path in paths {
                    t.pin(path, cx);
                }
            });
        })
}

pub fn toolbar(bench: &Workbench, cx: &mut Context<Workbench>) -> impl IntoElement {
    let this = cx.entity();
    let tool = |id: &'static str, label: &'static str, icon: Icon, command: Command| {
        Button::new(id, label).kind(ButtonKind::Ghost).icon(icon).on_click({
            let run = run(&this, command);
            move |_, window, cx| run(window, cx)
        })
    };
    let t = bench.tools.read(cx);
    let probe = t.probe.as_ref();
    let missing = |present: bool, what: &str| (!present).then(|| format!("{what} wasn't found. Open Setup Doctor from the title bar."));
    let mut ape = ToolButton::new("asset-editor", "Asset Editor")
        .image(t.icons.asset_editor.clone())
        .tooltip("Asset Editor (Ctrl+Shift+A)")
        .on_click(run(&this, Command::AssetEditor));
    if let Some(reason) = probe.and_then(|p| missing(p.asset_editor.is_some(), "Asset Editor")) {
        ape = ape.disabled(reason);
    }
    let mut radiant = ToolButton::new("radiant", "Radiant")
        .image(t.icons.radiant.clone())
        .fallback(Icon::Sun)
        .tooltip("Radiant (Ctrl+Shift+R)")
        .on_click(run(&this, Command::Radiant));
    if let Some(reason) = probe.and_then(|p| missing(p.radiant.is_some(), "Radiant")) {
        radiant = radiant.disabled(reason);
    }
    let apex = probe.filter(|p| p.apex.is_some()).map(|_| {
        ToolButton::new("apex", "Apex").image(t.icons.apex.clone()).tooltip("Apex").on_click(run(&this, Command::Apex))
    });
    let mut tools = vec![ape.into_any_element(), radiant.into_any_element()];
    tools.extend(apex.map(IntoElement::into_any_element));
    tools.push(tool("export2rust", "Export2Rust", Icon::Link, Command::Export2Rust).into_any_element());
    for (i, pinned) in t.pinned.iter().enumerate() {
        let entity = bench.tools.clone();
        let exe = pinned.exe.clone();
        let on = |f: fn(Entity<crate::tools::Tools>, std::path::PathBuf, &mut Window, &mut App)| {
            let (entity, exe) = (entity.clone(), exe.clone());
            move |window: &mut Window, cx: &mut App| f(entity.clone(), exe.clone(), window, cx)
        };
        let menu = vec![
            MenuEntry::item("Rename…", on(crate::tool_prompts::rename)),
            MenuEntry::item("Arguments…", on(crate::tool_prompts::arguments)),
            MenuEntry::Separator,
            MenuEntry::item("Remove", on(|tools, exe, _, cx| tools.update(cx, |t, cx| t.remove(&exe, cx)))),
        ];
        tools.push(
            ToolButton::new(("pinned-tool", i), pinned.name.clone())
                .image(pinned.icon.clone())
                .menu(menu)
                .on_click(on(|tools, exe, _, cx| tools.update(cx, |t, cx| t.launch_pinned(&exe, cx))))
                .into_any_element(),
        );
    }
    tools.push(
        ToolButton::new("pin-tool", "Add a tool")
            .fallback(Icon::Plus)
            .tooltip("Add a tool. You can also drop an .exe here.")
            .on_click(run(&this, Command::AddTool))
            .into_any_element(),
    );
    Toolbar::new()
        .group(vec![tool("new", "New…", Icon::Plus, Command::NewMap).into_any_element(), tool("publish", "Publish…", Icon::Upload, Command::Publish).into_any_element()])
        .group(tools)
}

pub fn status_bar(log: &Entity<LogModel>, message: Option<SharedString>, cx: &App) -> impl IntoElement {
    let store = &log.read(cx).store;
    let status = match message {
        Some(m) => m.to_string(),
        None if store.is_empty() => "Ready".to_string(),
        None => format!("{} lines", bb_core::log::group(store.total())),
    };
    StatusBar::new().left(text(Text::Body, status))
}
