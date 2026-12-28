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

/// The files one install replaces or adds, by the SHA-256 of what was there and of what it puts there, so undoing it
/// never touches a file somebody changed since. On disk from just before the first file moves until the install is kept
/// or undone. It names them relative to the install, so it can't change another one.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct Journal {
    files: Vec<Entry>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Entry {
    /// Its path in the install, and that of its copy in the backup folder.
    name: PathBuf,
    /// What it replaces, or None for a file the install adds, which has no copy.
    original: Option<String>,
    /// What the install puts there.
    staged: String,
}

/// What [`undo`] did.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Undone {
    /// There was no unfinished install.
    Nothing,
    /// The old files are back.
    All,
    /// Some files were changed after the install, by a repair of the game for one. Those were left alone, and the
    /// copies of the old files are in this folder now.
    Conflict(PathBuf),
}

impl Journal {
    /// Copies what is at `target` into `folder`, before the file with the SHA-256 `staged` replaces it. `name` is its
    /// path in the bundle.
    pub fn keep(&mut self, folder: &Path, name: &str, target: &Path, staged: String) -> io::Result<()> {
        let mut original = None;
        if target.is_file() {
            let backup = folder.join(name);
            if let Some(parent) = backup.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(target, &backup)?;
            original = Some(feed::sha256_hex(&backup)?);
        }
        self.files.push(Entry { name: name.into(), original, staged });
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

/// Puts back what an unfinished install into `root` replaced and removes what it added, then forgets it. On an error
/// the copies in `folder` stay, for the next try.
pub(super) fn undo(folder: &Path, root: &Path) -> io::Result<Undone> {
    if folder.join(OVER).is_file() {
        // Only its files are left. If one still can't go, the next check tries again.
        clear(folder).ok();
        return Ok(Undone::Nothing);
    }
    let journal = match std::fs::read_to_string(folder.join(FILE)) {
        Ok(text) => serde_json::from_str::<Journal>(&text)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // It never got as far as moving a file.
            feed::try_delete_folder(folder);
            return Ok(Undone::Nothing);
        }
        Err(e) => return Err(e),
    };
    // Every file is looked at before the first one moves.
    let mut ours = Vec::new();
    let mut conflict = false;
    for entry in &journal.files {
        let there = match feed::sha256_hex(&root.join(&entry.name)) {
            Ok(digest) => Some(digest),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        if there == entry.original {
            continue;
        }
        // One that's missing was cut off between the two renames of a swap; putting it back overwrites nothing.
        if there.is_none() || there.as_ref() == Some(&entry.staged) {
            ours.push(entry);
        } else {
            conflict = true;
        }
    }
    for entry in ours {
        put_back(entry, folder, root)?;
    }
    if conflict {
        return set_aside(folder).map(Undone::Conflict);
    }
    forget(folder)?;
    Ok(Undone::All)
}

/// Ends an install that can't be undone fully: its copies move to a folder of their own, where nothing undoes it again
/// and the next install doesn't write over them.
fn set_aside(folder: &Path) -> io::Result<PathBuf> {
    let mut number = 1;
    let mut kept = folder.with_file_name("kept-1");
    while kept.exists() {
        number += 1;
        kept.set_file_name(format!("kept-{number}"));
    }
    std::fs::rename(folder, &kept)?;
    Ok(kept)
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
    let Some(original) = &entry.original else {
        return remove(target);
    };
    let old = std::fs::read(folder.join(&entry.name))?;
    if feed::sha256_of(&mut old.as_slice())? != *original {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "the copy of the old file was changed"));
    }
    // A program that still runs can be renamed but not written over.
    let staged = with_suffix(target, ".new");
    std::fs::write(&staged, old)?;
    let aside = with_suffix(target, ".old");
    if target.is_file() {
        remove(&aside)?;
        std::fs::rename(target, &aside)?;
    }
    std::fs::rename(&staged, target)?;
    feed::try_delete(&aside);
    Ok(())
}
