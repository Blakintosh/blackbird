//! Reading a package, and checking it against the Mod Tools folder without changing anything.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

use crate::archive::{self, Activity, Entry, PackageInfo};
use crate::gdt::{Gdt, decode};
use crate::plan::{Duplicate, Plan, Prefer, Shared};
use crate::state::{Layer, Owner, State, store, stored};

/// The most of a readme or licence that is kept to show.
const MAX_TEXT: u64 = 1024 * 1024;

/// What is where a file goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileState {
    New,
    /// The same file is there already.
    Same,
    /// A different version is there.
    Differs,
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
    /// Files and assets the Mod Tools have a different version of. The user picks with [`Prefer`].
    pub shared: Vec<Shared>,
    pub duplicates: Vec<Duplicate>,
    /// The version installed now, when a package with this name is ("" when it has no version).
    pub installed: Option<String>,
    /// What all of this was worked out from, so an install can tell that some of it has changed since.
    pub(crate) fingerprint: String,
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

/// Everything in a package.
pub(crate) struct Contents {
    pub info: PackageInfo,
    readme: Option<String>,
    license: Option<String>,
    /// The owner isn't set yet.
    pub files: Vec<Layer>,
    sizes: Vec<u64>,
    /// The GDTs that can be merged, by path.
    pub gdts: HashMap<String, Gdt>,
}

impl Contents {
    /// Everything about the package that decides what installing it does.
    pub fn fingerprint(&self) -> String {
        let files = self.files.iter().map(|f| format!("{}\n{}\n{}\n", f.path, f.sha256, f.modified));
        hash_bytes(files.fold(format!("{:?}\n", self.info), |all, file| all + &file).as_bytes())
    }
}

/// Reads the whole package, and unpacks it into the store when `unpack` has the Mod Tools folder.
pub(crate) fn read(package: &Path, activity: &Activity, unpack: Option<&Path>) -> Result<Contents> {
    let (mut info, mut readme, mut license) = (None, None, None);
    let (mut files, mut sizes, mut gdts) = (Vec::new(), Vec::new(), HashMap::new());
    archive::read(package, activity, |entry| {
        if entry.is_detail() {
            let name = entry.path.to_lowercase();
            let mut bytes = Vec::new();
            entry.data.take(MAX_TEXT).read_to_end(&mut bytes)?;
            let text = String::from_utf8_lossy(&bytes).into_owned();
            if name == "package.json" {
                info = Some(PackageInfo::parse(&text)?);
            } else if name.starts_with("readme") {
                readme = Some(text);
            } else if name.starts_with("license") || name.starts_with("licence") {
                license = Some(text);
            }
            return Ok(());
        }
        let Entry { path, size, modified, data } = entry;
        let mut bytes = Vec::new();
        let is_gdt = path.to_lowercase().ends_with(".gdt");
        let mut data: Box<dyn Read> = if is_gdt {
            data.read_to_end(&mut bytes)?;
            Box::new(bytes.as_slice())
        } else {
            Box::new(data)
        };
        let sha256 = match unpack {
            Some(tools) => {
                let staged = store(tools).join("unpacking");
                let mut file =
                    fs::File::create(&staged).with_context(|| format!("Couldn't write {}", staged.display()))?;
                let sha256 = copy(&mut data, &mut file).with_context(|| format!("Couldn't unpack {path}"))?;
                drop(file);
                fs::rename(&staged, stored(tools, &path, &sha256))
                    .with_context(|| format!("Couldn't unpack {path}"))?;
                sha256
            }
            None => copy(&mut data, &mut io::sink())?,
        };
        drop(data);
        if let Some(gdt) = is_gdt.then(|| Gdt::parse(decode(&bytes))).flatten() {
            gdts.insert(path.clone(), gdt);
        }
        files.push(Layer { owner: Owner::User, path, sha256, modified, parents: BTreeSet::new() });
        sizes.push(size);
        Ok(())
    })?;
    ensure!(!activity.is_cancelled(), "Cancelled");
    let info = info.context("It has no package.json, so it isn't a package")?;
    ensure!(!files.is_empty(), "It has nothing to install");
    Ok(Contents { info, readme, license, files, sizes, gdts })
}

/// Reads the whole package and compares it with the files under `tools`.
pub fn inspect(tools: &Path, package: &Path, activity: &Activity) -> Result<Inspection> {
    let state = State::load(tools)?;
    let mut contents = read(package, activity, None)?;
    let info = contents.info.clone();
    let (readme, license) = (contents.readme.take(), contents.license.take());
    let installed =
        state.packages.iter().rfind(|p| p.is_named(&info.name)).map(|p| p.version.clone().unwrap_or_default());
    let mut files: Vec<PackageFile> = Vec::new();
    let hashes: Vec<String> = contents.files.iter().map(|f| f.sha256.clone()).collect();
    for (file, &size) in contents.files.iter().zip(&contents.sizes) {
        files.push(PackageFile { path: file.path.clone(), size, state: FileState::New });
    }
    let mut plan = Plan::new(tools, state)?;
    plan.add(contents, Prefer::Newest)?;
    for (file, sha256) in files.iter_mut().zip(&hashes) {
        file.state = plan.compare(&file.path, sha256);
    }
    let fingerprint = plan.fingerprint();
    let (shared, duplicates) = (plan.shared, plan.duplicates);
    let package = package.to_path_buf();
    Ok(Inspection { package, info, readme, license, files, shared, duplicates, installed, fingerprint })
}

pub(crate) fn hash(path: &Path) -> Result<String> {
    let file = fs::File::open(path).with_context(|| format!("Couldn't read {}", path.display()))?;
    copy(&mut io::BufReader::with_capacity(1 << 20, file), &mut io::sink())
        .with_context(|| format!("Couldn't read {}", path.display()))
}

pub(crate) fn hash_bytes(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Copies everything and returns its SHA-256.
fn copy(from: &mut dyn Read, to: &mut dyn Write) -> Result<String> {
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
