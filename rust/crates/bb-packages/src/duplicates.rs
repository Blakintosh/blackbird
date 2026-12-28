//! Finding a package's GDT assets in the GDTs no package installed. Nothing here edits those: they are the user's.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::gdt::{Gdt, Key, decode, header_name};

/// The folders gdtdb reads GDTs from.
const GDT_FOLDERS: [&str; 11] = [
    "_custom",
    "aitype",
    "archetypes",
    "model_export",
    "source_data",
    "temp_assets",
    "texture_assets",
    "xanim_export",
    "art_assets",
    "usermaps",
    "mods",
];

/// The assets in `wanted` that a GDT under `tools` defines, each with that GDT, leaving out the GDTs in `managed`
/// (lower-case relative paths).
pub(crate) fn find(tools: &Path, wanted: &HashSet<Key>, managed: &HashSet<String>) -> Vec<(Key, String)> {
    let names: HashSet<&str> = wanted.iter().map(|(_, name)| name.as_str()).collect();
    if names.is_empty() {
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
            (!managed.contains(&relative.to_lowercase())).then_some((file, relative))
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
                    let text = decode(&bytes);
                    if !text.lines().filter_map(header_name).any(|name| names.contains(name.as_str())) {
                        continue;
                    }
                    let assets = Gdt::parse(text).map(|gdt| gdt.blocks).unwrap_or_default();
                    let matches =
                        assets.into_iter().filter(|b| wanted.contains(&b.key)).map(|b| (b.key, relative.clone()));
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
