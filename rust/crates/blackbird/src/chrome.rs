//! Title bar, toolbar and status bar.

use titanium::prelude::*;

use crate::build_session::{BuildSession, GameState};
use crate::commands::Command;
use crate::log_model::LogModel;
use crate::workbench::Workbench;

pub fn title_bar(file: Vec<MenuEntry>, tools: Vec<MenuEntry>) -> impl IntoElement {
    let menu = |id: &'static str, label: &'static str, entries: Vec<MenuEntry>| {
        MenuButton::new(id, label, entries).plain().size(ControlSize::Compact)
    };
    TitleBar::new()
        .left(menu("menu-file", "File", file))
        .left(menu("menu-edit", "Edit", Vec::new()))
        .left(menu("menu-tools", "Tools", tools))
        .left(menu("menu-help", "Help", Vec::new()))
}

pub fn toolbar(bench: &Entity<Workbench>) -> impl IntoElement {
    let tool = |id: &'static str, label: &'static str, icon: Icon| {
        Button::new(id, label).kind(ButtonKind::Ghost).icon(icon).into_any_element()
    };
    let command = |id: &'static str, label: &'static str, icon: Icon, command: Command| {
        let bench = bench.clone();
        Button::new(id, label)
            .kind(ButtonKind::Ghost)
            .icon(icon)
            .on_click(move |_, window, cx| bench.update(cx, |b, cx| b.run_command(command, window, cx)))
            .into_any_element()
    };
    Toolbar::new()
        .group(vec![command("new", "New…", Icon::Plus, Command::NewMap), command("publish", "Publish…", Icon::Upload, Command::Publish)])
        .group(vec![
            tool("asset-editor", "Asset Editor", Icon::Folder),
            tool("radiant", "Radiant", Icon::Sun),
            command("export2rust", "Export2Rust", Icon::Link, Command::Export2Rust),
            IconButton::new("pin-tool", Icon::Plus, "Pin a program").into_any_element(),
        ])
}

pub fn status_bar(log: &Entity<LogModel>, session: &Entity<BuildSession>, message: Option<SharedString>, cx: &App) -> impl IntoElement {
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
    bar.left(text(Text::Body, status))
}
