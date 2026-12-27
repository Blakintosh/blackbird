//! Title bar, toolbar and status bar.

use titanium::prelude::*;

use crate::build_session::GameState;
use crate::commands::Command;
use crate::workbench::Workbench;

/// A handler that runs `command` on the workbench.
fn run(bench: &Entity<Workbench>, command: Command) -> impl Fn(&mut Window, &mut App) + 'static {
    let bench = bench.clone();
    move |window, cx| bench.update(cx, |b, cx| b.run_command(command, window, cx))
}

/// A menu line from the command catalogue: the palette's label, so the two never disagree.
fn item(bench: &Entity<Workbench>, command: Command) -> MenuEntry {
    MenuEntry::item(command.spec().label, run(bench, command)).keys(crate::keys::action_for(command))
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

fn help_menu(bench: &Workbench, this: &Entity<Workbench>, cx: &App) -> Vec<MenuEntry> {
    let about = {
        let this = this.clone();
        MenuEntry::item("About Blackbird", move |window, cx| this.update(cx, |b, cx| b.about(window, cx)))
    };
    vec![crate::updates_view::updates_menu(&bench.updates, &bench.settings, cx), MenuEntry::Separator, about]
}

/// The title bar: File and Tools come from `menus`, Edit and Help are built here.
pub fn title_bar(
    bench: &Workbench,
    file: Vec<MenuEntry>,
    tools: Vec<MenuEntry>,
    cx: &mut Context<Workbench>,
) -> impl IntoElement {
    let this = cx.entity();
    let doctor = bench.tools.read(cx).tool_issues().map(|message| {
        UpdateChip::new("setup-doctor-chip", "Setup Doctor")
            .glyph(Icon::Warning, Some(Intent::Caution))
            .tooltip(message)
            .on_click(run(&this, Command::SetupDoctor))
    });
    let menus = MenuBar::new("menu-bar")
        .state(&bench.menu_bar)
        .menu("File", file)
        .menu("Edit", edit_menu(&this))
        .menu("Tools", tools)
        .menu("Help", help_menu(bench, &this, cx));
    let bar = TitleBar::new()
        .left(menus)
        .center(
            SearchTrigger::new("title-search", "Search commands…")
                .shortcut("Ctrl K")
                .width(Width::Aside)
                .on_click(run(&this, Command::Palette)),
        )
        .right(
            hstack()
                .gap(Space::S1)
                .children(crate::updates_view::app_chip(&bench.updates, cx))
                .children(crate::updates_view::component_chip(&bench.updates, cx))
                .children(doctor),
        );
    let pinned = bench.tools.clone();
    DropOverlay::new("pin-drop", "Drop to pin this program to the title bar", bar)
        .accept(|path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
        .on_drop(move |paths, _, cx| {
            pinned.update(cx, |t, cx| {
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
    let missing = |present: bool, what: &str| {
        (!present).then(|| format!("{what} wasn't found. Open Setup Doctor from the title bar."))
    };
    // Prefer the programs' own cached icons. Only hide the names when pins need the space.
    let builtin = |id: &'static str, label: &'static str, icon, command, image, tip: &'static str, reason: Option<String>| {
        let button = ToolButton::new(id, label)
            .image(image)
            .fallback(icon)
            .show_label(t.pinned.len() < 4)
            .tooltip(tip)
            .on_click(run(&this, command));
        (if let Some(reason) = reason { button.disabled(reason) } else { button }).into_any_element()
    };
    let mut tools: Vec<AnyElement> = Vec::new();
    if probe.is_some_and(|p| p.apex.is_some()) {
        let tip = if t.ape_is_apex { "Apex (Ctrl+Shift+A)" } else { "Apex" };
        tools.push(builtin("apex", "Apex", Icon::Model, Command::Apex, t.icons.apex.clone(), tip, None));
    }
    tools.push(builtin(
        "radiant",
        "Radiant",
        Icon::Sun,
        Command::Radiant,
        t.icons.radiant.clone(),
        "Radiant (Ctrl+Shift+R)",
        probe.and_then(|p| missing(p.radiant.is_some(), "Radiant")),
    ));
    if !t.ape_is_apex {
        tools.push(builtin(
            "asset-editor",
            "Asset Editor",
            Icon::Material,
            Command::AssetEditor,
            t.icons.asset_editor.clone(),
            "Asset Editor (Ctrl+Shift+A)",
            probe.and_then(|p| missing(p.asset_editor.is_some(), "Asset Editor")),
        ));
    }
    let mut folder = IconButton::new("open-project-folder", Icon::Folder, "Open project folder").on_click({
        let open = run(&this, Command::OpenFolder);
        move |_, w, cx| open(w, cx)
    });
    if bench.projects.read(cx).active().is_none() {
        folder = folder.disabled("Select one project to open its folder.");
    }
    tools.push(folder.into_any_element());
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
    let (linker, entries) = crate::menus::toolchain(bench, &this, cx);
    tools.push(spacer().into_any_element());
    tools.push(
        MenuButton::new("toolchain", format!("cod2map64 / {linker}"), entries)
            .size(ControlSize::Compact)
            .into_any_element(),
    );
    Toolbar::new()
        .group(vec![
            tool("new", "New…", Icon::Plus, Command::NewMap).into_any_element(),
            tool("publish", "Publish…", Icon::Upload, Command::Publish).into_any_element(),
        ])
        .group(tools)
}

pub fn status_bar(bench: &Workbench, cx: &App) -> impl IntoElement {
    let (log, session, message) = (&bench.log, &bench.session, bench.status.clone());
    let store = &log.read(cx).store;
    let build = session.read(cx);
    let activity = build.activity();
    let status = match (&activity, message) {
        (Some(a), _) => a.clone(),
        (None, Some(m)) => m.to_string(),
        (None, None) if store.is_empty() => "Ready".to_string(),
        (None, None) => format!("{} lines", bb_core::log::group(store.total())),
    };
    let progress = activity.is_some().then(|| build.percent().map(|p| p / 100.));
    let mut bar = StatusBar::new().progress(progress);
    let pill = match &build.game {
        GameState::Idle => None,
        GameState::Starting => Some(("Starting Black Ops III…".to_string(), "Close")),
        GameState::Running { .. } => Some(("Game running".to_string(), "Close")),
        GameState::Stopping => Some(("Game running".to_string(), "Closing…")),
    };
    if let Some((label, action)) = pill {
        let session = session.clone();
        let mut close = Button::new("close-game", action).kind(ButtonKind::Ghost).size(ControlSize::Compact);
        if build.game == GameState::Stopping {
            close = close.busy(true);
        } else {
            close = close.on_click(move |_, _, cx| session.update(cx, |s, cx| s.close_game(cx)));
        }
        bar = bar.left(StatusPill::new(label, Intent::Positive).action(close));
    }
    if activity.is_none() {
        let f5 = if bench.mode == crate::workbench::BuildMode::Build { "Run" } else { bench.mode.label() };
        let duration = bench
            .projects
            .read(cx)
            .active()
            .and_then(|p| bench.settings.read(cx).snapshot.project(p.key().as_str()))
            .and_then(crate::projects::last_duration);
        let prefix = duration.map(|d| format!("Last build  {d}     ·     ")).unwrap_or_default();
        bar = bar.right(format!("{prefix}F5  {f5}"));
    }
    bar.message(status)
}
