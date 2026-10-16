//! Finding processes by name and start time.
//!
//! Steam starts the game itself, so after `steam.exe -applaunch` Blackbird looks for a `BlackOps3` process that
//! started after the request (BB-GAME-02). The single-instance check uses the same name lookup (BB-BOOT-03).

use std::os::windows::io::OwnedHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

use crate::Error;
use crate::handle::{own, raw};

/// A process that matched a lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessMatch {
    pub pid: u32,
    pub started: SystemTime,
}

/// The ids of running processes named `name`, like .NET's `Process.GetProcessesByName`: the exe file name without
/// `.exe`, compared case-insensitively, in the system's enumeration order.
pub fn pids_by_name(name: &str) -> Result<Vec<u32>, Error> {
    let wanted = name.to_lowercase();
    let mut pids = Vec::new();
    for_each_process(|pid, exe| {
        let lower = exe.to_lowercase();
        if lower.strip_suffix(".exe").unwrap_or(&lower) == wanted {
            pids.push(pid);
        }
    })?;
    Ok(pids)
}

/// When process `pid` was created.
pub fn start_time(pid: u32) -> Result<SystemTime, Error> {
    // SAFETY: plain open by id; the handle is owned and closed on return.
    let process = own(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .map_err(|e| Error::win("OpenProcess", &e))?);
    start_time_of(&process)
}

fn start_time_of(process: &OwnedHandle) -> Result<SystemTime, Error> {
    let (mut created, mut exited, mut kernel, mut user) =
        (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: the handle has PROCESS_QUERY_LIMITED_INFORMATION and the four FILETIMEs are ours.
    unsafe { GetProcessTimes(raw(process), &raw mut created, &raw mut exited, &raw mut kernel, &raw mut user) }
        .map_err(|e| Error::win("GetProcessTimes", &e))?;
    Ok(filetime_to_system_time(created))
}

/// Processes named `name` (see [`pids_by_name`]) that started at or after `after`, in enumeration order. The C#
/// takes the first. Processes that exit or can't be inspected mid-lookup are skipped.
pub fn started_after(name: &str, after: SystemTime) -> Result<Vec<ProcessMatch>, Error> {
    Ok(pids_by_name(name)?
        .into_iter()
        .filter_map(|pid| start_time(pid).ok().map(|started| ProcessMatch { pid, started }))
        .filter(|m| m.started >= after)
        .collect())
}

fn filetime_to_system_time(ft: FILETIME) -> SystemTime {
    // 100 ns ticks since 1601-01-01; the Unix epoch is this many ticks later.
    const UNIX_EPOCH_TICKS: u64 = 116_444_736_000_000_000;
    let ticks = (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime);
    if ticks >= UNIX_EPOCH_TICKS {
        UNIX_EPOCH + Duration::from_nanos((ticks - UNIX_EPOCH_TICKS).saturating_mul(100))
    } else {
        UNIX_EPOCH - Duration::from_nanos((UNIX_EPOCH_TICKS - ticks).saturating_mul(100))
    }
}

/// Calls `f(pid, exe_file_name)` for every process in a Toolhelp snapshot.
pub(crate) fn for_each_process(mut f: impl FnMut(u32, String)) -> Result<(), Error> {
    // SAFETY: a process snapshot of the whole system; the handle is owned and closed on return.
    let snapshot = own(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }
        .map_err(|e| Error::win("CreateToolhelp32Snapshot", &e))?);
    #[allow(clippy::cast_possible_truncation)]
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    // SAFETY: `entry.dwSize` is set and the snapshot is live.
    let mut more = unsafe { Process32FirstW(raw(&snapshot), &raw mut entry) }.is_ok();
    while more {
        let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
        f(entry.th32ProcessID, String::from_utf16_lossy(&entry.szExeFile[..len]));
        // SAFETY: as above.
        more = unsafe { Process32NextW(raw(&snapshot), &raw mut entry) }.is_ok();
    }
    Ok(())
}

/// Stops this process's stdin, stdout and stderr from being inherited by processes it starts. A launcher whose own
/// output is being captured (`out=$(chase launch app)`) would otherwise hand the capture pipe to a long-lived child,
/// and whoever reads the pipe would wait for that child to exit. Std's `Command` inherits every inheritable handle,
/// not only the three it sets.
pub fn keep_std_handles_private() {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation};
    let handles = [std::io::stdin().as_raw_handle(), std::io::stdout().as_raw_handle(), std::io::stderr().as_raw_handle()];
    for raw in handles {
        if raw.is_null() {
            continue;
        }
        // SAFETY: the handles are this process's own std handles, valid for its lifetime; clearing the inherit
        // flag changes nothing about how this process uses them. A failure (e.g. a console handle) is harmless.
        unsafe {
            SetHandleInformation(HANDLE(raw), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    #[test]
    fn finds_this_process_by_name_and_start_time() {
        let exe = std::env::current_exe().unwrap();
        let name = exe.file_stem().unwrap().to_str().unwrap().to_uppercase();
        let me = std::process::id();
        assert!(pids_by_name(&name).unwrap().contains(&me));
        let started = start_time(me).unwrap();
        assert!(started <= SystemTime::now());
        assert!(started > SystemTime::now() - Duration::from_secs(3600));
    }

    #[test]
    fn bb_game_02_finds_a_process_started_after_the_request() {
        let requested = SystemTime::now();
        let mut child = Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let found = started_after("PING", requested).unwrap();
        let later = started_after("PING", SystemTime::now() + Duration::from_secs(60)).unwrap();
        child.kill().unwrap();
        child.wait().unwrap();

        assert!(found.iter().any(|m| m.pid == child.id()));
        assert!(later.iter().all(|m| m.pid != child.id()));
    }

    #[test]
    fn filetime_epoch_conversion() {
        let ft = FILETIME { dwLowDateTime: 0xD53E_8000, dwHighDateTime: 0x019D_B1DE };
        assert_eq!(filetime_to_system_time(ft), UNIX_EPOCH);
    }
}
