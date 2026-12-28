//! Installing and removing packages.

use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::archive::Activity;
use crate::change::{self, Lock};
use crate::inspect::read;
use crate::plan::{Plan, Prefer, Removal};
use crate::state::{Package, State};

/// A finished install.
#[derive(Clone, Debug)]
pub struct Installed {
    pub package: Package,
    /// What an update left behind of the version it replaced.
    pub previous: Removal,
}

/// Installs a package, or updates the installed one with the same name.
pub fn install(tools: &Path, package: &Path, prefer: Prefer, activity: &Activity) -> Result<Installed> {
    let _lock = Lock::take(tools)?;
    let state = change::recover(tools)?;
    state.save(tools)?;
    let result = place(tools, package, state.clone(), prefer, activity);
    if result.is_err() {
        change::recover(tools).ok();
    }
    result
}

fn place(tools: &Path, package: &Path, state: State, prefer: Prefer, activity: &Activity) -> Result<Installed> {
    let contents = read(package, activity, Some(tools))?;
    let mut plan = Plan::new(tools, state)?;
    let package = plan.add(contents, prefer)?;
    let previous = plan.commit(&backups(tools, &package))?;
    Ok(Installed { package, previous })
}

/// Removes an installed package. Files other packages have too become their copies.
pub fn remove(tools: &Path, id: u32) -> Result<Removal> {
    let _lock = Lock::take(tools)?;
    let state = change::recover(tools)?;
    let folder = state.packages.iter().find(|p| p.id == id).map(|p| backups(tools, p)).unwrap_or_default();
    let mut plan = Plan::new(tools, state)?;
    plan.remove(id)?;
    plan.commit(&folder)
}

/// Undoes whatever an install or removal left half done.
pub fn recover(tools: &Path) -> Result<()> {
    let _lock = Lock::take(tools)?;
    change::recover(tools).map(drop)
}

/// The installed packages, oldest first.
pub fn installed(tools: &Path) -> Result<Vec<Package>> {
    State::load(tools).map(|state| state.packages)
}

/// A new folder for the user's originals.
fn backups(tools: &Path, package: &Package) -> PathBuf {
    let name: String = package.name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).take(40).collect();
    let root = tools.join(".blackbird").join("backups");
    let mut folder = root.join(&name);
    let mut number = 2;
    while folder.exists() {
        folder = root.join(format!("{name}-{number}"));
        number += 1;
    }
    folder
}
