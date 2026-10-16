//! Title bar, toolbar and status bar.

use titanium::prelude::*;

use crate::log_model::LogModel;

pub fn title_bar() -> impl IntoElement {
    let menu = |id: &'static str, label: &'static str| MenuButton::new(id, label, Vec::new()).plain().size(ControlSize::Compact);
    TitleBar::new()
        .left(menu("menu-file", "File"))
        .left(menu("menu-edit", "Edit"))
        .left(menu("menu-tools", "Tools"))
        .left(menu("menu-help", "Help"))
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

pub fn status_bar(log: &Entity<LogModel>, message: Option<SharedString>, cx: &App) -> impl IntoElement {
    let store = &log.read(cx).store;
    let status = match message {
        Some(m) => m.to_string(),
        None if store.is_empty() => "Ready".to_string(),
        None => format!("{} lines", bb_core::log::group(store.total())),
    };
    StatusBar::new().left(text(Text::Body, status))
}
