//! The modeless tool windows (Project analysis, Export2Rust): one of each. Opening again brings the open one
//! forward; Analyze also re-runs for the current selection, since files may have changed (C# `MainWindow`).

use std::path::PathBuf;

use bo3::project::Project;
use titanium::actions::{KeyBinding, actions, gpui};
use titanium::prelude::*;

use crate::analysis::AnalysisWindow;
use crate::export2rust::Export2RustWindow;
use crate::workbench::{Status, Workbench};

actions!(tool_window, [CloseTool, RemoveJob]);

/// The open tool windows, if any.
#[derive(Default)]
struct ToolWindows {
    bound: bool,
    analysis: Option<(gpui::AnyWindowHandle, WeakEntity<AnalysisWindow>)>,
    export2rust: Option<gpui::AnyWindowHandle>,
}

impl gpui::Global for ToolWindows {}

fn registry(cx: &mut App) -> &mut ToolWindows {
    if !cx.has_global::<ToolWindows>() {
        cx.set_global(ToolWindows::default());
    }
    cx.global_mut::<ToolWindows>()
}

fn bind_once(cx: &mut App) {
    if !registry(cx).bound {
        registry(cx).bound = true;
        cx.bind_keys([
            KeyBinding::new("escape", CloseTool, Some("ToolWindow")),
            KeyBinding::new("delete", RemoveJob, Some("ToolWindow")),
        ]);
    }
}

/// Brings `window` forward; false when it has closed.
fn activate(window: gpui::AnyWindowHandle, cx: &mut App) -> bool {
    window.update(cx, |_, window, _| window.activate_window()).is_ok()
}

impl Workbench {
    fn install_paths(&self, cx: &App) -> (PathBuf, PathBuf) {
        match &self.projects.read(cx).install {
            crate::projects::InstallState::Ready { game, tools } => (PathBuf::from(game), PathBuf::from(tools)),
            _ => (PathBuf::new(), PathBuf::new()),
        }
    }

    pub(crate) fn display_name(&self, project: &Project, cx: &App) -> String {
        let ps = self.settings.read(cx).snapshot.project_or_default(project.key().as_str());
        if ps.display_name.trim().is_empty() { project.name.clone() } else { ps.display_name.clone() }
    }

    /// Analyze project… (BB-OPS-07).
    pub(crate) fn open_analysis(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.projects.read(cx).active().cloned() else { return };
        let name = self.display_name(&project, cx);
        let (game, tools) = self.install_paths(cx);
        let bench = cx.entity().downgrade();
        cx.defer(move |cx| {
            bind_once(cx);
            if let Some((window, view)) = registry(cx).analysis.clone()
                && activate(window, cx)
                && let Some(view) = view.upgrade()
            {
                view.update(cx, |v, cx| v.analyze(project, name, game, tools, cx));
                return;
            }
            // GPUI opens the window asynchronously: it is registered and starts its analysis once it is open.
            let opening = titanium::overlay::open_tool_window(
                "Project analysis",
                (880., 560.),
                (640., 420.),
                cx,
                |window, cx| cx.new(|cx| AnalysisWindow::new(window, cx)),
            );
            cx.spawn(async move |cx| {
                let opened = opening.await;
                cx.update(move |cx| match opened {
                    Ok((window, view)) => {
                        registry(cx).analysis = Some((window, view.downgrade()));
                        view.update(cx, |v, cx| v.analyze(project, name, game, tools, cx));
                    }
                    Err(error) => report_open_failure(&bench, "Project analysis", &error, cx),
                });
            })
            .detach();
        });
    }

    /// Export2Rust… (BB-OPS-08).
    pub(crate) fn open_export2rust(&mut self, cx: &mut Context<Self>) {
        let bench = cx.entity().downgrade();
        cx.defer(move |cx| {
            bind_once(cx);
            if let Some(window) = registry(cx).export2rust
                && activate(window, cx)
            {
                return;
            }
            let opening =
                titanium::overlay::open_tool_window("Export2Rust", (940., 620.), (720., 480.), cx, |window, cx| {
                    cx.new(|cx| Export2RustWindow::new(window, cx))
                });
            cx.spawn(async move |cx| {
                let opened = opening.await;
                cx.update(move |cx| match opened {
                    Ok((window, _)) => registry(cx).export2rust = Some(window),
                    Err(error) => report_open_failure(&bench, "Export2Rust", &error, cx),
                });
            })
            .detach();
        });
    }
}

fn report_open_failure(bench: &WeakEntity<Workbench>, what: &str, error: &anyhow::Error, cx: &mut App) {
    let message = format!("Couldn't open {what}: {error}");
    bench
        .update(cx, |b, cx| {
            b.status = Some(Status::Said(message.into()));
            cx.notify();
        })
        .ok();
}
