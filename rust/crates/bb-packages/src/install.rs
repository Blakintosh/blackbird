//! Installing: unpack beside the Mod Tools' files, then move everything into place, or put everything back.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, ensure};

use crate::archive::{self, Activity, Entry};
use crate::inspect::{Details, FileState, compare, copy};
use crate::receipt::{self, Before, InstalledFile, Receipt, Stage};
use crate::remove::{Removal, prune, remove};

/// A finished install.
#[derive(Clone, Debug)]
pub struct Installed {
    pub receipt: Receipt,
    /// What an update left behind of the version it replaced.
    pub previous: Removal,
}

/// Installs a package, or updates the installed one with the same name.
pub fn install(tools: &Path, package: &Path, activity: &Activity) -> Result<Installed> {
    recover(tools)?;
    let stem = package.file_stem().unwrap_or_default().to_string_lossy();
    let folder = receipt::next_folder(tools, &stem);
    let receipt = unpack(tools, package, folder.clone(), activity)
        .and_then(|receipt| receipt.save().map(|()| receipt))
        .inspect_err(|_| {
            fs::remove_dir_all(&folder).ok();
        })?;
    let mut receipt = place(tools, receipt)?;
    receipt.stage = Stage::Installed;
    receipt.save()?;
    fs::remove_dir_all(receipt.folder.join("files")).ok();

    let mut previous = Removal::default();
    for old in receipt::installed(tools) {
        if old.is_named(&receipt.name) && old.folder != receipt.folder {
            let removal = remove(tools, &old.folder)
                .with_context(|| format!("{} is installed, but its old version wasn't removed", receipt.name))?;
            previous.kept.extend(removal.kept);
            previous.backups = previous.backups.or(removal.backups);
        }
    }
    Ok(Installed { receipt, previous })
}

/// Unpacks into `folder\files`, keeping only what differs from the files under `tools`.
fn unpack(tools: &Path, package: &Path, folder: PathBuf, activity: &Activity) -> Result<Receipt> {
    let staging = folder.join("files");
    fs::create_dir_all(&staging).with_context(|| format!("Couldn't create {}", staging.display()))?;
    let mut details = Details::default();
    let mut files = Vec::new();
    archive::read(package, activity, |entry| {
        if entry.is_detail() {
            return details.read(entry);
        }
        let Entry { path, size, data } = entry;
        let staged = archive::join(&staging, &path);
        create_parent(&staged)?;
        let mut file = fs::File::create(&staged).with_context(|| format!("Couldn't write {}", staged.display()))?;
        let sha256 = copy(data, &mut file).with_context(|| format!("Couldn't unpack {path}"))?;
        file.flush()?;
        drop(file);
        let before = match compare(&archive::join(tools, &path), size, &sha256)? {
            FileState::New => Before::Nothing,
            FileState::Replaces => Before::Backup,
            FileState::Same => {
                fs::remove_file(&staged)?;
                Before::Same
            }
        };
        files.push(InstalledFile { path, sha256, before });
        Ok(())
    })?;
    ensure!(!files.is_empty(), "It has nothing to install");
    ensure!(!activity.is_cancelled(), "Cancelled");
    Ok(Receipt::new(folder, &details.info()?, files))
}

/// Moves the unpacked files into place. When one can't be, everything goes back as it was.
fn place(tools: &Path, receipt: Receipt) -> Result<Receipt> {
    let moved = receipt.files.iter().filter(|f| f.before != Before::Same).try_for_each(|file| {
        let target = archive::join(tools, &file.path);
        if file.before == Before::Backup {
            move_file(&target, &receipt.backup(&file.path))?;
        }
        move_file(&receipt.staged(&file.path), &target)
    });
    let Err(error) = moved else { return Ok(receipt) };
    match undo(tools, &receipt) {
        Ok(()) => Err(error.context("Nothing was installed")),
        Err(left) => Err(anyhow!(
            "{error:#}. Putting the files back failed too ({left:#}). Close the Mod Tools and open Packages again to retry"
        )),
    }
}

/// Puts back what an unfinished install had moved, and forgets it. Safe to run again after a failure.
fn undo(tools: &Path, receipt: &Receipt) -> Result<()> {
    for file in receipt.files.iter().rev().filter(|f| f.before != Before::Same) {
        let target = archive::join(tools, &file.path);
        let backup = receipt.backup(&file.path);
        // The unpacked file is gone from the staging folder only once it was moved into place.
        if !receipt.staged(&file.path).exists() && target.exists() && (file.before == Before::Nothing || backup.exists()) {
            fs::rename(&target, receipt.staged(&file.path))
                .with_context(|| format!("Couldn't remove {}", target.display()))?;
        }
        if backup.exists() {
            move_file(&backup, &target)?;
        }
        prune(tools, &target);
    }
    fs::remove_dir_all(&receipt.folder).with_context(|| format!("Couldn't remove {}", receipt.folder.display()))
}

/// Finishes or undoes whatever an install or removal left half done.
pub fn recover(tools: &Path) -> Result<()> {
    for folder in receipt::folders(tools) {
        // Without a receipt nothing had been moved yet.
        if !folder.join("receipt.json").exists() {
            fs::remove_dir_all(&folder).with_context(|| format!("Couldn't remove {}", folder.display()))?;
        }
    }
    for receipt in receipt::all(tools).into_iter().rev() {
        match receipt.stage {
            Stage::Installing => undo(tools, &receipt)?,
            Stage::Removing => {
                remove(tools, &receipt.folder)?;
            }
            Stage::Installed => {}
        }
    }
    Ok(())
}

fn create_parent(path: &Path) -> Result<()> {
    let parent = path.parent().unwrap_or(path);
    fs::create_dir_all(parent).with_context(|| format!("Couldn't create {}", parent.display()))
}

/// Moves a file, replacing one already there.
pub(crate) fn move_file(from: &Path, to: &Path) -> Result<()> {
    create_parent(to)?;
    fs::rename(from, to).with_context(|| format!("Couldn't move {} to {}", from.display(), to.display()))
}
