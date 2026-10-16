//! The settings store: where Blackbird's data lives, reading `settings.json` safely, and the one actor that writes it
//! (BB-SET-03/04/05, BB-BOOT-05/09). The model and its migrations are in `bb-settings`.
//!
//! Start-up: [`DataDir::from_env`], then [`DataDir::migrate_legacy`], then [`load`], then [`SettingsWriter::spawn`]
//! with the load's [`LoadOutcome::writes_blocked`]. Every change after that is an immutable snapshot passed to
//! [`SettingsWriter::submit`]; exit calls [`SettingsWriter::flush`].

mod atomic;
mod clock;
mod load;
mod paths;
mod writer;

#[cfg(test)]
mod tests;

pub use atomic::write_atomic;
pub use clock::{Clock, SystemClock};
pub use load::{BlockReason, LoadOutcome, Loaded, WritesBlocked, load};
pub use paths::{DataDir, move_build_log};
pub use writer::{DEBOUNCE, SaveError, SettingsWriter, WriteEvent};
