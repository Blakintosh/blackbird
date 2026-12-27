//! Asset packages (`.harvest`): read, check, install and remove them. See this crate's README.
//!
//! Every function here blocks on the disk: call them from background tasks, never the UI thread.

mod archive;
mod duplicates;
mod inspect;
mod install;
mod receipt;
mod remove;
#[cfg(test)]
mod tests;

pub use archive::{Activity, PackageInfo, is_package};
pub use duplicates::Duplicate;
pub use inspect::{FileState, Inspection, PackageFile, inspect};
pub use install::{Installed, install, recover};
pub use receipt::{Receipt, installed};
pub use remove::{Removal, remove_installed as remove};
