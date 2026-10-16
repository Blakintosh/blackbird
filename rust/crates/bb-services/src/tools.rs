//! Files and programs the tool windows need: VS Code for Analyze's Open (BB-OPS-07), and the existence and size
//! checks Export2Rust makes when files are queued and run (BB-OPS-08). Blocking: call from background tasks.

use std::path::{Path, PathBuf};

use crate::process::{Spec, start_detached};

/// `code.cmd`: on PATH, else the per-user and machine-wide installs.
pub fn find_vscode() -> Option<PathBuf> {
    let on_path = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).map(|dir| dir.join("code.cmd")).collect::<Vec<_>>())
        .unwrap_or_default();
    let local = std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("Programs").join("Microsoft VS Code").join("bin").join("code.cmd"));
    let machine =
        std::env::var_os("ProgramFiles").map(|d| PathBuf::from(d).join("Microsoft VS Code").join("bin").join("code.cmd"));
    on_path.into_iter().chain(local).chain(machine).find(|p| p.is_file())
}

/// Opens `file` in VS Code, at `line` when it's above 0 (`--goto file:line`). `Err` when the file is missing, or
/// VS Code isn't installed or wouldn't start; the caller then opens it with the system.
pub fn open_in_vscode(file: &Path, line: usize) -> Result<(), String> {
    if !file.is_file() {
        return Err(format!("{} doesn't exist", file.display()));
    }
    let code = find_vscode().ok_or_else(|| "VS Code wasn't found".to_string())?;
    // code.cmd is a batch file: cmd /c runs it, as the shell would.
    let mut args = vec!["/c".to_string(), code.display().to_string()];
    if line > 0 {
        args.extend(["--goto".to_string(), format!("{}:{line}", file.display())]);
    } else {
        args.push(file.display().to_string());
    }
    start_detached(&Spec { program: PathBuf::from("cmd.exe"), args, ..Spec::default() })
}

/// What Analyze's Open falls back to: the file when it exists, else its folder when that does.
pub fn open_target(file: &Path) -> Option<PathBuf> {
    if file.exists() {
        return Some(file.to_path_buf());
    }
    file.parent().filter(|p| p.is_dir()).map(Path::to_path_buf)
}

/// The paths that are files, made absolute and without duplicates (ignoring case), with their sizes.
pub fn existing_files(paths: &[PathBuf]) -> Vec<(PathBuf, Option<u64>)> {
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for path in paths {
        if path.as_os_str().is_empty() {
            continue;
        }
        let full = std::path::absolute(path).unwrap_or_else(|_| path.clone());
        let Ok(meta) = std::fs::metadata(&full) else { continue };
        if !meta.is_file() {
            continue;
        }
        let key = full.to_string_lossy().to_lowercase();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        out.push((full, Some(meta.len())));
    }
    out
}

/// Whether each path is still a file.
pub fn files_exist(paths: &[PathBuf]) -> Vec<bool> {
    paths.iter().map(|p| p.is_file()).collect()
}

/// Whether one path is a file.
pub fn is_file(path: &Path) -> bool {
    path.is_file()
}

/// Whether one path is a folder.
pub fn is_dir(path: &Path) -> bool {
    path.is_dir()
}

/// The local time as a short clock ("3:41 PM"), for "Draft autosaved …".
pub fn local_short_time() -> String {
    chrono::Local::now().format("%-I:%M %p").to_string()
}

/// Measures how long a tool ran (Export2Rust's per-file durations). The UI crate has no clock of its own.
#[derive(Clone, Copy, Debug)]
pub struct Stopwatch(std::time::Instant);

impl Stopwatch {
    pub fn start() -> Self {
        Stopwatch(std::time::Instant::now())
    }

    pub fn elapsed(&self) -> std::time::Duration {
        self.0.elapsed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_ops_08_existing_files_dedupes_and_sizes() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.bin");
        std::fs::write(&a, b"12345").unwrap();
        let upper = PathBuf::from(a.to_string_lossy().to_uppercase());
        let found = existing_files(&[a.clone(), upper, dir.path().join("missing"), dir.path().to_path_buf()]);
        assert_eq!(found, vec![(a.clone(), Some(5))]);
        assert_eq!(files_exist(&[a, dir.path().join("x")]), vec![true, false]);
    }

    #[test]
    fn bb_ops_07_open_target_falls_back_to_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(open_target(&dir.path().join("gone.gdt")), Some(dir.path().to_path_buf()));
        assert_eq!(open_target(Path::new("Z:\\nope\\gone.gdt")), None);
    }
}
