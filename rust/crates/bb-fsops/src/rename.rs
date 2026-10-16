//! Rename and Duplicate a map or mod (BB-OPS-04/05, C# `MainWindowViewModel.RenameSelectedProjectAsync`,
//! `DuplicateSelectedProjectAsync` and their helpers).
//!
//! The project name is replaced as a token (`bb_core::names::TokenReplacer`) inside text-like files and in file and
//! folder names. A map's `map_source\<prefix>\<name>.map` follows it. Settings aren't touched here: the outcome says
//! what changed so the caller can move the project's settings, QuickLaunchMap references, recents and build log.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use bb_core::names::{TokenReplacer, map_prefix_folder};
use bo3::{ProjectKey, ProjectKind};

use crate::text::{self, WriteMode, is_text_like};
use crate::workshop::{self, MEDIA_FOLDER_NAME, PROFILES_NAME, WORKSHOP_JSON_NAME, WorkshopFileError};

/// `<game>\map_source\<prefix>\<name>.map`: the file Radiant edits and the compile and light steps read.
#[must_use]
pub fn map_source_path(game: &Path, map_name: &str) -> PathBuf {
    game.join("map_source").join(map_prefix_folder(map_name)).join(format!("{map_name}.map"))
}

/// Why a map's source can't follow it to `new_name`: another map's `.map` already sits where it would go. `None` when
/// there's nothing to move or the way is clear.
#[must_use]
pub fn map_source_conflict(game: &Path, kind: ProjectKind, current: &str, new_name: &str) -> Option<String> {
    let new_name = new_name.trim();
    if kind != ProjectKind::Map || new_name.is_empty() || game.as_os_str().is_empty() {
        return None;
    }
    let source = map_source_path(game, current);
    let target = map_source_path(game, new_name);
    if same_ignoring_case(&source, &target) || !source.is_file() || !target.is_file() {
        return None;
    }
    Some(format!(
        "map_source\\{}\\{new_name}.map already exists. Move or rename that file first.",
        map_prefix_folder(new_name)
    ))
}

fn same_ignoring_case(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// What to rename or duplicate.
#[derive(Debug, Clone)]
pub struct ProjectChange<'a> {
    /// The game folder, for the map source.
    pub game: &'a Path,
    pub kind: ProjectKind,
    /// The project folder (`<game>\usermaps\<name>` or `<game>\mods\<name>`).
    pub folder: &'a Path,
    pub old_name: &'a str,
    /// Trimmed before use.
    pub new_name: &'a str,
    /// The Workshop title. Blank means the new name.
    pub display_name: &'a str,
}

impl ProjectChange<'_> {
    fn new_name(&self) -> &str {
        self.new_name.trim()
    }

    fn display_name(&self) -> String {
        match self.display_name.trim() {
            "" => self.new_name().to_owned(),
            name => name.to_owned(),
        }
    }

    fn target_folder(&self) -> PathBuf {
        self.folder.parent().unwrap_or(self.folder).join(self.new_name())
    }
}

/// Why nothing was renamed or duplicated.
#[derive(Debug)]
pub enum ChangeError {
    /// The project folder isn't there.
    FolderMissing(PathBuf),
    /// Another folder already has the new name.
    TargetExists(PathBuf),
    /// Another map's source is where this one's would go (the message from [`map_source_conflict`]).
    MapSourceConflict(String),
    /// The folder couldn't be moved or copied. For Duplicate, the half-made copy has been removed.
    Io { path: PathBuf, source: io::Error },
    /// Duplicate only: the copy's `workshop.json` couldn't be written. The copy has been removed.
    Workshop(WorkshopFileError),
}

impl fmt::Display for ChangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FolderMissing(_) => f.write_str("A folder it needed isn't there any more."),
            Self::TargetExists(path) => write!(f, "A project folder already exists at {}.", path.display()),
            Self::MapSourceConflict(message) => f.write_str(message),
            Self::Io { source, .. } => f.write_str(text::describe_io(source)),
            Self::Workshop(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for ChangeError {}

/// A step that failed after the folder had already moved.
#[derive(Debug)]
pub enum StepError {
    Io { path: PathBuf, source: io::Error },
    Workshop(WorkshopFileError),
}

impl fmt::Display for StepError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { source, .. } => f.write_str(text::describe_io(source)),
            Self::Workshop(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for StepError {}

fn io_at(path: &Path) -> impl FnOnce(io::Error) -> StepError + '_ {
    move |source| StepError::Io { path: path.to_path_buf(), source }
}

/// The project is renamed (its folder moved) but some files inside still use the old name (C#
/// `PartialRenameException`). The settings must still follow the new key.
#[derive(Debug)]
pub struct PartialRename {
    pub old_name: String,
    pub new_name: String,
    pub folder: PathBuf,
    pub cause: StepError,
}

impl fmt::Display for PartialRename {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Renamed {} to {} in {}, but some files inside still use the old name.",
            self.old_name,
            self.new_name,
            self.folder.display()
        )
    }
}

/// A rename that happened.
#[derive(Debug)]
pub struct Renamed {
    pub folder: PathBuf,
    /// Move the project's settings (as they are) from this key…
    pub old_key: ProjectKey,
    /// …to this one, and replace it in recents and the last active project; move the build log.
    pub new_key: ProjectKey,
    /// For maps: every project's QuickLaunchMap equal to `.0` (ignoring case) becomes `.1` (BB-RUNMAP-05; see
    /// [`renamed_quick_launch_map`]).
    pub quick_launch_map: Option<(String, String)>,
    /// Set when a step after the folder move failed.
    pub partial: Option<PartialRename>,
}

/// What Rename did.
#[derive(Debug)]
pub enum RenameOutcome {
    /// The names are identical: nothing on disk changed; only the display name and category are saved.
    SameName,
    Renamed(Box<Renamed>),
}

impl RenameOutcome {
    /// The rename, when one happened.
    #[must_use]
    pub fn renamed(self) -> Option<Renamed> {
        match self {
            Self::SameName => None,
            Self::Renamed(renamed) => Some(*renamed),
        }
    }
}

/// The QuickLaunchMap a project should have after `old` was renamed to `new`, or `None` when it doesn't change.
#[must_use]
pub fn renamed_quick_launch_map(current: &str, old: &str, new: &str) -> Option<String> {
    current.eq_ignore_ascii_case(old).then(|| new.to_owned())
}

/// Renames the project folder, the name inside its text-like files and in its file and folder names, the map source,
/// and the Workshop folder name, type and title (keeping its Workshop identity). A case-only rename goes through a
/// temporary name.
pub fn rename_project(change: &ProjectChange<'_>) -> Result<RenameOutcome, ChangeError> {
    let new_name = change.new_name();
    if change.old_name == new_name {
        return Ok(RenameOutcome::SameName);
    }
    let case_only = change.old_name.eq_ignore_ascii_case(new_name);
    let target = change.target_folder();
    if !change.folder.is_dir() {
        return Err(ChangeError::FolderMissing(change.folder.to_path_buf()));
    }
    if !case_only && target.is_dir() {
        return Err(ChangeError::TargetExists(target));
    }
    // Checked before anything moves: the map source must never land on another map's .map.
    if let Some(conflict) = map_source_conflict(change.game, change.kind, change.old_name, new_name) {
        return Err(ChangeError::MapSourceConflict(conflict));
    }
    move_path(change.folder, &target)
        .map_err(|source| ChangeError::Io { path: change.folder.to_path_buf(), source })?;

    // Once the folder has moved the project *is* renamed: a failure from here on is reported as partial.
    let tokens = TokenReplacer::new(change.old_name, new_name);
    let follow_up = (|| {
        rename_references_in_place(&target, &tokens)?;
        if change.kind == ProjectKind::Map {
            rename_map_source_in_place(change.game, change.old_name, new_name, &tokens)?;
        }
        update_renamed_workshop_identity(&target, change.kind, new_name, &change.display_name())
    })();

    Ok(RenameOutcome::Renamed(Box::new(Renamed {
        old_key: ProjectKey::new(change.kind, change.old_name),
        new_key: ProjectKey::new(change.kind, new_name),
        quick_launch_map: (change.kind == ProjectKind::Map).then(|| (change.old_name.to_owned(), new_name.to_owned())),
        partial: follow_up.err().map(|cause| PartialRename {
            old_name: change.old_name.to_owned(),
            new_name: new_name.to_owned(),
            folder: target.clone(),
            cause,
        }),
        folder: target,
    })))
}

/// Moves a file or folder, refusing to replace anything; a case-only change goes through a temporary name, since
/// Windows sees one entry.
fn move_path(source: &Path, target: &Path) -> io::Result<()> {
    if source == target {
        return Ok(());
    }
    if same_ignoring_case(source, target) {
        let name = source.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let temp = source.with_file_name(format!("{name}.{}.renaming", uuid::Uuid::new_v4().simple()));
        fs::rename(source, &temp)?;
        return fs::rename(&temp, target);
    }
    if fs::symlink_metadata(target).is_ok() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{} already exists", target.display())));
    }
    fs::rename(source, target)
}

fn renamed_path(path: &Path, tokens: &TokenReplacer) -> PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    path.with_file_name(tokens.replace(&name))
}

/// Replaces the name inside every text-like file, then in file names, then folder names, deepest first: renaming
/// an entry only changes the paths below it, which are already done. The first failure stops the rest.
fn rename_references_in_place(folder: &Path, tokens: &TokenReplacer) -> Result<(), StepError> {
    let (mut files, mut folders) = crate::walk::entries_recursive(folder).map_err(io_at(folder))?;
    for file in files.iter().filter(|f| is_text_like(f)) {
        let content = text::read_text(file).map_err(io_at(file))?;
        let replaced = tokens.replace(&content.text);
        if replaced != content.text {
            text::write_text(file, &replaced, content.encoding, WriteMode::Replace).map_err(io_at(file))?;
        }
    }
    files.sort_by_key(|p| std::cmp::Reverse(p.as_os_str().len()));
    folders.sort_by_key(|p| std::cmp::Reverse(p.as_os_str().len()));
    for entry in files.iter().chain(&folders) {
        move_path(entry, &renamed_path(entry, tokens)).map_err(io_at(entry))?;
    }
    Ok(())
}

fn rename_map_source_in_place(game: &Path, old: &str, new: &str, tokens: &TokenReplacer) -> Result<(), StepError> {
    let source = map_source_path(game, old);
    if !source.is_file() {
        return Ok(());
    }
    let target = map_source_path(game, new);
    if same_ignoring_case(&source, &target) {
        let content = text::read_text(&source).map_err(io_at(&source))?;
        let replaced = tokens.replace(&content.text);
        if replaced != content.text {
            text::write_text(&source, &replaced, content.encoding, WriteMode::Replace).map_err(io_at(&source))?;
        }
        return move_path(&source, &target).map_err(io_at(&source));
    }
    copy_file_with_rename(&source, &target, tokens).map_err(io_at(&target))?;
    fs::remove_file(&source).map_err(io_at(&source))?;
    if let Some(folder) = source.parent()
        && fs::read_dir(folder).is_ok_and(|mut e| e.next().is_none())
    {
        fs::remove_dir(folder).map_err(io_at(folder))?;
    }
    Ok(())
}

fn update_renamed_workshop_identity(
    folder: &Path,
    kind: ProjectKind,
    name: &str,
    display_name: &str,
) -> Result<(), StepError> {
    let zone = folder.join("zone");
    if !zone.is_dir() {
        return Ok(());
    }
    let current = workshop::read_workshop_json(&zone);
    let mut profiles = workshop::read_workshop_profiles(&zone, current.as_ref());
    for item in profiles.profiles.iter_mut().filter_map(|p| p.workshop_json.as_mut()) {
        item.folder_name = name.to_owned();
        item.kind = kind.as_str().to_owned();
        if !display_name.trim().is_empty() {
            item.title = display_name.to_owned();
        }
    }
    let active = profiles.active_item().cloned_clean();
    workshop::write_workshop_profiles(&zone, &profiles).map_err(StepError::Workshop)?;
    workshop::write_workshop_json(&zone, &active).map_err(StepError::Workshop)
}

/// A duplicate that was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Duplicated {
    pub folder: PathBuf,
    /// The copy's settings key. The caller copies the original's settings there (QuickLaunchMap included, BB-RUNMAP-05)
    /// and resets the notes and last build and publish-prep results.
    pub new_key: ProjectKey,
    /// The map source the copy made, if any.
    pub map_source: Option<PathBuf>,
}

/// Copies the project under a new name, skipping generated XPaks, logs, the Workshop versions file and
/// `workshop_media`, and clears the copy's Workshop ID so publishing it makes a new item. On failure the copy is
/// removed again.
pub fn duplicate_project(change: &ProjectChange<'_>) -> Result<Duplicated, ChangeError> {
    let new_name = change.new_name();
    let target = change.target_folder();
    if !change.folder.is_dir() {
        return Err(ChangeError::FolderMissing(change.folder.to_path_buf()));
    }
    if target.is_dir() {
        return Err(ChangeError::TargetExists(target));
    }
    if let Some(conflict) = map_source_conflict(change.game, change.kind, change.old_name, new_name) {
        return Err(ChangeError::MapSourceConflict(conflict));
    }

    let tokens = TokenReplacer::new(change.old_name, new_name);
    let mut copied_map_source = None;
    let result = (|| {
        fs::create_dir_all(&target).map_err(io_at(&target))?;
        copy_directory_with_rename(change.folder, &target, &tokens)?;
        if change.kind == ProjectKind::Map {
            let source = map_source_path(change.game, change.old_name);
            if source.is_file() {
                let map_target = map_source_path(change.game, new_name);
                copy_file_with_rename(&source, &map_target, &tokens).map_err(io_at(&map_target))?;
                copied_map_source = Some(map_target);
            }
        }
        reset_copied_workshop_identity(&target, change.kind, new_name, &change.display_name())
    })();

    match result {
        Ok(()) => Ok(Duplicated {
            folder: target,
            new_key: ProjectKey::new(change.kind, new_name),
            map_source: copied_map_source,
        }),
        Err(error) => {
            // This call made the folder and map source, so a half-finished copy is ours to remove.
            let _ = fs::remove_dir_all(&target);
            if let Some(map) = &copied_map_source {
                let _ = fs::remove_file(map);
            }
            Err(match error {
                StepError::Io { path, source } => ChangeError::Io { path, source },
                StepError::Workshop(error) => ChangeError::Workshop(error),
            })
        }
    }
}

/// Generated output, logs and the Workshop versions file: a copy that kept the original's Workshop item IDs would
/// publish over the original.
fn skip_when_duplicating(path: &Path, is_dir: bool) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if is_dir {
        return name == MEDIA_FOLDER_NAME;
    }
    let extension = text::extension_of(&name);
    extension == ".xpak" || extension == ".log" || name == PROFILES_NAME
}

fn copy_directory_with_rename(source: &Path, target: &Path, tokens: &TokenReplacer) -> Result<(), StepError> {
    fs::create_dir_all(target).map_err(io_at(target))?;
    let (files, folders) = crate::walk::entries(source).map_err(io_at(source))?;
    for folder in folders.iter().filter(|f| !skip_when_duplicating(f, true)) {
        let child = target.join(renamed_path(folder, tokens).file_name().unwrap_or_default());
        copy_directory_with_rename(folder, &child, tokens)?;
    }
    for file in files.iter().filter(|f| !skip_when_duplicating(f, false)) {
        let copy = target.join(renamed_path(file, tokens).file_name().unwrap_or_default());
        copy_file_with_rename(file, &copy, tokens).map_err(io_at(&copy))?;
    }
    Ok(())
}

/// Copies a file under its new name, never over an existing one; text keeps its encoding.
fn copy_file_with_rename(source: &Path, target: &Path, tokens: &TokenReplacer) -> io::Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    if !is_text_like(source) {
        let mut input = fs::File::open(source)?;
        let mut output = fs::OpenOptions::new().write(true).create_new(true).open(target)?;
        io::copy(&mut input, &mut output)?;
        return Ok(());
    }
    let content = text::read_text(source)?;
    text::write_text(target, &tokens.replace(&content.text), content.encoding, WriteMode::CreateNew)
}

/// The copy never takes the versions file, so its only Workshop identity is `workshop.json`: cleared here. One that
/// won't parse may carry the original's ID, so the copy of it is removed.
fn reset_copied_workshop_identity(
    folder: &Path,
    kind: ProjectKind,
    name: &str,
    display_name: &str,
) -> Result<(), StepError> {
    let zone = folder.join("zone");
    if !zone.is_dir() {
        return Ok(());
    }
    let Some(mut data) = workshop::read_workshop_json(&zone) else {
        let copied = zone.join(WORKSHOP_JSON_NAME);
        if copied.is_file() {
            fs::remove_file(&copied).map_err(io_at(&copied))?;
        }
        return Ok(());
    };
    data.publisher_id = String::new();
    data.folder_name = name.to_owned();
    data.kind = kind.as_str().to_owned();
    if !display_name.trim().is_empty() {
        data.title = display_name.to_owned();
    }
    workshop::write_workshop_json(&zone, &data).map_err(StepError::Workshop)
}

#[cfg(test)]
#[path = "rename_tests.rs"]
mod tests;
