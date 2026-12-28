//! An open Workshop draft's two files. It remembers what they held when it last read or wrote them, and won't write
//! over anybody else's change.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use super::{
    MovedMedia, PROFILES_NAME, Profiles, WorkshopFileError, WorkshopItem, existing_media_folder, io_err,
    legacy_profiles_path, migrate_legacy_media, profiles_path, project_folder_of, read_item, read_versions,
    remap_media_paths, unique_file_path, versions_of, write_workshop_json,
};
use crate::json::to_dotnet_json;

/// The text of `workshop.json` and of the versions file. `None` is a missing file.
#[derive(Debug, Default, PartialEq, Eq)]
struct Texts {
    item: Option<String>,
    versions: Option<String>,
}

/// `workshop.json` and the versions file, as one draft last saw them, and the media its saves have moved. Clones are the
/// same draft.
#[derive(Debug, Clone)]
pub struct DraftFiles {
    zone: PathBuf,
    /// Held for a whole read or save, so one follows another.
    seen: Arc<Mutex<Texts>>,
    /// Kept whether or not the save that moved it worked: the paths a retry brings are the old ones.
    moved: Arc<Mutex<MovedMedia>>,
}

impl DraftFiles {
    /// Reads the versions to edit. A file that can't be read or parsed is an error.
    pub fn open(zone: &Path) -> Result<(Self, Profiles), WorkshopFileError> {
        Self { zone: zone.to_owned(), seen: Arc::default(), moved: Arc::default() }.reopen()
    }

    /// Reads the versions again, for what's on disk to replace the draft. Until the caller takes the new one up, this
    /// one still won't save over a change it hasn't seen.
    pub fn reopen(&self) -> Result<(Self, Profiles), WorkshopFileError> {
        let draft = Self { zone: self.zone.clone(), seen: Arc::default(), moved: self.moved.clone() };
        let mut profiles = draft.look()?;
        draft.follow_media(&mut profiles);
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

    /// Every media file this draft's saves have moved, failed ones included.
    #[must_use]
    pub fn moved(&self) -> MovedMedia {
        self.moved.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn follow_media(&self, profiles: &mut Profiles) {
        let moved = self.moved();
        for profile in &mut profiles.profiles {
            remap_media_paths(profile.item_mut(), &self.zone, &moved);
        }
    }

    /// Saves the draft: the versions file then `workshop.json` (`active`), in that order. The first save also moves
    /// the versions file and media an older build left in `zone`; both inputs' paths follow it (C#
    /// `SaveWorkshopFilesAsync`). Nothing is touched while either file is corrupt, unreadable or
    /// [changed by somebody else](WorkshopFileError::ChangedOutside). Returns the project's media folder, if one exists.
    pub fn save(
        &self,
        profiles: &mut Profiles,
        active: &mut WorkshopItem,
    ) -> Result<Option<PathBuf>, WorkshopFileError> {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let zone = &self.zone;
        let now = Texts { item: read_item(zone)?.map(|f| f.text), versions: read_versions(zone)?.map(|f| f.text) };
        if now != *seen {
            return Err(WorkshopFileError::ChangedOutside);
        }
        let moved = migrate_legacy_media(zone);
        self.moved.lock().unwrap_or_else(PoisonError::into_inner).0.extend(moved.0);
        profiles.normalize(None);
        self.follow_media(profiles);
        remap_media_paths(active, zone, &self.moved());

        self.write_versions(profiles, &mut seen)?;
        seen.item = Some(write_workshop_json(zone, active)?);
        Ok(existing_media_folder(zone))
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
