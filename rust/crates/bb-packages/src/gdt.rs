//! Merging GDTs from several packages, so each asset is in one file only. A derived asset needs its parent earlier in
//! the same file (gdtdb refuses the GDT otherwise), so an asset and everything derived from it stay together.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use bb_fsops::analysis::gdt::looks_like_json_gdt;
use bb_fsops::analysis::parse::{parse_legacy_gdt_header, remove_line_comment};

use crate::state::{Layer, Owner};

/// An asset's type (without `.gdf`) and name, in lower case.
pub(crate) type Key = (String, String);

/// One asset in a GDT.
#[derive(Clone, Debug)]
pub(crate) struct Block {
    pub key: Key,
    /// The type and name as they are written.
    pub kind: String,
    pub name: String,
    parent: Option<Key>,
    lines: Range<usize>,
    /// Its lines without indentation or endings, for telling copies apart.
    pub content: String,
}

/// A GDT's text, one `char` per byte so every byte survives, and its assets.
#[derive(Clone, Debug)]
pub(crate) struct Gdt {
    pub text: String,
    pub blocks: Vec<Block>,
}

/// A GDT as someone made it: a package, or the user.
#[derive(Clone, Debug)]
pub(crate) struct Source {
    pub layer: Layer,
    pub gdt: Rc<Gdt>,
}

pub(crate) fn decode(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

pub(crate) fn encode(text: &str) -> Vec<u8> {
    text.chars().map(|c| c as u8).collect()
}

/// `"name" ( "type.gdf" )` or `"name" [ "parent" ]`: the name, the other text, and whether it's a parent.
fn header(line: &str) -> Option<(String, String, bool)> {
    if let Some((name, kind)) = parse_legacy_gdt_header(line) {
        return Some((name, kind, false));
    }
    let (name, rest) = line.strip_prefix('"')?.split_once('"')?;
    let (parent, rest) = rest.trim_start().strip_prefix('[')?.trim_start().strip_prefix('"')?.split_once('"')?;
    rest.trim_start().strip_prefix(']')?;
    Some((name.trim().to_owned(), parent.trim().to_owned(), true))
}

/// The name in a line that starts an asset.
pub(crate) fn header_name(line: &str) -> Option<String> {
    let line = line.trim();
    line.starts_with('"').then(|| header(line)).flatten().map(|(name, ..)| name.to_lowercase())
}

impl Gdt {
    /// `None` when it isn't a text GDT, or its braces don't match.
    pub fn parse(text: String) -> Option<Self> {
        if looks_like_json_gdt(&text) {
            return None;
        }
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        let mut blocks: Vec<Block> = Vec::new();
        let mut names: HashMap<String, usize> = HashMap::new();
        let mut open: Option<(usize, (String, String, bool))> = None;
        let mut depth = 0usize;
        for (i, line) in lines.iter().enumerate() {
            let line = remove_line_comment(line);
            if depth == 1 && open.is_none() {
                open = header(line.trim()).map(|h| (i, h));
            }
            let mut quoted = false;
            for c in line.chars() {
                match c {
                    '"' => quoted = !quoted,
                    '{' if !quoted => depth += 1,
                    '}' if !quoted => {
                        depth = depth.checked_sub(1)?;
                        if depth == 1 {
                            let (start, (name, other, derived)) = open.take()?;
                            let parent =
                                derived.then(|| names.get(&other.to_lowercase()).map(|&b| &blocks[b])).flatten();
                            let kind =
                                parent.map_or_else(|| other.trim_end_matches(".gdf").to_owned(), |p| p.kind.clone());
                            let key = (kind.to_lowercase(), name.to_lowercase());
                            let block = Block {
                                parent: parent.map(|p| p.key.clone()),
                                content: lines[start..=i].iter().map(|l| l.trim()).collect::<Vec<_>>().join("\n"),
                                lines: start..i + 1,
                                key,
                                kind,
                                name,
                            };
                            names.insert(block.key.1.clone(), blocks.len());
                            blocks.push(block);
                        }
                    }
                    _ => {}
                }
            }
        }
        (depth == 0 && lines.iter().any(|l| l.trim_start().starts_with('{'))).then_some(Self { text, blocks })
    }

    /// A GDT with only the assets in `keys`, and the parents they need.
    pub fn only(&self, keys: &HashSet<Key>) -> Option<Self> {
        if keys.is_empty() {
            return None;
        }
        let mut wanted = keys.clone();
        for block in self.blocks.iter().rev() {
            if wanted.contains(&block.key) {
                wanted.extend(block.parent.clone());
            }
        }
        let lines: Vec<&str> = self.text.split_inclusive('\n').collect();
        let blocks = self.blocks.iter().filter(|b| wanted.contains(&b.key));
        let text: String = blocks.flat_map(|b| lines[b.lines.clone()].iter().copied()).collect();
        Self::parse(format!("{{\r\n{text}}}\r\n"))
    }

    /// The GDT without the assets in `keys` and what derives from them.
    pub fn without(&self, keys: &HashSet<Key>) -> Option<Self> {
        let mut gone = keys.clone();
        let mut next = 0;
        let lines: Vec<&str> = self.text.split_inclusive('\n').collect();
        let mut text = String::with_capacity(self.text.len());
        for block in &self.blocks {
            if block.parent.as_ref().is_some_and(|p| gone.contains(p)) {
                gone.insert(block.key.clone());
            }
            if gone.contains(&block.key) {
                text.extend(lines[next..block.lines.start].iter().copied());
                next = block.lines.end;
            }
        }
        text.extend(lines[next..].iter().copied());
        Self::parse(text)
    }

    /// Whether both have the same assets, however they are laid out.
    pub fn same_assets(&self, other: &Self) -> bool {
        let contents =
            |gdt: &Self| gdt.blocks.iter().map(|b| (b.key.clone(), b.content.clone())).collect::<BTreeSet<_>>();
        contents(self) == contents(other)
    }
}

/// Which sources are merged, and which go back to being the user's own files as no package has those any more.
pub(crate) struct Settled {
    pub users: Vec<Source>,
    pub sources: Vec<Source>,
    /// What the user's own GDTs define, with those in `users`.
    pub elsewhere: BTreeSet<Key>,
}

impl Settled {
    pub fn new(sources: Vec<Source>, elsewhere: &BTreeSet<Key>) -> Self {
        let used: HashSet<String> = sources.iter().filter(|s| s.layer.is_package()).map(|s| s.layer.key()).collect();
        let (sources, users): (Vec<_>, Vec<_>) = sources.into_iter().partition(|s| used.contains(&s.layer.key()));
        let mut elsewhere = elsewhere.clone();
        elsewhere.extend(users.iter().flat_map(|s| s.gdt.blocks.iter().map(|b| b.key.clone())));
        Self { users, sources, elsewhere }
    }

    pub fn merge(&self) -> Merge<'_> {
        Merge::new(&self.sources, &self.elsewhere)
    }
}

/// Where each asset's text comes from and which file it goes in.
pub(crate) struct Merge<'a> {
    sources: &'a [Source],
    /// The source and block that provide each asset. Later sources win.
    best: HashMap<&'a Key, (usize, usize)>,
    /// Assets that aren't written, as the user's own GDTs have them.
    pub left_out: HashSet<Key>,
}

/// The source and block that provide each asset. With `replace_parents`, the parents an edit only came with are taken
/// from another source when one has them. Without, nothing can derive from itself: a source has the parents of its
/// assets, earlier in its text, so going to a parent stays in a source or goes to a later one.
fn best(sources: &[Source], replace_parents: bool) -> HashMap<&Key, (usize, usize)> {
    let mut best: HashMap<&Key, (usize, usize)> = HashMap::new();
    for (s, source) in sources.iter().enumerate() {
        for (b, block) in source.gdt.blocks.iter().enumerate() {
            let known = best.entry(&block.key).or_insert((s, b));
            if known.0 != s && !(replace_parents && source.layer.parents.contains(&block.key)) {
                *known = (s, b);
            }
        }
    }
    best
}

impl<'a> Merge<'a> {
    /// `elsewhere` is what the user's own GDTs define. A family is left out only when all of it is there, and only
    /// packages' copies are.
    pub fn new(sources: &'a [Source], elsewhere: &BTreeSet<Key>) -> Self {
        let mut merge = Self { sources, best: best(sources, true), left_out: HashSet::new() };
        if merge.has_loop() {
            merge.best = best(sources, false);
        }
        let mut families: HashMap<&Key, Vec<&Key>> = HashMap::new();
        for key in merge.best.keys() {
            families.entry(merge.root(key)).or_default().push(key);
        }
        let is_there = |key: &Key| elsewhere.contains(key) && sources[merge.best[key].0].layer.is_package();
        merge.left_out = families.into_values().filter(|f| f.iter().all(|k| is_there(k))).flatten().cloned().collect();
        merge
    }

    /// Whether an asset derives from itself: the user changed one, and its parent's new version derives from it.
    fn has_loop(&self) -> bool {
        let parent = |key: &&'a Key| self.provider(key).and_then(|(_, block)| block.parent.as_ref());
        self.best.keys().any(|key| std::iter::successors(Some(*key), parent).nth(self.best.len()).is_some())
    }

    /// The asset `key` derives from in the end, or itself, going by the versions that are used.
    fn root(&self, mut key: &'a Key) -> &'a Key {
        while let Some(parent) = self.provider(key).and_then(|(_, block)| block.parent.as_ref()) {
            key = parent;
        }
        key
    }

    /// The source and block an asset's text comes from.
    fn provider(&self, key: &Key) -> Option<(&'a Source, &'a Block)> {
        let &(s, b) = self.best.get(key)?;
        Some((&self.sources[s], &self.sources[s].gdt.blocks[b]))
    }

    /// The same, unless the asset is left out.
    pub fn used(&self, key: &Key) -> Option<(&'a Source, &'a Block)> {
        self.provider(key).filter(|_| !self.left_out.contains(key))
    }

    fn home(&self, key: &'a Key) -> Option<String> {
        self.used(key)?;
        Some(self.provider(self.root(key))?.0.layer.key())
    }

    /// Every file's text, by lower-case path. A file nothing was moved in or out of keeps its exact text.
    pub fn files(&self) -> BTreeMap<String, (String, String)> {
        let bases: BTreeMap<String, usize> = self.sources.iter().enumerate().map(|(i, s)| (s.layer.key(), i)).collect();
        let mut homes: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
        for (key, &place) in &self.best {
            if let Some(home) = self.home(key) {
                homes.entry(home).or_default().push(place);
            }
        }
        bases
            .into_iter()
            .map(|(path, base)| {
                let mut here = homes.remove(&path).unwrap_or_default();
                here.sort_unstable();
                let text = self.file(base, &here);
                (path, (self.sources[base].layer.path.clone(), text))
            })
            .collect()
    }

    fn file(&self, base: usize, here: &[(usize, usize)]) -> String {
        let gdt = &self.sources[base].gdt;
        let lines: Vec<&str> = gdt.text.split_inclusive('\n').collect();
        let ending = if lines[0].ends_with("\r\n") { "\r\n" } else { "\n" };
        let homed: HashSet<&Key> = here.iter().map(|&(s, b)| &self.sources[s].gdt.blocks[b].key).collect();
        let mut written: HashSet<&Key> = HashSet::new();
        let mut in_place: HashSet<&Key> = HashSet::new();
        let mut out = String::with_capacity(gdt.text.len());
        let mut next = 0;
        for block in &gdt.blocks {
            out.extend(lines[next..block.lines.start].iter().copied());
            next = block.lines.end;
            if !homed.contains(&block.key) {
                if lines.get(next).is_some_and(|l| l.trim().is_empty()) {
                    next += 1;
                }
                continue;
            }
            if self.best[&block.key].0 != base {
                self.write(&block.key, ending, &homed, &mut written, &mut out);
            } else if written.insert(&block.key) || in_place.contains(&block.key) {
                // Unless it's there already, before one from another source that derives from it.
                in_place.insert(&block.key);
                out.extend(lines[block.lines.clone()].iter().copied());
            }
        }
        let close = lines.iter().rposition(|l| remove_line_comment(l).contains('}')).unwrap_or(lines.len()).max(next);
        out.extend(lines[next..close].iter().copied());
        for &(s, b) in here {
            self.write(&self.sources[s].gdt.blocks[b].key, ending, &homed, &mut written, &mut out);
        }
        out.extend(lines[close..].iter().copied());
        out
    }

    /// Writes an asset, after the parents it needs, unless it's there already.
    fn write(
        &self,
        key: &'a Key,
        ending: &str,
        homed: &HashSet<&Key>,
        written: &mut HashSet<&'a Key>,
        out: &mut String,
    ) {
        if !homed.contains(key) || !written.insert(key) {
            return;
        }
        let Some((source, block)) = self.provider(key) else { return };
        if let Some(parent) = &block.parent {
            self.write(parent, ending, homed, written, out);
        }
        for line in source.gdt.text.split_inclusive('\n').skip(block.lines.start).take(block.lines.len()) {
            out.push_str(line.trim_end_matches(['\r', '\n']));
            out.push_str(ending);
        }
    }
}

impl Source {
    pub fn is_edit(&self) -> bool {
        self.layer.owner == Owner::Edit
    }

    /// Its assets, without the parents that only came with them.
    pub fn own(&self) -> impl Iterator<Item = &Key> {
        self.gdt.blocks.iter().map(|b| &b.key).filter(|key| !self.layer.parents.contains(key))
    }
}
