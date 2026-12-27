//! GDT assets a package defines that the Mod Tools already define in another GDT. Theirs to sort out: nothing here
//! edits a GDT.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use bb_fsops::analysis::gdt::gdt_assets;
use bb_fsops::analysis::parse::parse_legacy_gdt_header;

/// The folders gdtdb reads GDTs from.
const GDT_FOLDERS: [&str; 11] = [
    "_custom", "aitype", "archetypes", "model_export", "source_data", "temp_assets", "texture_assets", "xanim_export",
    "art_assets", "usermaps", "mods",
];

/// An asset defined twice.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Duplicate {
    /// The type, without `.gdf`.
    pub kind: String,
    pub name: String,
    /// The GDT that already has it, relative to the Mod Tools folder.
    pub file: String,
}

fn key(kind: &str, name: &str) -> (String, String) {
    (kind.to_lowercase(), name.to_lowercase())
}

/// Assets in `gdts` (path and text) that a GDT under `tools` has too, leaving out the GDTs in `replaced` (lower-case
/// relative paths), which the package brings its own copy of.
pub(crate) fn find(tools: &Path, gdts: &[(String, String)], replaced: &HashSet<String>) -> Vec<Duplicate> {
    let wanted: HashMap<_, _> = gdts
        .iter()
        .flat_map(|(path, text)| gdt_assets(Path::new(path), text))
        .map(|asset| (key(&asset.kind, &asset.name), asset))
        .collect();
    if wanted.is_empty() {
        return Vec::new();
    }

    let mut files = Vec::new();
    for folder in GDT_FOLDERS {
        collect(&tools.join(folder), &mut files);
    }
    let files: Vec<(PathBuf, String)> = files
        .into_iter()
        .filter_map(|file| {
            let relative = file.strip_prefix(tools).ok()?.to_string_lossy().replace('\\', "/");
            (!replaced.contains(&relative.to_lowercase())).then_some((file, relative))
        })
        .collect();

    let next = Mutex::new(files.iter());
    let found = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some((file, relative)) = next.lock().ok().and_then(|mut files| files.next()) {
                    let Ok(bytes) = fs::read(file) else { continue };
                    let text = String::from_utf8_lossy(&bytes);
                    let matches = text.lines().filter(|line| line.contains(".gdf\"")).filter_map(|line| {
                        let (name, kind) = parse_legacy_gdt_header(line.trim())?;
                        let asset = wanted.get(&key(&kind, &name))?;
                        let kind = asset.kind.trim_end_matches(".gdf").to_string();
                        Some(Duplicate { kind, name: asset.name.clone(), file: relative.clone() })
                    });
                    let matches: Vec<_> = matches.collect();
                    if let Ok(mut found) = found.lock() {
                        found.extend(matches);
                    }
                }
            });
        }
    });
    let mut found = found.into_inner().unwrap_or_default();
    found.sort();
    found.dedup();
    found
}

fn collect(folder: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        let path = entry.path();
        if kind.is_dir() {
            collect(&path, files);
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gdt")) {
            files.push(path);
        }
    }
}
