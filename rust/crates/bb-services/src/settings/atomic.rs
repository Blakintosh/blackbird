//! `JsonSettingsService.WriteAtomic`: temp file, flush to disk, swap in, keep the previous file as a backup.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// A name next to `path` no other write uses: `<path>.<unique>.tmp`.
fn temp_beside(path: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.subsec_nanos());
    let unique = format!("{:x}{:08x}{:x}", std::process::id(), nanos, NEXT.fetch_add(1, Ordering::Relaxed));
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{unique}.tmp"));
    PathBuf::from(name)
}

/// Removes a temp file left by a failed step. If that fails too, a stray `.tmp` beside settings.json is harmless and
/// the next write uses a new name, so the write's own error is the one worth reporting.
fn discard(temp: &Path) {
    let _ = fs::remove_file(temp);
}

/// Writes `contents` to `path` so neither a crash nor a power cut mid-write leaves a truncated file: the bytes go to
/// a unique temp file, are flushed to disk, then replace `path`. With `backup`, the file being replaced is kept there
/// first (C#'s `File.Replace`), so `.bak` always holds the last good save. A failed write removes its temp file.
pub fn write_atomic(path: &Path, contents: &[u8], backup: Option<&Path>) -> io::Result<()> {
    let temp = temp_beside(path);
    let result = (|| {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&temp)?;
        file.write_all(contents)?;
        file.sync_all()?;
        drop(file);

        if let Some(backup) = backup
            && path.exists()
        {
            // Copy, then rename over the old backup: there's always a complete `.bak`, and `path` is never missing.
            let backup_temp = temp_beside(backup);
            let kept = fs::copy(path, &backup_temp).and_then(|_| fs::rename(&backup_temp, backup));
            if kept.is_err() {
                discard(&backup_temp);
            }
            kept?;
        }
        // On Windows this is MoveFileEx with MOVEFILE_REPLACE_EXISTING: one rename, so `path` is old or new, never
        // partial.
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        discard(&temp);
    }
    result
}
