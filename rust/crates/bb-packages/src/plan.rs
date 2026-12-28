//! Working out what adding or removing a package does, from what is installed and what the user has changed since.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result, bail, ensure};

use crate::archive::join;
use crate::change::{Step, commit};
use crate::duplicates;
use crate::gdt::{Gdt, Key, Merge, Source, decode, encode};
use crate::inspect::{Contents, FileState, hash, hash_bytes};
use crate::state::{Layer, Owner, Package, State, stored, stored_gdt};

/// Which version to use when a package and the Mod Tools have different ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Prefer {
    /// Whichever was changed last.
    #[default]
    Newest,
    Package,
    Installed,
}

/// A file or asset the package has a different version of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shared {
    /// The file's path, or the asset's type and name.
    pub name: String,
    /// Whether the package's version is the newer one.
    pub newer: bool,
}

/// An asset in the package that one of the user's own GDTs defines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Duplicate {
    /// The type, without `.gdf`.
    pub kind: String,
    pub name: String,
    /// The GDT that has it, relative to the Mod Tools folder.
    pub file: String,
    /// Whether the package's copy isn't installed. It has to be when assets derived from it are only in the package.
    pub left_out: bool,
}

/// What removing a package left behind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Removal {
    /// Files changed since the install, so they were left alone.
    pub kept: Vec<String>,
    /// Where the originals of `kept` files are, when there were any.
    pub backups: Option<PathBuf>,
}

/// A GDT as the packages left it, and as it is now.
struct LiveGdt {
    path: String,
    expected: Option<String>,
    text: Option<String>,
}

pub(crate) struct Plan<'a> {
    tools: &'a Path,
    old: State,
    state: State,
    sources: Vec<Source>,
    /// The files looked at so far, by lower-case path, with the SHA-256 of what is there.
    live: BTreeMap<String, (String, Option<String>)>,
    gdts: BTreeMap<String, LiveGdt>,
    /// Everything read so far that decides what the change does, for [`Plan::fingerprint`].
    seen: Vec<String>,
    pub shared: Vec<Shared>,
    pub duplicates: Vec<Duplicate>,
}

impl<'a> Plan<'a> {
    pub fn new(tools: &'a Path, state: State) -> Result<Self> {
        let mut sources = Vec::new();
        for layer in &state.gdts {
            let path = stored_gdt(tools, layer);
            let bytes = fs::read(&path).with_context(|| format!("The kept copy of {} is missing", layer.path))?;
            let gdt =
                Gdt::parse(decode(&bytes)).with_context(|| format!("The kept copy of {} is damaged", layer.path))?;
            sources.push(Source { layer: layer.clone(), gdt });
        }
        let expected = Merge::new(&sources, &state.elsewhere).files();
        let mut plan = Self {
            tools,
            seen: vec![format!("{state:?}")],
            old: state.clone(),
            state,
            sources,
            live: BTreeMap::new(),
            gdts: BTreeMap::new(),
            shared: Vec::new(),
            duplicates: Vec::new(),
        };
        for (key, (path, expected)) in expected {
            let text = read(&join(tools, &path))?;
            if let Some(text) = text.as_ref().filter(|t| **t != expected) {
                plan.keep_edits(&path, &expected, text)?;
            }
            plan.saw(&path, text.as_ref().map(|t| hash_bytes(&encode(t))).as_deref());
            plan.gdts.insert(key, LiveGdt { path, expected: Some(expected), text });
        }
        Ok(plan)
    }

    /// Notes what is at `path` now.
    fn saw(&mut self, path: &str, sha256: Option<&str>) {
        self.seen.push(format!("{path} {sha256:?} {}", modified(&join(self.tools, path))));
    }

    /// Stands for everything the plan was made from: the package, what is installed, and the files and GDTs it meets.
    /// Which versions are preferred isn't part of it.
    pub fn fingerprint(&self) -> String {
        hash_bytes(self.seen.join("\n").as_bytes())
    }

    /// Assets the user changed, added or deleted in a GDT stay that way.
    fn keep_edits(&mut self, path: &str, expected: &str, text: &str) -> Result<()> {
        let Some(live) = Gdt::parse(text.to_owned()) else {
            bail!("{path} was changed and can't be read any more. Fix or delete it first");
        };
        let ours: HashMap<Key, String> =
            Gdt::parse(expected.to_owned()).into_iter().flat_map(|g| g.blocks).map(|b| (b.key, b.content)).collect();
        let is_old = |s: &Source| s.is_edit() && s.layer.path.eq_ignore_ascii_case(path);
        let before: HashSet<Key> = self
            .sources
            .iter()
            .filter(|s| is_old(s))
            .flat_map(|s| s.gdt.blocks.iter().map(|b| b.key.clone()))
            .collect();
        let edited: HashSet<Key> = live
            .blocks
            .iter()
            .filter(|b| before.contains(&b.key) || ours.get(&b.key) != Some(&b.content))
            .map(|b| b.key.clone())
            .collect();
        let left: HashSet<&Key> = live.blocks.iter().map(|b| &b.key).collect();
        self.state.elsewhere.extend(ours.into_keys().filter(|k| !left.contains(k)));
        self.sources.retain(|s| !is_old(s));
        if let Some(gdt) = live.only(&edited) {
            let sha256 = hash_bytes(&encode(&gdt.text));
            let layer = Layer {
                owner: Owner::Edit,
                path: path.to_owned(),
                sha256,
                modified: modified(&join(self.tools, path)),
            };
            self.sources.push(Source { layer, gdt });
        }
        Ok(())
    }

    /// Makes what is at `path` now the last layer, when it isn't already.
    fn look(&mut self, path: &str) -> Result<()> {
        let key = path.to_lowercase();
        if self.live.contains_key(&key) {
            return Ok(());
        }
        let target = join(self.tools, path);
        ensure!(!target.is_dir(), "{} is a folder, and the package has a file with that name", target.display());
        let sha256 = target.exists().then(|| hash(&target)).transpose()?;
        self.saw(path, sha256.as_deref());
        let layers = self.state.files.entry(key.clone()).or_default();
        let last = layers.last().map(|l| l.sha256.clone());
        match &sha256 {
            Some(sha256) if last.as_ref() != Some(sha256) => {
                let owner = if layers.is_empty() { Owner::User } else { Owner::Edit };
                layers.push(Layer {
                    owner,
                    path: path.to_owned(),
                    sha256: sha256.clone(),
                    modified: modified(&target),
                });
            }
            Some(_) => {}
            None => layers.retain(|l| Some(&l.sha256) != last.as_ref()),
        }
        self.live.insert(key, (path.to_owned(), sha256));
        Ok(())
    }

    /// Adds a package, in place of any version of it that is installed.
    pub fn add(&mut self, contents: Contents, prefer: Prefer) -> Result<Package> {
        self.seen.push(contents.fingerprint());
        let info = contents.info;
        let package = Package {
            id: self.state.packages.iter().map(|p| p.id).max().unwrap_or_default() + 1,
            name: info.name.trim().to_owned(),
            version: info.version,
            author: info.author,
            files: contents.files.iter().map(|f| f.path.clone()).collect(),
        };
        let previous: Vec<u32> =
            self.state.packages.iter().filter(|p| p.is_named(&package.name)).map(|p| p.id).collect();
        let is_previous = |layer: &Layer| matches!(layer.owner, Owner::Package(id) if previous.contains(&id));

        let mut gdts = Vec::new();
        for file in contents.files {
            let layer = Layer { owner: Owner::Package(package.id), ..file };
            let gdt = contents.gdts.get(&layer.path).cloned();
            match gdt {
                Some(gdt) if self.look_at_gdt(&layer.path)? => gdts.push(Source { layer, gdt }),
                _ if self.gdts.contains_key(&layer.key()) => {
                    bail!("{} is a GDT other packages use, and this package's can't be merged with it", layer.path)
                }
                _ => self.add_file(layer, prefer, is_previous)?,
            }
        }
        self.add_gdts(gdts, prefer, is_previous)?;
        for id in previous {
            self.remove(id)?;
        }
        self.state.packages.push(package.clone());
        Ok(package)
    }

    fn add_file(&mut self, layer: Layer, prefer: Prefer, is_previous: impl Fn(&Layer) -> bool) -> Result<()> {
        self.look(&layer.path)?;
        let layers = self.state.files.entry(layer.key()).or_default();
        let floor = layers.iter().position(&is_previous).unwrap_or_default();
        layers.retain(|l| !is_previous(l));
        let differs = floor < layers.len() && layers.last().is_some_and(|l| l.sha256 != layer.sha256);
        let newest = position(layers, layer.modified).max(floor);
        if differs {
            self.shared.push(Shared { name: layer.path.clone(), newer: newest == layers.len() });
        }
        let at = match prefer {
            Prefer::Newest if differs => newest,
            Prefer::Installed if differs => layers.len() - 1,
            _ => layers.len(),
        };
        layers.insert(at, layer);
        Ok(())
    }

    /// How a file of an added package compares with what is there now.
    pub fn compare(&self, path: &str, sha256: &str) -> FileState {
        let key = path.to_lowercase();
        let now = match self.gdts.get(&key) {
            Some(live) => live.text.as_ref().map(|t| hash_bytes(&encode(t))),
            None => self.live.get(&key).and_then(|(_, now)| now.clone()),
        };
        match now {
            None => FileState::New,
            Some(now) if now == sha256 => FileState::Same,
            Some(_) => FileState::Differs,
        }
    }

    /// Whether the GDT at `path` can be merged. One that was there before any package becomes a source of its own.
    fn look_at_gdt(&mut self, path: &str) -> Result<bool> {
        let key = path.to_lowercase();
        if self.gdts.contains_key(&key) {
            return Ok(true);
        }
        if self.state.files.contains_key(&key) {
            return Ok(false);
        }
        let target = join(self.tools, path);
        let text = read(&target)?;
        self.saw(path, text.as_ref().map(|t| hash_bytes(&encode(t))).as_deref());
        if let Some(text) = &text {
            let Some(gdt) = Gdt::parse(text.clone()) else { return Ok(false) };
            let layer = Layer {
                owner: Owner::User,
                path: path.to_owned(),
                sha256: hash_bytes(&encode(text)),
                modified: modified(&target),
            };
            self.insert(Source { layer, gdt }, Prefer::Newest, 0);
        }
        self.gdts.insert(key, LiveGdt { path: path.to_owned(), expected: None, text });
        Ok(true)
    }

    /// Puts a source where `prefer` says, and under the user's edits.
    fn insert(&mut self, source: Source, prefer: Prefer, floor: usize) {
        let edits = self.sources.iter().position(Source::is_edit).unwrap_or(self.sources.len());
        let at = match prefer {
            Prefer::Newest => self.sources[..edits]
                .iter()
                .rposition(|s| s.layer.modified < source.layer.modified)
                .map_or(0, |i| i + 1),
            Prefer::Package => edits,
            Prefer::Installed => 0,
        };
        self.sources.insert(at.max(floor).min(edits), source);
    }

    fn add_gdts(&mut self, gdts: Vec<Source>, prefer: Prefer, is_previous: impl Fn(&Layer) -> bool) -> Result<()> {
        let last = self.sources.iter().rposition(|s| is_previous(&s.layer)).unwrap_or_default();
        let floor = self.sources[..last].iter().filter(|s| !is_previous(&s.layer)).count();
        self.sources.retain(|s| !is_previous(&s.layer));

        let assets: BTreeMap<Key, (String, String, String)> = gdts
            .iter()
            .flat_map(|s| &s.gdt.blocks)
            .map(|b| (b.key.clone(), (b.kind.clone(), b.name.clone(), b.content.clone())))
            .collect();
        let managed = self.gdts.keys().cloned().collect();
        let found = duplicates::find(self.tools, &assets.keys().cloned().collect(), &managed)?;
        self.seen.extend(found.iter().map(|asset| format!("{asset:?}")));
        self.state.elsewhere.retain(|k| !assets.contains_key(k));
        self.state.elsewhere.extend(found.iter().map(|(key, _)| key.clone()));

        let before = Merge::new(&self.sources, &self.state.elsewhere);
        let mut differ = Vec::new();
        let mut edited = Vec::new();
        for (key, (kind, name, content)) in &assets {
            match before.provider(key) {
                Some((source, _)) if source.is_edit() => edited.push((key.clone(), source.layer.path.clone())),
                Some((source, block)) if block.content != *content => {
                    differ.push((key.clone(), format!("{kind} {name}"), source.layer.modified));
                }
                _ => {}
            }
        }
        let modified = gdts.iter().map(|s| s.layer.modified).max().unwrap_or_default();
        for source in gdts {
            self.insert(source, prefer, floor);
        }

        let after = Merge::new(&self.sources, &self.state.elsewhere);
        let differ = differ.into_iter().filter(|(key, ..)| !after.left_out.contains(key));
        self.shared.extend(differ.map(|(_, name, theirs)| Shared { name, newer: theirs < modified }));
        let is_edited: HashSet<Key> = edited.iter().map(|(key, _)| key.clone()).collect();
        self.duplicates = found
            .into_iter()
            .chain(edited)
            .map(|(key, file)| {
                let (kind, name, _) = &assets[&key];
                let left_out = after.left_out.contains(&key) || is_edited.contains(&key);
                Duplicate { kind: kind.clone(), name: name.clone(), file, left_out }
            })
            .collect();
        Ok(())
    }

    pub fn remove(&mut self, id: u32) -> Result<()> {
        let index =
            self.state.packages.iter().position(|p| p.id == id).context("That package isn't installed any more")?;
        let package = self.state.packages.remove(index);
        for path in package.files {
            if self.gdts.contains_key(&path.to_lowercase()) {
                continue;
            }
            self.look(&path)?;
            if let Some(layers) = self.state.files.get_mut(&path.to_lowercase()) {
                layers.retain(|l| l.owner != Owner::Package(id));
            }
        }
        self.sources.retain(|s| s.layer.owner != Owner::Package(id));
        Ok(())
    }

    /// Makes the changes.
    pub fn commit(mut self, backups: &Path) -> Result<Removal> {
        let mut steps = Vec::new();
        let mut removal = Removal::default();
        let originals = self.file_steps(&mut steps, &mut removal);
        self.gdt_steps(&mut steps, &mut removal)?;
        for source in &self.sources {
            let path = stored_gdt(self.tools, &source.layer);
            if !path.exists() {
                write(&path, &source.gdt.text)?;
            }
        }
        self.state.gdts = self.sources.iter().map(|s| s.layer.clone()).collect();
        let used: HashSet<&Key> = self.sources.iter().flat_map(|s| s.gdt.blocks.iter().map(|b| &b.key)).collect();
        self.state.elsewhere.retain(|k| used.contains(k));
        removal.backups = (!originals.is_empty()).then(|| backups.to_path_buf());

        let tools = self.tools;
        commit(tools, &self.old, &self.state, steps, || {
            for layer in &originals {
                let to = join(backups, &layer.path);
                fs::create_dir_all(to.parent().unwrap_or(backups))
                    .and_then(|()| fs::copy(stored(tools, &layer.path, &layer.sha256), &to))
                    .with_context(|| format!("Couldn't write {}", to.display()))?;
            }
            Ok(())
        })?;
        Ok(removal)
    }

    /// Returns the user's originals of files that stay as they are now.
    fn file_steps(&mut self, steps: &mut Vec<Step>, removal: &mut Removal) -> Vec<Layer> {
        let mut originals = Vec::new();
        for (key, (path, from)) in &self.live {
            let layers = self.state.files.remove(key).unwrap_or_default();
            let last = layers.last().cloned();
            let to = last.as_ref().map(|l| l.sha256.clone());
            if *from != to {
                let touch = from.is_some() && last.as_ref().is_some_and(Layer::is_package);
                steps.push(Step { path: path.clone(), from: from.clone(), to, touch });
            }
            if layers.iter().any(Layer::is_package) {
                self.state.files.insert(key.clone(), layers);
            } else if let Some(last) = last.filter(|l| l.owner == Owner::Edit) {
                removal.kept.push(path.clone());
                originals.extend(layers.into_iter().find(|l| l.owner == Owner::User && l.sha256 != last.sha256));
            }
        }
        originals
    }

    fn gdt_steps(&mut self, steps: &mut Vec<Step>, removal: &mut Removal) -> Result<()> {
        let used: HashSet<String> =
            self.sources.iter().filter(|s| s.layer.is_package()).map(|s| s.layer.key()).collect();
        let (kept, users): (Vec<_>, Vec<_>) = self.sources.drain(..).partition(|s| used.contains(&s.layer.key()));
        self.sources = kept;
        let mut files = Merge::new(&users, &BTreeSet::new()).files();
        self.state.elsewhere.extend(users.iter().flat_map(|s| s.gdt.blocks.iter().map(|b| b.key.clone())));
        removal.kept.extend(users.iter().filter(|s| s.is_edit()).map(|s| s.layer.path.clone()));
        files.extend(Merge::new(&self.sources, &self.state.elsewhere).files());

        for (key, live) in &self.gdts {
            let text = files.remove(key).map(|(_, text)| text);
            if text == live.text || (text.is_some() && text == live.expected) {
                continue;
            }
            let parse = |text: &Option<String>| text.clone().and_then(Gdt::parse);
            if let (Some(new), Some(now)) = (parse(&text), parse(&live.text))
                && new.same_assets(&now)
            {
                continue;
            }
            let sha256 = |text: &Option<String>| text.as_ref().map(|t| hash_bytes(&encode(t)));
            let step = Step { path: live.path.clone(), from: sha256(&live.text), to: sha256(&text), touch: false };
            if let (Some(text), Some(to)) = (&text, &step.to) {
                write(&stored(self.tools, &live.path, to), text)?;
            }
            steps.push(step);
        }
        Ok(())
    }
}

/// Just above the last layer older than `modified`.
fn position(layers: &[Layer], modified: u64) -> usize {
    layers.iter().rposition(|l| l.modified < modified).map_or(0, |i| i + 1)
}

fn read(path: &Path) -> Result<Option<String>> {
    if !path.exists() {
        return Ok(None);
    }
    let bytes = fs::read(path).with_context(|| format!("Couldn't read {}", path.display()))?;
    Ok(Some(decode(&bytes)))
}

fn write(path: &Path, text: &str) -> Result<()> {
    fs::write(path, encode(text)).with_context(|| format!("Couldn't write {}", path.display()))
}

fn modified(path: &Path) -> u64 {
    let time = fs::metadata(path).and_then(|m| m.modified()).ok();
    time.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}
