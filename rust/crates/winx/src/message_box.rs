//! The native message box, for the one place Blackbird can't draw its own UI: the crash path (BB-BOOT-04).

use std::ffi::OsStr;

use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_TASKMODAL, MessageBoxW};
use windows::core::PCWSTR;

use crate::Error;
use crate::handle::wide;

/// Shows an error box with no owner window (`MB_ICONERROR | MB_TASKMODAL`, as `Program.ReportFatal` does) and blocks
/// until it's dismissed. Showing it once per run is the caller's job.
pub fn show_fatal_error(caption: &str, text: &str) -> Result<(), Error> {
    let text = wide("MessageBoxW", OsStr::new(text))?;
    let caption = wide("MessageBoxW", OsStr::new(caption))?;
    // SAFETY: both strings are null-terminated and outlive the call.
    let result =
        unsafe { MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(caption.as_ptr()), MB_ICONERROR | MB_TASKMODAL) };
    if result.0 == 0 { Err(Error::last("MessageBoxW")) } else { Ok(()) }
}
