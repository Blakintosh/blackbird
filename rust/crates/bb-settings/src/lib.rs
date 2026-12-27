//! Blackbird settings model. Pure.
//!
//! `settings.json` exactly as Blackbird 1.0.0 (C#, `Services/JsonSettingsService.cs`) reads and writes it:
//! PascalCase keys, C#'s defaults, and the same JSON text (two-space indent, CRLF, System.Text.Json's escaping), so the
//! C# app and this one can share a file during the release-candidate week. Keys this model doesn't know are kept in
//! `extra` and written back, so nothing is dropped.
//!
//! Strings and integers C# uses as state are enums here, each with an `Other` variant that keeps a value this version
//! doesn't know exactly as it was written (BB-SET-07).
//!
//! This crate does no IO: [`parse`] takes text and [`to_json`] returns it. The store in `bb-services` owns the file.

mod enums;
mod json;
mod migrate;
mod model;
mod ops;
mod timestamp;

pub use enums::{BuildMode, BuildStatus, CompileMode, LaunchConfig, LightQuality, ProjectTypeTag, Theme};
pub use json::{ParseError, parse, to_json};
pub use migrate::{KeyMigration, migrate_name_only_keys};
pub use model::{BuildPreset, CachedProject, ModuleSettings, ProjectSettings, SettingValue, Settings, ToolShortcut};
pub use ops::{
    Issue, ProjectType, RECENT_COMMANDS_MAX, RECENT_PROJECTS_MAX, parse_project_key, project_key, push_recent,
    push_recent_command, push_recent_project,
};
pub use timestamp::Timestamp;
