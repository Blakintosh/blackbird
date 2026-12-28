//! What a component install is replacing, kept until the new version has proved it runs. The components delete their
//! own `<file>.old` when they start, so the old files are copied here first; a crash, a failed check or a file that
//! can't be put back yet loses nothing, because the next check or install finishes the job from here.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::app::io::with_suffix;
use crate::feed;

const FILE: &str = "journal.json";
/// Beside a journal that is over but couldn't be deleted, because another program was reading it.
const OVER: &str = "over";

/// The files one install replaces or adds. On disk from just before the first file moves until the install is kept
/// or undone. It names them relative to the install, so it can't change another one.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct Journal {
    files: Vec<Entry>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Entry {
    /// Its path in the install, and that of its copy in the backup folder.
    name: PathBuf,
    /// False for a file the install adds, which has no copy.
    replaced: bool,
}

impl Journal {
    /// Copies what is at `target` into `folder`, before anything replaces it. `name` is its path in the bundle.
    pub fn keep(&mut self, folder: &Path, name: &str, target: &Path) -> io::Result<()> {
        let replaced = target.is_file();
        if replaced {
            let backup = folder.join(name);
            if let Some(parent) = backup.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(target, backup)?;
        }
        self.files.push(Entry { name: name.into(), replaced });
        Ok(())
    }

    /// From here on an unfinished install is undone by [`undo`].
    pub fn write(&self, folder: &Path) -> io::Result<()> {
        std::fs::create_dir_all(folder)?;
        bb_fsops::atomic::write(&folder.join(FILE), &serde_json::to_string(self)?)?;
        // Left by an earlier install, it would say this one is over too.
        remove(&folder.join(OVER))
    }
}

/// Puts back what an unfinished install into `root` replaced and removes what it added, then forgets it. True when
/// there was one. On an error the copies in `folder` stay, for the next try.
pub(super) fn undo(folder: &Path, root: &Path) -> io::Result<bool> {
    if folder.join(OVER).is_file() {
        // Only its files are left. If one still can't go, the next check tries again.
        clear(folder).ok();
        return Ok(false);
    }
    let journal = match std::fs::read_to_string(folder.join(FILE)) {
        Ok(text) => serde_json::from_str::<Journal>(&text)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // It never got as far as moving a file.
            feed::try_delete_folder(folder);
            return Ok(false);
        }
        Err(e) => return Err(e),
    };
    for entry in &journal.files {
        put_back(entry, folder, root)?;
    }
    forget(folder)?;
    Ok(true)
}

/// The install is over, kept or undone: its copies go. An error means it could still be undone later.
pub(super) fn forget(folder: &Path) -> io::Result<()> {
    clear(folder).or_else(|_| bb_fsops::atomic::write(&folder.join(OVER), ""))
}

/// The journal goes first, so what is left can't undo anything.
fn clear(folder: &Path) -> io::Result<()> {
    remove(&folder.join(FILE))?;
    feed::try_delete_folder(folder);
    Ok(())
}

fn remove(file: &Path) -> io::Result<()> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn put_back(entry: &Entry, folder: &Path, root: &Path) -> io::Result<()> {
    let target = &root.join(&entry.name);
    if entry.replaced {
        let old = std::fs::read(folder.join(&entry.name))?;
        if std::fs::read(target).is_ok_and(|there| there == old) {
            return Ok(());
        }
        // A program that still runs can be renamed but not written over.
        let staged = with_suffix(target, ".new");
        std::fs::write(&staged, old)?;
        let aside = with_suffix(target, ".old");
        if target.is_file() {
            if aside.is_file() {
                std::fs::remove_file(&aside)?;
            }
            std::fs::rename(target, &aside)?;
        }
        std::fs::rename(&staged, target)?;
        feed::try_delete(&aside);
    } else if target.is_file() {
        std::fs::remove_file(target)?;
    }
    Ok(())
}
