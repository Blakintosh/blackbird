//! Finding a package's GDT assets in the GDTs no package installed. Nothing here edits those: they are the user's.

use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};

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
/// (lower-case relative paths). A GDT that can't be read is an error: skipping it could install an asset twice.
pub(crate) fn find(tools: &Path, wanted: &HashSet<Key>, managed: &HashSet<String>) -> Result<Vec<(Key, String)>> {
    let names: HashSet<&str> = wanted.iter().map(|(_, name)| name.as_str()).collect();
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    for folder in GDT_FOLDERS {
        collect(&tools.join(folder), &mut files)?;
    }
    let files: Vec<(PathBuf, String)> = files
        .into_iter()
        .filter_map(|file| {
            let relative = file.strip_prefix(tools).ok()?.to_string_lossy().replace('\\', "/");
            (!managed.contains(&relative.to_lowercase())).then_some((file, relative))
        })
        .collect();

    let next = Mutex::new(files.iter());
    let results = Mutex::new(Vec::new());
    let work = || {
        while let Some((file, relative)) = next.lock().ok().and_then(|mut files| files.next()) {
            let keys = search(file, wanted, &names);
            if let Ok(mut results) = results.lock() {
                results.push(keys.map(|keys| keys.into_iter().map(|key| (key, relative.clone())).collect::<Vec<_>>()));
            }
        }
    };
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    std::thread::scope(|scope| {
        // This thread works too, so helpers Windows won't start only make it slower.
        for _ in 1..threads {
            std::thread::Builder::new().spawn_scoped(scope, work).ok();
        }
        work();
    });
    let results = results.into_inner().unwrap_or_default().into_iter().collect::<Result<Vec<_>>>()?;
    let mut found: Vec<_> = results.into_iter().flatten().collect();
    found.sort();
    found.dedup();
    Ok(found)
}

/// The assets in `wanted` that the GDT `file` defines. `names` are their names, to pass over most GDTs quickly.
fn search(file: &Path, wanted: &HashSet<Key>, names: &HashSet<&str>) -> Result<Vec<Key>> {
    let bytes = match fs::read(file) {
        Ok(bytes) => bytes,
        // Deleted since it was listed.
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).with_context(|| format!("Couldn't read {}", file.display())),
    };
    let text = decode(&bytes);
    if !text.lines().filter_map(header_name).any(|name| names.contains(name.as_str())) {
        return Ok(Vec::new());
    }
    let assets = Gdt::parse(text).map(|gdt| gdt.blocks).unwrap_or_default();
    Ok(assets.into_iter().map(|b| b.key).filter(|key| wanted.contains(key)).collect())
}

fn collect(folder: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    let failed = || format!("Couldn't read {}", folder.display());
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error).with_context(failed),
    };
    for entry in entries {
        let entry = entry.with_context(failed)?;
        let kind = entry.file_type().with_context(failed)?;
        let path = entry.path();
        if kind.is_dir() {
            collect(&path, files)?;
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gdt")) {
            files.push(path);
        }
    }
    Ok(())
}
