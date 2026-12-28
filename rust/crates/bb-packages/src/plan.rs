//! Working out what adding or removing a package does, from what is installed and what the user has changed since.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result, bail, ensure};

use crate::archive::join;
use crate::change::{Step, commit};
use crate::duplicates;
use crate::gdt::{Block, Gdt, Key, Merge, Settled, Source, decode, encode};
use crate::inspect::{Contents, FileState, hash, hash_bytes};
use crate::state::{Layer, Owner, Package, State, original, store, stored, stored_gdt};

/// Which version to use when a package and the Mod Tools have different ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Prefer {
    /// Whichever was changed last.
    #[default]
    Newest,
    Package,
    Installed,
}

impl Prefer {
    pub const ALL: [Self; 3] = [Self::Newest, Self::Package, Self::Installed];
}

/// A file or asset the package has a different version of, where the choice decides which is used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shared {
    /// The file's path, or the asset's type and name.
    pub name: String,
    /// The choices that use the package's version. The others use an installed one.
    pub package_for: Vec<Prefer>,
}

/// An asset in the package that one of the user's own GDTs defines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Duplicate {
    /// The type, without `.gdf`.
    pub kind: String,
    pub name: String,
    /// The GDT that has it, relative to the Mod Tools folder.
    pub file: String,
    /// The choices that leave the package's copy out. It has to be installed when assets derived from it are only in
    /// packages.
    pub left_out_for: Vec<Prefer>,
}

/// What removing a package left behind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Removal {
    /// Files changed since the install, so they were left alone.
    pub kept: Vec<String>,
    /// Where the originals of `kept` files are, when there were any.
    pub backups: Option<PathBuf>,
    /// Files whose earlier version should be back or in `backups`, but the copy Blackbird kept is gone.
    pub missing: Vec<String>,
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
            sources.push(Source { layer: layer.clone(), gdt: Rc::new(gdt) });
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
        // Edits are taken from the files again, where they are now.
        let (edits, sources): (Vec<_>, Vec<_>) = plan.sources.into_iter().partition(Source::is_edit);
        plan.sources = sources;
        let edited: HashSet<&Key> = edits.iter().flat_map(Source::own).collect();
        for (key, (path, expected)) in expected {
            let text = read(&join(tools, &path))?;
            if !edits.is_empty() || text.as_ref() != Some(&expected) {
                plan.keep_edits(&path, &expected, text.as_deref(), &edited)?;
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

    /// Assets the user changed, added or deleted in a GDT stay that way. `before` are those they had changed already.
    fn keep_edits(&mut self, path: &str, expected: &str, text: Option<&str>, before: &HashSet<&Key>) -> Result<()> {
        let ours: HashMap<Key, String> =
            Gdt::parse(expected.to_owned()).into_iter().flat_map(|g| g.blocks).map(|b| (b.key, b.content)).collect();
        let Some(text) = text else {
            // Other GDTs still get their own copies of what was in it.
            return self.forget(&ours.into_keys().collect(), |s| s.layer.path.eq_ignore_ascii_case(path));
        };
        let Some(live) = Gdt::parse(text.to_owned()) else {
            bail!("{path} was changed and can't be read any more. Fix or delete it first");
        };
        let edited: HashSet<Key> = live
            .blocks
            .iter()
            .filter(|b| before.contains(&b.key) || ours.get(&b.key) != Some(&b.content))
            .map(|b| b.key.clone())
            .collect();
        let left: HashSet<&Key> = live.blocks.iter().map(|b| &b.key).collect();
        let deleted = ours.into_keys().filter(|k| !left.contains(k)).collect();
        self.forget(&deleted, |s| !s.is_edit())?;
        if let Some(gdt) = live.only(&edited) {
            let sha256 = hash_bytes(&encode(&gdt.text));
            let layer = Layer {
                owner: Owner::Edit,
                path: path.to_owned(),
                sha256,
                modified: modified(&join(self.tools, path)),
                parents: gdt.blocks.iter().map(|b| b.key.clone()).filter(|k| !edited.contains(k)).collect(),
            };
            self.sources.push(Source { layer, gdt: Rc::new(gdt) });
        }
        Ok(())
    }

    /// Takes assets the user deleted out of the sources `from` picks, so no later change brings them back.
    fn forget(&mut self, deleted: &HashSet<Key>, from: impl Fn(&Source) -> bool) -> Result<()> {
        for source in self.sources.iter_mut().filter(|s| from(s)) {
            if source.gdt.blocks.iter().any(|b| deleted.contains(&b.key)) {
                let path = &source.layer.path;
                let gdt = source.gdt.without(deleted).with_context(|| format!("The kept copy of {path} is damaged"))?;
                source.layer.sha256 = hash_bytes(&encode(&gdt.text));
                source.gdt = Rc::new(gdt);
            }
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
                    parents: BTreeSet::new(),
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
            id: self.state.next_id,
            name: info.name.trim().to_owned(),
            version: info.version,
            author: info.author,
            files: contents.files.iter().map(|f| f.path.clone()).collect(),
        };
        self.state.next_id += 1;
        let previous: Vec<u32> =
            self.state.packages.iter().filter(|p| p.is_named(&package.name)).map(|p| p.id).collect();
        let is_previous = |layer: &Layer| matches!(layer.owner, Owner::Package(id) if previous.contains(&id));

        let mut gdts = Vec::new();
        for file in contents.files {
            let layer = Layer { owner: Owner::Package(package.id), ..file };
            let gdt = contents.gdts.get(&layer.path).cloned();
            match gdt {
                Some(gdt) if self.look_at_gdt(&layer.path)? => gdts.push(Source { layer, gdt: Rc::new(gdt) }),
                _ if self.gdts.contains_key(&layer.key()) => {
                    bail!("{} is a GDT other packages use, and this package's can't be merged with it", layer.path)
                }
                _ => self.add_file(layer, prefer, is_previous)?,
            }
        }
        self.add_gdts(&gdts, prefer, is_previous)?;
        for id in previous {
            self.take_out(id)?;
        }
        self.state.packages.push(package.clone());
        Ok(package)
    }

    fn add_file(&mut self, layer: Layer, prefer: Prefer, is_previous: impl Fn(&Layer) -> bool) -> Result<()> {
        self.look(&layer.path)?;
        let layers = self.state.files.entry(layer.key()).or_default();
        let floor = layers.iter().position(&is_previous).unwrap_or_default();
        layers.retain(|l| !is_previous(l));
        let top = layers.len();
        let package_for: Vec<Prefer> =
            Prefer::ALL.into_iter().filter(|p| file_place(layers, &layer, *p, floor) == top).collect();
        if package_for.len() < Prefer::ALL.len() {
            self.shared.push(Shared { name: layer.path.clone(), package_for });
        }
        let at = file_place(layers, &layer, prefer, floor);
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
                parents: BTreeSet::new(),
            };
            place(&mut self.sources, Source { layer, gdt: Rc::new(gdt) }, Prefer::Newest, 0);
        }
        self.gdts.insert(key, LiveGdt { path: path.to_owned(), expected: None, text });
        Ok(true)
    }

    fn add_gdts(&mut self, gdts: &[Source], prefer: Prefer, is_previous: impl Fn(&Layer) -> bool) -> Result<()> {
        let last = self.sources.iter().rposition(|s| is_previous(&s.layer)).unwrap_or_default();
        let floor = self.sources[..last].iter().filter(|s| !is_previous(&s.layer)).count();
        self.sources.retain(|s| !is_previous(&s.layer));

        let assets: BTreeMap<&Key, &Block> =
            gdts.iter().flat_map(|s| &s.gdt.blocks).map(|block| (&block.key, block)).collect();
        let found = self.find_elsewhere(gdts)?;

        let with = |prefer| {
            let mut sources = self.sources.clone();
            for source in gdts {
                place(&mut sources, source.clone(), prefer, floor);
            }
            sources
        };
        let choices = Prefer::ALL.map(|p| (p, Settled::new(with(p), &self.state.elsewhere)));
        let merges = choices.each_ref().map(|(p, settled)| (*p, settled.merge()));
        for (key, block) in &assets {
            let used = merges.each_ref().map(|(p, merge)| (*p, merge.used(key)));
            let is_ours = |source: &Source| gdts.iter().any(|s| s.layer.owner == source.layer.owner);
            let (ours, theirs): (Vec<_>, Vec<_>) =
                used.into_iter().partition(|(_, used)| used.is_some_and(|(source, _)| is_ours(source)));
            let content = |used: Option<(&Source, &Block)>| used.map(|(_, block)| block.content.clone());
            if ours.iter().any(|(_, ours)| theirs.iter().any(|(_, theirs)| content(*ours) != content(*theirs))) {
                let package_for = ours.into_iter().map(|(p, _)| p).collect();
                self.shared.push(Shared { name: format!("{} {}", block.kind, block.name), package_for });
            }
        }

        // Edits in a GDT the update leaves to the user keep their parents too.
        let users: HashSet<String> = choices[0].1.users.iter().map(|s| s.layer.key()).collect();
        let edited: Vec<(Key, String)> = self
            .sources
            .iter()
            .filter(|s| s.is_edit())
            .flat_map(|s| s.gdt.blocks.iter().map(move |b| (s, &b.key)))
            .filter(|(s, key)| {
                assets.contains_key(key) && (users.contains(&s.layer.key()) || s.own().any(|k| k == *key))
            })
            .map(|(s, key)| (key.clone(), s.layer.path.clone()))
            .collect();
        let is_edited: HashSet<Key> = edited.iter().map(|(key, _)| key.clone()).collect();
        self.duplicates = found
            .into_iter()
            .filter(|(key, _)| assets.contains_key(key))
            .chain(edited)
            .map(|(key, file)| {
                let is_out = |merge: &Merge| merge.left_out.contains(&key) || is_edited.contains(&key);
                let left_out_for = merges.iter().filter(|(_, merge)| is_out(merge)).map(|(p, _)| *p).collect();
                Duplicate { kind: assets[&key].kind.clone(), name: assets[&key].name.clone(), file, left_out_for }
            })
            .collect();
        self.sources = with(prefer);
        Ok(())
    }

    /// Finds which assets of the packages, with those in `added`, the user's own GDTs define now.
    fn find_elsewhere(&mut self, added: &[Source]) -> Result<Vec<(Key, String)>> {
        let packages = self.sources.iter().chain(added).filter(|s| s.layer.is_package());
        let wanted = packages.flat_map(|s| s.gdt.blocks.iter().map(|b| b.key.clone())).collect();
        let found = duplicates::find(self.tools, &wanted, &self.gdts.keys().cloned().collect())?;
        self.seen.extend(found.iter().map(|asset| format!("{asset:?}")));
        self.state.elsewhere = found.iter().map(|(key, _)| key.clone()).collect();
        Ok(found)
    }

    pub fn remove(&mut self, id: u32) -> Result<()> {
        self.take_out(id)?;
        self.find_elsewhere(&[])?;
        Ok(())
    }

    fn take_out(&mut self, id: u32) -> Result<()> {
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
        let originals = self.file_steps(&mut steps, &mut removal)?;
        self.gdt_steps(&mut steps, &mut removal)?;
        for source in &self.sources {
            let path = stored_gdt(self.tools, &source.layer);
            if !path.exists() {
                write(&path, &source.gdt.text)?;
            }
        }
        self.state.gdts = self.sources.iter().map(|s| s.layer.clone()).collect();
        removal.backups = (!originals.is_empty()).then(|| backups.to_path_buf());

        let tools = self.tools;
        commit(tools, &self.old, &self.state, steps, || {
            for layer in &originals {
                let to = join(backups, &layer.path);
                fs::create_dir_all(to.parent().unwrap_or(backups))
                    .and_then(|()| fs::copy(original(tools, layer), &to))
                    .with_context(|| format!("Couldn't write {}", to.display()))?;
            }
            Ok(())
        })?;
        Ok(removal)
    }

    /// Returns the user's originals of files that stay as they are now.
    fn file_steps(&mut self, steps: &mut Vec<Step>, removal: &mut Removal) -> Result<Vec<Layer>> {
        let mut originals = Vec::new();
        for (key, (path, from)) in &self.live {
            let mut layers = self.state.files.remove(key).unwrap_or_default();
            let mut is_missing = false;
            while let Some(last) = layers.last()
                && from.as_ref() != Some(&last.sha256)
                && !fetch(self.tools, last)?
            {
                // A package's version isn't kept once the user has changed it, so it's no loss when they delete that.
                is_missing |= from.is_some() || !last.is_package();
                layers.pop();
            }
            if is_missing {
                removal.missing.push(path.clone());
            }
            let last = layers.last().cloned();
            let to = last.as_ref().map(|l| l.sha256.clone());
            if *from != to {
                let touch = from.is_some() && last.as_ref().is_some_and(Layer::is_package);
                steps.push(Step { path: path.clone(), from: from.clone(), to, touch });
            }
            let user = layers.iter().find(|l| l.owner == Owner::User);
            if layers.iter().any(Layer::is_package) {
                if let Some(user) = user.filter(|l| from.as_ref() == Some(&l.sha256)) {
                    keep_original(self.tools, user)?;
                }
                self.state.files.insert(key.clone(), layers);
            } else if let Some(last) = last.filter(|l| l.owner == Owner::Edit) {
                removal.kept.push(path.clone());
                match user.filter(|l| l.sha256 != last.sha256) {
                    Some(user) if original(self.tools, user).exists() => originals.push(user.clone()),
                    Some(_) => removal.missing.push(path.clone()),
                    None => {}
                }
            }
        }
        Ok(originals)
    }

    fn gdt_steps(&mut self, steps: &mut Vec<Step>, removal: &mut Removal) -> Result<()> {
        let settled = Settled::new(std::mem::take(&mut self.sources), &self.state.elsewhere);
        let mut files = Merge::new(&settled.users, &BTreeSet::new()).files();
        files.extend(settled.merge().files());
        removal.kept.extend(settled.users.iter().filter(|s| s.is_edit()).map(|s| s.layer.path.clone()));
        self.sources = settled.sources;
        self.state.elsewhere = settled.elsewhere;

        for (key, live) in &self.gdts {
            let text = files.remove(key).map(|(_, text)| text);
            if text == live.text || (text.is_some() && text == live.expected) {
                continue;
            }
            let parse = |text: &Option<String>| text.clone().and_then(Gdt::parse);
            let is_same = match (parse(&text), parse(&live.text)) {
                (Some(new), Some(now)) => new.same_assets(&now),
                // The user deleted the file, and nothing new goes in it.
                (Some(new), None) => live.expected.is_some() && new.blocks.is_empty(),
                _ => false,
            };
            if is_same {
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

/// Gets a version ready to move into the Mod Tools folder. False when its copy is gone.
fn fetch(tools: &Path, layer: &Layer) -> Result<bool> {
    let to = stored(tools, &layer.path, &layer.sha256);
    let kept = original(tools, layer);
    if !to.exists() && layer.owner == Owner::User && kept.exists() {
        fs::copy(&kept, &to).with_context(|| format!("Couldn't write {}", to.display()))?;
    }
    Ok(to.exists())
}

/// Copies the user's file to the store before a package can replace it.
fn keep_original(tools: &Path, layer: &Layer) -> Result<()> {
    let to = original(tools, layer);
    if to.exists() {
        return Ok(());
    }
    let copy = store(tools).join("copying");
    fs::copy(join(tools, &layer.path), &copy).with_context(|| format!("Couldn't keep a copy of {}", layer.path))?;
    ensure!(hash(&copy)? == layer.sha256, "{} was changed while this ran. Save your work and try again", layer.path);
    fs::rename(&copy, &to).with_context(|| format!("Couldn't write {}", to.display()))
}

/// Where a file's new layer goes. Only on top is it the one that's used. It never goes under what the version it
/// replaces was above (`floor`).
fn file_place(layers: &[Layer], layer: &Layer, prefer: Prefer, floor: usize) -> usize {
    let differs = floor < layers.len() && layers.last().is_some_and(|l| l.sha256 != layer.sha256);
    match prefer {
        Prefer::Newest if differs => position(layers.iter(), layer.modified).max(floor),
        Prefer::Installed if differs => layers.len() - 1,
        _ => layers.len(),
    }
}

/// Puts a GDT where `prefer` says, under the user's edits and never under what the version it replaces was above
/// (`floor`).
fn place(sources: &mut Vec<Source>, source: Source, prefer: Prefer, floor: usize) {
    let edits = sources.iter().position(Source::is_edit).unwrap_or(sources.len());
    let at = match prefer {
        Prefer::Newest => position(sources[..edits].iter().map(|s| &s.layer), source.layer.modified),
        Prefer::Package => edits,
        Prefer::Installed => 0,
    };
    sources.insert(at.max(floor).min(edits), source);
}

/// Just above the last layer older than `modified`.
fn position<'a>(mut layers: impl ExactSizeIterator<Item = &'a Layer> + DoubleEndedIterator, modified: u64) -> usize {
    layers.rposition(|l| l.modified < modified).map_or(0, |i| i + 1)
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
