//! Small owned-handle helpers shared by the modules.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use windows::Win32::Foundation::HANDLE;

use crate::Error;

/// Takes ownership of a kernel handle a `windows` call just returned, so it's closed on drop.
pub(crate) fn own(handle: HANDLE) -> OwnedHandle {
    // SAFETY: callers pass a valid handle they own (fresh from a successful Create*/Open* call), and nothing else
    // closes it, so `OwnedHandle` becomes its sole owner.
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}

/// The `windows` view of a handle we hold.
pub(crate) fn raw(handle: &impl AsRawHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

/// A null-terminated UTF-16 copy of `s`. Interior NULs are refused: Windows would silently truncate at them.
pub(crate) fn wide(op: &'static str, s: &OsStr) -> Result<Vec<u16>, Error> {
    let mut out: Vec<u16> = s.encode_wide().collect();
    if out.contains(&0) {
        return Err(Error::invalid_input(op, format!("{} contains a NUL character", s.to_string_lossy())));
    }
    out.push(0);
    Ok(out)
}
