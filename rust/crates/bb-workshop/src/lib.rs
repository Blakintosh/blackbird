//! Steam Workshop for Blackbird (docs/rust/parity.md, BB-WS-01…09 and BB-PROJ-04).
//!
//! - [`steam`]: the [`steam::SteamApi`] trait and the actor that owns Steam on its own thread, over
//!   `steam_api64.dll` or the scripted [`steam::FakeSteam`].
//! - [`files`]: `workshop.json`, the Workshop versions file and media beside `zone`, legacy copies
//!   migrated, `zone` cleared before an upload, corrupt JSON blocking every write.
//! - [`preflight`]: the publish checks, pure over a snapshot.
//! - [`sync`]: the sync check and Pull from Workshop.
//! - [`bbcode`]: the description toolbar and preview.
//! - [`flow`]: the publish flow as a reducer.
//! - [`prepare`]: the draft saved and `zone` cleared, right before the upload.
//! - [`saves`]: when the draft may be written.

pub mod bbcode;
pub mod flow;
pub mod form;
pub mod model;
pub mod preflight;
pub mod prepare;
pub mod saves;
pub mod steam;
pub mod sync;
mod text;

pub use bb_fsops::workshop as files;
pub use text::{join_with_and, n0};
