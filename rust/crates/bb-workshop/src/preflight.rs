//! The publish preflight (BB-WS-07, C# `PublishPreflightBuilder`): every row's title, text, severity and fix action.
//!
//! [`build`] and the section checks are pure over a [`PreflightSnapshot`] and a [`MediaProbe`]; [`gather`] reads the
//! disk once to fill the snapshot.

use std::path::{Path, PathBuf};

use bb_core::build::modules::{Deployed, UNREADABLE_LOCK};
use bb_fsops::linker_lock;

use crate::files::{self, WORKSHOP_JSON_NAME};
use crate::text::n0;

/// Steam rejects preview images (thumbnail and gallery alike) of 1 MB or more.
pub const PREVIEW_MAX_BYTES: u64 = 1024 * 1024;
/// Steam's title limit, in UTF-8 bytes (`k_cchPublishedDocumentTitleMax` less the terminator).
pub const TITLE_MAX_BYTES: usize = 128;
/// Steam's description limit, in UTF-8 bytes.
pub const DESCRIPTION_MAX_BYTES: usize = 8000;
/// Steam's change-note limit, in UTF-8 bytes.
pub const CHANGELOG_MAX_BYTES: usize = 8000;

/// How a row weighs on publishing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// Nothing to do.
    Ok,
    /// Worth reviewing; doesn't block.
    Info,
    /// Publishing works but probably shouldn't happen like this.
    Warning,
    /// Publishing is disabled until it's fixed.
    Blocker,
}

impl Severity {
    /// The C# status string.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "OK",
            Self::Info => "Info",
            Self::Warning => "Warning",
            Self::Blocker => "Blocker",
        }
    }
}

/// The form section a row belongs to, for its inline indicator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section {
    /// The "Prepare for publish" freshness row.
    PublishPrep,
    /// Thumbnail.
    Thumbnail,
    /// Title.
    Title,
    /// Description.
    Description,
    /// Changelog.
    Changelog,
    /// Gallery images.
    Gallery,
    /// The "Workshop sync" row.
    WorkshopSync,
    /// The saved draft, when somebody else changed it.
    Draft,
}

impl Section {
    /// Whether the form has a field for this, so its row shows there.
    #[must_use]
    pub fn is_field(self) -> bool {
        !matches!(self, Self::PublishPrep | Self::WorkshopSync | Self::Draft)
    }

    /// The C# `RelatedSection` tag.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PublishPrep => "publish-prep",
            Self::Thumbnail => "thumbnail",
            Self::Title => "title",
            Self::Description => "description",
            Self::Changelog => "changelog",
            Self::Gallery => "gallery",
            Self::WorkshopSync => "workshop-sync",
            Self::Draft => "draft",
        }
    }
}

/// What a row's button does. The host dispatches it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ActionKind {
    /// Opens Setup Doctor.
    SetupDoctor,
    /// Starts Steam again.
    RetrySteam,
    /// Opens a file.
    OpenFile(PathBuf),
    /// Builds the project.
    BuildNow,
    /// Opens a folder.
    OpenFolder(PathBuf),
    /// Moves the project's XPaks to the Recycle Bin.
    CleanXpaks,
    /// Runs Prepare for publish.
    ReadyForPublish,
    /// Pull from Workshop.
    PullWorkshop,
    /// Writes the draft over the files somebody else changed.
    KeepDraft,
    /// Replaces the draft with what's on disk.
    LoadDraft,
    /// Removes the named info row.
    DismissInfo(String),
}

impl ActionKind {
    /// The C# action `Kind` string.
    #[must_use]
    pub fn id(&self) -> &'static str {
        match self {
            Self::SetupDoctor => "setup-doctor",
            Self::RetrySteam => "retry-steam",
            Self::OpenFile(_) => "open-file",
            Self::BuildNow => "build-now",
            Self::OpenFolder(_) => "open-folder",
            Self::CleanXpaks => "clean-xpaks",
            Self::ReadyForPublish => "ready-for-publish",
            Self::PullWorkshop => "pull-workshop",
            Self::KeepDraft => "keep-draft",
            Self::LoadDraft => "load-draft",
            Self::DismissInfo(_) => "dismiss-info",
        }
    }
}

/// A button on a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    /// Button text.
    pub label: &'static str,
    /// What it does.
    pub kind: ActionKind,
}

const fn action(label: &'static str, kind: ActionKind) -> Option<Action> {
    Some(Action { label, kind })
}

/// One row in the publish banner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// Severity.
    pub severity: Severity,
    /// The row's title ("Steam", "Thumbnail").
    pub title: &'static str,
    /// The sentence the user reads.
    pub detail: String,
    /// The technical detail (a path, Steam's words), on hover.
    pub tooltip: Option<String>,
    /// The form section it marks.
    pub section: Option<Section>,
    /// The main fix.
    pub primary: Option<Action>,
    /// A second button.
    pub secondary: Option<Action>,
}

impl Check {
    pub(crate) fn new(severity: Severity, title: &'static str, detail: impl Into<String>) -> Self {
        Self { severity, title, detail: detail.into(), tooltip: None, section: None, primary: None, secondary: None }
    }
}

/// A local date and time, already in the user's time zone (the settings store when Prepare for publish finished).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    /// Year.
    pub year: i32,
    /// 1–12.
    pub month: u8,
    /// 1–31.
    pub day: u8,
    /// 0–23.
    pub hour: u8,
    /// 0–59.
    pub minute: u8,
}

/// The project-type rows' inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectFacts {
    /// A map.
    Map {
        /// Folder name.
        name: String,
        /// `zone_source\<name>.zone` exists.
        zone_source_exists: bool,
        /// `<game>\map_source\<first two letters>\<name>.map`.
        map_source: PathBuf,
        /// It exists.
        map_source_exists: bool,
        /// `<project>\sound\zoneconfig\<name>.szc`.
        szc: PathBuf,
        /// It exists.
        szc_exists: bool,
    },
    /// A mod.
    Mod {
        /// The mod's zone files found, each with whether it's selected for the build and still on disk.
        zones: Vec<ModZone>,
    },
}

/// One of a mod's zones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModZone {
    /// Zone name (`core_mod`).
    pub name: String,
    /// Ticked for the build.
    pub selected: bool,
    /// `zone_source\<name>.zone` exists.
    pub file_exists: bool,
}

/// Everything [`build`] reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreflightSnapshot {
    /// Setup Doctor finds nothing missing.
    pub setup_healthy: bool,
    /// Steam started.
    pub steam_initialized: bool,
    /// Why Steam isn't available, in Steam's terms; empty before the first attempt.
    pub steam_detail: String,
    /// A Workshop file that isn't valid JSON (full path).
    pub corrupt_file: Option<PathBuf>,
    /// The project folder.
    pub project_folder: PathBuf,
    /// `<project>\zone`.
    pub zone: PathBuf,
    /// `zone` exists.
    pub zone_exists: bool,
    /// `zone` holds something besides `workshop.json` and Blackbird's files.
    pub zone_has_content: bool,
    /// How Prepare for publish last went.
    pub last_publish_prep: LastPrep,
    /// The language Ship builds ("All" for every language); see [`ship_build_language`].
    pub ship_language: String,
    /// XPaks from earlier builds in the project folder.
    pub xpak_count: usize,
    /// What Dragon left in the zone folder.
    pub deployed: Deployed,
    /// Map or mod rows.
    pub project: ProjectFacts,
}

/// The last Prepare for publish, unless something was built after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LastPrep {
    /// Not run since the last build, so the linked output may be stale, single-language, or carry dev XPaks.
    None,
    /// It linked, and reported errors.
    WithErrors(LocalTime),
    Clean(LocalTime),
}

/// The language Ship builds: an explicit choice, else "All" (C# `GetShipBuildLanguage`). `configured` is the
/// project's stored Ship language, if any; "Default" is the launcher default.
#[must_use]
pub fn ship_build_language(configured: Option<&str>) -> String {
    match configured {
        Some(language) if !language.trim().is_empty() && language != "Default" => language.to_owned(),
        _ => "All".to_owned(),
    }
}

/// The project rows, in the C# order. The section rows (thumbnail, title…) come from the form; see
/// [`section_checks`].
#[must_use]
pub fn build(s: &PreflightSnapshot) -> Vec<Check> {
    let mut checks = Vec::new();
    let open_project = || action("Open project folder", ActionKind::OpenFolder(s.project_folder.clone()));

    if !s.setup_healthy {
        checks.push(Check {
            primary: action("Run Setup Doctor", ActionKind::SetupDoctor),
            ..Check::new(Severity::Blocker, "Setup", "Some of the Mod Tools Blackbird needs are missing.")
        });
    }

    if !s.steam_initialized {
        checks.push(Check {
            tooltip: (!s.steam_detail.trim().is_empty()).then(|| s.steam_detail.clone()),
            primary: action("Try again", ActionKind::RetrySteam),
            ..Check::new(Severity::Blocker, "Steam", "Steam isn't running. Start Steam and sign in to publish.")
        });
    }

    if let Some(corrupt) = &s.corrupt_file {
        checks.push(Check {
            tooltip: Some(corrupt.to_string_lossy().into_owned()),
            primary: action("Open file", ActionKind::OpenFile(corrupt.clone())),
            ..Check::new(
                Severity::Blocker,
                "Workshop files",
                format!(
                    "{} isn't valid JSON, so Blackbird can't tell which Workshop item this is. Fix the file, then open Publish again.",
                    files::file_name(corrupt)
                ),
            )
        });
    }

    if !s.zone_exists {
        checks.push(Check {
            tooltip: Some(s.zone.to_string_lossy().into_owned()),
            primary: action("Build now", ActionKind::BuildNow),
            secondary: open_project(),
            ..Check::new(Severity::Blocker, "Publish folder", "The zone folder is missing. Build the project first.")
        });
    } else if !s.zone_has_content {
        checks.push(Check {
            primary: action("Build now", ActionKind::BuildNow),
            secondary: action("Open folder", ActionKind::OpenFolder(s.zone.clone())),
            ..Check::new(
                Severity::Blocker,
                "Published output",
                "The zone folder has nothing to upload. Build (link) the project first.",
            )
        });
    }

    if s.deployed.unreadable {
        checks.push(Check {
            primary: open_project(),
            ..Check::new(Severity::Blocker, "Development modules", UNREADABLE_LOCK)
        });
    }

    if !s.deployed.dev_only.is_empty() {
        checks.push(Check {
            primary: action("Prepare now", ActionKind::ReadyForPublish),
            secondary: action("Open folder", ActionKind::OpenFolder(s.zone.clone())),
            ..Check::new(
                Severity::Blocker,
                "Development modules",
                format!(
                    "{} would go to everyone who subscribes. Prepare for publish takes {} out.",
                    s.deployed.dev_only.join(", "),
                    if s.deployed.dev_only.len() == 1 { "it" } else { "them" }
                ),
            )
        });
    }

    checks.push(publish_prep_check(s.last_publish_prep));

    if s.ship_language != "All" {
        checks.push(Check::new(
            Severity::Warning,
            "Ship language",
            format!(
                "The Ship launch config builds \u{201C}{}\u{201D} only. Public releases usually build all languages.",
                s.ship_language
            ),
        ));
    }

    match &s.project {
        ProjectFacts::Map { .. } => add_map_checks(&mut checks, &s.project, &s.project_folder),
        ProjectFacts::Mod { zones } => add_mod_checks(&mut checks, zones, &s.project_folder),
    }

    if s.xpak_count > 0 {
        let detail = if s.xpak_count == 1 {
            "1 XPak from an earlier build is in the project folder. Clean it if it's outdated.".to_owned()
        } else {
            format!(
                "{} XPaks from earlier builds are in the project folder. Clean them if they're outdated.",
                n0(s.xpak_count)
            )
        };
        checks.push(Check {
            primary: action("Clean XPaks", ActionKind::CleanXpaks),
            secondary: action("Open folder", ActionKind::OpenFolder(s.project_folder.clone())),
            ..Check::new(Severity::Warning, "XPak cleanup", detail)
        });
    }
    checks
}

fn add_map_checks(checks: &mut Vec<Check>, facts: &ProjectFacts, project_folder: &Path) {
    let ProjectFacts::Map { name, zone_source_exists, map_source, map_source_exists, szc, szc_exists } = facts else {
        return;
    };
    if !zone_source_exists {
        checks.push(Check {
            primary: action("Open folder", ActionKind::OpenFolder(project_folder.to_owned())),
            ..Check::new(Severity::Blocker, "Map zone source", "The map's zone source file is missing.")
        });
    }
    if !map_source_exists {
        checks.push(Check {
            tooltip: Some(map_source.to_string_lossy().into_owned()),
            ..Check::new(Severity::Warning, "Map source", format!("{name}.map isn't in map_source."))
        });
    }
    if !szc_exists {
        checks.push(Check {
            tooltip: Some(szc.to_string_lossy().into_owned()),
            ..Check::new(Severity::Warning, "Sound zone config", format!(r"{name}.szc isn't in sound\zoneconfig."))
        });
    }
}

fn add_mod_checks(checks: &mut Vec<Check>, zones: &[ModZone], project_folder: &Path) {
    if zones.is_empty() {
        checks.push(Check {
            primary: action("Open folder", ActionKind::OpenFolder(project_folder.to_owned())),
            ..Check::new(Severity::Blocker, "Mod zones", "No mod zone source files were found.")
        });
        return;
    }
    let selected: Vec<&ModZone> = zones.iter().filter(|z| z.selected).collect();
    if selected.is_empty() {
        checks.push(Check::new(Severity::Warning, "Selected zones", "No zones are selected for the build."));
    }
    let missing: Vec<String> = selected.iter().filter(|z| !z.file_exists).map(|z| format!("{}.zone", z.name)).collect();
    if !missing.is_empty() {
        checks.push(Check::new(
            Severity::Blocker,
            "Selected zone files",
            format!("Missing from zone_source: {}", missing.join(", ")),
        ));
    }
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// How the last Prepare for publish leaves the output.
#[must_use]
pub fn publish_prep_check(last: LastPrep) -> Check {
    let at = |t: LocalTime| {
        let month = MONTHS[usize::from(t.month.clamp(1, 12) - 1)];
        format!("{} {month} {} at {:02}:{:02}", t.day, t.year, t.hour, t.minute)
    };
    match last {
        LastPrep::Clean(t) => Check {
            section: Some(Section::PublishPrep),
            ..Check::new(Severity::Ok, "Prepare for publish", format!("Last completed {}.", at(t)))
        },
        LastPrep::WithErrors(t) => Check {
            primary: action("Prepare again", ActionKind::ReadyForPublish),
            section: Some(Section::PublishPrep),
            ..Check::new(
                Severity::Warning,
                "Prepare for publish",
                format!("It finished with errors {}. Check the output, fix them, then prepare again.", at(t)),
            )
        },
        LastPrep::None => Check {
            primary: action("Prepare now", ActionKind::ReadyForPublish),
            section: Some(Section::PublishPrep),
            ..Check::new(
                Severity::Warning,
                "Prepare for publish",
                "Prepare for publish hasn't been run since the last build. It cleans generated XPaks and links all languages with the Ship launch config.",
            )
        },
    }
}

/// The row shown while Prepare for publish runs from the dialog.
#[must_use]
pub fn publish_prep_running_check() -> Check {
    Check {
        section: Some(Section::PublishPrep),
        ..Check::new(Severity::Info, "Prepare for publish", "Running now. Publishing unlocks when the build finishes.")
    }
}

#[path = "preflight_sections.rs"]
mod sections;
pub use sections::*;

/// Reads everything [`build`] needs except settings-owned values, which the caller passes in.
#[derive(Clone)]
pub struct GatherInput<'a> {
    /// The project.
    pub project: &'a bo3::Project,
    /// The game folder (for `map_source`).
    pub game_path: &'a Path,
    /// For a mod: whether the build includes a zone.
    pub builds_zone: &'a dyn Fn(&str) -> bool,
    /// Setup Doctor's verdict.
    pub setup_healthy: bool,
    /// Steam's state.
    pub steam_initialized: bool,
    /// Steam's detail.
    pub steam_detail: String,
    /// From settings.
    pub last_publish_prep: LastPrep,
    /// From settings, via [`ship_build_language`].
    pub ship_language: String,
    /// XPaks found in the project folder.
    pub xpak_count: usize,
}

/// Walks the project once to fill a [`PreflightSnapshot`]. Run it off the UI thread.
#[must_use]
pub fn gather(input: &GatherInput<'_>) -> PreflightSnapshot {
    let project = input.project;
    let zone = project.path.join("zone");
    let corrupt_file = files::find_corrupt_file(&zone).map(|p| std::path::absolute(&p).unwrap_or(p));
    let zone_exists = zone.is_dir();
    let zone_has_content = zone_exists && zone_has_content(&zone);
    let facts = match project.kind {
        bo3::ProjectKind::Map => {
            let name = &project.name;
            let prefix: String = name.chars().take(2).collect();
            let map_source = input.game_path.join("map_source").join(prefix).join(format!("{name}.map"));
            let szc = project.path.join("sound").join("zoneconfig").join(format!("{name}.szc"));
            ProjectFacts::Map {
                name: name.clone(),
                zone_source_exists: project.zones.first().is_some_and(|z| z.file.is_file()),
                map_source_exists: map_source.is_file(),
                map_source,
                szc_exists: szc.is_file(),
                szc,
            }
        }
        bo3::ProjectKind::Mod => ProjectFacts::Mod {
            zones: project
                .zones
                .iter()
                .map(|z| ModZone {
                    name: z.name.clone(),
                    selected: (input.builds_zone)(&z.name),
                    file_exists: z.file.is_file(),
                })
                .collect(),
        },
    };
    PreflightSnapshot {
        setup_healthy: input.setup_healthy,
        steam_initialized: input.steam_initialized,
        steam_detail: input.steam_detail.clone(),
        corrupt_file,
        project_folder: project.path.clone(),
        zone,
        zone_exists,
        zone_has_content,
        last_publish_prep: input.last_publish_prep,
        ship_language: input.ship_language.clone(),
        xpak_count: input.xpak_count,
        deployed: linker_lock::deployed(&project.path),
        project: facts,
    }
}

/// Whether `zone` holds anything to upload besides `workshop.json` and Blackbird's own files.
fn zone_has_content(zone: &Path) -> bool {
    fn walk(root: &Path, dir: &Path) -> bool {
        let Ok(entries) = std::fs::read_dir(dir) else { return false };
        entries.flatten().any(|entry| {
            let path = entry.path();
            if path.is_dir() {
                return walk(root, &path);
            }
            let relative = path.strip_prefix(root).map(|r| r.to_string_lossy().into_owned()).unwrap_or_default();
            !relative.eq_ignore_ascii_case(WORKSHOP_JSON_NAME) && !files::is_blackbird_file(&relative)
        })
    }
    walk(zone, zone)
}

#[cfg(test)]
#[path = "preflight_tests.rs"]
mod tests;
