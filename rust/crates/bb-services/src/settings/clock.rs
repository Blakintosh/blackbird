//! Time, injected so tests can fix it.

use std::time::{Duration, SystemTime};

/// The store's clock: the time a damaged file is stamped with, and the pause before re-reading a file another program
/// has open.
pub trait Clock: Send + Sync {
    fn now(&self) -> SystemTime;

    /// Waits before a retry. Tests make this return at once.
    fn pause(&self, duration: Duration);
}

/// The real clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> SystemTime {
        SystemTime::now()
    }

    fn pause(&self, duration: Duration) {
        // Only the load path pauses, once, before the app has a window; a spurious early wake just retries sooner.
        std::thread::park_timeout(duration);
    }
}

/// `DateTime.Now:yyyyMMdd-HHmmss`, the stamp on a damaged file kept for recovery.
pub(crate) fn local_stamp(at: SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(at).format("%Y%m%d-%H%M%S").to_string()
}

/// `d MMM yyyy, HH:mm`, as the restored-backup message shows the backup's time.
pub(crate) fn local_display(at: SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(at).format("%-d %b %Y, %H:%M").to_string()
}
