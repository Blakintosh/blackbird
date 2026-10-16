//! Title bar, toolbar and status bar.

use titanium::prelude::*;

use crate::commands::Command;
use crate::log_model::LogModel;
use crate::workbench::Workbench;

pub fn title_bar() -> impl IntoElement {
    let menu = |id: &'static str, label: &'static str| MenuButton::new(id, label, Vec::new()).plain().size(ControlSize::Compact);
    TitleBar::new()
        .left(menu("menu-file", "File"))
        .left(menu("menu-edit", "Edit"))
        .left(menu("menu-tools", "Tools"))
        .left(menu("menu-help", "Help"))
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
        .group(vec![tool("new", "New…", Icon::Plus), command("publish", "Publish…", Icon::Upload, Command::Publish)])
        .group(vec![
            tool("asset-editor", "Asset Editor", Icon::Folder),
            tool("radiant", "Radiant", Icon::Sun),
            command("export2rust", "Export2Rust", Icon::Link, Command::Export2Rust),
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
