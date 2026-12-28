//! The last step before Steam gets the files: the draft saved, Blackbird's files out of `zone`, and the item as it goes
//! up. Both move images an older build kept in `zone`, so what's uploaded is what comes out of here, never the form.

use std::path::{Path, PathBuf};

use crate::files::{self, MovedMedia};
use crate::flow::PrepareFailure;
use crate::model::{Profiles, WorkshopItem};
use crate::preflight::{self, FsProbe, Severity};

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
/// is the active version. Blocks on the disk.
pub fn prepare_upload(zone: &Path, mut profiles: Profiles, mut item: WorkshopItem) -> Result<Prepared, PrepareFailure> {
    let saved = files::save_workshop_files(zone, &mut profiles, &mut item).map_err(|e| PrepareFailure::from(&e))?;
    let mut moved = saved.moved;
    let cleared = files::prepare_zone_for_upload(zone).map_err(|e| PrepareFailure::from(&e))?;
    files::remap_media_paths(&mut item, zone, &cleared);
    moved.0.extend(cleared.0);

    let rows = [
        preflight::thumbnail_check(&item.thumbnail, &FsProbe),
        preflight::gallery_check(&item.preview_images, &FsProbe),
    ];
    if let Some(row) = rows.into_iter().flatten().find(|row| row.severity == Severity::Blocker) {
        return Err(PrepareFailure { detail: row.detail.clone(), message: row.detail, retryable: false });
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

        let prepared = prepare_upload(&zone, profiles.clone(), item.clone()).unwrap();
        assert_eq!(fs::read_to_string(&prepared.item.thumbnail).unwrap(), "the item's");
        assert_eq!(fs::read_to_string(&prepared.item.preview_images[0]).unwrap(), "gallery");
        assert!(!old.exists());

        // An image that has gone since the checks stops the upload.
        fs::remove_file(&prepared.item.preview_images[0]).unwrap();
        let gone = prepare_upload(&zone, profiles, prepared.item).unwrap_err();
        assert_eq!((gone.message.as_str(), gone.retryable), ("a.png isn't there any more.", false));
    }
}
