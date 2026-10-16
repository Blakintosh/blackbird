//! `JsonSettingsService.Load`: read `settings.json` without ever losing it (BB-SET-05).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use bb_settings::{Settings, parse};

use super::clock::{Clock, local_display, local_stamp};

/// How long to wait before reading a file another program has open a second time (C#'s `ReadWithRetry`).
const RETRY_AFTER: Duration = Duration::from_millis(150);

/// What [`load`] found.
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    /// The settings to use: the file's, the backup's, or defaults.
    pub settings: Settings,
    pub outcome: LoadOutcome,
}

/// How the load went. Everything but `Missing` and `Read` has a message for the user ([`LoadOutcome::message`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadOutcome {
    /// No settings file yet: defaults.
    Missing,
    /// Read the file.
    Read,
    /// The file was damaged. It was moved to `damaged` and the backup restored.
    RestoredBackup { damaged: PathBuf, backup_saved: Option<SystemTime> },
    /// The file was damaged and moved to `damaged`; there was no usable backup, so defaults.
    Damaged { damaged: PathBuf },
    /// Defaults, and nothing may be written this session, because writing would replace the only copy of the user's
    /// data.
    Blocked(WritesBlocked),
}

/// Why writes are blocked for the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WritesBlocked {
    pub path: PathBuf,
    pub reason: BlockReason,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockReason {
    /// Another program (antivirus, a sync client) has the file open, so it couldn't be read. It isn't damaged.
    Locked { error: String },
    /// The file is damaged and couldn't be moved aside to keep it.
    DamagedAndUnmovable { error: String },
}

impl LoadOutcome {
    #[must_use]
    pub fn writes_blocked(&self) -> Option<&WritesBlocked> {
        match self {
            Self::Blocked(blocked) => Some(blocked),
            _ => None,
        }
    }

    /// C#'s `LoadError`: what to tell the user, or `None` when there's nothing to say.
    #[must_use]
    pub fn message(&self) -> Option<String> {
        match self {
            Self::Missing | Self::Read => None,
            Self::RestoredBackup { damaged, backup_saved } => {
                let when = backup_saved.map_or_else(|| "its last save".to_owned(), local_display);
                Some(format!(
                    "Blackbird's settings file was damaged, so it restored the backup from {when}. The damaged file \
                     was kept:\n{}",
                    damaged.display()
                ))
            }
            Self::Damaged { damaged } => Some(format!(
                "Blackbird's settings file was damaged, so defaults are in use. The damaged file was kept:\n{}",
                damaged.display()
            )),
            Self::Blocked(WritesBlocked { path, reason: BlockReason::Locked { .. } }) => Some(format!(
                "Another program has Blackbird's settings file open, so defaults are in use this session and nothing \
                 will be saved over it. Restart Blackbird once it's free:\n{}",
                path.display()
            )),
            Self::Blocked(WritesBlocked { path, reason: BlockReason::DamagedAndUnmovable { .. } }) => Some(format!(
                "Blackbird's settings file is damaged, so defaults are in use this session and nothing will be saved \
                 over it:\n{}",
                path.display()
            )),
        }
    }
}

/// `<path><suffix>`, e.g. `settings.json.bak`.
pub(crate) fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Reads a file as `File.ReadAllText` does: invalid UTF-8 becomes U+FFFD rather than an error.
fn read_text(path: &Path) -> io::Result<String> {
    fs::read(path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// Reads once more after a pause when another program briefly has the file open. Access denied isn't retried.
fn read_with_retry(path: &Path, clock: &dyn Clock) -> io::Result<String> {
    match read_text(path) {
        Err(error) if error.kind() != io::ErrorKind::PermissionDenied => {
            clock.pause(RETRY_AFTER);
            read_text(path)
        }
        result => result,
    }
}

/// Reads `settings.json` (BB-SET-05):
/// - missing: defaults;
/// - unreadable (locked): defaults, and writes blocked for the session so the file isn't saved over;
/// - damaged: moved to `settings.json.corrupt-<yyyyMMdd-HHmmss>` and `settings.json.bak` restored, or defaults if
///   there's no good backup; if it can't be moved aside, defaults and writes blocked.
///
/// Runs on a background thread at start-up.
pub fn load(path: &Path, clock: &dyn Clock) -> Loaded {
    let defaults = |outcome| Loaded { settings: Settings::default(), outcome };
    if !path.exists() {
        return defaults(LoadOutcome::Missing);
    }

    let text = match read_with_retry(path, clock) {
        Ok(text) => text,
        Err(error) => {
            let reason = BlockReason::Locked { error: error.to_string() };
            return defaults(LoadOutcome::Blocked(WritesBlocked { path: path.to_owned(), reason }));
        }
    };
    if let Ok(settings) = parse(&text) {
        return Loaded { settings, outcome: LoadOutcome::Read };
    }

    // Damaged. Keep it for recovery, and fall back to the copy the last good save left behind.
    let damaged = with_suffix(path, &format!(".corrupt-{}", local_stamp(clock.now())));
    if let Err(error) = fs::rename(path, &damaged) {
        let reason = BlockReason::DamagedAndUnmovable { error: error.to_string() };
        return defaults(LoadOutcome::Blocked(WritesBlocked { path: path.to_owned(), reason }));
    }

    let backup = with_suffix(path, ".bak");
    if let Some(settings) = read_text(&backup).ok().and_then(|text| parse(&text).ok()) {
        let backup_saved = fs::metadata(&backup).and_then(|meta| meta.modified()).ok();
        return Loaded { settings, outcome: LoadOutcome::RestoredBackup { damaged, backup_saved } };
    }
    defaults(LoadOutcome::Damaged { damaged })
}
