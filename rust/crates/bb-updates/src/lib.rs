//! Updates for Blackbird (and, through [`app`], Apex): the app's own self-update and the Mod Tools components it
//! keeps up to date. See docs/rust/parity.md, rows BB-UPD-*, BB-BOOT-02/08, BB-COMP-* and BB-DRAG-06.
//!
//! Flows are reducers (`(state, event) → (state, effects)`) with no IO; the effects run through the `*Io` types,
//! which block, so the app runs them off the UI thread. Processes go through [`runner::ToolRunner`].

pub mod app;
pub mod components;
pub mod feed;
pub mod runner;
pub mod text;
pub mod win32;

/// Appends one line to a log file, creating its folder. Best effort: a failed log write is not worth a message.
pub(crate) fn append_log(file: &std::path::Path, line: &str) {
    use std::io::Write;
    if let Some(parent) = file.parent() {
        drop(std::fs::create_dir_all(parent));
    }
    if let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        drop(writeln!(out, "{line}"));
    }
}
