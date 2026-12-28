//! The log's actions (BB-LOG-07): Copy log, errors or warnings; Export log… through the save picker; Clear log…,
//! which asks once, then deletes the saved log file and the project's stored build result. Words are the C#
//! `MainWindow`'s.

use crate::guard::GuardedSpawn as _;
use bb_core::log::Severity;
use titanium::prelude::*;

use crate::commands::Command;
use crate::workbench::{Status, Workbench};

/// What a copy or export takes from the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogExport {
    Full,
    Errors,
    Warnings,
}

impl LogExport {
    fn empty_message(self, verb: &str) -> String {
        match self {
            LogExport::Errors => format!("No errors to {verb}."),
            LogExport::Warnings => format!("No warnings to {verb}."),
            LogExport::Full => format!("No log output to {verb}."),
        }
    }

    fn copied(self) -> &'static str {
        match self {
            LogExport::Errors => "Copied the errors.",
            LogExport::Warnings => "Copied the warnings.",
            LogExport::Full => "Copied the log.",
        }
    }

    fn exported(self) -> &'static str {
        match self {
            LogExport::Errors => "Exported errors",
            LogExport::Warnings => "Exported warnings",
            LogExport::Full => "Exported log",
        }
    }

    fn file_label(self) -> &'static str {
        match self {
            LogExport::Errors => "errors",
            LogExport::Warnings => "warnings",
            LogExport::Full => "build",
        }
    }
}

impl Workbench {
    /// The text a copy or export takes (C# `GetLogExportText`): the whole log, or only its error or warning lines,
    /// one per line with a trailing line break.
    fn log_export_text(&self, kind: LogExport, cx: &App) -> String {
        let store = &self.log.read(cx).store;
        let severity = match kind {
            LogExport::Full => return store.plain_text(),
            LogExport::Errors => Severity::Errors,
            LogExport::Warnings => Severity::Warnings,
        };
        let lines = store.lines_where(severity);
        if lines.is_empty() { lines } else { format!("{}\r\n", lines.replace('\n', "\r\n")) }
    }

    fn say(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status = Some(Status::Said(message.into()));
        cx.notify();
    }

    pub(crate) fn copy_log(&mut self, kind: LogExport, cx: &mut Context<Self>) {
        let text = self.log_export_text(kind, cx);
        if text.trim().is_empty() {
            return self.say(kind.empty_message("copy"), cx);
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.say(kind.copied(), cx);
    }

    /// Export log…: the save picker opens in the project folder (else the logs folder), and the file is written off
    /// the UI thread.
    pub(crate) fn export_log(&mut self, kind: LogExport, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.log_export_text(kind, cx);
        if text.is_empty() {
            return self.say(kind.empty_message("export"), cx);
        }
        let project = self.projects.read(cx).active().cloned();
        let name = project.as_ref().map(|p| {
            let ps = self.settings.read(cx).snapshot.project_or_default(p.key().as_str());
            if ps.display_name.trim().is_empty() { p.name.clone() } else { ps.display_name.clone() }
        });
        let folder = project.map(|p| p.path);
        self.log_task = Some(cx.spawn_in(window, async move |this, cx| {
            let start = cx
                .guarded_spawn(async move {
                    folder
                        .filter(|f| bb_services::tools::is_dir(f))
                        .unwrap_or_else(|| bb_services::logs::data_dir().join("logs"))
                })
                .await;
            let suggested = bb_services::logs::export_file_name(name.as_deref(), kind.file_label());
            let Ok(picked) = cx.update(|_, cx| pick_save_path(&start, &suggested, cx)) else { return };
            let Some(path) = picked.await else { return };
            let target = path.clone();
            let written = cx.guarded_spawn(async move { bb_services::logs::write_export(&target, &text) }).await;
            this.update_in(cx, |this, window, cx| match written {
                Ok(()) => this.say(format!("{}: {}", kind.exported(), path.display()), cx),
                Err(_) => window.defer(cx, |window, cx| {
                    titanium::overlay::message(
                        window,
                        cx,
                        "Couldn't export the log",
                        "The file couldn't be written. Check the folder isn't read-only, then try again.",
                    )
                }),
            })
            .ok();
        }));
    }

    /// Clear log…: asks once (nothing brings the file back), then empties the log, forgets the stored result and
    /// deletes the saved file.
    pub(crate) fn confirm_clear_log(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.projects.read(cx).active().map(|p| p.key().to_string()) else { return };
        let store = &self.log.read(cx).store;
        let (errors, warnings) = (store.errors(), store.warnings());
        let mut summary = Vec::new();
        if errors > 0 {
            summary.push(format!("{errors} error{}", if errors == 1 { "" } else { "s" }));
        }
        if warnings > 0 {
            summary.push(format!("{warnings} warning{}", if warnings == 1 { "" } else { "s" }));
        }
        let detail = if summary.is_empty() {
            String::new()
        } else {
            format!("\n\nThe current result ({}) will be discarded.", summary.join(" and "))
        };
        let message = format!(
            "This deletes the saved log file and the last build result for this project, and can't be undone.{detail}"
        );
        let this = cx.entity();
        window.defer(cx, move |window, cx| {
            titanium::overlay::confirm(
                window,
                cx,
                "Clear the build log?",
                message,
                Verb::new("Clear log"),
                true,
                move |_, cx| {
                    let key = key.clone();
                    this.update(cx, |this, cx| this.clear_log(key, cx));
                },
            );
        });
    }

    fn clear_log(&mut self, key: String, cx: &mut Context<Self>) {
        self.log.update(cx, |log, cx| log.clear(cx));
        self.settings.update(cx, |s, cx| {
            s.update_project(&key, cx, |p| {
                p.last_build_status = None;
                p.last_build_timestamp = None;
                p.last_build_error_count = 0;
                p.last_build_warning_count = 0;
                p.last_build_duration_ms = 0;
                p.last_build_steps = None;
            })
        });
        self.status = None;
        // Best effort: the result is already cleared in settings.
        bb_services::writes::queue(move || {
            bb_services::logs::delete_saved_log(&bb_services::logs::data_dir(), &key).ok()
        });
        cx.notify();
    }

    /// The log header's "⋯" menu (C# `ColoredLogView`).
    pub(crate) fn log_menu(&self, this: Entity<Workbench>, cx: &App) -> MenuButton {
        let item = |label: &'static str, command: Command| {
            let this = this.clone();
            MenuEntry::item(label, move |window, cx| {
                this.update(cx, |b, cx| b.run_command(command, window, cx));
            })
            .disabled(self.blocked(command, cx))
        };
        let entries = vec![
            item("Copy log", Command::CopyLog),
            item("Copy errors", Command::CopyLogErrors),
            item("Copy warnings", Command::CopyLogWarnings),
            MenuEntry::Separator,
            item("Export log…", Command::ExportLog),
            MenuEntry::Separator,
            item("Clear log…", Command::ClearLog),
        ];
        MenuButton::new("log-actions", "Log actions", entries).icon(Icon::More).size(ControlSize::Compact).tab_stop()
    }
}
