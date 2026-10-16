//! Title bar, toolbar and status bar.

use titanium::prelude::*;

use crate::build_session::{BuildSession, GameState};
use crate::log_model::LogModel;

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

/// `run` runs a toolbar button's command.
pub fn toolbar(run: impl Fn(crate::commands::Command, &mut Window, &mut App) + 'static) -> impl IntoElement {
    let tool = |id: &'static str, label: &'static str, icon: Icon| {
        Button::new(id, label).kind(ButtonKind::Ghost).icon(icon).into_any_element()
    };
    let new_item = Button::new("new", "New…")
        .kind(ButtonKind::Ghost)
        .icon(Icon::Plus)
        .on_click(move |_, window, cx| run(crate::commands::Command::NewMap, window, cx))
        .into_any_element();
    Toolbar::new()
        .group(vec![new_item, tool("publish", "Publish…", Icon::Upload)])
        .group(vec![
            tool("asset-editor", "Asset Editor", Icon::Folder),
            tool("radiant", "Radiant", Icon::Sun),
            tool("export2rust", "Export2Rust", Icon::Link),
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
