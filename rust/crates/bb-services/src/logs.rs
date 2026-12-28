//! Saved build logs: `<data dir>\logs\<key with ':' as '_'>_last.log` (BB-SET-08, BB-LOG-08).

use std::path::{Path, PathBuf};

/// `%APPDATA%\Blackbird`, or `BLACKBIRD_DATA_DIR` when set.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("BLACKBIRD_DATA_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default().join("Blackbird")
}

/// Where a project's last log lives.
pub fn saved_log_path(data_dir: &Path, project_key: &str) -> PathBuf {
    data_dir.join("logs").join(format!("{}_last.log", project_key.replace(':', "_")))
}

/// Reads a saved log; a missing file is an empty log. Call from a background task.
pub fn read_saved_log(data_dir: &Path, project_key: &str) -> std::io::Result<String> {
    match std::fs::read(saved_log_path(data_dir, project_key)) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e),
    }
}

/// Saves a project's last log (BB-SET-08): written beside it, then moved over it, so a crash never leaves half a
/// log. Best effort: the build result is already in settings. Call from a background task.
pub fn save_log(data_dir: &Path, project_key: &str, text: &str) -> std::io::Result<()> {
    let path = saved_log_path(data_dir, project_key);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    bb_fsops::atomic::write(&path, text)
}

/// Deletes a project's saved log (Clear log, BB-LOG-07). A missing file is fine. Call from a background task.
pub fn delete_saved_log(data_dir: &Path, project_key: &str) -> std::io::Result<()> {
    match std::fs::remove_file(saved_log_path(data_dir, project_key)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Writes exported log text (Export log…). Call from a background task.
pub fn write_export(path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::write(path, text)
}

/// Replaces characters Windows doesn't allow in a file name with `_`.
pub fn safe_file_name(name: &str) -> String {
    bb_core::names::safe_file_name(name)
}

/// The suggested export name: `<project>_<label>_<yyyyMMdd_HHmmss>.log`, in local time (C#
/// `GetSuggestedLogExportFileName`). `label` is `build`, `errors` or `warnings`.
pub fn export_file_name(project_name: Option<&str>, label: &str) -> String {
    let name = project_name.map_or_else(|| "build".to_string(), safe_file_name);
    format!("{name}_{label}_{}.log", chrono::Local::now().format("%Y%m%d_%H%M%S"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_set_08_saved_logs_read_back() {
        let dir = tempfile::tempdir().unwrap();
        save_log(
            dir.path(),
            "map:zm_a",
            "one
two
",
        )
        .unwrap();
        save_log(
            dir.path(),
            "map:zm_a",
            "three
",
        )
        .unwrap();
        assert_eq!(
            read_saved_log(dir.path(), "map:zm_a").unwrap(),
            "three
"
        );
    }

    #[test]
    fn bb_set_08_log_file_names_replace_the_colon() {
        assert_eq!(
            saved_log_path(Path::new("C:/data"), "map:zm_castle"),
            Path::new("C:/data").join("logs").join("map_zm_castle_last.log")
        );
    }

    #[test]
    fn bb_log_07_export_names_are_safe() {
        assert_eq!(safe_file_name("a:b/c?"), "a_b_c_");
        let name = export_file_name(Some("Castle"), "errors");
        assert!(name.starts_with("Castle_errors_") && name.ends_with(".log"), "{name}");
        assert!(export_file_name(None, "build").starts_with("build_build_"));
    }

    #[test]
    fn bb_log_07_clear_deletes_the_saved_log() {
        let dir = tempfile::tempdir().unwrap();
        let path = saved_log_path(dir.path(), "map:zm_a");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "x").unwrap();
        delete_saved_log(dir.path(), "map:zm_a").unwrap();
        assert!(!path.exists());
        delete_saved_log(dir.path(), "map:zm_a").unwrap();
    }
}
