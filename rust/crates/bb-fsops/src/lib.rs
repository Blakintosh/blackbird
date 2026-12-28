//! Project file operations: New (from a template), Rename, Duplicate, Delete and Clean XPaks, and Analyze.
//! See docs/rust/parity.md, rows BB-OPS-01..09 and BB-PROJ-04.
//!
//! Every function here is synchronous and may block on the disk or the shell: the app calls them from background
//! tasks, never the UI thread. Settings are never touched; outcomes say what changed so the caller can update them.
//!
//! - [`atomic`]: writing a file whole or not at all.
//! - [`linker_lock`]: what Dragon recorded putting in a project.
//! - [`template`]: new map from a Mod Tools template, new mod (BB-OPS-01/02).
//! - [`rename`]: Rename and Duplicate (BB-OPS-04/05).
//! - [`recycle`]: Delete and Clean XPaks through the Recycle Bin (BB-OPS-06).
//! - [`analysis`]: the project analysis and the GDT duplicate cleanup (BB-OPS-07).
//! - [`text`]: encoding-preserving text files and the one text-extension list (BB-OPS-09).
//! - [`workshop`]: `workshop.json` and the versions file, and the Published check (BB-PROJ-04).

pub mod analysis;
pub mod atomic;
pub mod linker_lock;
pub mod recycle;
pub mod rename;
pub mod template;
pub mod text;
pub mod workshop;

mod json;
mod walk;

pub use analysis::{
    AnalysisInput, AnalysisIssue, AnalysisResult, Cancelled, IssueStatus, analyze_project, clean_duplicate_gdt_assets,
};
pub use recycle::{Recycler, ShellRecycleBin, clean_xpaks, recycle_project, xpak_files};
pub use rename::{
    ChangeError, Duplicated, PartialRename, ProjectChange, RenameOutcome, Renamed, duplicate_project,
    map_source_conflict, map_source_path, rename_project, renamed_quick_launch_map,
};
pub use template::{CreateError, create_map_from_template, create_mod};
