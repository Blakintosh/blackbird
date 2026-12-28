//! Which Workshop item a project's page is (BB-PROJ-04).
//!
//! Pure over the two files' contents, plus thin readers. A corrupt `workshop.json` reads as absent, as in C#.

use std::path::Path;

use crate::files::{self, WORKSHOP_JSON_NAME};
use crate::model::{Profiles, WorkshopItem};

fn parse_both(workshop_json: Option<&str>, profiles: Option<&str>) -> (Option<WorkshopItem>, Profiles) {
    let item = workshop_json.and_then(files::parse_workshop_json);
    let profiles = files::parse_profiles(profiles, item.as_ref());
    (item, profiles)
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

/// The text of `zone\workshop.json` and the versions file for a project folder.
fn read_project_files(project_folder: &Path) -> (Option<String>, Option<String>) {
    let zone = project_folder.join("zone");
    let read =
        |p: &Path| std::fs::read(p).ok().map(|b| String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').to_owned());
    let profiles = files::existing_profiles_path(&zone).and_then(|p| read(&p));
    (read(&zone.join(WORKSHOP_JSON_NAME)), profiles)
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

    const PROFILES_UNPUBLISHED: &str = r#"{"activeProfileId":"stable","profiles":[{"id":"stable","name":"Stable","workshopJson":{"PublisherID":""}}]}"#;
    const PROFILES_CANARY_PUBLISHED: &str = r#"{"activeProfileId":"stable","profiles":[
        {"id":"stable","name":"Stable","workshopJson":{"PublisherID":"0"}},
        {"id":"canary","name":"Canary","workshopJson":{"PublisherID":"555"}}]}"#;

    #[test]
    fn bb_proj_04_page_item_prefers_active_then_workshop_json_then_any() {
        assert_eq!(workshop_file_id(Some(r#"{"PublisherID":"9"}"#), Some(PROFILES_CANARY_PUBLISHED)), Some(9));
        assert_eq!(workshop_file_id(None, Some(PROFILES_CANARY_PUBLISHED)), Some(555));
        assert_eq!(workshop_file_id(None, Some(PROFILES_UNPUBLISHED)), None);
        assert_eq!(page_url(5), "https://steamcommunity.com/sharedfiles/filedetails/?id=5");
    }
}
