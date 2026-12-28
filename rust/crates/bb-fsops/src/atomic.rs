//! Writing a file so that a crash, a full disk or a power cut leaves either the old file or the new one, never half:
//! the bytes go to a uniquely named file beside it, are flushed to disk, then take its place in one rename. Every
//! file Blackbird can't regenerate is written through here.

use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

/// A name beside `path` no other write uses: `<path>.<unique>.tmp`.
fn temp_beside(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{}.tmp", uuid::Uuid::new_v4().simple()));
    PathBuf::from(name)
}

/// Fills a temp file beside `path` and hands it to `place`. Whatever fails, the temp file is gone afterwards.
fn staged(path: &Path, contents: &[u8], place: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
    let temp = temp_beside(path);
    let result = (|| {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&temp)?;
        file.write_all(contents)?;
        file.sync_all()?;
        drop(file);
        place(&temp)
    })();
    if result.is_err() {
        // A stray `.tmp` is harmless; the write's own error is the one worth reporting.
        let _ = fs::remove_file(&temp);
    }
    result
}

/// Writes `path`, replacing what's there. A read-only file is somebody's choice, so it's left alone and the error says
/// so (`PermissionDenied`).
pub fn write(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    refuse_read_only(path)?;
    staged(path, contents.as_ref(), |temp| fs::rename(temp, path))
}

/// [`write`], keeping the file being replaced at `backup`, so there's always a complete copy of the last good save.
pub fn write_with_backup(path: &Path, contents: impl AsRef<[u8]>, backup: &Path) -> io::Result<()> {
    refuse_read_only(path)?;
    staged(path, contents.as_ref(), |temp| {
        match fs::read(path) {
            Ok(previous) => write(backup, previous)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        fs::rename(temp, path)
    })
}

/// Creates `path`, failing with `AlreadyExists` when something is there, however late it arrived.
pub fn create(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    // A hard link is the one call that puts a finished file in place and refuses to replace; the temp name then goes.
    // Drives without links (FAT, some shares) get a plain create, which still never replaces.
    staged(path, contents.as_ref(), |temp| match fs::hard_link(temp, path) {
        Ok(()) => {
            let _ = fs::remove_file(temp);
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
        Err(_) => {
            let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
            let copied =
                fs::File::open(temp).and_then(|mut from| io::copy(&mut from, &mut file)).and_then(|_| file.sync_all());
            drop(file);
            let _ = fs::remove_file(if copied.is_ok() { temp } else { path });
            copied
        }
    })
}

fn refuse_read_only(path: &Path) -> io::Result<()> {
    match fs::metadata(path) {
        Ok(meta) if meta.is_file() && meta.permissions().readonly() => {
            Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{} is read-only.", path.display())))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> =
            fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn bb_set_03_the_backup_is_the_last_good_save() {
        let dir = tempfile::tempdir().unwrap();
        let (path, backup) = (dir.path().join("s.json"), dir.path().join("s.json.bak"));
        write_with_backup(&path, "first", &backup).unwrap();
        assert!(!backup.exists(), "nothing to back up on the first write");
        write_with_backup(&path, "second", &backup).unwrap();
        write_with_backup(&path, "third", &backup).unwrap();
        assert_eq!((fs::read(&path).unwrap(), fs::read(&backup).unwrap()), (b"third".to_vec(), b"second".to_vec()));
        assert_eq!(names(dir.path()), ["s.json", "s.json.bak"], "no temp files left");
    }

    #[test]
    fn a_write_that_cant_land_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let locked = dir.path().join("mine.gsc");
        fs::write(&locked, "mine").unwrap();
        let mut permissions = fs::metadata(&locked).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&locked, permissions.clone()).unwrap();
        assert_eq!(write(&locked, "theirs").unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(create(&locked, "theirs").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&locked).unwrap(), b"mine");
        assert_eq!(names(dir.path()), ["mine.gsc"]);
        #[allow(clippy::permissions_set_readonly_false)] // Windows: so the folder can be deleted
        permissions.set_readonly(false);
        fs::set_permissions(&locked, permissions).unwrap();
        create(&dir.path().join("new.gsc"), "new").unwrap();
        assert_eq!(names(dir.path()), ["mine.gsc", "new.gsc"]);
    }
}
