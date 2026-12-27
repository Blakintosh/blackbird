//! What is installed, in `<tools>\.blackbird\packages\packages.json`, and the files kept beside it in `store`.
//!
//! Each file a package has is a stack of layers: what the user had, then each package's copy. The last layer is the one
//! in the Mod Tools folder; the others wait in the store until the ones above them are removed.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::change::Step;
use crate::gdt::Key;

const SCHEMA: &str = "blackbird.packages/1";

/// An installed package.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    pub id: u32,
    pub name: String,
    pub version: Option<String>,
    pub author: Option<String>,
    /// Relative to the Mod Tools folder, with `/` between folders.
    pub files: Vec<String>,
}

impl Package {
    #[must_use]
    pub fn is_named(&self, name: &str) -> bool {
        self.name.to_lowercase() == name.trim().to_lowercase()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Owner {
    /// There before any package.
    User,
    /// The user's change to a file a package installed.
    Edit,
    Package(u32),
}

/// One version of a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Layer {
    pub owner: Owner,
    pub path: String,
    pub sha256: String,
    /// When its author last changed it, in seconds since 1970.
    pub modified: u64,
}

impl Layer {
    pub fn key(&self) -> String {
        self.path.to_lowercase()
    }

    pub fn is_package(&self) -> bool {
        matches!(self.owner, Owner::Package(_))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct State {
    schema: String,
    pub packages: Vec<Package>,
    /// Lower-case path to its layers.
    pub files: BTreeMap<String, Vec<Layer>>,
    /// GDTs are merged asset by asset, and later ones win. Their original texts are always in the store.
    pub gdts: Vec<Layer>,
    /// Assets in the packages that the user's own GDTs define.
    pub elsewhere: BTreeSet<Key>,
    /// The file moves of a change that hasn't finished.
    pub change: Vec<Step>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            schema: SCHEMA.into(),
            packages: Vec::new(),
            files: BTreeMap::new(),
            gdts: Vec::new(),
            elsewhere: BTreeSet::new(),
            change: Vec::new(),
        }
    }
}

impl State {
    pub fn load(tools: &Path) -> Result<Self> {
        let path = file(tools);
        if !path.exists() {
            let kept = fs::read_dir(store(tools)).is_ok_and(|mut d| d.next().is_some());
            ensure!(!kept, "{} is missing, so the installed packages aren't known", path.display());
            return Ok(Self::default());
        }
        let bytes = fs::read(&path).with_context(|| format!("Couldn't read {}", path.display()))?;
        let state: Self = serde_json::from_slice(&bytes).with_context(|| format!("{} is damaged", path.display()))?;
        ensure!(state.schema == SCHEMA, "{} is from a newer Blackbird", path.display());
        Ok(state)
    }

    pub fn save(&self, tools: &Path) -> Result<()> {
        let path = file(tools);
        let temporary = path.with_extension("json.tmp");
        fs::create_dir_all(store(tools))
            .and_then(|()| fs::write(&temporary, serde_json::to_vec(self)?))
            .and_then(|()| fs::rename(&temporary, &path))
            .with_context(|| format!("Couldn't write {}", path.display()))
    }

    /// Deletes everything in the store that no layer needs.
    pub fn clean(&self, tools: &Path) {
        let waiting = self.files.values().flat_map(|layers| {
            let live = layers.last().map(|l| l.sha256.as_str()).unwrap_or_default();
            layers.iter().filter(move |l| l.sha256 != live).map(|l| stored(tools, &l.path, &l.sha256))
        });
        let needed: HashSet<PathBuf> = waiting.chain(self.gdts.iter().map(|l| stored_gdt(tools, l))).collect();
        for entry in fs::read_dir(store(tools)).into_iter().flatten().flatten() {
            if !needed.contains(&entry.path()) {
                fs::remove_file(entry.path()).ok();
            }
        }
    }
}

fn file(tools: &Path) -> PathBuf {
    tools.join(".blackbird").join("packages").join("packages.json")
}

pub(crate) fn store(tools: &Path) -> PathBuf {
    tools.join(".blackbird").join("packages").join("store")
}

/// Where a version of a file waits while it isn't in the Mod Tools folder.
pub(crate) fn stored(tools: &Path, path: &str, sha256: &str) -> PathBuf {
    let name = Sha256::digest(format!("{}\n{sha256}", path.to_lowercase()));
    store(tools).join(format!("{name:x}"))
}

/// Where a GDT's original text is.
pub(crate) fn stored_gdt(tools: &Path, layer: &Layer) -> PathBuf {
    stored(tools, &layer.path, &layer.sha256).with_extension("gdt")
}
