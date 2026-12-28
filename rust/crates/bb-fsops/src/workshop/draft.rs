//! An open Workshop draft's two files. It remembers what they held when it last read or wrote them, and won't write
//! over anybody else's change.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use super::{
    MovedMedia, PROFILES_NAME, Profiles, WorkshopFileError, WorkshopItem, copy_legacy_media, existing_media_folder,
    io_err, legacy_profiles_path, profiles_path, project_folder_of, read_item, read_versions, remove_legacy_media,
    unique_file_path, versions_of, write_workshop_json,
};
use crate::json::to_dotnet_json;

/// The text of `workshop.json` and of the versions file. `None` is a missing file.
#[derive(Debug, Default, PartialEq, Eq)]
struct Texts {
    item: Option<String>,
    versions: Option<String>,
}

/// What a save did besides writing the two files.
#[derive(Debug, Default)]
pub struct Saved {
    /// The project's media folder, if one exists.
    pub media_folder: Option<PathBuf>,
    /// The images it moved out of `zone`, for what the draft shows by now to follow.
    pub moved: MovedMedia,
}

/// `workshop.json` and the versions file, as one draft last saw them. Clones are the same draft.
#[derive(Debug, Clone)]
pub struct DraftFiles {
    zone: PathBuf,
    /// Held for a whole read or save, so one follows another.
    seen: Arc<Mutex<Texts>>,
}

impl DraftFiles {
    /// Reads the versions to edit. A file that can't be read or parsed is an error.
    pub fn open(zone: &Path) -> Result<(Self, Profiles), WorkshopFileError> {
        let draft = Self { zone: zone.to_owned(), seen: Arc::default() };
        let profiles = draft.look()?;
        Ok((draft, profiles))
    }

    /// The user chose this draft over what somebody else saved: the next save replaces what's on disk now.
    pub fn allow_replacing(&self) {
        // Files that can't be read are the next save's to report.
        let _ = self.look();
    }

    fn look(&self) -> Result<Profiles, WorkshopFileError> {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let (item, versions) = (read_item(&self.zone)?, read_versions(&self.zone)?);
        *seen =
            Texts { item: item.as_ref().map(|f| f.text.clone()), versions: versions.as_ref().map(|f| f.text.clone()) };
        Ok(versions_of(item, versions))
    }

    /// The folder Steam uploads.
    #[must_use]
    pub fn zone(&self) -> &Path {
        &self.zone
    }

    /// Saves the draft: the versions file then `workshop.json` (`active`), in that order. The first save also moves
    /// the versions file and media an older build left in `zone`; both inputs' paths follow it (C#
    /// `SaveWorkshopFilesAsync`). Nothing is touched while either file is corrupt, unreadable or
    /// [changed by somebody else](WorkshopFileError::ChangedOutside). A save that fails leaves the images where they
    /// were, so the paths it was given still hold.
    pub fn save(&self, profiles: &mut Profiles, active: &mut WorkshopItem) -> Result<Saved, WorkshopFileError> {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let zone = &self.zone;
        let now = Texts { item: read_item(zone)?.map(|f| f.text), versions: read_versions(zone)?.map(|f| f.text) };
        if now != *seen {
            return Err(WorkshopFileError::ChangedOutside);
        }
        let moved = copy_legacy_media(zone);
        profiles.normalize(None);
        for profile in &mut profiles.profiles {
            moved.follow_item(profile.item_mut());
        }
        moved.follow_item(active);

        self.write_versions(profiles, &mut seen)?;
        seen.item = Some(write_workshop_json(zone, active)?);
        remove_legacy_media(zone, &moved);
        Ok(Saved { media_folder: existing_media_folder(zone), moved })
    }

    fn write_versions(&self, profiles: &Profiles, seen: &mut Texts) -> Result<(), WorkshopFileError> {
        let path = profiles_path(&self.zone);
        let had_project_copy = path.is_file();
        let project = project_folder_of(&self.zone);
        fs::create_dir_all(&project).map_err(io_err(&project))?;
        let text = to_dotnet_json(profiles);
        crate::atomic::write(&path, &text).map_err(io_err(&path))?;
        seen.versions = Some(text);

        // zone's copy was what this save migrated, unless the project folder already had one: then zone's is a
        // separate older copy, kept beside it rather than lost.
        let legacy = legacy_profiles_path(&self.zone);
        if legacy.is_file() {
            if had_project_copy {
                let to = unique_file_path(&project, PROFILES_NAME);
                fs::rename(&legacy, &to).map_err(io_err(&legacy))?;
            } else {
                fs::remove_file(&legacy).map_err(io_err(&legacy))?;
            }
        }
        Ok(())
    }
}
