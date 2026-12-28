//! Where the Workshop files live, and reading and writing them (C# `WorkshopFiles.cs` and the Workshop half of
//! `FileSystemService.cs`; BB-WS-05, BB-WS-06).
//!
//! `workshop.json` is Treyarch's and stays in `zone`, which Steam uploads whole. Blackbird's versions file and media
//! sit beside `zone` in the project folder so they never ship to subscribers. Older builds kept them in `zone`: that
//! copy is read as a fallback and moved out on the next save. A Workshop file that can't be read, or isn't valid JSON,
//! blocks every write, because it may hold the only copy of the Workshop ID.
//!
//! Publishing, Rename and Duplicate all go through here, so there is one reader and one writer of these files.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::json::to_dotnet_json;

pub use draft::{DraftFiles, SaveOutcome};
pub use item::{Profile, Profiles, Visibility, WorkshopItem, parse_file_id};

mod draft;
mod item;

/// Treyarch's file, in `zone`.
pub const WORKSHOP_JSON_NAME: &str = "workshop.json";
/// Blackbird's Workshop versions, beside `zone`.
pub const PROFILES_NAME: &str = "workshop.profiles.json";
/// Blackbird's thumbnails and gallery images, beside `zone`.
pub const MEDIA_FOLDER_NAME: &str = "workshop_media";
/// What Steam takes for a thumbnail or gallery image.
pub const IMAGE_EXTENSIONS: [&str; 4] = [".png", ".jpg", ".jpeg", ".gif"];

/// A Workshop file Blackbird won't write, or one of its files stuck in `zone`.
#[derive(Debug, thiserror::Error)]
pub enum WorkshopFileError {
    /// The file isn't valid JSON. Blackbird won't overwrite it: it may hold the only copy of the Workshop ID.
    #[error("{} isn't valid JSON, so Blackbird won't overwrite it. Fix or delete it, then try again.", file_name(.path))]
    Corrupt {
        /// The corrupt file.
        path: PathBuf,
    },
    /// The file is there but can't be read, so what it holds isn't known.
    #[error("{} can't be read, so Blackbird won't overwrite it. {}", file_name(.path), crate::text::describe_io(.source))]
    Unreadable {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// Somebody else changed the draft's files since it last read or wrote them, so they're left alone.
    #[error("The saved draft was changed outside Publish.")]
    ChangedOutside,
    /// One of Blackbird's own files couldn't be moved out of `zone` before an upload.
    #[error(
        "{name} is still in the zone folder, so nothing was uploaded (it would ship to subscribers). Close anything using it, then try again."
    )]
    StillInZone {
        /// The file or folder name left behind.
        name: String,
    },
    /// Reading or writing failed.
    #[error("{}", crate::text::describe_io(.source))]
    Io {
        /// What failed.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
}

impl WorkshopFileError {
    /// The raw error, for a tooltip.
    #[must_use]
    pub fn detail(&self) -> String {
        match self {
            Self::Io { source, .. } | Self::Unreadable { source, .. } => source.to_string(),
            other => other.to_string(),
        }
    }
}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> WorkshopFileError + '_ {
    move |source| WorkshopFileError::Io { path: path.to_owned(), source }
}

pub fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The project folder: `zone`'s parent.
#[must_use]
pub fn project_folder_of(zone: &Path) -> PathBuf {
    zone.parent().map_or_else(|| zone.to_owned(), Path::to_path_buf)
}

/// `<project>\workshop.profiles.json`.
#[must_use]
pub fn profiles_path(zone: &Path) -> PathBuf {
    project_folder_of(zone).join(PROFILES_NAME)
}

/// `<project>\workshop_media`.
#[must_use]
pub fn media_folder(zone: &Path) -> PathBuf {
    project_folder_of(zone).join(MEDIA_FOLDER_NAME)
}

/// Where older builds kept the versions file: `zone\workshop.profiles.json`.
#[must_use]
pub fn legacy_profiles_path(zone: &Path) -> PathBuf {
    zone.join(PROFILES_NAME)
}

/// Where older builds kept media: `zone\workshop_media`.
#[must_use]
pub fn legacy_media_folder(zone: &Path) -> PathBuf {
    zone.join(MEDIA_FOLDER_NAME)
}

/// The versions file to read: the project folder's, else the one an older build left in `zone`.
#[must_use]
pub fn existing_profiles_path(zone: &Path) -> Option<PathBuf> {
    [profiles_path(zone), legacy_profiles_path(zone)].into_iter().find(|p| p.is_file())
}

/// The media folder that exists (the project folder's, else `zone`'s legacy one).
#[must_use]
pub fn existing_media_folder(zone: &Path) -> Option<PathBuf> {
    [media_folder(zone), legacy_media_folder(zone)].into_iter().find(|p| p.is_dir())
}

/// True for Blackbird's own files in `zone` (path relative to `zone`): the versions file, media, and a temp or
/// set-aside copy of either JSON file. None of them may be uploaded.
#[must_use]
pub fn is_blackbird_file(relative: &str) -> bool {
    let parts: Vec<&str> = relative.split(['\\', '/']).collect();
    if parts.len() > 1 {
        return parts[0].eq_ignore_ascii_case(MEDIA_FOLDER_NAME);
    }
    let name = parts[0].to_ascii_lowercase();
    name == PROFILES_NAME || (name.starts_with("workshop.") && (name.ends_with(".tmp") || name.contains(".corrupt-")))
}

/// Parses a JSON object as System.Text.Json would: `null` is `Ok(None)`; anything but an object (serde would take
/// an array for a struct) or a mismatched field is an error. Duplicate keys keep the last, as there.
fn parse_object<T: serde::de::DeserializeOwned>(text: &str) -> Result<Option<T>, serde_json::Error> {
    match serde_json::from_str::<serde_json::Value>(text)? {
        serde_json::Value::Null => Ok(None),
        value @ serde_json::Value::Object(_) => serde_json::from_value(value).map(Some),
        other => Err(serde::de::Error::custom(format!("expected an object, not {other}"))),
    }
}

/// Reads text; `None` when there's no such file.
fn read_text(path: &Path) -> Result<Option<String>, WorkshopFileError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(WorkshopFileError::Unreadable { path: path.to_owned(), source }),
    };
    // System.Text.Json skips a UTF-8 BOM.
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    // Invalid UTF-8 is replaced when .NET reads text, then fails to parse only if it lands in syntax.
    Ok(Some(String::from_utf8_lossy(bytes).into_owned()))
}

/// The text of both files: `workshop.json`, and the project folder's versions, else `zone`'s legacy ones. `None` is a
/// missing file.
#[derive(Debug, Default, PartialEq, Eq)]
struct Texts {
    item: Option<String>,
    versions: Option<String>,
}

/// Both files as they are on disk.
struct OnDisk {
    texts: Texts,
    /// `None` for a missing file, or a top-level `null`.
    item: Option<WorkshopItem>,
    versions: Option<Profiles>,
}

impl OnDisk {
    /// The versions to edit: the versions file's, else one holding `workshop.json`.
    fn into_profiles(self) -> Profiles {
        let mut profiles = self.versions.unwrap_or_else(|| Profiles::from_workshop_json(self.item.as_ref()));
        profiles.normalize(self.item.as_ref());
        profiles
    }
}

/// Reads both files; one that can't be read or parsed is an error.
fn read_files(zone: &Path) -> Result<OnDisk, WorkshopFileError> {
    fn parse<T: serde::de::DeserializeOwned>(path: &Path, text: &str) -> Result<Option<T>, WorkshopFileError> {
        parse_object(text).map_err(|_| WorkshopFileError::Corrupt { path: path.to_owned() })
    }
    let path = zone.join(WORKSHOP_JSON_NAME);
    let mut found = OnDisk { texts: Texts::default(), item: None, versions: None };
    if let Some(text) = read_text(&path)? {
        found.item = parse(&path, &text)?;
        found.texts.item = Some(text);
    }
    for path in [profiles_path(zone), legacy_profiles_path(zone)] {
        if let Some(text) = read_text(&path)? {
            found.versions = parse(&path, &text)?;
            found.texts.versions = Some(text);
            break;
        }
    }
    Ok(found)
}

/// The versions to edit. Unlike [`read_profiles`], a file that can't be read or parsed is an error: saving what was
/// made up in its place would lose what it holds.
pub fn load_profiles(zone: &Path) -> Result<Profiles, WorkshopFileError> {
    read_files(zone).map(OnDisk::into_profiles)
}

/// `workshop.json` or the versions file when it exists but isn't valid JSON.
#[must_use]
pub fn find_corrupt_file(zone: &Path) -> Option<PathBuf> {
    match read_files(zone) {
        Err(WorkshopFileError::Corrupt { path }) => Some(path),
        _ => None,
    }
}

fn ensure_readable(zone: &Path) -> Result<(), WorkshopFileError> {
    read_files(zone).map(|_| ())
}

/// Whether the project has any Workshop metadata (Project info shows "Not published to the Workshop." without any).
#[must_use]
pub fn has_metadata(zone: &Path) -> bool {
    zone.join(WORKSHOP_JSON_NAME).is_file() || existing_profiles_path(zone).is_some()
}

/// The item the Workshop page opens: the active version's, else `workshop.json`'s, else any published version's
/// (C# `ReadWorkshopFileId`; BB-PROJ-04).
#[must_use]
pub fn published_file_id(project_folder: &Path) -> Option<u64> {
    let zone = project_folder.join("zone");
    let data = read_workshop_json(&zone);
    let mut profiles = read_profiles(&zone, data.as_ref());
    profiles
        .active()
        .item()
        .published_file_id()
        .or_else(|| data.as_ref().and_then(WorkshopItem::published_file_id))
        .or_else(|| profiles.profiles.iter().find_map(|p| p.item().published_file_id()))
}

/// The item's page on the Steam Community.
#[must_use]
pub fn page_url(file_id: u64) -> String {
    format!("https://steamcommunity.com/sharedfiles/filedetails/?id={file_id}")
}

/// Parses `workshop.json` text; invalid or `null` is `None`.
#[must_use]
pub fn parse_workshop_json(text: &str) -> Option<WorkshopItem> {
    parse_object::<WorkshopItem>(text).ok().flatten()
}

/// Parses a versions file, normalised against `fallback`; unreadable text gives a single version holding
/// `fallback` (C# `ReadWorkshopProfiles`).
#[must_use]
pub fn parse_profiles(text: Option<&str>, fallback: Option<&WorkshopItem>) -> Profiles {
    let parsed = text.and_then(|t| parse_object::<Profiles>(t).ok().flatten());
    let mut data = parsed.unwrap_or_else(|| Profiles::from_workshop_json(fallback));
    data.normalize(fallback);
    data
}

/// Reads `zone\workshop.json`. Reading never writes: a file that won't parse stays as it is and reads as `None`.
#[must_use]
pub fn read_workshop_json(zone: &Path) -> Option<WorkshopItem> {
    parse_workshop_json(&read_text(&zone.join(WORKSHOP_JSON_NAME)).ok()??)
}

/// Reads the versions (the project folder's file, else `zone`'s legacy one), else one version from `fallback`. For
/// showing them; to edit and save them, use [`load_profiles`].
#[must_use]
pub fn read_profiles(zone: &Path, fallback: Option<&WorkshopItem>) -> Profiles {
    let text = existing_profiles_path(zone).and_then(|p| read_text(&p).ok().flatten());
    parse_profiles(text.as_deref(), fallback)
}

/// Writes `zone\workshop.json`. Either Workshop file corrupt or unreadable leaves both alone.
pub fn write_workshop_json(zone: &Path, data: &mut WorkshopItem) -> Result<(), WorkshopFileError> {
    ensure_readable(zone)?;
    put_workshop_json(zone, data, &mut Texts::default())
}

/// Writes `zone\workshop.json`, and into `seen` what it now holds.
fn put_workshop_json(zone: &Path, data: &mut WorkshopItem, seen: &mut Texts) -> Result<(), WorkshopFileError> {
    fs::create_dir_all(zone).map_err(io_err(zone))?;
    remap_media_paths(data, zone, &MovedMedia::default());
    let path = zone.join(WORKSHOP_JSON_NAME);
    let text = to_dotnet_json(data);
    crate::atomic::write(&path, &text).map_err(io_err(&path))?;
    seen.item = Some(text);
    Ok(())
}

/// Writes the versions file to the project folder. An older build's copy in `zone`, and its `zone\workshop_media`,
/// move out here, with every path in `data` following.
pub fn write_profiles(zone: &Path, data: &mut Profiles) -> Result<MovedMedia, WorkshopFileError> {
    ensure_readable(zone)?;
    put_profiles(zone, data, &mut Texts::default())
}

/// Writes the versions file, and into `seen` what it now holds.
fn put_profiles(zone: &Path, data: &mut Profiles, seen: &mut Texts) -> Result<MovedMedia, WorkshopFileError> {
    data.normalize(None);
    let moved = migrate_legacy_media(zone);
    for profile in &mut data.profiles {
        remap_media_paths(profile.item_mut(), zone, &moved);
    }

    let path = profiles_path(zone);
    let had_project_copy = path.is_file();
    let project = project_folder_of(zone);
    fs::create_dir_all(&project).map_err(io_err(&project))?;
    let text = to_dotnet_json(data);
    crate::atomic::write(&path, &text).map_err(io_err(&path))?;
    seen.versions = Some(text);

    // zone's copy was what this save migrated, unless the project folder already had one: then zone's is a
    // separate older copy, kept beside it rather than lost.
    let legacy = legacy_profiles_path(zone);
    if legacy.is_file() {
        if had_project_copy {
            let to = unique_file_path(&project, PROFILES_NAME);
            fs::rename(&legacy, &to).map_err(io_err(&legacy))?;
        } else {
            fs::remove_file(&legacy).map_err(io_err(&legacy))?;
        }
    }
    Ok(moved)
}

/// Old path → new path for media moved out of `zone`. Lookups ignore case, as Windows does.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MovedMedia(pub Vec<(PathBuf, PathBuf)>);

impl MovedMedia {
    /// Where `full` moved to, if it did.
    #[must_use]
    pub fn get(&self, full: &Path) -> Option<&Path> {
        let key = full.to_string_lossy().to_lowercase();
        self.0.iter().find(|(from, _)| from.to_string_lossy().to_lowercase() == key).map(|(_, to)| to.as_path())
    }

    /// Nothing moved.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Moves an older build's `zone\workshop_media` into the project folder's, never overwriting: a clashing name
/// gets a number. A file that won't move (open elsewhere) stays and is tried again on the next save.
pub fn migrate_legacy_media(zone: &Path) -> MovedMedia {
    let mut moved = MovedMedia::default();
    let legacy = legacy_media_folder(zone);
    if !legacy.is_dir() {
        return moved;
    }
    let target = media_folder(zone);
    let (files, mut folders) = crate::walk::entries_recursive(&legacy).unwrap_or_default();
    for file in files {
        let Ok(relative) = file.strip_prefix(&legacy) else { continue };
        let destination = target.join(relative);
        let Some(parent) = destination.parent() else { continue };
        if fs::create_dir_all(parent).is_err() {
            continue;
        }
        let destination = unique_file_path(parent, &file_name(&destination));
        if fs::rename(&file, &destination).is_ok() {
            moved.0.push((std::path::absolute(&file).unwrap_or(file), destination));
        }
    }

    folders.sort_by_key(|p| std::cmp::Reverse(p.as_os_str().len()));
    folders.push(legacy);
    for folder in folders {
        if fs::read_dir(&folder).is_ok_and(|mut entries| entries.next().is_none()) {
            let _ = fs::remove_dir(&folder);
        }
    }
    moved
}

/// Points a thumbnail or gallery path that was in `zone\workshop_media` at its moved copy: from `moved`, else
/// (moved by an earlier save) the same name in the new folder.
#[must_use]
pub fn remap_media_path(path: &str, zone: &Path, moved: &MovedMedia) -> String {
    if path.trim().is_empty() {
        return path.to_owned();
    }
    let Ok(full) = std::path::absolute(path.trim()) else { return path.to_owned() };
    if let Some(to) = moved.get(&full) {
        return to.to_string_lossy().into_owned();
    }
    let Ok(legacy) = std::path::absolute(legacy_media_folder(zone)) else { return path.to_owned() };
    let legacy_prefix = format!("{}{}", legacy.to_string_lossy(), std::path::MAIN_SEPARATOR);
    let full_text = full.to_string_lossy();
    let under_legacy =
        full_text.get(..legacy_prefix.len()).is_some_and(|head| head.to_lowercase() == legacy_prefix.to_lowercase());
    if !under_legacy || full.is_file() {
        return path.to_owned();
    }
    let candidate = media_folder(zone).join(&full_text[legacy_prefix.len()..]);
    if candidate.is_file() { candidate.to_string_lossy().into_owned() } else { path.to_owned() }
}

/// Rewrites the thumbnail and gallery paths; true when any changed.
pub fn remap_media_paths(data: &mut WorkshopItem, zone: &Path, moved: &MovedMedia) -> bool {
    let thumbnail = remap_media_path(&data.thumbnail, zone, moved);
    let gallery: Vec<String> = data.preview_images.iter().map(|p| remap_media_path(p, zone, moved)).collect();
    if thumbnail == data.thumbnail && gallery == data.preview_images {
        return false;
    }
    data.thumbnail = thumbnail;
    data.set_preview_image_list(&gallery);
    true
}

/// Clears `zone` of Blackbird's files before Steam uploads it: an older build's versions file and media move to
/// the project folder, a left-over temp file is deleted, and a set-aside corrupt copy moves to the project folder.
/// Fails when anything is still there. Returns the media it moved, for the draft's paths to follow.
pub fn prepare_zone_for_upload(zone: &Path) -> Result<MovedMedia, WorkshopFileError> {
    let project = project_folder_of(zone);
    let moved = migrate_legacy_media(zone);

    let entries: Vec<PathBuf> =
        fs::read_dir(zone).map_err(io_err(zone))?.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    for file in entries {
        let name = file_name(&file);
        if !is_blackbird_file(&name) {
            continue;
        }
        // A temp file is only ever a failed write. Anything else, an older build's versions file included, moves
        // beside the live one rather than being lost.
        let _ = if name.to_ascii_lowercase().ends_with(".tmp") {
            fs::remove_file(&file)
        } else {
            fs::rename(&file, unique_file_path(&project, &name))
        };
    }

    let left = fs::read_dir(zone)
        .map_err(io_err(zone))?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .find(|name| is_blackbird_file(name) || name.eq_ignore_ascii_case(MEDIA_FOLDER_NAME));
    match left {
        Some(name) => Err(WorkshopFileError::StillInZone { name }),
        None => Ok(moved),
    }
}

/// `file_name` in `folder`, numbered `name (2).ext` when taken.
#[must_use]
pub fn unique_file_path(folder: &Path, file_name: &str) -> PathBuf {
    let mut path = folder.join(file_name);
    let as_path = Path::new(file_name);
    let stem = as_path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let extension = as_path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut n = 2;
    while path.exists() {
        path = folder.join(format!("{stem} ({n}){extension}"));
        n += 1;
    }
    path
}

/// Whether a path has an extension Steam takes for an image (C# `IsWorkshopImage`).
#[must_use]
pub fn is_workshop_image(path: &str) -> bool {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    name.rfind('.').is_some_and(|dot| IMAGE_EXTENSIONS.iter().any(|e| e.eq_ignore_ascii_case(&name[dot..])))
}

#[cfg(test)]
mod tests;
