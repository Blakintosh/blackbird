//! Where Blackbird keeps its data (`AppPaths.cs`, BB-SET-08), and the move from the Typhoon-era folder (BB-BOOT-05).

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The data folder: `%APPDATA%\Blackbird`, or `BLACKBIRD_DATA_DIR` when set (the screenshot harness and tests use it
/// so they never touch the user's own settings).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataDir {
    root: PathBuf,
    /// `%APPDATA%\Typhoon`, where earlier builds kept their data. `None` when the folder is overridden: an overridden
    /// data folder must never pull in the user's real files.
    legacy: Option<PathBuf>,
}

/// In the data folder once Typhoon's files have moved.
const LEGACY_MOVED: &str = "typhoon.moved";

impl DataDir {
    /// Reads `BLACKBIRD_DATA_DIR` and `APPDATA`. The only place this module reads the environment. `None` when
    /// neither is set.
    #[must_use]
    pub fn from_env() -> Option<Self> {
        Self::resolve(std::env::var_os("APPDATA").map(PathBuf::from), std::env::var_os("BLACKBIRD_DATA_DIR"))
    }

    /// The decision behind [`DataDir::from_env`]. An empty override counts as unset, as in C#.
    #[must_use]
    pub fn resolve(appdata: Option<PathBuf>, override_dir: Option<OsString>) -> Option<Self> {
        match override_dir.filter(|dir| !dir.is_empty()) {
            Some(dir) => Some(Self { root: PathBuf::from(dir), legacy: None }),
            None => {
                appdata.map(|appdata| Self { root: appdata.join("Blackbird"), legacy: Some(appdata.join("Typhoon")) })
            }
        }
    }

    /// A data folder at an explicit path, with no legacy folder to migrate (tests, tools).
    #[must_use]
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into(), legacy: None }
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// True when `BLACKBIRD_DATA_DIR` (or [`DataDir::at`]) chose the folder.
    #[must_use]
    pub fn is_overridden(&self) -> bool {
        self.legacy.is_none()
    }

    #[must_use]
    pub fn settings_file(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    #[must_use]
    pub fn logs_dir(&self) -> PathBuf {
        self.root.join("logs")
    }

    #[must_use]
    pub fn icons_dir(&self) -> PathBuf {
        self.root.join("icons")
    }

    #[must_use]
    pub fn crash_log(&self) -> PathBuf {
        self.root.join("crash.log")
    }

    #[must_use]
    pub fn updates_log(&self) -> PathBuf {
        self.root.join("updates.log")
    }

    #[must_use]
    pub fn gdtdb_state(&self) -> PathBuf {
        self.root.join("gdtdb-state.txt")
    }

    /// `logs/<key with ':' as '_'>_last.log`.
    #[must_use]
    pub fn build_log(&self, project_key: &str) -> PathBuf {
        crate::logs::saved_log_path(&self.root, project_key)
    }

    /// Creates the data and logs folders (the C# settings service did this as it started).
    pub fn ensure(&self) -> io::Result<()> {
        fs::create_dir_all(self.logs_dir())
    }

    /// `AppPaths.MigrateLegacyData`: moves each file in `%APPDATA%\Typhoon` that Blackbird doesn't already have,
    /// folder by folder, and removes each legacy folder once it's empty. Nothing is overwritten; a file that can't move
    /// stays put and is retried on the next start. Once everything has had its turn, a marker keeps what was left behind
    /// from coming back after a reset. Does nothing for an overridden data folder or when there's no
    /// legacy folder. The error names the first file that couldn't move; the rest were still tried.
    pub fn migrate_legacy(&self) -> io::Result<()> {
        let Some(legacy) = &self.legacy else { return Ok(()) };
        let done = self.root.join(LEGACY_MOVED);
        if done.exists() || !legacy.is_dir() {
            return Ok(());
        }
        let mut first_failure = None;
        merge_folder(legacy, &self.root, &mut first_failure)?;
        match first_failure {
            None => fs::write(done, ""),
            Some(error) => Err(io::Error::new(
                error.kind(),
                format!("Some files in {} couldn't be moved: {error}", legacy.display()),
            )),
        }
    }
}

fn merge_folder(source: &Path, target: &Path, first_failure: &mut Option<io::Error>) -> io::Result<()> {
    fs::create_dir_all(target)?;
    let mut folders = Vec::new();
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            folders.push(entry.path());
            continue;
        }
        let target_file = target.join(entry.file_name());
        if target_file.exists() {
            continue;
        }
        if let Err(error) = fs::rename(entry.path(), &target_file) {
            first_failure.get_or_insert(error);
        }
    }
    for folder in folders {
        let name = folder.file_name().map(PathBuf::from).unwrap_or_default();
        merge_folder(&folder, &target.join(name), first_failure)?;
    }
    if fs::read_dir(source)?.next().is_none() {
        // Only ever an empty folder, so nothing can be lost.
        fs::remove_dir(source)?;
    }
    Ok(())
}

/// C#'s `MoveBuildLog`, after a project key changes (a rename, or [`bb_settings::migrate_name_only_keys`]): moves the
/// saved log to the new key unless one is already there. Best effort; log housekeeping never fails the change that
/// caused it, so the error is only returned for the caller to log.
pub fn move_build_log(data: &DataDir, old_key: &str, new_key: &str) -> io::Result<()> {
    let (old_log, new_log) = (data.build_log(old_key), data.build_log(new_key));
    if !old_log.exists() || new_log.exists() {
        return Ok(());
    }
    if let Some(parent) = new_log.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::rename(old_log, new_log)
}
