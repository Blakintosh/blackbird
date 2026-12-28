//! The project half of the preflight: what it needs from settings, read on the UI thread, and the walk over the
//! project's files, which is not. Publish makes it on opening, when other work with the files ends, and once more
//! under the lease before anything is sent.

use std::path::{Path, PathBuf};

use bb_settings::{BuildStatus, ProjectSettings};
use bb_workshop::files::{self, DraftFiles, WorkshopFileError};
use bb_workshop::model::Profiles;
use bb_workshop::preflight::{self, Check, GatherInput, LastPrep};
use bo3::project::Project;
use titanium::prelude::*;

use crate::workbench::Workbench;

#[derive(Clone)]
pub(super) struct ProjectLook {
    pub project: Project,
    game: String,
    tools: String,
    settings: ProjectSettings,
}

fn last_prep(settings: &ProjectSettings) -> LastPrep {
    let at = settings.last_publish_prep_timestamp.as_ref().and_then(|t| bb_workshop::form::local_time_of(t.as_str()));
    match (at, settings.last_build_status.as_ref()) {
        (Some(at), Some(BuildStatus::PublishPrepWithErrors)) => LastPrep::WithErrors(at),
        (Some(at), _) => LastPrep::Clean(at),
        (None, _) => LastPrep::None,
    }
}

impl ProjectLook {
    pub fn new(bench: &Workbench, project: Project, cx: &App) -> Self {
        let settings = bench.settings.read(cx).snapshot.project_or_default(project.key().as_str());
        let (game, tools) = bench.install(cx).map(|i| (i.game, i.tools)).unwrap_or_default();
        Self { project, game, tools, settings }
    }

    /// The project's rows. `steam` is whether it's up, and its own words about it. Blocks on the disk.
    pub fn checks(&self, (steam_initialized, steam_detail): (bool, String)) -> Vec<Check> {
        let Self { project, game, tools, settings } = self;
        let language = settings.environment_build_languages.get("Ship").map(String::as_str);
        preflight::build(&preflight::gather(&GatherInput {
            project,
            game_path: Path::new(game),
            builds_zone: &|zone| settings.builds_zone(zone),
            setup_healthy: bo3::validate::validate_setup(game, tools, &bo3::probe::FsProbe::new()).is_healthy(),
            steam_initialized,
            steam_detail,
            last_publish_prep: last_prep(settings),
            ship_language: preflight::ship_build_language(language),
            xpak_count: bb_fsops::xpak_files(&project.path).map_or(0, |found| found.len()),
        }))
    }

    /// The Workshop versions, and where the kept media is.
    pub fn versions(&self) -> Result<(DraftFiles, Profiles, Option<PathBuf>), WorkshopFileError> {
        let zone = self.project.path.join("zone");
        let (draft, profiles) = DraftFiles::open(&zone)?;
        Ok((draft, profiles, files::existing_media_folder(&zone)))
    }
}

/// `fresh` project rows with the rows the form and Steam own kept from `shown`.
pub(super) fn merge(fresh: Vec<Check>, shown: &[Check]) -> Vec<Check> {
    let kept = shown.iter().filter(|c| c.section.is_some_and(|s| s != preflight::Section::PublishPrep)).cloned();
    fresh.into_iter().chain(kept).collect()
}
