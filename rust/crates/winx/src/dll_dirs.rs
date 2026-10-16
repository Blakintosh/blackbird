//! DLL search hardening (BB-BOOT-01).
//!
//! Blackbird ships as `<BO3>\bin\modlauncher.exe`, and installs often keep other copies of `dxgi.dll` and
//! `d3d11.dll` there for the Mod Tools (DXVK, or old Windows 10 builds). Rendering through those crashes, so the
//! process's default search skips the exe folder: System32 plus directories added with `AddDllDirectory`.
//! Libraries loaded by full path (`steam_api64.dll`) are unaffected. Call this first thing in `main`.

use windows::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_SYSTEM32, LOAD_LIBRARY_SEARCH_USER_DIRS, SetDefaultDllDirectories,
};

use crate::Error;

/// `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_USER_DIRS)`, as `Program.Main` does.
pub fn harden_dll_search() -> Result<(), Error> {
    // SAFETY: takes only flags; it changes process-wide loader state, which is its purpose.
    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_USER_DIRS) }
        .map_err(|e| Error::win("SetDefaultDllDirectories", &e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_boot_01_harden_dll_search_succeeds() {
        harden_dll_search().unwrap();
        // System DLLs still resolve by name afterwards.
        // SAFETY: a static, null-terminated name.
        let module = unsafe { windows::Win32::System::LibraryLoader::LoadLibraryW(windows::core::w!("version.dll")) };
        assert!(module.is_ok());
    }
}
