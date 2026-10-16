//! Windows helpers shared by Blackbird and Apex. The only crate besides Titanium's viewport allowed `unsafe`.
//!
//! Each module wraps one Win32 area behind a small safe API:
//!
//! - [`recycle_bin`]: send files and folders to the Recycle Bin (BB-OPS-06).
//! - [`icons`]: an executable's icon as RGBA pixels (BB-TOOL-01).
//! - [`single_instance`]: the named mutex and focusing the first instance (BB-BOOT-03).
//! - [`dll_dirs`]: harden the DLL search path (BB-BOOT-01).
//! - [`jobs`]: job objects, to kill whole process trees (BB-BUILD-12, BB-GAME-03).
//! - [`message_box`]: the native message box for the crash path (BB-BOOT-04).
//! - [`pipes`]: inbound named pipes, for Dragon's progress stream (BB-BUILD-10).
//! - [`processes`]: finding processes by name and start time (BB-GAME-02).

// allow: this crate is the workspace's Win32 boundary. Every call into the `windows` crate is `unsafe`; each block
// carries a `// SAFETY:` comment and nothing unsafe leaks through the public API.
#![allow(unsafe_code)]
#![cfg(windows)]

mod error;
mod handle;

pub mod dll_dirs;
pub mod icons;
pub mod jobs;
pub mod message_box;
pub mod pipes;
pub mod processes;
pub mod recycle_bin;
pub mod single_instance;

pub use error::Error;
