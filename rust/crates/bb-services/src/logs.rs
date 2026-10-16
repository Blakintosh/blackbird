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
    let tmp = path.with_extension("log.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, &path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_set_08_saved_logs_read_back() {
        let dir = tempfile::tempdir().unwrap();
        save_log(dir.path(), "map:zm_a", "one
two
").unwrap();
        save_log(dir.path(), "map:zm_a", "three
").unwrap();
        assert_eq!(read_saved_log(dir.path(), "map:zm_a").unwrap(), "three
");
    }

    #[test]
    fn bb_set_08_log_file_names_replace_the_colon() {
        assert_eq!(
            saved_log_path(Path::new("C:/data"), "map:zm_castle"),
            Path::new("C:/data").join("logs").join("map_zm_castle_last.log")
        );
    }
}
