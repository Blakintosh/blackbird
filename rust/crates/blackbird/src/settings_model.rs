//! The settings entity: an immutable snapshot that edits replace, saved by the debounced writer (BB-SET-*).

use std::sync::Arc;

use bb_services::settings::{DataDir, SettingsWriter, SystemClock, WriteEvent};
use bb_settings::{ProjectSettings, Settings};
use titanium::prelude::*;

pub struct SettingsModel {
    pub snapshot: Arc<Settings>,
    pub data: Option<DataDir>,
    /// Why settings won't be saved this session, or what happened while loading (shown once).
    pub load_message: Option<String>,
    writer: Option<SettingsWriter>,
    /// Saves that failed since, for the status bar.
    pub failures: Option<smol::channel::Receiver<String>>,
}

impl SettingsModel {
    /// Loads settings synchronously. The file is small; this runs before the window opens.
    pub fn load() -> Self {
        let Some(data) = DataDir::from_env() else {
            return SettingsModel {
                snapshot: Arc::new(Settings::default()),
                data: None,
                load_message: None,
                writer: None,
                failures: None,
            };
        };
        data.migrate_legacy().ok();
        data.ensure().ok();
        let loaded = bb_services::settings::load(&data.settings_file(), &SystemClock);
        let mut load_message = loaded.outcome.message();
        let blocked = loaded.outcome.writes_blocked().cloned();
        let (failed, failures) = smol::channel::unbounded();
        let listener = Box::new(move |event| {
            if let WriteEvent::Failed { error, .. } = event {
                failed.try_send(error).ok();
            }
        });
        let writer =
            match SettingsWriter::spawn(data.settings_file(), blocked, bb_services::settings::DEBOUNCE, Some(listener))
            {
                Ok(writer) => Some(writer),
                Err(error) => {
                    load_message = Some(format!("Changes to settings won't be saved this time: {error}"));
                    None
                }
            };
        SettingsModel {
            snapshot: Arc::new(loaded.settings),
            data: Some(data),
            load_message,
            writer,
            failures: Some(failures),
        }
    }

    /// Applies an edit and schedules the save.
    pub fn update(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Settings)) {
        let mut next = (*self.snapshot).clone();
        edit(&mut next);
        self.snapshot = Arc::new(next);
        if let Some(writer) = &self.writer {
            writer.submit(self.snapshot.clone());
        }
        cx.notify();
    }

    /// Edits one project's settings, creating them on first use.
    pub fn update_project(&mut self, key: &str, cx: &mut Context<Self>, edit: impl FnOnce(&mut ProjectSettings)) {
        let key = key.to_string();
        self.update(cx, move |s| {
            let entry = s.projects.entry(key).or_default();
            edit(entry);
        });
    }

    /// Writes anything pending now (exit, BB-BOOT-09).
    pub fn flush(&self) {
        if let Some(writer) = &self.writer {
            writer.flush().ok();
        }
    }
}
