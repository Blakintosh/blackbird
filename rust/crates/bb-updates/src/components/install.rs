//! Installing a component (BB-COMP-09): only spec files, written as `.new`; a private backup of each replaced file;
//! the `.old` swap; the component's update cache deleted; the new exe verified; everything put back on failure.

use std::io;
use std::path::{Path, PathBuf};

use super::contract::read_field;
use super::io::ComponentIo;
use super::journal::{self, Journal};
use super::spec::ComponentSpec;
use super::watch::UpdateItem;
use crate::app::io::{Placed, move_in, with_suffix};
use crate::feed;
use crate::runner::CLI_TIMEOUT;
use crate::text::{compare_versions, normalize_bundle_path};

impl ComponentIo {
    /// Where the files `spec`'s install replaces are kept until the new version has proved it runs.
    pub(super) fn backups(&self, spec: &ComponentSpec) -> PathBuf {
        self.download_folder.join(spec.id).join("backup")
    }

    /// Swaps the component in and checks the new exe runs; on any failure every file is put back. None, or why in
    /// a sentence.
    pub fn install(&self, item: &UpdateItem) -> Option<String> {
        let spec = item.spec;
        let root = std::path::absolute(self.root_of(spec)).unwrap_or_else(|_| self.root_of(spec));
        let exe = self.exe_of(spec);
        let backups = self.backups(spec);
        let Some(bundle) = item.bundle_path.as_deref() else {
            return Some(format!("The update doesn't contain {}. Nothing was changed.", spec.exe_path));
        };

        // One that couldn't be undone still needs the copies this one would replace.
        if self.recover(spec).is_err() {
            return Some(format!(
                "An earlier update of {} couldn't be undone yet. Close it, then try again.",
                spec.display_name
            ));
        }

        let mut placed = Vec::new();
        let result = self.try_install(item, bundle, &root, &exe, &mut placed);
        for p in placed.iter().filter(|p| !p.moved) {
            feed::try_delete(&p.staged);
        }
        match result {
            Ok(Some(refusal)) => return Some(refusal),
            Ok(None) => {}
            Err(error) => {
                let undone = journal::undo(&backups).is_ok();
                self.log(&format!(
                    "Install of {} failed: {error}{}",
                    item.title(),
                    if undone { "" } else { " (some files couldn't be put back)" }
                ));
                return Some(if !undone {
                    format!("Some files couldn't be put back. {}", restore_by_hand(spec.display_name, &backups))
                } else if error.kind() == io::ErrorKind::PermissionDenied {
                    format!("Blackbird can't write to {}'s folder. Nothing was changed.", spec.display_name)
                } else {
                    "A file was in use or couldn't be replaced. Nothing was changed.".to_string()
                });
            }
        }

        // The component's own daily cache still says the old version is installed.
        feed::try_delete(&self.registry.update_cache(spec.id));

        if let Some(problem) = self.verify(item, &exe) {
            let undone = journal::undo(&backups).is_ok();
            self.log(&format!(
                "{} didn't verify after install: the new {} {problem}{}",
                item.title(),
                spec.display_name,
                if undone { "; the old files were put back" } else { "; some files couldn't be put back" }
            ));
            return Some(if undone {
                format!("The new {} {problem}. The old version was put back.", spec.display_name)
            } else {
                format!(
                    "The new {} {problem}, and some files couldn't be put back. {}",
                    spec.display_name,
                    restore_by_hand(spec.display_name, &backups)
                )
            });
        }

        if let Err(error) = journal::forget(&backups) {
            // Left behind, it would undo this install at the next check.
            self.log(&format!("{} was installed, but its backup couldn't be removed: {error}", item.title()));
        }
        for p in placed.iter().filter(|p| p.had_old) {
            feed::try_delete(&with_suffix(&p.target, ".old"));
        }
        None
    }

    fn try_install(
        &self,
        item: &UpdateItem,
        bundle: &Path,
        root: &Path,
        exe: &Path,
        placed: &mut Vec<Placed>,
    ) -> io::Result<Option<String>> {
        let spec = item.spec;
        let mut archive = zip::ZipArchive::new(std::fs::File::open(bundle)?)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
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
            {
                let mut entry = archive.by_index(*index).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                let mut out = std::fs::File::create(&staged)?;
                io::copy(&mut entry, &mut out)?;
            }
            journal.keep(&backups, name, target)?;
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

/// What's left to do when a rollback couldn't finish: the old files are still in the private backup.
fn restore_by_hand(name: &str, backups: &Path) -> String {
    format!("Reinstall {name} from its release page, or copy the old files back from {}.", backups.display())
}
