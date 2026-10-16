//! Treyarch's `workshop.json` and Blackbird's `workshop.profiles.json`, as Rename, Duplicate and the Published filter
//! read and write them (C# `FileSystemService.Read/WriteWorkshop*`, `WorkshopFiles`, `WorkshopItemData`,
//! `WorkshopProfilesData`).
//!
//! A file that isn't valid JSON is never overwritten: it may hold the only copy of the Workshop ID.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};

use crate::json::to_dotnet_json;

pub const WORKSHOP_JSON_NAME: &str = "workshop.json";
pub const PROFILES_NAME: &str = "workshop.profiles.json";
pub const MEDIA_FOLDER_NAME: &str = "workshop_media";

const DEFAULT_PROFILE_ID: &str = "stable";
const DEFAULT_PROFILE_NAME: &str = "Stable";

fn lenient_string<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

/// A string, a number (as its digits) or null (as ""), like C#'s `LenientStringConverter`.
fn lenient_id<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Id {
        Text(String),
        Number(serde_json::Number),
    }
    Ok(match Option::<Id>::deserialize(d)? {
        Some(Id::Text(text)) => text,
        Some(Id::Number(number)) => number.to_string(),
        None => String::new(),
    })
}

fn lenient_list<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(Option::<Vec<Option<String>>>::deserialize(d)?.unwrap_or_default().into_iter().flatten().collect())
}

fn private() -> String {
    "Private".to_owned()
}

/// `workshop.json`. Unknown fields are dropped on the next write, as in the C#.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkshopItem {
    #[serde(rename = "PublisherID", default, deserialize_with = "lenient_id")]
    pub publisher_id: String,
    #[serde(rename = "Title", default, deserialize_with = "lenient_string")]
    pub title: String,
    #[serde(rename = "Description", default, deserialize_with = "lenient_string")]
    pub description: String,
    #[serde(rename = "Thumbnail", default, deserialize_with = "lenient_string")]
    pub thumbnail: String,
    #[serde(rename = "Type", default, deserialize_with = "lenient_string")]
    pub kind: String,
    #[serde(rename = "FolderName", default, deserialize_with = "lenient_string")]
    pub folder_name: String,
    #[serde(rename = "Tags", default, deserialize_with = "lenient_string")]
    pub tags: String,
    #[serde(rename = "Visibility", default = "private", deserialize_with = "lenient_string")]
    pub visibility: String,
    #[serde(rename = "Changelog", default, deserialize_with = "lenient_string")]
    pub changelog: String,
    #[serde(rename = "PreviewImages", default, deserialize_with = "lenient_list")]
    pub preview_images: Vec<String>,
}

impl Default for WorkshopItem {
    fn default() -> Self {
        Self {
            publisher_id: String::new(),
            title: String::new(),
            description: String::new(),
            thumbnail: String::new(),
            kind: String::new(),
            folder_name: String::new(),
            tags: String::new(),
            visibility: private(),
            changelog: String::new(),
            preview_images: Vec::new(),
        }
    }
}

/// Trimmed, non-blank, distinct ignoring case (C# `CleanPaths`).
fn clean_paths(paths: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for path in paths {
        let path = path.trim();
        if !path.is_empty() && !out.iter().any(|p| p.to_lowercase() == path.to_lowercase()) {
            out.push(path.to_owned());
        }
    }
    out
}

impl WorkshopItem {
    /// C# `Clone`: the gallery comes back cleaned.
    #[must_use]
    pub fn cloned_clean(&self) -> Self {
        Self { preview_images: clean_paths(self.preview_images.iter().cloned()), ..self.clone() }
    }

    /// The published file ID, when there is one (C# `TryGetPublishedFileId`: `ulong.TryParse` and non-zero).
    #[must_use]
    pub fn published_file_id(&self) -> Option<u64> {
        let id = self.publisher_id.trim();
        let id = id.strip_prefix('+').unwrap_or(id);
        id.parse::<u64>().ok().filter(|id| *id != 0)
    }
}

/// One version in `workshop.profiles.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkshopProfile {
    #[serde(default, deserialize_with = "lenient_string")]
    pub id: String,
    #[serde(default, deserialize_with = "lenient_string")]
    pub name: String,
    #[serde(rename = "workshopJson", default)]
    pub workshop_json: Option<WorkshopItem>,
}

/// `workshop.profiles.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkshopProfiles {
    #[serde(rename = "activeProfileId", default = "default_profile_id", deserialize_with = "lenient_string")]
    pub active_profile_id: String,
    #[serde(default, deserialize_with = "lenient_profiles")]
    pub profiles: Vec<WorkshopProfile>,
}

fn default_profile_id() -> String {
    DEFAULT_PROFILE_ID.to_owned()
}

fn lenient_profiles<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<WorkshopProfile>, D::Error> {
    Ok(Option::<Vec<Option<WorkshopProfile>>>::deserialize(d)?.unwrap_or_default().into_iter().flatten().collect())
}

impl WorkshopProfiles {
    /// One "Stable" version holding `data` (C# `FromWorkshopJson`).
    #[must_use]
    pub fn from_workshop_json(data: Option<&WorkshopItem>) -> Self {
        Self {
            active_profile_id: DEFAULT_PROFILE_ID.to_owned(),
            profiles: vec![WorkshopProfile {
                id: DEFAULT_PROFILE_ID.to_owned(),
                name: DEFAULT_PROFILE_NAME.to_owned(),
                workshop_json: Some(data.map(WorkshopItem::cloned_clean).unwrap_or_default()),
            }],
        }
    }

    /// C# `Normalize`: at least one version, every version named with a unique ID and data, and a valid active ID.
    pub fn normalize(&mut self, fallback: Option<&WorkshopItem>) {
        let fallback_item = || fallback.map(WorkshopItem::cloned_clean).unwrap_or_default();
        if self.profiles.is_empty() {
            self.profiles.push(WorkshopProfile {
                id: DEFAULT_PROFILE_ID.to_owned(),
                name: DEFAULT_PROFILE_NAME.to_owned(),
                workshop_json: Some(fallback_item()),
            });
        }
        let mut used: Vec<String> = Vec::new();
        for (i, profile) in self.profiles.iter_mut().enumerate() {
            if profile.name.trim().is_empty() {
                profile.name = if i == 0 { DEFAULT_PROFILE_NAME.to_owned() } else { format!("Version {}", i + 1) };
            }
            let mut id = if profile.id.trim().is_empty() {
                make_profile_id(&profile.name, &mut used)
            } else {
                profile.id.trim().to_owned()
            };
            // As in the C#: an ID made just above is already in `used`, so this makes another ("stable-2").
            if !add_id(&mut used, &id) {
                id = make_profile_id(&profile.name, &mut used);
            }
            profile.id = id;
            if profile.workshop_json.is_none() {
                profile.workshop_json = Some(fallback_item());
            }
        }
        let active = self.active_profile_id.to_lowercase();
        if active.trim().is_empty() || !self.profiles.iter().any(|p| p.id.to_lowercase() == active) {
            self.active_profile_id = self.profiles[0].id.clone();
        }
    }

    /// The active version's data, after normalising.
    #[must_use]
    pub fn active_item(&mut self) -> WorkshopItem {
        self.normalize(None);
        let active = self.active_profile_id.to_lowercase();
        self.profiles
            .iter()
            .find(|p| p.id.to_lowercase() == active)
            .and_then(|p| p.workshop_json.clone())
            .unwrap_or_default()
    }
}

/// Adds `id` to `used` unless it's there already, ignoring case (C# `HashSet.Add`).
fn add_id(used: &mut Vec<String>, id: &str) -> bool {
    if used.iter().any(|u| u.to_lowercase() == id.to_lowercase()) {
        return false;
    }
    used.push(id.to_owned());
    true
}

/// A lower-case, dash-separated ID not in `used` (and adds it there).
fn make_profile_id(name: &str, used: &mut Vec<String>) -> String {
    let mut cleaned: String =
        name.trim().to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    while cleaned.contains("--") {
        cleaned = cleaned.replace("--", "-");
    }
    let cleaned = match cleaned.trim_matches('-') {
        "" => "profile".to_owned(),
        trimmed => trimmed.to_owned(),
    };
    let mut id = cleaned.clone();
    let mut suffix = 2;
    while !add_id(used, &id) {
        id = format!("{cleaned}-{suffix}");
        suffix += 1;
    }
    id
}

/// Why a Workshop file wasn't written.
#[derive(Debug)]
pub enum WorkshopFileError {
    /// The file isn't valid JSON, so it was left alone.
    Corrupt(PathBuf),
    Io {
        path: PathBuf,
        source: io::Error,
    },
}

impl fmt::Display for WorkshopFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Corrupt(path) => write!(
                f,
                "{} isn't valid JSON, so Blackbird won't overwrite it. Fix or delete it, then try again.",
                path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()
            ),
            Self::Io { source, .. } => f.write_str(crate::text::describe_io(source)),
        }
    }
}

impl std::error::Error for WorkshopFileError {}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> WorkshopFileError + '_ {
    move |source| WorkshopFileError::Io { path: path.to_path_buf(), source }
}

/// The project folder that holds `zone`.
fn project_folder_of(zone: &Path) -> &Path {
    zone.parent().unwrap_or(zone)
}

/// `<project>\workshop.profiles.json`, else the copy an older build left in zone, when either exists.
#[must_use]
pub fn existing_profiles_path(zone: &Path) -> Option<PathBuf> {
    [project_folder_of(zone).join(PROFILES_NAME), zone.join(PROFILES_NAME)].into_iter().find(|p| p.is_file())
}

enum Parsed<T> {
    Missing,
    Unreadable,
    Corrupt,
    Ok(Option<T>),
}

fn parse<T: for<'de> Deserialize<'de>>(path: &Path) -> Parsed<T> {
    if !path.is_file() {
        return Parsed::Missing;
    }
    let Ok(bytes) = fs::read(path) else { return Parsed::Unreadable };
    let text = crate::text::decode(&bytes).text;
    match serde_json::from_str::<Option<T>>(&text) {
        Ok(value) => Parsed::Ok(value),
        Err(_) => Parsed::Corrupt,
    }
}

/// Whether the project has any Workshop metadata: `zone\workshop.json` or a versions file (Project info shows "Not
/// published to the Workshop." without either).
#[must_use]
pub fn has_metadata(zone: &Path) -> bool {
    zone.join(WORKSHOP_JSON_NAME).is_file() || existing_profiles_path(zone).is_some()
}

/// `zone\workshop.json`, or `None` when it's missing, unreadable or not valid JSON. Reading never writes.
#[must_use]
pub fn read_workshop_json(zone: &Path) -> Option<WorkshopItem> {
    match parse(&zone.join(WORKSHOP_JSON_NAME)) {
        Parsed::Ok(item) => item,
        _ => None,
    }
}

/// The versions file, normalised; a single-version view of `fallback` when there's none or it won't parse.
#[must_use]
pub fn read_workshop_profiles(zone: &Path, fallback: Option<&WorkshopItem>) -> WorkshopProfiles {
    if let Some(path) = existing_profiles_path(zone)
        && let Parsed::Ok(Some(mut data)) = parse::<WorkshopProfiles>(&path)
    {
        data.normalize(fallback);
        return data;
    }
    let mut data = WorkshopProfiles::from_workshop_json(fallback);
    data.normalize(fallback);
    data
}

/// `workshop.json` or the versions file when it exists but isn't valid JSON.
#[must_use]
pub fn find_corrupt_file(zone: &Path) -> Option<PathBuf> {
    let json = zone.join(WORKSHOP_JSON_NAME);
    if matches!(parse::<WorkshopItem>(&json), Parsed::Corrupt) {
        return Some(json);
    }
    existing_profiles_path(zone).filter(|p| matches!(parse::<WorkshopProfiles>(p), Parsed::Corrupt))
}

/// Writes `zone\workshop.json`, refusing when either Workshop file is corrupt.
pub fn write_workshop_json(zone: &Path, data: &WorkshopItem) -> Result<(), WorkshopFileError> {
    if let Some(corrupt) = find_corrupt_file(zone) {
        return Err(WorkshopFileError::Corrupt(corrupt));
    }
    fs::create_dir_all(zone).map_err(io_err(zone))?;
    let mut data = data.clone();
    remap_media_paths(&mut data, zone, &HashMap::new());
    let path = zone.join(WORKSHOP_JSON_NAME);
    write_atomic(&path, &to_dotnet_json(&data)).map_err(io_err(&path))
}

/// Writes the versions file to the project folder. An older build's copy in zone, and its `zone\workshop_media`,
/// move out there, with every media path following.
pub fn write_workshop_profiles(zone: &Path, data: &WorkshopProfiles) -> Result<(), WorkshopFileError> {
    if let Some(corrupt) = find_corrupt_file(zone) {
        return Err(WorkshopFileError::Corrupt(corrupt));
    }
    let mut data = data.clone();
    data.normalize(None);
    let moved = migrate_legacy_media(zone);
    for profile in &mut data.profiles {
        if let Some(item) = profile.workshop_json.as_mut() {
            remap_media_paths(item, zone, &moved);
        }
    }
    let project = project_folder_of(zone);
    let path = project.join(PROFILES_NAME);
    let had_project_copy = path.is_file();
    fs::create_dir_all(project).map_err(io_err(project))?;
    write_atomic(&path, &to_dotnet_json(&data)).map_err(io_err(&path))?;

    // zone's copy was what this save migrated, unless the project folder already had one: then it's a separate
    // older copy, kept beside it rather than lost.
    let legacy = zone.join(PROFILES_NAME);
    if legacy.is_file() {
        let result = if had_project_copy {
            fs::rename(&legacy, unique_file_path(project, PROFILES_NAME))
        } else {
            fs::remove_file(&legacy)
        };
        result.map_err(io_err(&legacy))?;
    }
    Ok(())
}

/// Writes through a temp file flushed to disk, then swaps it in (C# `JsonSettingsService.WriteAtomic`).
fn write_atomic(path: &Path, contents: &str) -> io::Result<()> {
    use std::io::Write as _;
    let temp = PathBuf::from(format!("{}.{}.tmp", path.display(), uuid::Uuid::new_v4().simple()));
    let result = (|| {
        let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// `file_name` in `folder`, numbered `name (2).ext` when taken.
#[must_use]
pub fn unique_file_path(folder: &Path, file_name: &str) -> PathBuf {
    let extension = crate::text::extension_of(file_name);
    let stem = &file_name[..file_name.len() - extension.len()];
    let mut path = folder.join(file_name);
    let mut n = 2;
    while path.exists() {
        path = folder.join(format!("{stem} ({n}){extension}"));
        n += 1;
    }
    path
}

fn full_path_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// Moves an older build's `zone\workshop_media` into the project folder's, never overwriting. Returns old path →
/// new path (keys lower-cased) for every file moved. A file that won't move stays for the next save.
fn migrate_legacy_media(zone: &Path) -> HashMap<String, PathBuf> {
    let mut moved = HashMap::new();
    let legacy = zone.join(MEDIA_FOLDER_NAME);
    if !legacy.is_dir() {
        return moved;
    }
    let target = project_folder_of(zone).join(MEDIA_FOLDER_NAME);
    let (files, mut folders) = crate::walk::entries_recursive(&legacy).unwrap_or_default();
    for file in files {
        let relative = file.strip_prefix(&legacy).unwrap_or(&file);
        let destination = target.join(relative);
        let Some(parent) = destination.parent() else { continue };
        if fs::create_dir_all(parent).is_err() {
            continue;
        }
        let name = destination.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let destination = unique_file_path(parent, &name);
        if fs::rename(&file, &destination).is_ok() {
            let full = std::path::absolute(&file).unwrap_or(file);
            moved.insert(full_path_key(&full), destination);
        }
    }
    folders.sort_by_key(|f| std::cmp::Reverse(f.as_os_str().len()));
    folders.push(legacy);
    for folder in folders {
        if fs::read_dir(&folder).is_ok_and(|mut e| e.next().is_none()) {
            let _ = fs::remove_dir(&folder);
        }
    }
    moved
}

/// Points a thumbnail or gallery path that was in `zone\workshop_media` at its moved copy.
fn remap_media_path(path: &str, zone: &Path, moved: &HashMap<String, PathBuf>) -> String {
    if path.trim().is_empty() {
        return path.to_owned();
    }
    let Ok(full) = std::path::absolute(path.trim()) else { return path.to_owned() };
    if let Some(to) = moved.get(&full_path_key(&full)) {
        return to.to_string_lossy().into_owned();
    }
    let Ok(legacy) = std::path::absolute(zone.join(MEDIA_FOLDER_NAME)) else { return path.to_owned() };
    let legacy = format!("{}\\", legacy.display());
    let full_text = full.to_string_lossy();
    let is_under = full_text.len() > legacy.len()
        && full_text.is_char_boundary(legacy.len())
        && full_text[..legacy.len()].eq_ignore_ascii_case(&legacy);
    if !is_under || full.is_file() {
        return path.to_owned();
    }
    let candidate = project_folder_of(zone).join(MEDIA_FOLDER_NAME).join(&full_text[legacy.len()..]);
    if candidate.is_file() { candidate.to_string_lossy().into_owned() } else { path.to_owned() }
}

fn remap_media_paths(data: &mut WorkshopItem, zone: &Path, moved: &HashMap<String, PathBuf>) {
    let thumbnail = remap_media_path(&data.thumbnail, zone, moved);
    let gallery: Vec<String> = data.preview_images.iter().map(|p| remap_media_path(p, zone, moved)).collect();
    if thumbnail != data.thumbnail || gallery != data.preview_images {
        data.thumbnail = thumbnail;
        data.preview_images = clean_paths(gallery);
    }
}

/// Published = any version, or `workshop.json`, with a non-zero publisher ID (BB-PROJ-04).
#[must_use]
pub fn is_published(project_folder: &Path) -> bool {
    let zone = project_folder.join("zone");
    let data = read_workshop_json(&zone);
    let profiles = read_workshop_profiles(&zone, data.as_ref());
    profiles.profiles.iter().any(|p| p.workshop_json.as_ref().and_then(WorkshopItem::published_file_id).is_some())
        || data.as_ref().and_then(WorkshopItem::published_file_id).is_some()
}

#[cfg(test)]
#[path = "workshop_tests.rs"]
mod tests;
