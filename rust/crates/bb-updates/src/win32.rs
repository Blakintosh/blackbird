//! The few Win32 calls this crate needs that winx doesn't offer: a PE's version resource (`FileVersionInfo`), a
//! process's image path, and waiting for a process to exit. Everything else is std or winx.

/// The strings of an exe's version resource that the component rules read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VersionInfo {
    pub product_name: Option<String>,
    pub product_version: Option<String>,
    pub company_name: Option<String>,
    pub legal_copyright: Option<String>,
}

#[cfg(windows)]
pub use imp::{image_path, version_info, wait_for_exit};

/// Reads and removes an environment variable, so processes started later don't inherit it
/// (`GSCODE_UPDATE_PARENT`: the tools Blackbird starts aren't part of the update). Call it first thing in `main`,
/// before any other thread exists.
// allow: `remove_var` is unsafe since edition 2024 because another thread may read the environment at the same time.
#[allow(unsafe_code)]
pub fn take_env(name: &str) -> Option<String> {
    let value = std::env::var(name).ok().filter(|v| !v.is_empty());
    if value.is_some() {
        // SAFETY: documented as first thing in `main`, before the app starts any thread that reads the environment.
        unsafe { std::env::remove_var(name) };
    }
    value
}

#[cfg(not(windows))]
pub fn version_info(_exe: &std::path::Path) -> Option<VersionInfo> {
    None
}
#[cfg(not(windows))]
pub fn image_path(_pid: u32) -> Option<String> {
    None
}
#[cfg(not(windows))]
pub fn wait_for_exit(_pid: u32, _timeout: std::time::Duration) {}

#[cfg(windows)]
// allow: the Win32 boundary for this crate. Each block carries a SAFETY comment and only safe values leave the module.
#[allow(unsafe_code)]
mod imp {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::time::Duration;

    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        QueryFullProcessImageNameW, WaitForSingleObject,
    };
    use windows::core::{PCWSTR, PWSTR};

    use super::VersionInfo;

    fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
        text.encode_wide().chain(std::iter::once(0)).collect()
    }

    /// Closes the handle on drop.
    struct Owned(HANDLE);
    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: the handle came from a successful OpenProcess and is closed only here.
            drop(unsafe { CloseHandle(self.0) });
        }
    }

    /// `FileVersionInfo.GetVersionInfo(exe)`: the first translation the resource lists, then the code pages .NET
    /// falls back to. None when the file has no version resource.
    pub fn version_info(exe: &Path) -> Option<VersionInfo> {
        let name = wide(exe.as_os_str());
        // SAFETY: `name` is a NUL-terminated UTF-16 path that outlives the call.
        let size = unsafe { GetFileVersionInfoSizeW(PCWSTR(name.as_ptr()), None) };
        if size == 0 {
            return None;
        }
        let mut block = vec![0u8; size as usize];
        // SAFETY: `block` has exactly the `size` bytes the call was told about.
        unsafe { GetFileVersionInfoW(PCWSTR(name.as_ptr()), None, size, block.as_mut_ptr().cast::<c_void>()) }.ok()?;

        let mut pages = Vec::new();
        if let Some(bytes) = query(&block, "\\VarFileInfo\\Translation")
            && bytes.len() >= 4
        {
            let language = u16::from_le_bytes([bytes[0], bytes[1]]);
            let code_page = u16::from_le_bytes([bytes[2], bytes[3]]);
            pages.push(format!("{language:04X}{code_page:04X}"));
        }
        pages.extend(["040904B0", "040904E4", "04090000"].map(String::from));
        let string = |key: &str| {
            pages
                .iter()
                .find_map(|page| query(&block, &format!("\\StringFileInfo\\{page}\\{key}")).map(|b| utf16_string(&b)))
        };
        Some(VersionInfo {
            product_name: string("ProductName"),
            product_version: string("ProductVersion"),
            company_name: string("CompanyName"),
            legal_copyright: string("LegalCopyright"),
        })
    }

    /// The bytes `VerQueryValueW` points at for `sub_block`, copied out of `block`.
    fn query(block: &[u8], sub_block: &str) -> Option<Vec<u8>> {
        let key = wide(std::ffi::OsStr::new(sub_block));
        let mut pointer: *mut c_void = std::ptr::null_mut();
        let mut length = 0u32;
        // SAFETY: `block` is the buffer GetFileVersionInfoW filled; the out-pointers are ours.
        let found =
            unsafe { VerQueryValueW(block.as_ptr().cast(), PCWSTR(key.as_ptr()), &raw mut pointer, &raw mut length) };
        if !found.as_bool() || pointer.is_null() {
            return None;
        }
        let start = (pointer as usize).checked_sub(block.as_ptr() as usize)?;
        // String values are measured in characters, the translation table in bytes.
        let bytes = if sub_block.starts_with("\\StringFileInfo") { length as usize * 2 } else { length as usize };
        block.get(start..start.checked_add(bytes)?.min(block.len())).map(<[u8]>::to_vec)
    }

    fn utf16_string(bytes: &[u8]) -> String {
        let units: Vec<u16> =
            bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
        String::from_utf16_lossy(&units)
    }

    fn open(pid: u32, access: windows::Win32::System::Threading::PROCESS_ACCESS_RIGHTS) -> Option<Owned> {
        // SAFETY: plain open by id; the handle is owned by `Owned` and closed on drop.
        unsafe { OpenProcess(access, false, pid) }.ok().map(Owned)
    }

    /// The full path of process `pid`'s exe, or None when it can't be read (gone, or not ours to inspect).
    pub fn image_path(pid: u32) -> Option<String> {
        let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
        let mut buffer = vec![0u16; 32_768];
        let mut length = u32::try_from(buffer.len()).ok()?;
        // SAFETY: the handle has PROCESS_QUERY_LIMITED_INFORMATION; `length` is the buffer's size in characters.
        unsafe {
            QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &raw mut length)
        }
        .ok()?;
        Some(String::from_utf16_lossy(&buffer[..length as usize]))
    }

    /// Waits up to `timeout` for process `pid` to exit. Returns at once when it is already gone.
    pub fn wait_for_exit(pid: u32, timeout: Duration) {
        let Some(process) = open(pid, PROCESS_SYNCHRONIZE) else { return };
        let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: the handle has SYNCHRONIZE and lives until the wait returns.
        unsafe { WaitForSingleObject(process.0, millis) };
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn bb_comp_04_reads_a_system_exe_version_resource() {
            let info = version_info(Path::new("C:\\Windows\\System32\\cmd.exe")).unwrap();
            assert!(info.product_name.as_deref().unwrap_or("").contains("Windows"), "{info:?}");
            assert!(info.company_name.as_deref().unwrap_or("").contains("Microsoft"), "{info:?}");
            assert!(version_info(Path::new("C:\\nope\\missing.exe")).is_none());
        }

        #[test]
        fn reads_this_process_image_path() {
            let me = image_path(std::process::id()).unwrap();
            let exe = std::env::current_exe().unwrap();
            assert!(me.eq_ignore_ascii_case(&exe.to_string_lossy()), "{me} vs {}", exe.display());
            wait_for_exit(u32::MAX - 1, Duration::from_millis(10));
        }
    }
}
