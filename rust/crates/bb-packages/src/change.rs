//! Moving files in and out of the Mod Tools folder, so a change either happens completely or not at all.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::archive::join;
use crate::inspect::hash;
use crate::state::{State, stored};

/// Held while the folder's packages change, so two Blackbirds can't change them at once. Windows lets go of it when
/// the process ends, however it ends.
pub(crate) struct Lock(#[expect(dead_code, reason = "held, not read")] fs::File);

impl Lock {
    pub fn take(tools: &Path) -> Result<Self> {
        use std::os::windows::fs::OpenOptionsExt as _;
        let folder = tools.join(".blackbird").join("packages");
        let path = folder.join("lock");
        fs::create_dir_all(&folder).with_context(|| format!("Couldn't write {}", folder.display()))?;
        fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(&path)
            .map(Lock)
            .context("Another Blackbird is changing the installed packages. Try again when it's done")
    }
}

/// One file's move from one version to another. The versions are SHA-256s, and `None` is no file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Step {
    pub path: String,
    pub from: Option<String>,
    pub to: Option<String>,
    /// Marks the file as changed now, so the Mod Tools convert it again.
    pub touch: bool,
}

/// Takes the Mod Tools folder from `old` to `new`. On an error everything is as it was.
pub(crate) fn commit(
    tools: &Path,
    old: &State,
    new: &State,
    steps: Vec<Step>,
    last: impl FnOnce() -> Result<()>,
) -> Result<()> {
    for step in &steps {
        if let Some(to) = &step.to {
            ensure!(
                stored(tools, &step.path, to).exists(),
                "The kept copy of {} is missing. Nothing was changed",
                step.path
            );
        }
        if let Some(from) = &step.from {
            fs::remove_file(stored(tools, &step.path, from)).ok();
        }
    }
    let mut started = old.clone();
    started.change = steps;
    started.save(tools)?;
    let done = started
        .change
        .iter()
        .try_for_each(|step| apply(tools, step))
        .and_then(|()| last())
        .and_then(|()| new.save(tools));
    let Err(error) = done else {
        for step in started.change.iter().filter(|s| s.to.is_none()) {
            prune(tools, &join(tools, &step.path));
        }
        new.clean(tools);
        return Ok(());
    };
    match undo(tools, started) {
        Ok(_) => Err(error.context("Nothing was changed")),
        Err(left) => Err(anyhow!(
            "{error:#}. Putting the files back failed too ({left:#}). Close the Mod Tools and open Packages again to retry"
        )),
    }
}

/// Undoes a change that was cut off, and deletes what it left in the store. Also where it moved files the user saved
/// in the meantime.
pub(crate) fn recover(tools: &Path) -> Result<(State, Vec<PathBuf>)> {
    let state = State::load(tools)?;
    if state.change.is_empty() {
        state.clean(tools);
        return Ok((state, Vec::new()));
    }
    let edited = undo(tools, state)?;
    Ok((State::load(tools)?, edited))
}

fn apply(tools: &Path, step: &Step) -> Result<()> {
    let target = join(tools, &step.path);
    if let Some(from) = &step.from {
        let kept = stored(tools, &step.path, from);
        move_file(&target, &kept)?;
        // Checked once it's out of reach: an editor may have saved it since it was looked at.
        if hash(&kept)? != *from {
            move_file(&kept, &target)?;
            bail!("{} was changed while this ran. Save your work and try again", step.path);
        }
    } else if target.exists() {
        bail!("{} appeared while this ran. Try again", step.path);
    }
    if let Some(to) = &step.to {
        move_file(&stored(tools, &step.path, to), &target)?;
    }
    if step.touch {
        fs::File::options()
            .write(true)
            .open(&target)
            .and_then(|f| f.set_modified(SystemTime::now()))
            .with_context(|| format!("Couldn't change {}", target.display()))?;
    }
    Ok(())
}

/// Safe to run again after a failure: what has moved shows in which copies are in the store. A file saved there since
/// stays where it is, or moves to the backups when the one from before has to go back. Returns those backups.
fn undo(tools: &Path, mut state: State) -> Result<Vec<PathBuf>> {
    let mut backups = Vec::new();
    for step in state.change.iter().rev() {
        let target = join(tools, &step.path);
        let from = step.from.as_ref().map(|from| stored(tools, &step.path, from));
        let to = step.to.as_ref().map(|to| (to, stored(tools, &step.path, to)));
        // With the old version still in place, this step never started.
        if from.as_ref().is_none_or(|from| from.exists()) && target.exists() {
            match to.filter(|(_, kept)| !kept.exists()) {
                Some((to, kept)) if hash(&target)? == *to => move_file(&target, &kept)?,
                _ if from.is_some() => {
                    let backup = edited(tools, &step.path);
                    move_file(&target, &backup)?;
                    backups.push(backup);
                }
                _ => {}
            }
        }
        if let Some(from) = from.filter(|from| from.exists()) {
            ensure!(!target.exists(), "{} was saved while this ran", step.path);
            move_file(&from, &target)?;
        }
        prune(tools, &target);
    }
    state.change.clear();
    state.save(tools)?;
    state.clean(tools);
    Ok(backups)
}

/// A free place under the backups for the user's edit of `path`.
fn edited(tools: &Path, path: &str) -> PathBuf {
    let root = tools.join(".blackbird").join("backups");
    (1..)
        .map(|n| join(&root.join(if n == 1 { "Edited".to_owned() } else { format!("Edited-{n}") }), path))
        .find(|to| !to.exists())
        .unwrap_or_default()
}

/// Moves a file, replacing one already there.
pub(crate) fn move_file(from: &Path, to: &Path) -> Result<()> {
    let parent = to.parent().unwrap_or(to);
    fs::create_dir_all(parent)
        .and_then(|()| fs::rename(from, to))
        .with_context(|| format!("Couldn't move {} to {}", from.display(), to.display()))
}

/// Removes the folders `path` was in that are empty now, up to the Mod Tools' own top-level folder.
fn prune(tools: &Path, path: &Path) {
    for folder in path.ancestors().skip(1) {
        if folder.parent() == Some(tools) || folder == tools || fs::remove_dir(folder).is_err() {
            break;
        }
    }
}
