//! Installing and removing packages.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::archive::Activity;
use crate::change::{self, Lock};
use crate::inspect::{Inspection, inspect, read};
use crate::plan::{Plan, Prefer, Removal};
use crate::state::{Package, State};

/// A finished install.
#[derive(Clone, Debug)]
pub struct Installed {
    pub package: Package,
    /// What an update left behind of the version it replaced.
    pub previous: Removal,
}

/// What came of asking to install a package.
#[derive(Clone, Debug)]
pub enum Outcome {
    Installed(Installed),
    /// Nothing was installed: the package or the files it meets aren't as they were reviewed. This is what installing
    /// it does now.
    Changed(Box<Inspection>),
}

/// Installs the package that was looked at, or updates the installed one with the same name.
pub fn install(tools: &Path, reviewed: &Inspection, prefer: Prefer, activity: &Activity) -> Result<Outcome> {
    let _lock = Lock::take(tools)?;
    let (state, _) = change::recover(tools)?;
    state.save(tools)?;
    let result = place(tools, reviewed, state, prefer, activity);
    if !matches!(result, Ok(Some(_))) {
        change::recover(tools).ok();
    }
    Ok(match result? {
        Some(installed) => Outcome::Installed(installed),
        None => Outcome::Changed(Box::new(inspect(tools, &reviewed.package, activity)?)),
    })
}

/// `None` when what it does isn't what was reviewed any more.
fn place(
    tools: &Path,
    reviewed: &Inspection,
    state: State,
    prefer: Prefer,
    activity: &Activity,
) -> Result<Option<Installed>> {
    let contents = read(&reviewed.package, activity, Some(tools))?;
    let mut plan = Plan::new(tools, state)?;
    let package = plan.add(contents, prefer)?;
    if plan.fingerprint() != reviewed.fingerprint {
        return Ok(None);
    }
    let previous = plan.commit(&backups(tools, &package))?;
    Ok(Some(Installed { package, previous }))
}

/// Removes an installed package. Files other packages have too become their copies.
pub fn remove(tools: &Path, package: &Package) -> Result<Removal> {
    let _lock = Lock::take(tools)?;
    let (state, _) = change::recover(tools)?;
    // All of it, as the ids start again if the records were deleted.
    state.packages.iter().find(|p| *p == package).context("That package isn't installed any more")?;
    let mut plan = Plan::new(tools, state)?;
    plan.remove(package.id)?;
    plan.commit(&backups(tools, package))
}

/// Undoes whatever an install or removal left half done. Returns where it put files the user had saved in the
/// meantime over ones it brought back.
pub fn recover(tools: &Path) -> Result<Vec<PathBuf>> {
    let _lock = Lock::take(tools)?;
    change::recover(tools).map(|(_, edited)| edited)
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
