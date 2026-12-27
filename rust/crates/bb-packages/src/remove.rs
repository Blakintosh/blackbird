//! Removing a package: each file goes back to what was there before, unless something else has it now.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::archive;
use crate::inspect::hash;
use crate::install::{move_file, recover};
use crate::receipt::{self, Before, InstalledFile, Receipt, Stage};

/// What removing a package left behind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Removal {
    /// Files changed since the install, so they were left alone.
    pub kept: Vec<String>,
    /// Where the originals of `kept` files are, when there were any.
    pub backups: Option<PathBuf>,
}

/// Removes the package whose receipt is in `folder`.
pub fn remove(tools: &Path, folder: &Path) -> Result<Removal> {
    let mut receipts = receipt::all(tools);
    let index = receipts.iter().position(|r| r.folder == folder).context("That package isn't installed any more")?;
    let mut later = receipts.split_off(index + 1);
    let Some(mut receipt) = receipts.pop() else { return Ok(Removal::default()) };
    receipt.stage = Stage::Removing;
    receipt.save()?;

    let mut removal = Removal::default();
    for file in &receipt.files {
        let path = file.path.to_lowercase();
        let next = later.iter_mut().find_map(|r| {
            let index = r.files.iter().position(|f| f.path.to_lowercase() == path)?;
            Some((r, index))
        });
        let kept = match next {
            Some((next, index)) => hand_over(&receipt, file, next, index)?,
            None => restore(tools, &receipt, file, &mut removal)?,
        };
        if kept && receipt.backup(&file.path).exists() {
            let backups = tools.join(".blackbird").join("backups").join(folder.file_name().unwrap_or_default());
            move_file(&receipt.backup(&file.path), &archive::join(&backups, &file.path))?;
            removal.backups = Some(backups);
        }
    }
    for receipt in &later {
        receipt.save()?;
    }
    fs::remove_dir_all(folder).with_context(|| format!("Couldn't remove {}", folder.display()))?;
    Ok(removal)
}

/// Finishes anything left half done, then removes the package.
pub fn remove_installed(tools: &Path, folder: &Path) -> Result<Removal> {
    recover(tools)?;
    remove(tools, folder)
}

/// A later package has the file too: it stays, and that package's record of what came before becomes this one's.
/// Returns whether this package's backup is still needed.
fn hand_over(receipt: &Receipt, file: &InstalledFile, next: &mut Receipt, index: usize) -> Result<bool> {
    let theirs = next.backup(&file.path);
    let next_file = &mut next.files[index];
    match next_file.before {
        Before::Nothing => return Ok(true),
        // Someone changed the file between the two installs: that version is the one to go back to.
        Before::Backup if theirs.exists() && hash(&theirs)? != file.sha256 => return Ok(true),
        Before::Backup if theirs.exists() => {
            fs::remove_file(&theirs).with_context(|| format!("Couldn't remove {}", theirs.display()))?;
        }
        Before::Backup | Before::Same => {}
    }
    if receipt.backup(&file.path).exists() {
        move_file(&receipt.backup(&file.path), &theirs)?;
    }
    next_file.before = file.before;
    Ok(false)
}

/// Puts back what was there before the package. Returns whether the file was left alone because it has changed.
fn restore(tools: &Path, receipt: &Receipt, file: &InstalledFile, removal: &mut Removal) -> Result<bool> {
    let target = archive::join(tools, &file.path);
    let backup = receipt.backup(&file.path);
    if file.before == Before::Same || (file.before == Before::Backup && !backup.exists()) {
        return Ok(false);
    }
    if target.exists() && hash(&target)? != file.sha256 {
        removal.kept.push(file.path.clone());
        return Ok(true);
    }
    if file.before == Before::Backup {
        move_file(&backup, &target)?;
    } else if target.exists() {
        fs::remove_file(&target).with_context(|| format!("Couldn't remove {}", target.display()))?;
        prune(tools, &target);
    }
    Ok(false)
}

/// Removes the folders `path` was in that are empty now, up to the Mod Tools' own top-level folder.
pub(crate) fn prune(tools: &Path, path: &Path) {
    for folder in path.ancestors().skip(1) {
        if folder.parent() == Some(tools) || folder == tools || fs::remove_dir(folder).is_err() {
            break;
        }
    }
}
