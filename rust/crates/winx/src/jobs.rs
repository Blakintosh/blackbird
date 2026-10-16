//! Job objects: a process and every process it starts, as one unit that can be killed together.
//!
//! - A build run gets a job with [`OnClose::Kill`]: cancelling terminates cod2map, the linker and their children
//!   together (BB-BUILD-12), and if Blackbird dies Windows closes the handle and kills the lot.
//! - The game gets a job with [`OnClose::Leave`]: closing Blackbird must not close the game, but Close game still
//!   kills its whole tree (BB-GAME-03).
//!
//! Each job has its own I/O completion port, so [`JobObject::wait_until_empty`] waits on the kernel's "no active
//! processes" notification rather than polling.

use std::os::windows::io::{AsHandle, AsRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::IO::{CreateIoCompletionPort, GetQueuedCompletionStatus, OVERLAPPED};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_ASSOCIATE_COMPLETION_PORT, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectAssociateCompletionPortInformation, JobObjectBasicAccountingInformation, JobObjectBasicProcessIdList,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::SystemServices::JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO;
use windows::Win32::System::Threading::{
    CREATE_SUSPENDED, OpenProcess, OpenThread, PROCESS_SET_QUOTA, PROCESS_TERMINATE, ResumeThread,
    THREAD_SUSPEND_RESUME,
};
use windows::core::{HRESULT, PCWSTR};

use crate::Error;
use crate::handle::{own, raw};

/// What closing the job's last handle (dropping it, or Blackbird exiting) does to its processes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnClose {
    /// `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`: everything in the job dies. For build runs.
    Kill,
    /// The processes keep running. For the game.
    Leave,
}

/// An anonymous job object with its own completion port.
#[derive(Debug)]
pub struct JobObject {
    job: OwnedHandle,
    port: OwnedHandle,
}

/// Room for the process-id list; the kernel reports `ERROR_MORE_DATA` past it.
const MAX_LISTED: usize = 1024;

#[repr(C)]
struct ProcessIdList {
    assigned: u32,
    listed: u32,
    ids: [usize; MAX_LISTED],
}

impl JobObject {
    /// Creates an empty job.
    pub fn new(on_close: OnClose) -> Result<Self, Error> {
        // SAFETY: an anonymous job with default security; the handle is owned from here on.
        let job =
            own(unsafe { CreateJobObjectW(None, PCWSTR::null()) }.map_err(|e| Error::win("CreateJobObjectW", &e))?);

        if on_close == OnClose::Kill {
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: the struct matches the information class and outlives the call.
            unsafe { set_info(&job, JobObjectExtendedLimitInformation, &limits) }?;
        }

        // SAFETY: creates a fresh completion port not tied to any file.
        let port = own(unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, None, 0, 1) }
            .map_err(|e| Error::win("CreateIoCompletionPort", &e))?);
        let assoc =
            JOBOBJECT_ASSOCIATE_COMPLETION_PORT { CompletionKey: std::ptr::null_mut(), CompletionPort: raw(&port) };
        // SAFETY: the struct matches the information class and outlives the call.
        unsafe { set_info(&job, JobObjectAssociateCompletionPortInformation, &assoc) }?;

        Ok(Self { job, port })
    }

    /// Adds a running process (and so every process it starts from now on) to the job. Processes it started before
    /// joining stay outside; [`JobObject::spawn`] avoids that race.
    pub fn assign(&self, process: impl AsHandle) -> Result<(), Error> {
        let process = HANDLE(process.as_handle().as_raw_handle());
        // SAFETY: both handles are live for the call; the process handle needs PROCESS_SET_QUOTA|TERMINATE, which
        // handles from std::process::Child and `assign_pid` have.
        unsafe { AssignProcessToJobObject(raw(&self.job), process) }
            .map_err(|e| Error::win("AssignProcessToJobObject", &e))
    }

    /// [`JobObject::assign`] by process id, for processes Blackbird didn't start (the game, started by Steam).
    pub fn assign_pid(&self, pid: u32) -> Result<(), Error> {
        // SAFETY: plain open by id; the handle is owned and closed on return.
        let process = own(unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, pid) }
            .map_err(|e| Error::win("OpenProcess", &e))?);
        self.assign(&process)
    }

    /// Spawns `command` suspended, adds it to the job, then lets it run, so even its earliest children are in the
    /// job. `creation_flags` are the caller's own (e.g. `CREATE_NO_WINDOW`); `CREATE_SUSPENDED` is added. If the
    /// process can't be added or resumed it's killed and the error returned.
    pub fn spawn(&self, command: &mut Command, creation_flags: u32) -> Result<Child, Error> {
        let mut child = command
            .creation_flags(creation_flags | CREATE_SUSPENDED.0)
            .spawn()
            .map_err(|e| Error::io("CreateProcessW", &e))?;
        if let Err(e) = self.assign(&child).and_then(|()| resume_threads(child.id())) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        Ok(child)
    }

    /// Kills every process in the job, with `exit_code`.
    pub fn terminate(&self, exit_code: u32) -> Result<(), Error> {
        // SAFETY: the job handle is live and has JOB_OBJECT_TERMINATE (we created it).
        unsafe { TerminateJobObject(raw(&self.job), exit_code) }.map_err(|e| Error::win("TerminateJobObject", &e))
    }

    /// How many processes in the job are still running.
    pub fn active_processes(&self) -> Result<u32, Error> {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: the struct matches the information class and is ours to write.
        unsafe { query_info(&self.job, JobObjectBasicAccountingInformation, &mut info) }?;
        Ok(info.ActiveProcesses)
    }

    /// The ids of the job's running processes.
    pub fn process_ids(&self) -> Result<Vec<u32>, Error> {
        let mut list = Box::new(ProcessIdList { assigned: 0, listed: 0, ids: [0; MAX_LISTED] });
        // SAFETY: `ProcessIdList` has JOBOBJECT_BASIC_PROCESS_ID_LIST's layout with a longer tail, and its size is
        // what's passed, so the kernel writes within it.
        unsafe { query_info(&self.job, JobObjectBasicProcessIdList, &mut *list) }?;
        let listed = (list.listed as usize).min(MAX_LISTED);
        #[allow(clippy::cast_possible_truncation)]
        Ok(list.ids[..listed].iter().map(|&id| id as u32).collect())
    }

    /// Blocks until the job has no running processes, or `timeout` passes (`None` waits for ever). Returns whether
    /// it emptied. An empty job (nothing assigned yet, or everything already exited) returns `true` at once. The
    /// count drops during process rundown, so a process object can signal a moment after this returns: wait on the
    /// `Child` too when its exit code matters.
    pub fn wait_until_empty(&self, timeout: Option<Duration>) -> Result<bool, Error> {
        let deadline = timeout.map(|t| Instant::now() + t);
        loop {
            // Checked each time round: a notification can be stale, from before a later process joined.
            if self.active_processes()? == 0 {
                return Ok(true);
            }
            let wait_ms = match deadline {
                None => u32::MAX, // INFINITE
                Some(deadline) => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    u32::try_from(left.as_millis()).unwrap_or(u32::MAX - 1)
                }
            };
            let (mut message, mut key, mut overlapped) = (0u32, 0usize, std::ptr::null_mut::<OVERLAPPED>());
            // SAFETY: the port is live and the three out-parameters are ours.
            let got = unsafe {
                GetQueuedCompletionStatus(raw(&self.port), &raw mut message, &raw mut key, &raw mut overlapped, wait_ms)
            };
            match got {
                Ok(()) if message == JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO => {} // re-checked at the top
                Ok(()) => {}
                Err(e) if e.code() == HRESULT::from_win32(WAIT_TIMEOUT.0) => {
                    return Ok(self.active_processes()? == 0);
                }
                Err(e) => return Err(Error::win("GetQueuedCompletionStatus", &e)),
            }
        }
    }
}

/// Sets one fixed-size information class on a job.
///
/// # Safety
/// `T` must be the structure `class` expects.
unsafe fn set_info<T>(
    job: &OwnedHandle,
    class: windows::Win32::System::JobObjects::JOBOBJECTINFOCLASS,
    info: &T,
) -> Result<(), Error> {
    #[allow(clippy::cast_possible_truncation)]
    let size = size_of::<T>() as u32;
    // SAFETY: the caller guarantees `T` matches `class`; `info` is valid for `size` bytes.
    unsafe { SetInformationJobObject(raw(job), class, std::ptr::from_ref(info).cast(), size) }
        .map_err(|e| Error::win("SetInformationJobObject", &e))
}

/// Queries one information class into `info`.
///
/// # Safety
/// `T` must be the structure `class` expects (or a larger layout-compatible one for variable-length classes).
unsafe fn query_info<T>(
    job: &OwnedHandle,
    class: windows::Win32::System::JobObjects::JOBOBJECTINFOCLASS,
    info: &mut T,
) -> Result<(), Error> {
    #[allow(clippy::cast_possible_truncation)]
    let size = size_of::<T>() as u32;
    // SAFETY: the caller guarantees `T` matches `class`; `info` is writable for `size` bytes.
    unsafe { QueryInformationJobObject(Some(raw(job)), class, std::ptr::from_mut(info).cast(), size, None) }
        .map_err(|e| Error::win("QueryInformationJobObject", &e))
}

/// Resumes the threads of a process created suspended (it has exactly one).
fn resume_threads(pid: u32) -> Result<(), Error> {
    // SAFETY: a thread snapshot of the system; the handle is owned and closed on return.
    let snapshot = own(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }
        .map_err(|e| Error::win("CreateToolhelp32Snapshot", &e))?);
    #[allow(clippy::cast_possible_truncation)]
    let mut entry = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
    let mut resumed = 0;
    // SAFETY: `entry.dwSize` is set and the snapshot is live.
    let mut more = unsafe { Thread32First(raw(&snapshot), &raw mut entry) }.is_ok();
    while more {
        if entry.th32OwnerProcessID == pid {
            // SAFETY: plain open by id; the handle is owned and closed at the end of this block.
            let thread = own(unsafe { OpenThread(THREAD_SUSPEND_RESUME, false, entry.th32ThreadID) }
                .map_err(|e| Error::win("OpenThread", &e))?);
            // SAFETY: the handle has THREAD_SUSPEND_RESUME.
            if unsafe { ResumeThread(raw(&thread)) } == u32::MAX {
                return Err(Error::last("ResumeThread"));
            }
            resumed += 1;
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(raw(&snapshot), &raw mut entry) }.is_ok();
    }
    if resumed == 0 {
        return Err(Error::invalid_input("ResumeThread", format!("process {pid} has no threads")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::WAIT_OBJECT_0;
    use windows::Win32::System::Threading::{PROCESS_SYNCHRONIZE, WaitForSingleObject};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// `cmd` that starts a long `ping` grandchild.
    fn cmd_with_grandchild() -> Command {
        let mut cmd = Command::new("cmd");
        cmd.raw_arg("/c ping -n 30 127.0.0.1 >nul");
        cmd
    }

    /// Waits (on the job's own port, no sleeping) until it holds at least `n` processes.
    fn wait_for_processes(job: &JobObject, n: usize) -> Vec<u32> {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let ids = job.process_ids().unwrap();
            if ids.len() >= n {
                return ids;
            }
            assert!(Instant::now() < deadline, "the job never reached {n} processes");
            job.wait_until_empty(Some(Duration::from_millis(50))).unwrap();
        }
    }

    fn open_sync(pid: u32) -> OwnedHandle {
        // SAFETY: plain open by id; the handle is owned.
        own(unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }.unwrap())
    }

    /// Whether the process exits within a few seconds. The job's active count drops during process rundown,
    /// slightly before the process object is signalled, so this waits rather than polls once.
    fn exits(process: &OwnedHandle) -> bool {
        // SAFETY: a live handle with SYNCHRONIZE.
        let state = unsafe { WaitForSingleObject(raw(process), 5_000) };
        state == WAIT_OBJECT_0
    }

    #[test]
    fn bb_build_12_terminate_kills_the_whole_tree() {
        let job = JobObject::new(OnClose::Kill).unwrap();
        let mut child = job.spawn(&mut cmd_with_grandchild(), CREATE_NO_WINDOW).unwrap();
        let pids = wait_for_processes(&job, 2);
        assert!(pids.contains(&child.id()));
        let handles: Vec<OwnedHandle> = pids.iter().map(|&pid| open_sync(pid)).collect();

        job.terminate(7).unwrap();

        assert!(job.wait_until_empty(Some(Duration::from_secs(10))).unwrap());
        assert!(handles.iter().all(exits), "every process in the tree is gone");
        assert_eq!(child.wait().unwrap().code(), Some(7));
        assert_eq!(job.active_processes().unwrap(), 0);
    }

    #[test]
    fn bb_build_12_dropping_a_kill_job_kills_the_tree() {
        let job = JobObject::new(OnClose::Kill).unwrap();
        let mut child = job.spawn(&mut cmd_with_grandchild(), CREATE_NO_WINDOW).unwrap();
        let handles: Vec<OwnedHandle> = wait_for_processes(&job, 2).into_iter().map(open_sync).collect();

        drop(job);

        child.wait().unwrap();
        assert!(handles.iter().all(exits), "every process in the tree is gone");
    }

    #[test]
    fn bb_game_03_leave_job_survives_close_but_terminates_by_pid() {
        let mut game = Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();

        // Closing Blackbird (dropping the job) leaves the game running.
        let job = JobObject::new(OnClose::Leave).unwrap();
        job.assign_pid(game.id()).unwrap();
        drop(job);
        assert!(game.try_wait().unwrap().is_none());

        // Close game: a second job over the same process kills it.
        let job = JobObject::new(OnClose::Leave).unwrap();
        job.assign_pid(game.id()).unwrap();
        assert_eq!(job.process_ids().unwrap(), vec![game.id()]);
        job.terminate(1).unwrap();
        assert_eq!(game.wait().unwrap().code(), Some(1));
        assert!(job.wait_until_empty(Some(Duration::from_secs(5))).unwrap());
    }

    #[test]
    fn empty_job_is_empty_at_once() {
        let job = JobObject::new(OnClose::Kill).unwrap();
        assert!(job.wait_until_empty(Some(Duration::ZERO)).unwrap());
        assert!(job.process_ids().unwrap().is_empty());
    }
}
