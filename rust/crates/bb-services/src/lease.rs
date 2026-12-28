//! Who is using the Mod Tools now. A build, an upload and each kind of install take the lease before they start and
//! hold it until they end, wherever they run, so none of them changes files under another.
//!
//! It is this Blackbird's own. BO3 Mod Tools Setup has a lock too, which a module change holds and a build looks at
//! before it starts; a build doesn't hold it, because Setup's own reads wait on it and would hang for as long as the
//! build runs.

use std::sync::{Arc, Mutex, PoisonError};

use bb_updates::components::BusyProbe;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    Build,
    Upload,
    Modules,
    Packages,
    Components,
    /// Renaming, copying, deleting or cleaning a project.
    Project,
}

impl Work {
    /// "a build is running", for the middle of a sentence.
    pub fn phrase(self) -> &'static str {
        match self {
            Work::Build => "a build is running",
            Work::Upload => "a Workshop upload is running",
            Work::Modules => "a module is being installed or removed",
            Work::Packages => "a package is being checked or installed",
            Work::Components => "an update is being installed",
            Work::Project => "a project's files are being changed",
        }
    }

    /// What to wait for, on its own.
    pub fn wait(self) -> &'static str {
        match self {
            Work::Build => "Wait for the build to finish.",
            Work::Upload => "Wait for the Workshop upload to finish.",
            Work::Modules => "Wait for the module to finish installing.",
            Work::Packages => "Wait for the package to finish installing.",
            Work::Components => "Wait for the update to finish installing.",
            Work::Project => "Wait for the project's files to finish changing.",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ToolsLease(Arc<Mutex<Option<Work>>>);

/// The Mod Tools are yours until this drops.
#[derive(Debug)]
pub struct Held(ToolsLease);

impl ToolsLease {
    fn slot(&self) -> std::sync::MutexGuard<'_, Option<Work>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the lease, or says what has it.
    pub fn take(&self, work: Work) -> Result<Held, Work> {
        let mut slot = self.slot();
        match *slot {
            Some(other) => Err(other),
            None => {
                *slot = Some(work);
                Ok(Held(self.clone()))
            }
        }
    }

    pub fn current(&self) -> Option<Work> {
        *self.slot()
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        *self.0.slot() = None;
    }
}

impl BusyProbe for ToolsLease {
    fn busy_reason(&self) -> Option<String> {
        self.current().map(|w| w.phrase().to_string())
    }

    fn reserve(&self) -> Result<Box<dyn std::any::Any + Send>, String> {
        self.take(Work::Components).map(|held| Box::new(held) as _).map_err(|w| w.phrase().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_comp_10_one_kind_of_work_has_the_tools_at_a_time() {
        let lease = ToolsLease::default();
        let build = lease.take(Work::Build).unwrap();
        assert_eq!(lease.take(Work::Modules).unwrap_err(), Work::Build);
        assert_eq!(lease.reserve().unwrap_err(), "a build is running");
        drop(build);
        // A worker that panics gives it back.
        let worker = lease.clone();
        std::thread::spawn(move || {
            let _held = worker.take(Work::Packages).unwrap();
            std::panic::resume_unwind(Box::new(()));
        })
        .join()
        .unwrap_err();
        assert_eq!(lease.current(), None);
    }
}
