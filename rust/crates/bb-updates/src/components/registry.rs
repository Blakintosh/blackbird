//! Where the Mod Tools apps leave notes for each other (BB-COMP-01/02, BB-DRAG-06):
//! `%LOCALAPPDATA%\BO3ModTools\components\<install hash>\<id>.json`, one folder per Black Ops III install, and
//! Blackbird's own entry, `blackbird.json`.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use bb_core::build::command::LinkOutcome;
use bb_core::build::text::{cmp_ignore_case, eq_ignore_case};
use chrono::{DateTime, Utc};
use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;

use crate::text::round_trip_utc;

/// At most this many projects' last builds are kept.
pub const MAX_PROJECTS: usize = 100;

/// FNV-1a 64 of the canonical path, lower-cased, `/` as `\`, without a trailing `\`, as 16 hex digits (the Stock
/// Library's derivation).
pub fn fnv1a64_hex(canonical: &str) -> String {
    let text = canonical.to_lowercase().replace('/', "\\");
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.trim_end_matches('\\').bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// The install path as the Stock Library stores and hashes it: the final path Windows resolves it to (links and
/// substituted drives followed, `GetFinalPathNameByHandle` through `std::fs::canonicalize`), without the `\\?\`
/// prefix. A folder that isn't there is hashed as given (made absolute).
pub fn canonical(install: &str) -> String {
    let full = std::path::absolute(install).unwrap_or_else(|_| PathBuf::from(install));
    let resolved = if full.is_dir() { std::fs::canonicalize(&full).unwrap_or_else(|_| full.clone()) } else { full };
    let text = resolved.to_string_lossy().into_owned();
    if let Some(unc) = text.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{unc}")
    } else if let Some(local) = text.strip_prefix("\\\\?\\") {
        local.to_string()
    } else {
        text
    }
}

/// The install hash for `install` (BB-COMP-01).
pub fn install_hash(install: &str) -> String {
    fnv1a64_hex(&canonical(install))
}

/// The registry root and the files under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegistryPaths {
    pub root: PathBuf,
}

impl RegistryPaths {
    /// `%LOCALAPPDATA%\BO3ModTools`, or `<data>\BO3ModTools` when `BLACKBIRD_DATA_DIR` overrides the data folder.
    pub fn new(data_dir_override: Option<&Path>, local_app_data: &Path) -> Self {
        let base = data_dir_override.unwrap_or(local_app_data);
        Self { root: base.join("BO3ModTools") }
    }

    /// From the process: `BLACKBIRD_DATA_DIR` and `LOCALAPPDATA`.
    pub fn from_env() -> Self {
        let data = std::env::var_os("BLACKBIRD_DATA_DIR").filter(|v| !v.is_empty()).map(PathBuf::from);
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default();
        Self::new(data.as_deref(), &local)
    }

    pub fn components_folder(&self, install: &str) -> PathBuf {
        self.root.join("components").join(install_hash(install))
    }

    /// `<root>\components\<hash>\<id>.json`.
    pub fn entry(&self, install: &str, id: &str) -> PathBuf {
        self.components_folder(install).join(format!("{id}.json"))
    }

    /// The Stock Library's index for this install.
    pub fn stock_db(&self, install: &str) -> PathBuf {
        self.root.join("stock").join(install_hash(install)).join("stock.db")
    }

    /// A component's own daily update cache, deleted after it is replaced.
    pub fn update_cache(&self, id: &str) -> PathBuf {
        self.root.join("updates").join(format!("{id}.json"))
    }

    /// A string field of another app's entry, or None (missing, unreadable, being rewritten, blank).
    pub fn entry_text(&self, install: &str, id: &str, key: &str) -> Option<String> {
        read_text_field(&self.entry(install, id), key)
    }
}

/// A non-blank string field of a JSON file.
pub fn read_text_field(path: &Path, key: &str) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let root: Value = serde_json::from_str(&text).ok()?;
    root.get(key)?.as_str().filter(|t| !t.trim().is_empty()).map(str::to_string)
}

/// One project's last link.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildRecord {
    pub linker: String,
    pub fell_back: bool,
    pub exit: i32,
    pub ran: bool,
    pub time: String,
}

/// A record as read back: ours, or something another writer left (kept as it was).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
enum Stored {
    Record(BuildRecord),
    Other(Value),
}

impl Stored {
    fn time(&self) -> Option<&str> {
        match self {
            Stored::Record(r) => Some(&r.time),
            Stored::Other(v) => v.get("time").and_then(Value::as_str),
        }
    }
}

/// What Blackbird knows about the Dragon it would link with, for the entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DragonState {
    /// `BLACKBIRD_DRAGON` or `<tools>\bin\dragon.exe`, whether or not it exists.
    pub configured: String,
    pub found: bool,
    pub version: Option<String>,
    pub has_stock_carry: bool,
    /// The configured Dragon is the one `BLACKBIRD_DRAGON` names.
    pub dev_build: bool,
}

/// Blackbird's entry in the components registry. Builds from earlier runs stay in the file: they're read once,
/// before the first write replaces it. The owner serialises calls (an actor); every write is best effort.
#[derive(Debug)]
pub struct ComponentRegistry {
    paths: RegistryPaths,
    builds: Vec<(String, Stored)>,
    loaded_for: Option<String>,
}

#[derive(Serialize)]
struct Entry<'a> {
    id: &'a str,
    version: &'a str,
    path: &'a str,
    use_dragon: bool,
    dragon_path: &'a str,
    dragon_effective: bool,
    dragon_version: Option<&'a str>,
    dragon_dev_build: bool,
    written_at: String,
    last_builds: Builds<'a>,
}

/// `last_builds`, written in project order (case-insensitive).
struct Builds<'a>(&'a [(String, Stored)]);

impl Serialize for Builds<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sorted: Vec<&(String, Stored)> = self.0.iter().collect();
        sorted.sort_by(|a, b| cmp_ignore_case(&a.0, &b.0));
        let mut map = serializer.serialize_map(Some(sorted.len()))?;
        for (project, record) in sorted {
            map.serialize_entry(project, record)?;
        }
        map.end()
    }
}

/// What the entry says about Blackbird itself and its settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryInputs<'a> {
    pub install: &'a str,
    pub version: &'a str,
    /// The running exe.
    pub exe_path: &'a str,
    pub use_dragon: bool,
    pub dragon: &'a DragonState,
}

impl ComponentRegistry {
    pub fn new(paths: RegistryPaths) -> Self {
        Self { paths, builds: Vec::new(), loaded_for: None }
    }

    pub fn paths(&self) -> &RegistryPaths {
        &self.paths
    }

    fn load_builds(&mut self, install: &str) {
        if self.loaded_for.as_deref() == Some(install) {
            return;
        }
        self.loaded_for = Some(install.to_string());
        self.builds.clear();
        let Ok(text) = std::fs::read_to_string(self.paths.entry(install, "blackbird")) else { return };
        let Ok(Value::Object(root)) = serde_json::from_str::<Value>(&text) else { return };
        if let Some(Value::Object(old)) = root.get("last_builds") {
            for (project, record) in old {
                if record.is_object() {
                    let stored = serde_json::from_value(record.clone()).map_or_else(|_| Stored::Other(record.clone()), Stored::Record);
                    self.builds.push((project.clone(), stored));
                }
            }
        }
    }

    /// Notes how a project's link went (the latest per project, at most [`MAX_PROJECTS`]) and rewrites the entry.
    pub fn record_build(&mut self, inputs: &EntryInputs<'_>, project: &str, outcome: &LinkOutcome, now: DateTime<Utc>) {
        self.load_builds(inputs.install);
        let record = Stored::Record(BuildRecord {
            linker: outcome.linker.name().to_string(),
            fell_back: outcome.fell_back,
            exit: outcome.exit_code,
            ran: outcome.ran,
            time: round_trip_utc(now),
        });
        match self.builds.iter_mut().find(|(p, _)| eq_ignore_case(p, project)) {
            Some(slot) => slot.1 = record,
            None => self.builds.push((project.to_string(), record)),
        }
        // Newest first by time (ordinal, no time last); a stable sort keeps ties in their order.
        self.builds.sort_by(|a, b| match (a.1.time(), b.1.time()) {
            (Some(x), Some(y)) => y.as_bytes().cmp(x.as_bytes()),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        });
        self.builds.truncate(MAX_PROJECTS);
        self.write(inputs, now);
    }

    /// The entry's JSON, as written.
    pub fn render(&mut self, inputs: &EntryInputs<'_>, now: DateTime<Utc>) -> String {
        self.load_builds(inputs.install);
        let dragon = inputs.dragon;
        let entry = Entry {
            id: "blackbird",
            version: inputs.version,
            path: inputs.exe_path,
            use_dragon: inputs.use_dragon,
            dragon_path: &dragon.configured,
            dragon_effective: inputs.use_dragon && dragon.found && dragon.has_stock_carry,
            dragon_version: if dragon.found { dragon.version.as_deref() } else { None },
            dragon_dev_build: dragon.found && dragon.dev_build,
            written_at: round_trip_utc(now),
            last_builds: Builds(&self.builds),
        };
        serde_json::to_string_pretty(&entry).unwrap_or_default()
    }

    /// Rewrites the entry from the current settings and tools: whole, to a temp file renamed over the old one, so a
    /// reader never sees half of it. Skipped when the install folder isn't there; failures are ignored (nothing
    /// reads this to build).
    pub fn write(&mut self, inputs: &EntryInputs<'_>, now: DateTime<Utc>) {
        if inputs.install.trim().is_empty() || !Path::new(inputs.install).is_dir() {
            return;
        }
        let json = self.render(inputs, now);
        let target = self.paths.entry(inputs.install, "blackbird");
        let temp = PathBuf::from(format!("{}.{}.tmp", target.display(), std::process::id()));
        let written = target
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&temp, json.as_bytes()))
            .and_then(|()| std::fs::rename(&temp, &target));
        if written.is_err() {
            crate::feed::try_delete(&temp);
        }
    }
}

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;
