//! The one error type for failed Win32 calls.

use std::fmt;

/// A Win32 call that failed: which operation, and the `HRESULT` Windows gave back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    op: &'static str,
    code: i32,
    message: String,
}

impl Error {
    /// What was being attempted, e.g. `"CreateJobObjectW"`.
    pub fn op(&self) -> &'static str {
        self.op
    }

    /// The `HRESULT` (Win32 errors are wrapped as `0x8007xxxx`).
    pub fn code(&self) -> i32 {
        self.code
    }

    pub(crate) fn win(op: &'static str, error: &windows::core::Error) -> Self {
        Self { op, code: error.code().0, message: error.message() }
    }

    /// The calling thread's last error, for APIs that report failure through `GetLastError`.
    pub(crate) fn last(op: &'static str) -> Self {
        Self::win(op, &windows::core::Error::from_thread())
    }

    pub(crate) fn io(op: &'static str, error: &std::io::Error) -> Self {
        let code = error.raw_os_error().map_or(windows::Win32::Foundation::E_FAIL.0, |c| {
            // Raw OS errors from std are Win32 codes; reinterpreting the bits matches HRESULT_FROM_WIN32.
            #[allow(clippy::cast_sign_loss)]
            windows::core::HRESULT::from_win32(c as u32).0
        });
        Self { op, code, message: error.to_string() }
    }

    pub(crate) fn invalid_input(op: &'static str, message: impl Into<String>) -> Self {
        Self { op, code: windows::Win32::Foundation::E_INVALIDARG.0, message: message.into() }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} failed (0x{:08X})", self.op, self.code)?;
        if !self.message.is_empty() {
            write!(f, ": {}", self.message.trim_end())?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {}
