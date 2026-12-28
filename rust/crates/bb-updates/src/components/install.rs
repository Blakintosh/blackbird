//! Installing a component (BB-COMP-09): only spec files, written as `.new`; a private backup of each replaced file;
//! the `.old` swap; the component's update cache deleted; the new exe verified; everything put back on failure.

use std::fs::File;
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};

use super::contract::read_field;
use super::io::ComponentIo;
use super::journal::{self, Journal, Undone};
use super::spec::ComponentSpec;
use super::watch::UpdateItem;
use crate::app::io::{Placed, move_in, with_suffix};
use crate::feed;
use crate::runner::CLI_TIMEOUT;
use crate::text::{compare_versions, normalize_bundle_path};

impl ComponentIo {
    /// Where the files `spec`'s install replaces are kept until the new version has proved it runs.
    pub(super) fn backups(&self, spec: &ComponentSpec) -> PathBuf {
        self.downloads(spec).join("backup")
    }

    /// Opens `item`'s download so that nothing can change it, if it still is the file the release names. The install
    /// unpacks from this handle.
    pub(super) fn open_bundle(item: &UpdateItem) -> Option<File> {
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            options.share_mode(windows::Win32::Storage::FileSystem::FILE_SHARE_READ.0);
        }
        let mut bundle = options.open(item.bundle_path.as_deref()?).ok()?;
        let digest = feed::sha256_of(&mut bundle).ok()?;
        bundle.rewind().ok()?;
        (digest == item.digest).then_some(bundle)
    }

    /// Swaps the component in from `bundle` (see [`Self::open_bundle`]) and checks the new exe runs; on any failure
    /// every file is put back. None, or why in a sentence. The caller has the Mod Tools reserved and an earlier install
    /// recovered.
    pub(super) fn install(&self, item: &UpdateItem, bundle: File) -> Option<String> {
        let spec = item.spec;
        let root = std::path::absolute(self.root_of(spec)).unwrap_or_else(|_| self.root_of(spec));
        let exe = self.exe_of(spec);
        let backups = self.backups(spec);

        let mut placed = Vec::new();
        let result = self.try_install(item, bundle, &root, &exe, &mut placed);
        for p in placed.iter().filter(|p| !p.moved) {
            feed::try_delete(&p.staged);
        }
        match result {
            Ok(Some(refusal)) => return Some(refusal),
            Ok(None) => {}
            Err(error) => {
                let left = self.roll_back(spec, &root);
                self.log(&format!("Install of {} failed: {error}{}", item.title(), rolled_back(left.as_deref())));
                return Some(left.unwrap_or_else(|| {
                    if error.kind() == io::ErrorKind::PermissionDenied {
                        format!("Blackbird can't write to {}'s folder. Nothing was changed.", spec.display_name)
                    } else {
                        "A file was in use or couldn't be replaced. Nothing was changed.".to_string()
                    }
                }));
            }
        }

        // The component's own daily cache still says the old version is installed.
        feed::try_delete(&self.registry.update_cache(spec.id));

        // An install that could still be undone by the next check isn't done either.
        let problem = self.verify(item, &exe).or_else(|| {
            let error = journal::forget(&backups).err()?;
            self.log(&format!("{}: its backup couldn't be removed: {error}", item.title()));
            Some("couldn't be kept, because its backup is in use".into())
        });
        if let Some(problem) = problem {
            let left = self.roll_back(spec, &root);
            self.log(&format!(
                "{} didn't verify after install: the new {} {problem}{}",
                item.title(),
                spec.display_name,
                rolled_back(left.as_deref())
            ));
            let left = left.unwrap_or_else(|| "The old version was put back.".into());
            return Some(format!("The new {} {problem}. {left}", spec.display_name));
        }

        for p in placed.iter().filter(|p| p.had_old) {
            feed::try_delete(&with_suffix(&p.target, ".old"));
        }
        None
    }

    /// Undoes the install in the journal. None, or a sentence on what isn't back.
    fn roll_back(&self, spec: &ComponentSpec, root: &Path) -> Option<String> {
        let backups = self.backups(spec);
        match journal::undo(&backups, root) {
            Ok(Undone::Nothing | Undone::All) => None,
            Ok(Undone::Conflict(kept)) => Some(conflict_text(spec.display_name, &kept)),
            Err(_) => Some(format!(
                "Some files couldn't be put back. Reinstall {} from its release page, or copy the old files back from {}.",
                spec.display_name,
                backups.display()
            )),
        }
    }

    fn try_install(
        &self,
        item: &UpdateItem,
        bundle: File,
        root: &Path,
        exe: &Path,
        placed: &mut Vec<Placed>,
    ) -> io::Result<Option<String>> {
        let spec = item.spec;
        let mut archive = zip::ZipArchive::new(bundle).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let prefix = format!("{}\\", root.to_string_lossy().trim_end_matches('\\')).to_lowercase();
        let mut entries = Vec::new();
        for index in 0..archive.len() {
            let Some(name) = archive.name_for_index(index).map(str::to_string) else { continue };
            if name.ends_with('/') || name.ends_with('\\') {
                continue;
            }
            let normalized = normalize_bundle_path(&name);
            let Some(file) =
                spec.files.iter().find(|f| normalize_bundle_path(f.path).eq_ignore_ascii_case(&normalized))
            else {
                self.log(&format!("{}: ignoring {name}, which {} doesn't install.", item.title(), spec.display_name));
                continue;
            };
            let relative = normalize_bundle_path(file.path).replace('/', "\\");
            let target = std::path::absolute(root.join(&relative)).unwrap_or_else(|_| root.join(&relative));
            if !target.to_string_lossy().to_lowercase().starts_with(&prefix) {
                return Ok(Some("The update has files outside the Black Ops III folder. Nothing was changed.".into()));
            }
            if let Some(needed) = file.requires_file
                && !root.join(normalize_bundle_path(needed).replace('/', "\\")).is_file()
            {
                continue;
            }
            if file.keep_existing && target.is_file() {
                continue;
            }
            entries.push((index, relative, target));
        }

        if !entries.iter().any(|(_, _, t)| crate::components::io::same_path(t, exe)) {
            return Ok(Some(format!("The update doesn't contain {}. Nothing was changed.", spec.exe_path)));
        }

        let backups = self.backups(spec);
        let mut journal = Journal::default();
        for (index, name, target) in &entries {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let staged = with_suffix(target, ".new");
            let existed = target.is_file();
            // Known before it's written, so a copy that stops halfway is cleaned up too.
            placed.push(Placed { target: target.clone(), staged: staged.clone(), had_old: existed, moved: false });
            let mut bytes = Vec::new();
            archive
                .by_index(*index)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
                .read_to_end(&mut bytes)?;
            std::fs::write(&staged, &bytes)?;
            journal.keep(&backups, name, target, feed::sha256_of(&mut bytes.as_slice())?)?;
        }
        journal.write(&backups)?;
        move_in(placed)?;
        Ok(None)
    }

    /// The new exe has to start and say it's the version that was installed; one that hangs, crashes or answers with
    /// something else has not proved it works. None, or what is wrong ("didn't start", "reports 1.0.0, not 1.0.1").
    fn verify(&self, item: &UpdateItem, exe: &Path) -> Option<String> {
        let args: Vec<String> = item.spec.verify_args.iter().map(ToString::to_string).collect();
        let result = self.runner.run(exe, &args, &self.cli_env(item.spec), CLI_TIMEOUT);
        if !result.started {
            return Some("didn't start".into());
        }
        // Stock Library is asked for its version through an update check, which may fail while the program is fine.
        let asks_the_feed = item.spec.verify_args == item.spec.check_args;
        if result.exit_code != 0 && !asks_the_feed {
            return Some(format!("ended with an error (exit {})", result.exit_code));
        }
        match read_field(&result.output(), item.spec.verify_field) {
            Some(said) if compare_versions(&said, &item.latest).is_ne() => {
                Some(format!("reports {said}, not {}", item.latest))
            }
            Some(_) => None,
            None => Some(format!("didn't say its version (exit {})", result.exit_code)),
        }
    }
}

/// How a rollback went, for the log.
fn rolled_back(left: Option<&str>) -> String {
    left.map_or_else(|| "; the old files were put back".into(), |left| format!("; {left}"))
}

/// What the user is told when files changed after an install that then had to be undone.
pub(super) fn conflict_text(name: &str, kept: &Path) -> String {
    format!(
        "Some of {name}'s files were changed after an update that didn't finish, so Blackbird left them alone and kept \
         the old versions in {}.",
        kept.display()
    )
}
