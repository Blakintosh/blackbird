//! Delete a project and Clean XPaks, through the Recycle Bin and without asking (BB-OPS-06). When Windows warns
//! that something is too big for the Recycle Bin and the user declines, nothing is deleted.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

pub use winx::recycle_bin::{RecycleError, RecycleOutcome};

/// Where deleted things go. [`ShellRecycleBin`] is the real one; tests use a fake.
pub trait Recycler: Send + Sync {
    /// Sends `paths` (full paths) to the Recycle Bin in one operation. Blocks.
    fn recycle(&self, paths: &[PathBuf]) -> Result<RecycleOutcome, RecycleError>;
}

/// The Windows Recycle Bin, through the shell.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShellRecycleBin;

impl Recycler for ShellRecycleBin {
    fn recycle(&self, paths: &[PathBuf]) -> Result<RecycleOutcome, RecycleError> {
        winx::recycle_bin::send_to_recycle_bin(paths)
    }
}

/// Why a project wasn't deleted.
#[derive(Debug)]
pub enum DeleteError {
    /// The project folder isn't there.
    FolderMissing(PathBuf),
    Recycle(RecycleError),
}

impl fmt::Display for DeleteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FolderMissing(_) => f.write_str("A folder it needed isn't there any more."),
            Self::Recycle(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for DeleteError {}

/// Sends the project folder to the Recycle Bin. [`RecycleOutcome::Declined`] means the folder stayed (the user said
/// no to permanent deletion). The project's settings stay: restoring the folder brings them back with it, so the
/// caller only clears the last active project.
pub fn recycle_project(folder: &Path, bin: &dyn Recycler) -> Result<RecycleOutcome, DeleteError> {
    if !folder.is_dir() {
        return Err(DeleteError::FolderMissing(folder.to_path_buf()));
    }
    match bin.recycle(&[folder.to_path_buf()]).map_err(DeleteError::Recycle)? {
        // Declined, but gone anyway (deleted elsewhere meanwhile): it's deleted.
        RecycleOutcome::Declined if !folder.is_dir() => Ok(RecycleOutcome::Recycled),
        outcome => Ok(outcome),
    }
}

/// Every generated `.xpak` under the project folder, at any depth: what Clean XPaks removes. Empty when the folder
/// isn't there.
pub fn xpak_files(folder: &Path) -> io::Result<Vec<PathBuf>> {
    if !folder.is_dir() {
        return Ok(Vec::new());
    }
    Ok(crate::walk::files_recursive(folder)?
        .into_iter()
        .filter(|f| {
            let name = f.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            crate::text::extension_of(&name) == ".xpak"
        })
        .collect())
}

/// Why Clean XPaks didn't run.
#[derive(Debug)]
pub enum CleanXpaksError {
    List(io::Error),
    Recycle(RecycleError),
}

impl fmt::Display for CleanXpaksError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::List(error) => f.write_str(crate::text::describe_io(error)),
            Self::Recycle(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for CleanXpaksError {}

/// Sends the project's XPaks to the Recycle Bin. `Some(count)` when they went (0 when there were none), `None` when
/// the user declined permanent deletion, which stops a publish prep before it builds, or when it was no longer
/// `wanted` once they were found: that takes a while in a big project.
pub fn clean_xpaks(
    folder: &Path,
    bin: &dyn Recycler,
    wanted: &dyn Fn() -> bool,
) -> Result<Option<usize>, CleanXpaksError> {
    let xpaks = xpak_files(folder).map_err(CleanXpaksError::List)?;
    if !wanted() {
        return Ok(None);
    }
    match bin.recycle(&xpaks).map_err(CleanXpaksError::Recycle)? {
        RecycleOutcome::Recycled => Ok(Some(xpaks.len())),
        RecycleOutcome::Declined => Ok(None),
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::sync::Mutex;

    /// Deletes for real (or declines), and remembers what it was given.
    #[derive(Default)]
    pub struct FakeBin {
        pub decline: bool,
        pub sent: Mutex<Vec<PathBuf>>,
    }

    impl Recycler for FakeBin {
        fn recycle(&self, paths: &[PathBuf]) -> Result<RecycleOutcome, RecycleError> {
            self.sent.lock().unwrap().extend(paths.iter().cloned());
            if self.decline {
                return Ok(RecycleOutcome::Declined);
            }
            for path in paths {
                let _ = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
            }
            Ok(RecycleOutcome::Recycled)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::FakeBin;
    use super::*;
    use std::fs;

    #[test]
    fn bb_ops_06_clean_xpaks_targets_every_xpak_at_any_depth() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("zm_test");
        fs::create_dir_all(project.join("zone").join("en")).unwrap();
        fs::write(project.join("zone").join("zm_test.xpak"), "x").unwrap();
        fs::write(project.join("zone").join("en").join("en_zm_test.XPAK"), "x").unwrap();
        fs::write(project.join("zone").join("zm_test.ff"), "x").unwrap();
        fs::write(project.join("notes.xpak.txt"), "x").unwrap();

        let bin = FakeBin::default();
        assert_eq!(clean_xpaks(&project, &bin, &|| false).unwrap(), None, "cancelled while it looked");
        assert_eq!(xpak_files(&project).unwrap().len(), 2);
        assert_eq!(clean_xpaks(&project, &bin, &|| true).unwrap(), Some(2));
        let mut sent: Vec<String> =
            bin.sent.lock().unwrap().iter().map(|p| p.strip_prefix(&project).unwrap().display().to_string()).collect();
        sent.sort();
        assert_eq!(sent, [r"zone\en\en_zm_test.XPAK", r"zone\zm_test.xpak"]);
        assert!(project.join("zone").join("zm_test.ff").is_file());

        let declining = FakeBin { decline: true, ..FakeBin::default() };
        fs::write(project.join("zone").join("zm_test.xpak"), "x").unwrap();
        assert_eq!(clean_xpaks(&project, &declining, &|| true).unwrap(), None);
        assert_eq!(clean_xpaks(&dir.path().join("missing"), &bin, &|| true).unwrap(), Some(0));
    }

    #[test]
    fn bb_ops_06_delete_project_and_declined_warning() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("my_mod");
        fs::create_dir_all(project.join("zone_source")).unwrap();

        let declining = FakeBin { decline: true, ..FakeBin::default() };
        assert_eq!(recycle_project(&project, &declining).unwrap(), RecycleOutcome::Declined);
        assert!(project.is_dir());

        assert_eq!(recycle_project(&project, &FakeBin::default()).unwrap(), RecycleOutcome::Recycled);
        assert!(!project.exists());
        assert!(matches!(recycle_project(&project, &FakeBin::default()), Err(DeleteError::FolderMissing(_))));
    }
}
