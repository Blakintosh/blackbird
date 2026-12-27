//! Moving files in and out of the Mod Tools folder, so a change either happens completely or not at all.

use std::fs;
use std::path::Path;
use std::time::SystemTime;

use anyhow::{Context, Result, anyhow, ensure};
use serde::{Deserialize, Serialize};

use crate::archive::join;
use crate::state::{State, stored};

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
pub(crate) fn commit(tools: &Path, old: &State, new: &State, steps: Vec<Step>, last: impl FnOnce() -> Result<()>) -> Result<()> {
    for step in &steps {
        if let Some(to) = &step.to {
            ensure!(stored(tools, &step.path, to).exists(), "The kept copy of {} is missing. Nothing was changed", step.path);
        }
        if let Some(from) = &step.from {
            fs::remove_file(stored(tools, &step.path, from)).ok();
        }
    }
    let mut started = old.clone();
    started.change = steps;
    started.save(tools)?;
    let done = started.change.iter().try_for_each(|step| apply(tools, step)).and_then(|()| last()).and_then(|()| new.save(tools));
    let Err(error) = done else {
        for step in started.change.iter().filter(|s| s.to.is_none()) {
            prune(tools, &join(tools, &step.path));
        }
        new.clean(tools);
        return Ok(());
    };
    match undo(tools, started) {
        Ok(()) => Err(error.context("Nothing was changed")),
        Err(left) => Err(anyhow!(
            "{error:#}. Putting the files back failed too ({left:#}). Close the Mod Tools and open Packages again to retry"
        )),
    }
}

/// Undoes a change that was cut off, and deletes what it left in the store.
pub(crate) fn recover(tools: &Path) -> Result<State> {
    let state = State::load(tools)?;
    if state.change.is_empty() {
        state.clean(tools);
        return Ok(state);
    }
    undo(tools, state)?;
    State::load(tools)
}

fn apply(tools: &Path, step: &Step) -> Result<()> {
    let target = join(tools, &step.path);
    if let Some(from) = &step.from {
        move_file(&target, &stored(tools, &step.path, from))?;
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

/// Safe to run again after a failure: what has moved shows in which copies are in the store.
fn undo(tools: &Path, mut state: State) -> Result<()> {
    for step in state.change.iter().rev() {
        let target = join(tools, &step.path);
        let from = step.from.as_ref().map(|from| stored(tools, &step.path, from));
        let started = from.as_ref().is_none_or(|from| from.exists());
        if let Some(to) = step.to.as_ref().map(|to| stored(tools, &step.path, to)).filter(|to| started && !to.exists())
            && target.exists()
        {
            move_file(&target, &to)?;
        }
        if let Some(from) = from.filter(|from| from.exists()) {
            move_file(&from, &target)?;
        }
        prune(tools, &target);
    }
    state.change.clear();
    state.save(tools)?;
    state.clean(tools);
    Ok(())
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
