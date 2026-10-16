//! Steam Workshop for Blackbird (docs/rust/parity.md, BB-WS-01…09 and BB-PROJ-04).
//!
//! - [`steam`]: the [`steam::SteamApi`] trait and the actor that owns Steam on its own thread, over
//!   `steam_api64.dll` or the scripted [`steam::FakeSteam`].
//! - [`model`] and [`files`]: `workshop.json`, the Workshop versions file and media beside `zone`, legacy copies
//!   migrated, `zone` cleared before an upload, corrupt JSON blocking every write.
//! - [`published`]: whether a project is on the Workshop, and its page.
//! - [`preflight`]: the publish checks, pure over a snapshot.
//! - [`sync`]: the sync check and Pull from Workshop.
//! - [`bbcode`]: the description toolbar and preview.
//! - [`flow`]: the publish flow as a reducer.

pub mod bbcode;
pub mod files;
pub mod flow;
pub mod form;
pub mod model;
pub mod preflight;
pub mod published;
pub mod steam;
pub mod sync;
mod text;

pub use text::{join_with_and, n0};
