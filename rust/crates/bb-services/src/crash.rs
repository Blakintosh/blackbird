//! `crash.log` (`CrashLog.cs`, BB-BOOT-04): what went wrong, appended under the data folder. Best effort, since
//! nothing is left to report a failure to write it.

use std::io::Write as _;
use std::path::Path;

/// Appends `[yyyy-MM-dd HH:mm:ss] <source>`, the detail, and a blank line.
pub fn write(file: &Path, source: &str, detail: &str) {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    if let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        write!(out, "[{stamp}] {source}\r\n{detail}\r\n\r\n").ok();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn bb_boot_04_crash_log_appends() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sub").join("crash.log");
        super::write(&file, "Unhandled panic", "boom");
        super::write(&file, "Again", "bang");
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.starts_with('['));
        assert!(text.contains("] Unhandled panic\r\nboom\r\n\r\n["));
        assert!(text.ends_with("] Again\r\nbang\r\n\r\n"));
    }
}
