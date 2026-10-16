//! Sending files and folders to the Recycle Bin through the shell, the way Explorer does (BB-OPS-06).
//!
//! When something is too big for the Recycle Bin, Windows asks before deleting it for good. If the user says no,
//! nothing is deleted and the call reports [`RecycleOutcome::Declined`].

use std::fmt;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::{FO_DELETE, SHFILEOPSTRUCTW, SHFileOperationW};
use windows::core::PCWSTR;

// The flags `RecycleBin.Send` passes, as plain u16s like the C# (the `windows` constants are u32-typed).
const FOF_SILENT: u16 = 0x0004;
const FOF_NOCONFIRMATION: u16 = 0x0010;
const FOF_ALLOWUNDO: u16 = 0x0040;
const FOF_NOERRORUI: u16 = 0x0400; // failures come back as `RecycleError::Shell`, shown by the caller
const FOF_WANTNUKEWARNING: u16 = 0x4000;
const ERROR_CANCELLED: i32 = 0x4C7;

/// What happened to the paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecycleOutcome {
    /// Everything is in the Recycle Bin (or there was nothing to send).
    Recycled,
    /// The user declined a permanent-delete warning, so nothing was deleted.
    Declined,
}

/// Why the paths couldn't be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecycleError {
    /// The shell resolves relative paths against the current directory, which could be anywhere.
    NotFullPath(PathBuf),
    /// `SHFileOperationW` failed with this code.
    Shell(i32),
    /// The STA thread couldn't be started or died.
    Thread(String),
}

impl fmt::Display for RecycleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFullPath(path) => write!(f, "Only full paths can go to the Recycle Bin: '{}'.", path.display()),
            Self::Shell(code) => write!(f, "Windows couldn't move it to the Recycle Bin (error 0x{code:X})."),
            Self::Thread(why) => write!(f, "Windows couldn't move it to the Recycle Bin ({why})."),
        }
    }
}

impl std::error::Error for RecycleError {}

/// Moves `paths` to the Recycle Bin in one shell operation, on a short-lived STA thread (the shell's file operations
/// need one). Blocks until the shell is done, so call it off the UI thread (`smol::unblock`).
pub fn send_to_recycle_bin<P: AsRef<Path>>(paths: &[P]) -> Result<RecycleOutcome, RecycleError> {
    if paths.is_empty() {
        return Ok(RecycleOutcome::Recycled);
    }

    // Null-separated, double-null-terminated.
    let mut from: Vec<u16> = Vec::new();
    for path in paths {
        let path = path.as_ref();
        if !path.is_absolute() {
            return Err(RecycleError::NotFullPath(path.to_path_buf()));
        }
        let start = from.len();
        from.extend(path.as_os_str().encode_wide());
        if from[start..].contains(&0) {
            return Err(RecycleError::NotFullPath(path.to_path_buf()));
        }
        from.push(0);
    }
    from.push(0);

    std::thread::Builder::new()
        .name("Recycle Bin".into())
        .spawn(move || on_sta_thread(&from))
        .map_err(|e| RecycleError::Thread(e.to_string()))?
        .join()
        .map_err(|_| RecycleError::Thread("the Recycle Bin thread stopped".into()))?
}

fn on_sta_thread(from: &[u16]) -> Result<RecycleOutcome, RecycleError> {
    // SAFETY: this thread was just created and has no apartment yet; it's balanced by CoUninitialize below.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let result = shell_delete(from);
    if com.is_ok() {
        // SAFETY: pairs the successful CoInitializeEx on this same thread.
        unsafe { CoUninitialize() };
    }
    result
}

fn shell_delete(from: &[u16]) -> Result<RecycleOutcome, RecycleError> {
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOF_SILENT | FOF_NOERRORUI,
        ..Default::default()
    };
    // SAFETY: `op` is fully initialised, `pFrom` is double-null-terminated and outlives the call, and `pTo`, the
    // progress title and the window are null, which FO_DELETE allows.
    let result = unsafe { SHFileOperationW(&raw mut op) };
    if op.fAnyOperationsAborted.as_bool() || result == ERROR_CANCELLED {
        return Ok(RecycleOutcome::Declined);
    }
    if result != 0 {
        return Err(RecycleError::Shell(result));
    }
    Ok(RecycleOutcome::Recycled)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn scratch(name: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        std::env::temp_dir().join(format!("winx-{name}-{}-{nanos}", std::process::id()))
    }

    #[test]
    fn bb_ops_06_file_and_folder_leave_the_disk() {
        let file = scratch("file.txt");
        std::fs::write(&file, b"recycle me").unwrap();
        let folder = scratch("folder");
        std::fs::create_dir_all(folder.join("inner")).unwrap();
        std::fs::write(folder.join("inner").join("a.txt"), b"a").unwrap();

        let outcome = send_to_recycle_bin(&[&file, &folder]).unwrap();

        assert_eq!(outcome, RecycleOutcome::Recycled);
        assert!(!file.exists());
        assert!(!folder.exists());
    }

    #[test]
    fn bb_ops_06_relative_paths_are_refused() {
        let err = send_to_recycle_bin(&["relative.txt"]).unwrap_err();
        assert_eq!(err, RecycleError::NotFullPath(PathBuf::from("relative.txt")));
    }

    #[test]
    fn nothing_to_send_is_recycled() {
        let none: [&Path; 0] = [];
        assert_eq!(send_to_recycle_bin(&none).unwrap(), RecycleOutcome::Recycled);
    }
}
