//! The Mod Tools components Blackbird keeps up to date (`Services/ComponentUpdates.cs`): Dragon, the Stock Library
//! and Ultrasound, plus the components registry and the Components scan.
//!
//! - [`spec`]: what each component is, where it installs and how to ask it (BB-COMP-06).
//! - [`contract`]: the check contract and the feed's release JSON (BB-COMP-07).
//! - [`watch`]: the title-bar chip's phases as a reducer, and its texts (BB-COMP-10/11/13).
//! - [`io`]: checking, downloading, installing with rollback, leftovers, processes in use (BB-COMP-07..10).
//! - [`registry`]: `%LOCALAPPDATA%\BO3ModTools`, the install hash and `blackbird.json` (BB-COMP-01/02, BB-DRAG-06).
//! - [`scan`]: Tools > Components' rows and the "Use directly" verdict (BB-COMP-03..05).

pub mod contract;
mod install;
pub mod io;
mod journal;
pub mod registry;
pub mod scan;
pub mod spec;
pub mod watch;

pub use contract::{CheckInfo, parse_check};
pub use io::{BusyProbe, ChannelWait, ComponentIo, InUseProbe, ProcessInUse, Wait};
pub use spec::{ComponentFile, ComponentSpec, specs};
pub use watch::{
    ComponentEffect, ComponentEvent, ComponentPhase, ComponentUpdates, ItemState, PollIntervals, ProbePurpose,
    UpdateItem,
};
