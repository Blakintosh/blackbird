//! Asset packages (`.zip`): read, check, install and remove them. See this crate's README.
//!
//! Every function here blocks on the disk: call them from background tasks, never the UI thread.

mod archive;
mod change;
mod duplicates;
mod gdt;
mod inspect;
mod install;
mod plan;
mod state;
#[cfg(test)]
mod tests;

pub use archive::{Activity, PackageInfo, is_package};
pub use inspect::{FileState, Inspection, PackageFile, inspect};
pub use install::{Installed, Outcome, install, installed, recover, remove};
pub use plan::{Duplicate, Prefer, Removal, Shared};
pub use state::Package;
