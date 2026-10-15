//! Chase: the agent harness. See docs/rust/chase.md.
//!
//! The probe runs inside a debug build. It reads GPUI Kit's observation registry (every element that
//! called `.test_support()`), renders the window to an image, and dispatches input through GPUI's own
//! event path. The `chase` binary is the client.

pub mod protocol;

#[cfg(feature = "probe")]
pub mod probe;
