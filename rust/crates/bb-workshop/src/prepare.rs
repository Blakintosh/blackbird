//! The last step before Steam gets the files: the draft saved, Blackbird's files out of `zone`, and the item as it goes
//! up. Both move images an older build kept in `zone`, so what's uploaded is what comes out of here, never the form.

use std::path::PathBuf;

use crate::files::{self, DraftFiles, MovedMedia};
use crate::flow::PrepareFailure;
use crate::model::{Profile, Profiles, WorkshopItem};
use crate::preflight::{self, FsProbe, Severity};

/// One upload as it was confirmed: whatever the form shows by the time Steam is ready, this is what goes up, and the
/// version it came from is the one its results belong to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upload {
    /// The Workshop version.
    pub profile_id: String,
    /// Its Workshop item, visibility and fields.
    pub item: WorkshopItem,
}

impl Upload {
    /// Steam's item for this upload, kept by its version from now on: a failed upload's retry updates it.
    pub fn assign(&mut self, file_id: u64, profiles: &mut Profiles) {
        self.item.publisher_id = file_id.to_string();
        if let Some(profile) = self.version(profiles) {
            *profile.item_mut() = self.item.clone();
        }
    }

    /// The changelog went up with this upload: its version's next one starts empty.
    pub fn published(&self, profiles: &mut Profiles) {
        if let Some(profile) = self.version(profiles) {
            profile.item_mut().changelog.clear();
        }
    }

    fn version<'a>(&self, profiles: &'a mut Profiles) -> Option<&'a mut Profile> {
        profiles.profiles.iter_mut().find(|p| p.id.eq_ignore_ascii_case(&self.profile_id))
    }
}

/// What [`prepare_upload`] left.
#[derive(Debug)]
pub struct Prepared {
    /// What to upload: every image it names is on disk where it says.
    pub item: WorkshopItem,
    /// The media that moved, for the form to follow.
    pub moved: MovedMedia,
    /// The project's media folder, if one exists.
    pub media_folder: Option<PathBuf>,
}

/// Saves the draft, clears `zone` of Blackbird's files, and looks at the images once more where they ended up. `item`
/// is what goes up. Blocks on the disk.
pub fn prepare_upload(
    draft: &DraftFiles,
    mut profiles: Profiles,
    mut item: WorkshopItem,
) -> Result<Prepared, PrepareFailure> {
    let zone = draft.zone();
    let saved = draft.save(&mut profiles, &mut item).map_err(|e| PrepareFailure::from(&e))?;
    let mut moved = saved.moved;
    let cleared = files::prepare_zone_for_upload(zone).map_err(|e| PrepareFailure::from(&e))?;
    files::remap_media_paths(&mut item, zone, &cleared);
    moved.0.extend(cleared.0);

    let rows = [
        preflight::thumbnail_check(&item.thumbnail, &FsProbe),
        preflight::gallery_check(&item.preview_images, &FsProbe),
    ];
    if let Some(row) = rows.into_iter().flatten().find(|row| row.severity == Severity::Blocker) {
        return Err(PrepareFailure {
            detail: row.detail.clone(),
            message: row.detail,
            retryable: false,
            changed_outside: false,
        });
    }
    Ok(Prepared { item, moved, media_folder: files::existing_media_folder(zone) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn bb_ws_05_a_first_publish_uploads_images_from_where_they_moved_to() {
        let dir = tempfile::tempdir().unwrap();
        let zone = dir.path().join("demo").join("zone");
        let (old, new) = (files::legacy_media_folder(&zone), files::media_folder(&zone));
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        fs::write(old.join("thumb.png"), "the item's").unwrap();
        fs::write(old.join("a.png"), "gallery").unwrap();
        // Another image has the name already, so the thumbnail gets a number.
        fs::write(new.join("thumb.png"), "another").unwrap();
        let path = |name: &str| old.join(name).to_string_lossy().into_owned();
        let item = WorkshopItem {
            thumbnail: path("thumb.png"),
            preview_images: vec![path("a.png")],
            ..WorkshopItem::default()
        };
        let profiles = Profiles::from_workshop_json(Some(&item));

        let (draft, _) = DraftFiles::open(&zone).unwrap();
        let prepared = prepare_upload(&draft, profiles.clone(), item.clone()).unwrap();
        assert_eq!(fs::read_to_string(&prepared.item.thumbnail).unwrap(), "the item's");
        assert_eq!(fs::read_to_string(&prepared.item.preview_images[0]).unwrap(), "gallery");
        assert!(!old.exists());

        // An image that has gone since the checks stops the upload.
        fs::remove_file(&prepared.item.preview_images[0]).unwrap();
        let gone = prepare_upload(&draft, profiles, prepared.item).unwrap_err();
        assert_eq!((gone.message.as_str(), gone.retryable), ("a.png isn't there any more.", false));
    }

    #[test]
    fn bb_ws_05_an_upload_belongs_to_the_version_it_was_confirmed_for() {
        let version = |id: &str, item: &str| Profile {
            id: id.into(),
            name: id.into(),
            workshop_json: Some(WorkshopItem {
                publisher_id: item.into(),
                title: format!("{id} title"),
                changelog: format!("{id} changes"),
                ..WorkshopItem::default()
            }),
        };
        // Canary is the version showing by the time Steam answers.
        let mut profiles = Profiles {
            active_profile_id: "canary".into(),
            profiles: vec![version("stable", ""), version("canary", "2000")],
        };
        let canary = profiles.profiles[1].clone();
        let mut upload = Upload { profile_id: "stable".into(), item: profiles.profiles[0].item() };

        upload.assign(1000, &mut profiles);
        assert_eq!((upload.item.publisher_id.as_str(), upload.item.title.as_str()), ("1000", "stable title"));
        assert_eq!(profiles.profiles[0].item(), upload.item);
        upload.published(&mut profiles);
        assert_eq!(profiles.profiles[0].item().changelog, "");
        assert_eq!(profiles.profiles[1], canary);
    }
}
