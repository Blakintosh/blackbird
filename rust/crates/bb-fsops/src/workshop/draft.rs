//! An open Workshop draft's two files. It remembers what they held when it last read or wrote them, and won't write
//! over anybody else's change.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use super::{
    MovedMedia, Profiles, Texts, WorkshopFileError, WorkshopItem, existing_media_folder, migrate_legacy_media,
    put_profiles, put_workshop_json, read_files, remap_media_paths,
};

/// What a draft save did: media moved out of `zone`, and the media folder that now exists.
#[derive(Debug, Default)]
pub struct SaveOutcome {
    /// Old path → new path for every media file moved.
    pub moved: MovedMedia,
    /// The project's media folder, if one exists.
    pub media_folder: Option<PathBuf>,
}

/// `workshop.json` and the versions file, as one draft last saw them. Clones are the same draft.
#[derive(Debug, Clone)]
pub struct DraftFiles {
    zone: PathBuf,
    /// Held for a whole read or save, so one follows another.
    seen: Arc<Mutex<Texts>>,
}

impl DraftFiles {
    /// Reads the versions to edit, as [`super::load_profiles`] does.
    pub fn open(zone: &Path) -> Result<(Self, Profiles), WorkshopFileError> {
        let mut found = read_files(zone)?;
        let seen = Arc::new(Mutex::new(std::mem::take(&mut found.texts)));
        Ok((Self { zone: zone.to_owned(), seen }, found.into_profiles()))
    }

    /// The folder Steam uploads.
    #[must_use]
    pub fn zone(&self) -> &Path {
        &self.zone
    }

    /// Saves the draft: the versions file then `workshop.json` (`active`), in that order. The first save also moves
    /// media an older build left in `zone`; both inputs' paths follow it (C# `SaveWorkshopFilesAsync`). Nothing is
    /// touched while either file is corrupt, unreadable or [changed by somebody else](WorkshopFileError::ChangedOutside).
    pub fn save(&self, profiles: &mut Profiles, active: &mut WorkshopItem) -> Result<SaveOutcome, WorkshopFileError> {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let zone = &self.zone;
        if read_files(zone)?.texts != *seen {
            return Err(WorkshopFileError::ChangedOutside);
        }
        let mut moved = migrate_legacy_media(zone);
        for profile in &mut profiles.profiles {
            remap_media_paths(profile.item_mut(), zone, &moved);
        }
        remap_media_paths(active, zone, &moved);
        moved.0.append(&mut put_profiles(zone, profiles, &mut seen)?.0);
        put_workshop_json(zone, active, &mut seen)?;
        Ok(SaveOutcome { moved, media_folder: existing_media_folder(zone) })
    }

    /// Lets the next save replace what's on disk now: the user has chosen the draft over it. Files that can't be read
    /// are left for that save to report.
    pub fn allow_replacing(&self) {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        if let Ok(found) = read_files(&self.zone) {
            *seen = found.texts;
        }
    }
}
