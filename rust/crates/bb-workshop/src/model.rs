//! Treyarch's `workshop.json` and Blackbird's Workshop versions (C# `Models/Workshop*.cs`).

use serde::de::{self, Deserializer, Visitor};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Who can see a Workshop item. Stored in `workshop.json` by its C# name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Visibility {
    /// Only the owner.
    #[default]
    Private,
    /// The owner's Steam friends.
    FriendsOnly,
    /// Anyone with the link.
    Unlisted,
    /// Everyone.
    Public,
}

impl Visibility {
    /// The name `workshop.json` stores.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Private => "Private",
            Self::FriendsOnly => "FriendsOnly",
            Self::Unlisted => "Unlisted",
            Self::Public => "Public",
        }
    }

    /// Parses a stored name, ignoring case; anything else is `Private` (C# `GetVisibility`).
    #[must_use]
    pub fn parse(text: &str) -> Self {
        // Enum.TryParse also takes the numeric values.
        match text.trim().to_ascii_lowercase().as_str() {
            "friendsonly" | "1" => Self::FriendsOnly,
            "unlisted" | "2" => Self::Unlisted,
            "public" | "3" => Self::Public,
            _ => Self::Private,
        }
    }
}

/// Treyarch's `workshop.json`, read leniently: a hand-edited file may carry nulls or a numeric `PublisherID`.
/// Field order is the C# declaration order, which is the order the file is written in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkshopItem {
    /// The Workshop item ID as text; empty for an item not created yet.
    #[serde(rename = "PublisherID", deserialize_with = "lenient_id")]
    pub publisher_id: String,
    /// Workshop title.
    #[serde(rename = "Title", deserialize_with = "lenient_string")]
    pub title: String,
    /// BBCode description.
    #[serde(rename = "Description", deserialize_with = "lenient_string")]
    pub description: String,
    /// Thumbnail path.
    #[serde(rename = "Thumbnail", deserialize_with = "lenient_string")]
    pub thumbnail: String,
    /// `map` or `mod`.
    #[serde(rename = "Type", deserialize_with = "lenient_string")]
    pub kind: String,
    /// The project's folder name.
    #[serde(rename = "FolderName", deserialize_with = "lenient_string")]
    pub folder_name: String,
    /// Comma-separated tags.
    #[serde(rename = "Tags", deserialize_with = "lenient_string")]
    pub tags: String,
    /// A [`Visibility`] name.
    #[serde(rename = "Visibility", deserialize_with = "lenient_string")]
    pub visibility: String,
    /// The change note for the next upload.
    #[serde(rename = "Changelog", deserialize_with = "lenient_string")]
    pub changelog: String,
    /// Gallery image paths.
    #[serde(rename = "PreviewImages", deserialize_with = "lenient_paths")]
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
            visibility: Visibility::Private.as_str().to_owned(),
            changelog: String::new(),
            preview_images: Vec::new(),
        }
    }
}

impl WorkshopItem {
    /// The tags, trimmed, without empties.
    #[must_use]
    pub fn tag_list(&self) -> Vec<String> {
        self.tags.split(',').map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned).collect()
    }

    /// Stores tags comma-joined.
    pub fn set_tag_list<S: AsRef<str>>(&mut self, tags: &[S]) {
        self.tags = tags.iter().map(AsRef::as_ref).collect::<Vec<_>>().join(",");
    }

    /// The stored visibility.
    #[must_use]
    pub fn visibility(&self) -> Visibility {
        Visibility::parse(&self.visibility)
    }

    /// Stores a visibility by name.
    pub fn set_visibility(&mut self, visibility: Visibility) {
        visibility.as_str().clone_into(&mut self.visibility);
    }

    /// Gallery paths trimmed, without blanks or case-insensitive duplicates.
    #[must_use]
    pub fn preview_image_list(&self) -> Vec<String> {
        clean_paths(&self.preview_images)
    }

    /// Stores gallery paths, cleaned as [`Self::preview_image_list`] reads them.
    pub fn set_preview_image_list<S: AsRef<str>>(&mut self, paths: &[S]) {
        self.preview_images = clean_paths(paths);
    }

    /// The Workshop item ID when it is a non-zero number (C# `TryGetPublishedFileId`).
    #[must_use]
    pub fn published_file_id(&self) -> Option<u64> {
        parse_file_id(&self.publisher_id)
    }

    /// Stamps the project's identity: `map`/`mod` and its folder name (C# `EnsureWorkshopIdentity`).
    pub fn ensure_identity(&mut self, kind: bo3::ProjectKind, folder_name: &str) {
        kind.as_str().clone_into(&mut self.kind);
        folder_name.clone_into(&mut self.folder_name);
    }
}

/// A Workshop item ID from text: a non-zero `u64`, else `None`.
#[must_use]
pub fn parse_file_id(text: &str) -> Option<u64> {
    text.parse::<u64>().ok().filter(|id| *id != 0)
}

fn clean_paths<S: AsRef<str>>(paths: &[S]) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for path in paths {
        let trimmed = path.as_ref().trim();
        if trimmed.is_empty() {
            continue;
        }
        let key = trimmed.to_lowercase();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        out.push(trimmed.to_owned());
    }
    out
}

/// `workshop.profiles.json`: Blackbird's Workshop versions, each its own `workshop.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profiles {
    /// The version the dialog opens on.
    #[serde(rename = "activeProfileId", default, deserialize_with = "nullable_string")]
    pub active_profile_id: String,
    /// The versions, in order. Null entries in the file are dropped.
    #[serde(rename = "profiles", default, deserialize_with = "nullable_profiles")]
    pub profiles: Vec<Profile>,
}

/// One Workshop version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// Stable ID, also part of the create-item key.
    #[serde(rename = "id", default, deserialize_with = "nullable_string")]
    pub id: String,
    /// Display name ("Stable", "Canary").
    #[serde(rename = "name", default, deserialize_with = "nullable_string")]
    pub name: String,
    /// This version's `workshop.json`. Missing means "use the fallback" when normalised.
    #[serde(rename = "workshopJson", default, serialize_with = "serialize_item")]
    pub workshop_json: Option<WorkshopItem>,
}

fn serialize_item<S: serde::Serializer>(item: &Option<WorkshopItem>, s: S) -> Result<S::Ok, S::Error> {
    match item {
        Some(item) => item.serialize(s),
        None => WorkshopItem::default().serialize(s),
    }
}

/// The ID of the first version.
pub const DEFAULT_PROFILE_ID: &str = "stable";
/// The name of the first version.
pub const DEFAULT_PROFILE_NAME: &str = "Stable";

impl Default for Profiles {
    fn default() -> Self {
        Self::from_workshop_json(None)
    }
}

impl Profiles {
    /// One "Stable" version holding a copy of `workshop.json` (or an empty item).
    #[must_use]
    pub fn from_workshop_json(data: Option<&WorkshopItem>) -> Self {
        Self {
            active_profile_id: DEFAULT_PROFILE_ID.to_owned(),
            profiles: vec![Profile {
                id: DEFAULT_PROFILE_ID.to_owned(),
                name: DEFAULT_PROFILE_NAME.to_owned(),
                workshop_json: Some(data.cloned().unwrap_or_default()),
            }],
        }
    }

    /// Repairs what a hand edit or an older build could leave: no versions, blank or duplicate IDs, blank names,
    /// a missing item, an active ID that matches nothing (C# `Normalize`).
    pub fn normalize(&mut self, fallback: Option<&WorkshopItem>) {
        if self.profiles.is_empty() {
            self.profiles.push(Profile {
                id: DEFAULT_PROFILE_ID.to_owned(),
                name: DEFAULT_PROFILE_NAME.to_owned(),
                workshop_json: Some(fallback.cloned().unwrap_or_default()),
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
            if !insert_ci(&mut used, &id) {
                id = make_profile_id(&profile.name, &mut used);
            }
            profile.id = id;
            if profile.workshop_json.is_none() {
                profile.workshop_json = Some(fallback.cloned().unwrap_or_default());
            }
        }

        let active = self.active_profile_id.trim();
        if active.is_empty() || !self.profiles.iter().any(|p| p.id.eq_ignore_ascii_case(&self.active_profile_id)) {
            self.active_profile_id.clone_from(&self.profiles[0].id);
        }
    }

    /// The active version, after normalising.
    pub fn active(&mut self) -> &mut Profile {
        self.normalize(None);
        let index =
            self.profiles.iter().position(|p| p.id.eq_ignore_ascii_case(&self.active_profile_id)).unwrap_or_default();
        &mut self.profiles[index]
    }

    /// A new ID from a name, unique among the versions.
    #[must_use]
    pub fn unique_profile_id(&self, name: &str) -> String {
        let mut used: Vec<String> = self.profiles.iter().map(|p| p.id.to_lowercase()).collect();
        make_profile_id(name, &mut used)
    }
}

impl Profile {
    /// The version's item; normalised data always has one.
    #[must_use]
    pub fn item(&self) -> WorkshopItem {
        self.workshop_json.clone().unwrap_or_default()
    }

    /// The version's item, created when missing.
    pub fn item_mut(&mut self) -> &mut WorkshopItem {
        self.workshop_json.get_or_insert_with(WorkshopItem::default)
    }
}

/// Adds `id` (case-insensitively); false when already there.
fn insert_ci(used: &mut Vec<String>, id: &str) -> bool {
    let key = id.to_lowercase();
    if used.contains(&key) {
        return false;
    }
    used.push(key);
    true
}

/// Lowercase letters and digits, everything else `-`, runs collapsed, ends trimmed; `profile` when nothing is
/// left; `-2`, `-3`… until unique. The result is added to `used`.
fn make_profile_id(name: &str, used: &mut Vec<String>) -> String {
    let mut cleaned: String =
        name.trim().to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    while cleaned.contains("--") {
        cleaned = cleaned.replace("--", "-");
    }
    let mut cleaned = cleaned.trim_matches('-').to_owned();
    if cleaned.trim().is_empty() {
        cleaned = "profile".to_owned();
    }
    let mut id = cleaned.clone();
    let mut suffix = 2;
    while !insert_ci(used, &id) {
        id = format!("{cleaned}-{suffix}");
        suffix += 1;
    }
    id
}

/// What Steam reports for an item (C# `WorkshopRemoteItemData`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RemoteItem {
    /// Title, description, tags and visibility as a `workshop.json`; `publisher_id` is the item ID.
    pub metadata: WorkshopItem,
    /// The thumbnail's URL; empty when there is none.
    pub thumbnail_url: String,
    /// Gallery entries by Steam index: images, videos and Sketchfab models.
    pub additional_previews: Vec<RemotePreview>,
}

/// One gallery entry on Steam.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RemotePreview {
    /// The index updates and removals address it by.
    pub index: u32,
    /// The image URL, or a video ID.
    pub url: String,
    /// The file name it was uploaded from.
    pub original_file_name: String,
    /// `Image`, `YouTubeVideo`, `Sketchfab`…; empty when Steam wouldn't describe it.
    pub preview_type: String,
}

impl RemotePreview {
    /// Only images are replaced on upload; anything Steam wouldn't describe never counts as one.
    #[must_use]
    pub fn is_image(&self) -> bool {
        self.preview_type.eq_ignore_ascii_case("Image")
            || self.preview_type.eq_ignore_ascii_case("k_EItemPreviewType_Image")
    }
}

// --- Lenient readers, matching System.Text.Json plus Blackbird's converters ---

struct LenientString {
    numbers: bool,
}

impl Visitor<'_> for LenientString {
    type Value = String;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.numbers { "a string or number" } else { "a string" })
    }
    fn visit_str<E: de::Error>(self, v: &str) -> Result<String, E> {
        Ok(v.to_owned())
    }
    fn visit_unit<E: de::Error>(self) -> Result<String, E> {
        Ok(String::new())
    }
    fn visit_none<E: de::Error>(self) -> Result<String, E> {
        Ok(String::new())
    }
    fn visit_u64<E: de::Error>(self, v: u64) -> Result<String, E> {
        self.number(v)
    }
    fn visit_i64<E: de::Error>(self, v: i64) -> Result<String, E> {
        self.number(v)
    }
    fn visit_f64<E: de::Error>(self, v: f64) -> Result<String, E> {
        self.number(v)
    }
}

impl LenientString {
    fn number<E: de::Error, N: fmt::Display>(&self, n: N) -> Result<String, E> {
        if self.numbers { Ok(n.to_string()) } else { Err(E::custom("expected a string")) }
    }
}

/// A string, or null as "" (C# setters coerce null). Anything else is invalid, as in System.Text.Json.
fn lenient_string<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    d.deserialize_any(LenientString { numbers: false })
}

/// `PublisherID`: a string, a number (its digits) or null ("") — C# `LenientStringConverter`.
fn lenient_id<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    d.deserialize_any(LenientString { numbers: true })
}

fn nullable_string<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

/// `PreviewImages`: null is an empty list; null entries are kept as blanks for cleaning.
fn lenient_paths<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let list = Option::<Vec<Option<String>>>::deserialize(d)?.unwrap_or_default();
    Ok(list.into_iter().map(Option::unwrap_or_default).collect())
}

fn nullable_profiles<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Profile>, D::Error> {
    let list = Option::<Vec<Option<Profile>>>::deserialize(d)?.unwrap_or_default();
    Ok(list.into_iter().flatten().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_ws_05_reads_nulls_and_numeric_publisher_id() {
        let item: WorkshopItem = serde_json::from_str(
            r#"{"PublisherID": 123456, "Title": null, "PreviewImages": [null, " a.png ", "A.PNG"]}"#,
        )
        .unwrap();
        assert_eq!(item.publisher_id, "123456");
        assert_eq!(item.title, "");
        assert_eq!(item.visibility, "Private");
        assert_eq!(item.preview_image_list(), vec!["a.png"]);
        assert_eq!(item.published_file_id(), Some(123_456));
    }

    #[test]
    fn bb_ws_05_type_mismatch_is_invalid() {
        assert!(serde_json::from_str::<WorkshopItem>(r#"{"Title": 5}"#).is_err());
        assert!(serde_json::from_str::<WorkshopItem>(r#"{"PublisherID": {}}"#).is_err());
        assert!(serde_json::from_str::<WorkshopItem>("").is_err());
    }

    #[test]
    fn bb_ws_05_normalize_repairs_ids_names_and_active() {
        let mut data: Profiles = serde_json::from_str(
            r#"{"activeProfileId":"gone","profiles":[null,{"id":"","name":"My Beta!!"},{"id":"my-beta","name":""}]}"#,
        )
        .unwrap();
        data.normalize(None);
        let ids: Vec<_> = data.profiles.iter().map(|p| p.id.as_str()).collect();
        let names: Vec<_> = data.profiles.iter().map(|p| p.name.as_str()).collect();
        // As in C#: a blank ID's generated value is already taken when it's checked, so it gets the next one.
        assert_eq!(ids, ["my-beta-2", "version-2"]);
        assert_eq!(names, ["My Beta!!", "Version 2"]);
        assert_eq!(data.active_profile_id, "my-beta-2");
        assert!(data.profiles.iter().all(|p| p.workshop_json.is_some()));
    }

    #[test]
    fn bb_ws_05_unique_profile_ids() {
        let data = Profiles::default();
        assert_eq!(data.unique_profile_id("Stable"), "stable-2");
        assert_eq!(data.unique_profile_id("  --  "), "profile");
    }

    #[test]
    fn visibility_parses_case_insensitively() {
        assert_eq!(Visibility::parse("public"), Visibility::Public);
        assert_eq!(Visibility::parse("nonsense"), Visibility::Private);
    }
}
