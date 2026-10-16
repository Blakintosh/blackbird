//! Directory walks in a fixed order: entries sorted by name case-insensitively (NTFS lists them that way already),
//! so results never depend on the filesystem.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The entries of one folder, files and folders separately, each sorted.
pub(crate) fn entries(dir: &Path) -> io::Result<(Vec<PathBuf>, Vec<PathBuf>)> {
    let mut files = Vec::new();
    let mut folders = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            folders.push(entry.path());
        } else {
            files.push(entry.path());
        }
    }
    sort(&mut files);
    sort(&mut folders);
    Ok((files, folders))
}

fn sort(paths: &mut [PathBuf]) {
    paths.sort_by_cached_key(|p| {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        (name.to_uppercase(), name)
    });
}

/// Every file under `root`, breadth first like .NET's recursive enumeration. Any error stops the walk.
pub(crate) fn files_recursive(root: &Path) -> io::Result<Vec<PathBuf>> {
    let (files, _, failure) = walk(root, false);
    match failure {
        Some(error) => Err(error),
        None => Ok(files),
    }
}

/// Every file and every folder under `root` (not `root` itself).
pub(crate) fn entries_recursive(root: &Path) -> io::Result<(Vec<PathBuf>, Vec<PathBuf>)> {
    let (files, folders, failure) = walk(root, false);
    match failure {
        Some(error) => Err(error),
        None => Ok((files, folders)),
    }
}

/// Every file under `root`, skipping folders Windows won't open (C# `IgnoreInaccessible`). The error is set when the
/// walk stopped early for any other reason; the files found until then are still returned.
pub(crate) fn files_skipping_inaccessible(root: &Path) -> (Vec<PathBuf>, Option<io::Error>) {
    let (files, _, failure) = walk(root, true);
    (files, failure)
}

fn walk(root: &Path, skip_denied: bool) -> (Vec<PathBuf>, Vec<PathBuf>, Option<io::Error>) {
    let mut all_files = Vec::new();
    let mut all_folders = Vec::new();
    let mut queue = std::collections::VecDeque::from([root.to_path_buf()]);
    while let Some(dir) = queue.pop_front() {
        match entries(&dir) {
            Ok((files, folders)) => {
                all_files.extend(files);
                all_folders.extend(folders.iter().cloned());
                queue.extend(folders);
            }
            Err(error) if skip_denied && dir != root && error.kind() == io::ErrorKind::PermissionDenied => {}
            Err(error) => return (all_files, all_folders, Some(error)),
        }
    }
    (all_files, all_folders, None)
}
