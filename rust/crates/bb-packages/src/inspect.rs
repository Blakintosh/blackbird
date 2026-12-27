//! Checking a package against the Mod Tools folder. Changes nothing.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

use crate::archive::{self, Activity, Entry, PackageInfo};
use crate::duplicates::{self, Duplicate};
use crate::receipt;

/// The most of a readme or licence that is kept to show.
const MAX_TEXT: u64 = 1024 * 1024;

/// What installing would do to one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileState {
    New,
    /// The same file is there already.
    Same,
    /// A different file is there. It's backed up first.
    Replaces,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageFile {
    /// Relative to the Mod Tools folder, with `/` between folders.
    pub path: String,
    pub size: u64,
    pub state: FileState,
}

/// A package, and what installing it would do.
#[derive(Clone, Debug)]
pub struct Inspection {
    pub package: PathBuf,
    pub info: PackageInfo,
    pub readme: Option<String>,
    pub license: Option<String>,
    pub files: Vec<PackageFile>,
    pub duplicates: Vec<Duplicate>,
    /// The version installed now, when a package with this name is ("" when it has no version).
    pub installed: Option<String>,
}

impl Inspection {
    pub fn with(&self, state: FileState) -> impl Iterator<Item = &PackageFile> {
        self.files.iter().filter(move |f| f.state == state)
    }

    #[must_use]
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// The package's description, gathered from its root files as they are read.
#[derive(Default)]
pub(crate) struct Details {
    info: Option<PackageInfo>,
    readme: Option<String>,
    license: Option<String>,
}

impl Details {
    pub fn read(&mut self, entry: Entry<'_>) -> Result<()> {
        let name = entry.path.to_lowercase();
        let mut bytes = Vec::new();
        entry.data.take(MAX_TEXT).read_to_end(&mut bytes)?;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if name == "package.json" {
            self.info = Some(PackageInfo::parse(&text)?);
        } else if name.starts_with("readme") {
            self.readme = Some(text);
        } else if name.starts_with("license") || name.starts_with("licence") {
            self.license = Some(text);
        }
        Ok(())
    }

    pub fn info(&self) -> Result<PackageInfo> {
        self.info.clone().context("It has no package.json, so it isn't a package")
    }
}

/// Reads the whole package and compares it with the files under `tools`.
pub fn inspect(tools: &Path, package: &Path, activity: &Activity) -> Result<Inspection> {
    let mut details = Details::default();
    let mut files = Vec::new();
    let mut gdts = Vec::new();
    archive::read(package, activity, |entry| {
        if entry.is_detail() {
            return details.read(entry);
        }
        let Entry { path, size, data } = entry;
        let mut text = path.to_lowercase().ends_with(".gdt").then(Vec::new);
        let sha256 = match &mut text {
            Some(text) => copy(data, text)?,
            None => copy(data, &mut io::sink())?,
        };
        if let Some(text) = text {
            gdts.push((path.clone(), String::from_utf8_lossy(&text).into_owned()));
        }
        let state = compare(&archive::join(tools, &path), size, &sha256)?;
        files.push(PackageFile { path, size, state });
        Ok(())
    })?;
    let info = details.info()?;
    ensure!(!files.is_empty(), "It has nothing to install");

    let current: Vec<_> = receipt::installed(tools).into_iter().filter(|r| r.is_named(&info.name)).collect();
    let mut replaced: HashSet<String> = gdts.iter().map(|(path, _)| path.to_lowercase()).collect();
    replaced.extend(current.iter().flat_map(|r| r.files.iter().map(|f| f.path.to_lowercase())));
    Ok(Inspection {
        package: package.to_path_buf(),
        duplicates: duplicates::find(tools, &gdts, &replaced),
        installed: current.last().map(|r| r.version.clone().unwrap_or_default()),
        info,
        readme: details.readme,
        license: details.license,
        files,
    })
}

/// What's at `target` now, against a file of this size and hash.
pub(crate) fn compare(target: &Path, size: u64, sha256: &str) -> Result<FileState> {
    let Ok(current) = fs::metadata(target) else { return Ok(FileState::New) };
    ensure!(current.is_file(), "{} is a folder, and the package has a file with that name", target.display());
    let same = current.len() == size && hash(target)? == sha256;
    Ok(if same { FileState::Same } else { FileState::Replaces })
}

pub(crate) fn hash(path: &Path) -> Result<String> {
    let file = fs::File::open(path).with_context(|| format!("Couldn't read {}", path.display()))?;
    copy(&mut io::BufReader::with_capacity(1 << 20, file), &mut io::sink())
}

/// Copies everything and returns its SHA-256.
pub(crate) fn copy(from: &mut dyn Read, to: &mut dyn Write) -> Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 18];
    loop {
        let count = from.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
        to.write_all(&buffer[..count])?;
    }
    Ok(format!("{:x}", hasher.finalize()))
}
