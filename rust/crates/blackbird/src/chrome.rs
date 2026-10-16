//! Title bar, toolbar and status bar.

use titanium::prelude::*;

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

pub fn toolbar() -> impl IntoElement {
    let tool = |id: &'static str, label: &'static str, icon: Icon| {
        Button::new(id, label).kind(ButtonKind::Ghost).icon(icon).into_any_element()
    };
    Toolbar::new()
        .group(vec![tool("new", "New…", Icon::Plus), tool("publish", "Publish…", Icon::Upload)])
        .group(vec![
            tool("asset-editor", "Asset Editor", Icon::Folder),
            tool("radiant", "Radiant", Icon::Sun),
            tool("export2rust", "Export2Rust", Icon::Link),
            IconButton::new("pin-tool", Icon::Plus, "Pin a program").into_any_element(),
        ])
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
