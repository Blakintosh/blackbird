//! Whether Windows will draw Mica behind the window (BB-BOOT-06). C# asks for Mica and goes see-through only once
//! Windows grants it; it isn't granted before Windows 11 (build 22000) or with Settings > Personalization >
//! Colors > Transparency effects off, and then the window keeps its solid theme colour.

/// The first Windows 11 build.
pub const MICA_FIRST_BUILD: u32 = 22_000;

/// The rule: Windows 11 or later, and transparency effects not turned off (missing means on).
pub fn mica_allowed(build: Option<u32>, transparency_effects: Option<u32>) -> bool {
    build.is_some_and(|b| b >= MICA_FIRST_BUILD) && transparency_effects != Some(0)
}

/// Reads this machine's build and transparency setting.
#[cfg(windows)]
pub fn mica_available() -> bool {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    let build = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .and_then(|k| k.get_value::<String, _>("CurrentBuildNumber"))
        .ok()
        .and_then(|b| b.trim().parse().ok());
    let transparency = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|k| k.get_value::<u32, _>("EnableTransparency"))
        .ok();
    mica_allowed(build, transparency)
}

#[cfg(not(windows))]
pub fn mica_available() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_boot_06_mica_needs_windows_11_and_transparency() {
        assert!(mica_allowed(Some(26_200), Some(1)));
        assert!(mica_allowed(Some(22_000), None));
        assert!(!mica_allowed(Some(19_045), Some(1)), "Windows 10 keeps the solid colour");
        assert!(!mica_allowed(Some(26_200), Some(0)), "transparency effects off");
        assert!(!mica_allowed(None, Some(1)));
    }
}
