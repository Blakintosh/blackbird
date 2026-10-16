//! One Blackbird per user session: two would race each other's settings and build logs (BB-BOOT-03).
//!
//! The first instance holds a named mutex for its lifetime. A second launch finds it taken, brings the first
//! instance's window to the front and exits.

use std::ffi::OsStr;
use std::os::windows::io::OwnedHandle;

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SW_RESTORE,
    SetForegroundWindow, ShowWindow,
};
use windows::core::{BOOL, PCWSTR};

use crate::Error;
use crate::handle::{own, wide};
use crate::processes::pids_by_name;

/// Blackbird's mutex name, from `Program.SingleInstanceMutexName`.
pub const BLACKBIRD_MUTEX: &str = r"Local\Blackbird.SingleInstance";

/// The result of [`acquire`].
#[derive(Debug)]
pub enum Instance {
    /// This is the first instance. Keep the guard alive for the life of the process.
    First(InstanceGuard),
    /// Another process already holds the mutex.
    AlreadyRunning,
}

/// Holds the named mutex; dropping it lets the next launch be first.
#[derive(Debug)]
pub struct InstanceGuard {
    _mutex: OwnedHandle,
}

/// Creates (and initially owns) the named mutex `name`, as `new Mutex(initiallyOwned: true, name, out isFirst)` does.
pub fn acquire(name: &str) -> Result<Instance, Error> {
    let name = wide("CreateMutexW", OsStr::new(name))?;
    // SAFETY: `name` is null-terminated and outlives the call; default security.
    let mutex =
        own(unsafe { CreateMutexW(None, true, PCWSTR(name.as_ptr())) }.map_err(|e| Error::win("CreateMutexW", &e))?);
    // SAFETY: reads this thread's last error, which CreateMutexW just set; nothing ran in between.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return Ok(Instance::AlreadyRunning);
    }
    Ok(Instance::First(InstanceGuard { _mutex: mutex }))
}

/// Brings the instance that's already running to the front, as `Program.ActivateRunningInstance` does: the first
/// other process with this exe's name that has a main window gets restored if minimised and focused. Returns whether
/// a window was found; with none (the other instance has no window yet, or is exiting) this does nothing.
pub fn activate_running_instance() -> bool {
    let Some(name) = std::env::current_exe().ok().and_then(|exe| exe.file_stem().map(OsStr::to_os_string)) else {
        return false;
    };
    let Ok(pids) = pids_by_name(&name.to_string_lossy()) else {
        return false;
    };
    let me = std::process::id();
    for pid in pids.into_iter().filter(|&pid| pid != me) {
        if let Some(window) = main_window(pid) {
            // SAFETY: plain calls on a window handle; a window that closed in the meantime just makes them fail.
            unsafe {
                if IsIconic(window).as_bool() {
                    let _ = ShowWindow(window, SW_RESTORE);
                }
                let _ = SetForegroundWindow(window);
            }
            return true;
        }
    }
    false
}

/// .NET's `Process.MainWindowHandle`: the first top-level window, in z-order, that belongs to `pid`, is visible and
/// has no owner.
fn main_window(pid: u32) -> Option<HWND> {
    struct Search {
        pid: u32,
        found: Option<HWND>,
    }

    extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` is the `&mut Search` passed to EnumWindows below, alive for the whole enumeration.
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        let mut owner_pid = 0u32;
        // SAFETY: plain queries on a window handle EnumWindows gave us.
        let is_main = unsafe {
            GetWindowThreadProcessId(hwnd, Some(&raw mut owner_pid));
            owner_pid == search.pid
                && GetWindow(hwnd, GW_OWNER).is_err() // Err = no owner
                && IsWindowVisible(hwnd).as_bool()
        };
        if is_main {
            search.found = Some(hwnd);
            return BOOL(0); // stop
        }
        BOOL(1)
    }

    let mut search = Search { pid, found: None };
    // SAFETY: `visit` only dereferences `lparam` as the `Search` that lives on this frame until EnumWindows returns.
    // EnumWindows reports an error when the callback stops it early, so its result is ignored.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut search as isize)) };
    search.found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_boot_03_second_acquire_sees_the_first() {
        let name = format!(r"Local\winx.test.{}.{:?}", std::process::id(), std::thread::current().id());
        let first = acquire(&name).unwrap();
        assert!(matches!(first, Instance::First(_)));
        assert!(matches!(acquire(&name).unwrap(), Instance::AlreadyRunning));
        drop(first);
        assert!(matches!(acquire(&name).unwrap(), Instance::First(_)));
    }

    #[test]
    fn bb_boot_03_nothing_to_activate_without_another_window() {
        // The test binary has no other instance with a window.
        assert!(!activate_running_instance());
    }
}
