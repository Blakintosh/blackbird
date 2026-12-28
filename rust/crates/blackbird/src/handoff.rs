//! `--install-module <zip>`: BO3 Mod Tools Setup's "Continue with Blackbird" hands a module release over. Setup saves
//! the release to `%LOCALAPPDATA%\BO3ModTools\handoff\<release>-<version>.zip` and starts
//! `<BO3>\bin\modlauncher.exe --install-module <zip>`. Blackbird opens Tools > Modules with that ZIP inspected and
//! waits for the user's Install: nothing installs without it.
//!
//! Boot leaves the path in Blackbird's data folder (`bb_services::handoff`), so it reaches the window the same way
//! whether this start shows it or a Blackbird already running does (this start then brings that one to the front and
//! exits). The window takes it once the install is known, and whenever it's activated.

use std::ffi::OsString;
use std::path::PathBuf;

pub const FLAG: &str = "--install-module";

/// The ZIP named by `--install-module <path>` (or `--install-module=<path>`), program name excluded. The path is
/// checked when the dialog opens, so a missing or broken one is shown there rather than dropped here. A flag with no
/// path is ignored; with several, the last wins.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Option<PathBuf> {
    let mut args = args.into_iter();
    let mut found = None;
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy();
        if text.eq_ignore_ascii_case(FLAG) {
            if let Some(path) = args.next().filter(|p| !p.is_empty()) {
                found = Some(PathBuf::from(path));
            }
        } else if let Some((flag, path)) = text.split_once('=')
            && flag.eq_ignore_ascii_case(FLAG)
        {
            let path = path.trim_matches('"');
            if !path.is_empty() {
                found = Some(PathBuf::from(path));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_flag_names_the_zip() {
        let zip = r"C:\Users\me\AppData\Local\BO3ModTools\handoff\weapon-tech-0.1.1.zip";
        assert_eq!(parse(args(&["--install-module", zip])), Some(PathBuf::from(zip)));
        assert_eq!(parse(args(&["--INSTALL-MODULE", zip])), Some(PathBuf::from(zip)));
        assert_eq!(parse(args(&[&format!("--install-module={zip}")])), Some(PathBuf::from(zip)));
        assert_eq!(parse(args(&[&format!("--install-module=\"{zip}\"")])), Some(PathBuf::from(zip)));
        // Paths with spaces arrive as one argument.
        assert_eq!(
            parse(args(&["--install-module", r"D:\Steam Library\x.zip"])),
            Some(PathBuf::from(r"D:\Steam Library\x.zip"))
        );
        // Other flags around it are left alone; the last one wins.
        assert_eq!(
            parse(args(&["--foo", "--install-module", "a.zip", "--install-module", "b.zip"])),
            Some(PathBuf::from("b.zip"))
        );
    }

    #[test]
    fn no_flag_or_no_path_means_no_handoff() {
        assert_eq!(parse(args(&[])), None);
        assert_eq!(parse(args(&["--install-module"])), None);
        assert_eq!(parse(args(&["--install-module", ""])), None);
        assert_eq!(parse(args(&["--install-module="])), None);
        assert_eq!(parse(args(&["install-module", "a.zip"])), None);
        assert_eq!(parse(args(&["--install-modules", "a.zip"])), None);
    }
}
