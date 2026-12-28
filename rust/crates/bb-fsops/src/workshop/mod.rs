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
use std::time::SystemTime;

use crate::json::to_dotnet_json;

pub use draft::{DraftFiles, Saved};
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

/// One of the two files as it is on disk.
struct Found<T> {
    text: String,
    /// When it was last written.
    written: Option<SystemTime>,
    /// `None` for a top-level `null`.
    value: Option<T>,
}

/// `None` when there's no such file; one that can't be read or parsed is an error.
fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<Found<T>>, WorkshopFileError> {
    let Some(text) = read_text(path)? else { return Ok(None) };
    let value = parse_object(&text).map_err(|_| WorkshopFileError::Corrupt { path: path.to_owned() })?;
    let written = fs::metadata(path).and_then(|m| m.modified()).ok();
    Ok(Some(Found { text, written, value }))
}

/// `workshop.json`.
fn read_item(zone: &Path) -> Result<Option<Found<WorkshopItem>>, WorkshopFileError> {
    read_json(&zone.join(WORKSHOP_JSON_NAME))
}

/// The project folder's versions, else `zone`'s legacy ones.
fn read_versions(zone: &Path) -> Result<Option<Found<Profiles>>, WorkshopFileError> {
    Ok(match read_json(&profiles_path(zone))? {
        None => read_json(&legacy_profiles_path(zone))?,
        found => found,
    })
}

/// The versions both files describe. `workshop.json` is the active version's item, and other tools write it alone: when
/// it's the newer file, that version is what it says. The versions file is the newer one after a save that couldn't
/// write `workshop.json`, or an edit by hand, and then it's right as it is.
fn versions_of(item: Option<Found<WorkshopItem>>, versions: Option<Found<Profiles>>) -> Profiles {
    let item_is_newer = item.as_ref().map(|f| f.written) >= versions.as_ref().map(|f| f.written);
    let item = item.and_then(|f| f.value);
    let mut profiles = versions.and_then(|f| f.value).unwrap_or_else(|| Profiles::from_workshop_json(item.as_ref()));
    profiles.normalize(item.as_ref());
    // An empty object says nothing about the item.
    if let Some(item) = item.filter(|item| item_is_newer && *item != WorkshopItem::default()) {
        *profiles.active().item_mut() = item;
    }
    profiles
}

/// `workshop.json` or the versions file when it exists but isn't valid JSON.
#[must_use]
pub fn find_corrupt_file(zone: &Path) -> Option<PathBuf> {
    match ensure_readable(zone) {
        Err(WorkshopFileError::Corrupt { path }) => Some(path),
        _ => None,
    }
}

fn ensure_readable(zone: &Path) -> Result<(), WorkshopFileError> {
    read_item(zone)?;
    read_versions(zone)?;
    Ok(())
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
    let mut profiles = read_profiles(&zone);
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

/// Reads `zone\workshop.json`. Reading never writes: a file that won't parse stays as it is and reads as `None`.
#[must_use]
pub fn read_workshop_json(zone: &Path) -> Option<WorkshopItem> {
    read_item(zone).ok()??.value
}

/// Reads the versions for showing them, making do without a file that can't be read or parsed. To edit and save them,
/// use [`DraftFiles::open`]: saving what was made up in a file's place would lose what it holds.
#[must_use]
pub fn read_profiles(zone: &Path) -> Profiles {
    versions_of(read_item(zone).ok().flatten(), read_versions(zone).ok().flatten())
}

/// Writes `zone\workshop.json` and returns what it now holds. Either Workshop file corrupt or unreadable leaves both
/// alone.
pub fn write_workshop_json(zone: &Path, data: &WorkshopItem) -> Result<String, WorkshopFileError> {
    ensure_readable(zone)?;
    fs::create_dir_all(zone).map_err(io_err(zone))?;
    let path = zone.join(WORKSHOP_JSON_NAME);
    let text = to_dotnet_json(data);
    crate::atomic::write(&path, &text).map_err(io_err(&path))?;
    Ok(text)
}

/// Old path → new path for media moved out of `zone`. Lookups ignore case, as Windows does.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MovedMedia(Vec<(PathBuf, PathBuf)>);

impl MovedMedia {
    /// Where the image at `path` is now.
    #[must_use]
    pub fn follow(&self, path: &str) -> String {
        let key = std::path::absolute(path.trim()).unwrap_or_default().to_string_lossy().to_lowercase();
        let moved = self.0.iter().find(|(from, _)| from.to_string_lossy().to_lowercase() == key);
        moved.map_or_else(|| path.to_owned(), |(_, to)| to.to_string_lossy().into_owned())
    }

    /// Points an item's thumbnail and gallery at where they are now.
    pub fn follow_item(&self, item: &mut WorkshopItem) {
        item.thumbnail = self.follow(&item.thumbnail);
        let gallery: Vec<String> = item.preview_images.iter().map(|p| self.follow(p)).collect();
        item.set_preview_image_list(&gallery);
    }
}

/// Copies an older build's `zone\workshop_media` into the project folder's. The originals go with
/// [`remove_legacy_media`] once the files that name them say where the copies are. One that can't be copied (open
/// elsewhere) is tried again on the next save.
fn copy_legacy_media(zone: &Path) -> MovedMedia {
    let legacy = legacy_media_folder(zone);
    let target = media_folder(zone);
    let (files, _) = crate::walk::entries_recursive(&legacy).unwrap_or_default();
    let copies = files.into_iter().filter_map(|file| {
        let folder = target.join(file.strip_prefix(&legacy).ok()?.parent()?);
        let copy = keep_file(&folder, &file_name(&file), &fs::read(&file).ok()?).ok()?;
        Some((std::path::absolute(&file).unwrap_or(file), copy))
    });
    MovedMedia(copies.collect())
}

/// Deletes the originals [`copy_legacy_media`] copied, and the folders that leaves empty.
fn remove_legacy_media(zone: &Path, moved: &MovedMedia) {
    for (original, _) in &moved.0 {
        // One that's open elsewhere is copied and deleted again on the next save.
        let _ = fs::remove_file(original);
    }
    let legacy = legacy_media_folder(zone);
    let (_, mut folders) = crate::walk::entries_recursive(&legacy).unwrap_or_default();
    folders.sort_by_key(|p| std::cmp::Reverse(p.as_os_str().len()));
    folders.push(legacy);
    for folder in folders {
        // Only an empty one goes.
        let _ = fs::remove_dir(&folder);
    }
}

/// Clears `zone` of Blackbird's files before Steam uploads it: a left-over temp file is deleted, and an older build's
/// versions file or a set-aside corrupt copy moves to the project folder. Media has moved with the draft's save, whose
/// paths follow it. Fails when anything is still there.
pub fn prepare_zone_for_upload(zone: &Path) -> Result<(), WorkshopFileError> {
    let project = project_folder_of(zone);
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
        None => Ok(()),
    }
}

/// `file_name` in `folder`; from 2 up, `name (2).ext`.
fn numbered_path(folder: &Path, file_name: &str, n: u32) -> PathBuf {
    if n < 2 {
        return folder.join(file_name);
    }
    let name = Path::new(file_name);
    let stem = name.file_stem().unwrap_or_default().to_string_lossy();
    let extension = name.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    folder.join(format!("{stem} ({n}){extension}"))
}

/// A file name without the number [`keep_file`] may have given it.
#[must_use]
pub fn without_number(file_name: &str) -> String {
    let (stem, extension) = file_name.rfind('.').map_or((file_name, ""), |dot| file_name.split_at(dot));
    let name = stem.strip_suffix(')').and_then(|s| s.rsplit_once(" (")).filter(|(_, n)| n.parse::<u32>().is_ok());
    format!("{}{extension}", name.map_or(stem, |(name, _)| name))
}

/// `file_name` in `folder`, numbered when taken.
#[must_use]
pub fn unique_file_path(folder: &Path, file_name: &str) -> PathBuf {
    let mut n = 1;
    loop {
        let path = numbered_path(folder, file_name, n);
        if !path.exists() {
            return path;
        }
        n += 1;
    }
}

/// Keeps `bytes` in `folder` as `file_name`, numbered when another file has the name. One that already holds the same
/// bytes is used as it is, so keeping them again makes no second copy.
pub fn keep_file(folder: &Path, file_name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let mut n = 1;
    loop {
        let path = numbered_path(folder, file_name, n);
        if fs::read(&path).is_ok_and(|there| there == bytes) {
            return Ok(path);
        }
        if !path.exists() {
            match crate::atomic::create(&path, bytes) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                created => return created.map(|()| path),
            }
        }
        n += 1;
    }
}

/// Whether a path has an extension Steam takes for an image (C# `IsWorkshopImage`).
#[must_use]
pub fn is_workshop_image(path: &str) -> bool {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    name.rfind('.').is_some_and(|dot| IMAGE_EXTENSIONS.iter().any(|e| e.eq_ignore_ascii_case(&name[dot..])))
}

#[cfg(test)]
mod tests;
