//! What each installed package put where, and what was there before.
//!
//! `<tools>\.blackbird\packages\<number>-<name>\` holds a package's `receipt.json`, the files it replaced in `backup`
//! and, while it installs, its unpacked files in `files`. The numbers are the order packages were installed in.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::archive::{self, PackageInfo};

const SCHEMA: &str = "blackbird.package/1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Stage {
    Installing,
    Installed,
    Removing,
}

/// What was at a path before the package was installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Before {
    Nothing,
    /// The same file, so it wasn't written.
    Same,
    /// A different file, now in the package's `backup` folder.
    Backup,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledFile {
    pub path: String,
    pub sha256: String,
    pub before: Before,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    schema: String,
    pub(crate) stage: Stage,
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    pub files: Vec<InstalledFile>,
    /// The package's folder.
    #[serde(skip)]
    pub folder: PathBuf,
}

impl Receipt {
    pub(crate) fn new(folder: PathBuf, info: &PackageInfo, files: Vec<InstalledFile>) -> Self {
        Self {
            schema: SCHEMA.into(),
            stage: Stage::Installing,
            name: info.name.trim().to_string(),
            version: info.version.clone(),
            author: info.author.clone(),
            files,
            folder,
        }
    }

    #[must_use]
    pub fn is_named(&self, name: &str) -> bool {
        self.name.to_lowercase() == name.trim().to_lowercase()
    }

    pub(crate) fn staged(&self, path: &str) -> PathBuf {
        archive::join(&self.folder.join("files"), path)
    }

    pub(crate) fn backup(&self, path: &str) -> PathBuf {
        archive::join(&self.folder.join("backup"), path)
    }

    pub(crate) fn save(&self) -> Result<()> {
        let path = self.folder.join("receipt.json");
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, serde_json::to_vec_pretty(self)?)
            .and_then(|()| fs::rename(&temporary, &path))
            .with_context(|| format!("Couldn't write {}", path.display()))
    }

    fn load(folder: &Path) -> Result<Self> {
        let path = folder.join("receipt.json");
        let bytes = fs::read(&path).with_context(|| format!("Couldn't read {}", path.display()))?;
        let mut receipt: Self =
            serde_json::from_slice(&bytes).with_context(|| format!("{} is damaged", path.display()))?;
        anyhow::ensure!(receipt.schema == SCHEMA, "{} is from a newer Blackbird", path.display());
        receipt.folder = folder.to_path_buf();
        Ok(receipt)
    }
}

pub(crate) fn root(tools: &Path) -> PathBuf {
    tools.join(".blackbird").join("packages")
}

/// Every package folder, oldest install first.
pub(crate) fn folders(tools: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(root(tools)) else { return Vec::new() };
    let mut folders: Vec<_> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    folders.sort_by_key(|f| number(f));
    folders
}

fn number(folder: &Path) -> u32 {
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    name.split('-').next().and_then(|n| n.parse().ok()).unwrap_or_default()
}

/// A folder for the next install, named after the package.
pub(crate) fn next_folder(tools: &Path, name: &str) -> PathBuf {
    let number = folders(tools).last().map_or(1, |f| number(f) + 1);
    let name: String =
        name.trim().chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).take(40).collect();
    root(tools).join(format!("{number:04}-{name}"))
}

/// Every receipt that can be read, oldest install first, whatever its stage.
pub(crate) fn all(tools: &Path) -> Vec<Receipt> {
    folders(tools).iter().filter_map(|folder| Receipt::load(folder).ok()).collect()
}

/// The packages installed under `tools`, oldest first.
#[must_use]
pub fn installed(tools: &Path) -> Vec<Receipt> {
    all(tools).into_iter().filter(|r| r.stage == Stage::Installed).collect()
}
