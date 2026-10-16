//! Whether a project is on the Workshop (BB-PROJ-04), and which item its page is.
//!
//! Pure over the two files' contents, plus thin readers. A corrupt `workshop.json` reads as absent, as in C#.

use std::path::Path;

use crate::files::{self, WORKSHOP_JSON_NAME};
use crate::model::{Profiles, WorkshopItem, parse_file_id};

fn parse_both(workshop_json: Option<&str>, profiles: Option<&str>) -> (Option<WorkshopItem>, Profiles) {
    let item = workshop_json.and_then(files::parse_workshop_json);
    let profiles = files::parse_profiles(profiles, item.as_ref());
    (item, profiles)
}

/// Published = any Workshop version, or `workshop.json`, with a non-zero publisher ID
/// (C# `HasPublishedWorkshopItem`). Takes the files' text; `None` for a missing or unreadable file.
#[must_use]
pub fn is_published(workshop_json: Option<&str>, profiles: Option<&str>) -> bool {
    let (item, profiles) = parse_both(workshop_json, profiles);
    profiles.profiles.iter().any(|p| p.item().published_file_id().is_some())
        || item.is_some_and(|i| i.published_file_id().is_some())
}

/// The item the Workshop page opens: the active version's, else `workshop.json`'s, else any published version's
/// (C# `ReadWorkshopFileId`).
#[must_use]
pub fn workshop_file_id(workshop_json: Option<&str>, profiles: Option<&str>) -> Option<u64> {
    let (item, mut profiles) = parse_both(workshop_json, profiles);
    profiles
        .active()
        .item()
        .published_file_id()
        .or_else(|| item.as_ref().and_then(WorkshopItem::published_file_id))
        .or_else(|| profiles.profiles.iter().find_map(|p| p.item().published_file_id()))
}

/// The item's page on the Steam Community.
#[must_use]
pub fn page_url(file_id: u64) -> String {
    format!("https://steamcommunity.com/sharedfiles/filedetails/?id={file_id}")
}

/// Parses a stored ID, as [`parse_file_id`].
#[must_use]
pub fn file_id_of(text: &str) -> Option<u64> {
    parse_file_id(text)
}

/// The text of `zone\workshop.json` and the versions file for a project folder.
fn read_project_files(project_folder: &Path) -> (Option<String>, Option<String>) {
    let zone = project_folder.join("zone");
    let read =
        |p: &Path| std::fs::read(p).ok().map(|b| String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').to_owned());
    let profiles = files::existing_profiles_path(&zone).and_then(|p| read(&p));
    (read(&zone.join(WORKSHOP_JSON_NAME)), profiles)
}

/// [`is_published`] for a project folder on disk.
#[must_use]
pub fn project_is_published(project_folder: &Path) -> bool {
    let (json, profiles) = read_project_files(project_folder);
    is_published(json.as_deref(), profiles.as_deref())
}

/// [`workshop_file_id`] for a project folder on disk.
#[must_use]
pub fn project_workshop_file_id(project_folder: &Path) -> Option<u64> {
    let (json, profiles) = read_project_files(project_folder);
    workshop_file_id(json.as_deref(), profiles.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::PROFILES_NAME;

    const PROFILES_UNPUBLISHED: &str = r#"{"activeProfileId":"stable","profiles":[{"id":"stable","name":"Stable","workshopJson":{"PublisherID":""}}]}"#;
    const PROFILES_CANARY_PUBLISHED: &str = r#"{"activeProfileId":"stable","profiles":[
        {"id":"stable","name":"Stable","workshopJson":{"PublisherID":"0"}},
        {"id":"canary","name":"Canary","workshopJson":{"PublisherID":"555"}}]}"#;

    #[test]
    fn bb_proj_04_published_by_any_profile_or_workshop_json() {
        assert!(!is_published(None, None));
        assert!(!is_published(Some(r#"{"PublisherID":"0"}"#), None));
        assert!(!is_published(Some(r#"{"PublisherID":"abc"}"#), None));
        assert!(is_published(Some(r#"{"PublisherID":"123"}"#), None), "no versions file: workshop.json decides");
        assert!(is_published(Some(r#"{"PublisherID":123}"#), None), "a numeric ID counts");
        assert!(is_published(None, Some(PROFILES_CANARY_PUBLISHED)), "any version counts");
        assert!(is_published(Some(r#"{"PublisherID":"9"}"#), Some(PROFILES_UNPUBLISHED)), "workshop.json counts too");
        assert!(!is_published(Some("{ corrupt"), Some(PROFILES_UNPUBLISHED)));
    }

    #[test]
    fn bb_proj_04_page_item_prefers_active_then_workshop_json_then_any() {
        assert_eq!(workshop_file_id(Some(r#"{"PublisherID":"9"}"#), Some(PROFILES_CANARY_PUBLISHED)), Some(9));
        assert_eq!(workshop_file_id(None, Some(PROFILES_CANARY_PUBLISHED)), Some(555));
        assert_eq!(workshop_file_id(None, Some(PROFILES_UNPUBLISHED)), None);
        assert_eq!(page_url(5), "https://steamcommunity.com/sharedfiles/filedetails/?id=5");
    }

    #[test]
    fn bb_proj_04_reads_project_folder() {
        let dir = tempfile::tempdir().unwrap();
        let zone = dir.path().join("zone");
        std::fs::create_dir_all(&zone).unwrap();
        assert!(!project_is_published(dir.path()));
        std::fs::write(dir.path().join(PROFILES_NAME), PROFILES_CANARY_PUBLISHED).unwrap();
        assert!(project_is_published(dir.path()));
        assert_eq!(project_workshop_file_id(dir.path()), Some(555));
    }
}
