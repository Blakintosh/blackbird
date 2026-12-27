//! Reading a package, which is a zip, and the rules its paths must follow.

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use anyhow::{Context, Result, bail, ensure};
use bb_fsops::analysis::gdt::strip_json_extras;
use serde::Deserialize;
use time::OffsetDateTime;
use zip::ZipArchive;

const EXTENSION: &str = "zip";
/// Folders the Mod Tools' own programs live in.
const PROGRAM_FOLDERS: [&str; 3] = ["bin", "gdtdb", ".blackbird"];
const PROGRAM_EXTENSIONS: [&str; 14] =
    ["exe", "dll", "com", "scr", "msi", "bat", "cmd", "ps1", "vbs", "vbe", "wsf", "hta", "lnk", "reg"];
const RESERVED_NAMES: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9", "lpt1", "lpt2",
    "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Whether `path` is named like a package.
#[must_use]
pub fn is_package(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}

/// `package.json`: what the author says about the package.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct PackageInfo {
    pub name: String,
    pub version: Option<String>,
    pub author: Option<String>,
    pub description: Option<String>,
    pub website: Option<String>,
}

impl PackageInfo {
    pub(crate) fn parse(text: &str) -> Result<Self> {
        let text = strip_json_extras(text.trim_start_matches('\u{feff}'));
        let info: Self = serde_json::from_str(&text).context("Its package.json can't be read")?;
        ensure!(!info.name.trim().is_empty(), "Its package.json has no name");
        Ok(info)
    }
}

/// A running read's progress, and the way to stop it. Share it with the UI.
#[derive(Debug, Default)]
pub struct Activity {
    read: AtomicU64,
    total: AtomicU64,
    cancelled: AtomicBool,
}

impl Activity {
    /// How much of the package has been read, from 0 to 1.
    #[must_use]
    pub fn progress(&self) -> f32 {
        let total = self.total.load(Ordering::Relaxed);
        if total == 0 { 0.0 } else { self.read.load(Ordering::Relaxed) as f32 / total as f32 }
    }

    /// Stops the read at its next block. Files already being moved into place are finished first.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

struct Tracked<'a> {
    file: File,
    activity: &'a Activity,
}

impl Read for Tracked<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.activity.is_cancelled() {
            return Err(io::Error::other("Cancelled"));
        }
        let count = self.file.read(buffer)?;
        self.activity.read.fetch_add(count as u64, Ordering::Relaxed);
        Ok(count)
    }
}

impl Seek for Tracked<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.file.seek(position)
    }
}

/// One file in a package.
pub(crate) struct Entry<'a> {
    /// Relative, with `/` between folders, and checked: joining it to the Mod Tools folder stays inside.
    pub path: String,
    pub size: u64,
    /// When the author last changed it, in seconds since 1970.
    pub modified: u64,
    pub data: &'a mut dyn Read,
}

impl Entry<'_> {
    /// A file at the package's root describes it and is never installed.
    pub fn is_detail(&self) -> bool {
        !self.path.contains('/')
    }
}

/// Reads every file in the package, in order, and checks its checksum.
pub(crate) fn read(package: &Path, activity: &Activity, mut each: impl FnMut(Entry<'_>) -> Result<()>) -> Result<()> {
    let name = package.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let file = File::open(package).with_context(|| format!("Couldn't open {name}"))?;
    activity.total.store(file.metadata()?.len(), Ordering::Relaxed);

    let damaged = || format!("{name} is damaged or isn't a package");
    let mut archive = ZipArchive::new(Tracked { file, activity }).with_context(damaged)?;
    activity.read.store(0, Ordering::Relaxed);
    let mut seen = HashSet::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).with_context(damaged)?;
        if entry.is_dir() {
            continue;
        }
        let path = entry.name().replace('\\', "/");
        ensure!(!entry.is_symlink(), "{path} isn't a plain file, so this package can't be installed");
        check_path(&path)?;
        ensure!(seen.insert(path.to_lowercase()), "{path} is in the package twice");
        let size = entry.size();
        let date = entry.last_modified().and_then(|date| OffsetDateTime::try_from(date).ok());
        let modified = date.map_or(0, |date| date.unix_timestamp().unsigned_abs());
        each(Entry { path, size, modified, data: &mut entry }).map_err(|error| {
            let kind = error.root_cause().downcast_ref::<io::Error>().map(io::Error::kind);
            if kind == Some(io::ErrorKind::InvalidData) { error.context(damaged()) } else { error }
        })?;
        io::copy(&mut entry, &mut io::sink()).with_context(damaged)?;
    }
    Ok(())
}

pub(crate) fn check_path(path: &str) -> Result<()> {
    for part in path.split('/') {
        let stem = part.split('.').next().unwrap_or_default().trim_end().to_lowercase();
        let safe = !part.is_empty()
            && !part.ends_with(['.', ' '])
            && !part.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
            && !part.contains(char::is_control)
            && !RESERVED_NAMES.contains(&stem.as_str());
        ensure!(safe, "“{path}” isn't a path a package may install to");
    }
    let Some((folder, _)) = path.split_once('/') else { return Ok(()) };
    if PROGRAM_FOLDERS.iter().any(|f| f.eq_ignore_ascii_case(folder)) {
        bail!("It would change the Mod Tools' own files ({path}), and packages may only add assets");
    }
    let extension = path.rsplit(['.', '/']).next().unwrap_or_default();
    if PROGRAM_EXTENSIONS.iter().any(|e| e.eq_ignore_ascii_case(extension)) {
        bail!("It has a program in it ({path}), and packages may only add assets");
    }
    Ok(())
}

/// Where a checked package path lands under `root`.
pub(crate) fn join(root: &Path, path: &str) -> PathBuf {
    path.split('/').fold(root.to_path_buf(), |folder, part| folder.join(part))
}
