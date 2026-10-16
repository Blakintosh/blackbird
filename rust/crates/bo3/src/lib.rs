//! Black Ops III install knowledge shared by Blackbird and Apex.
//!
//! - [`install`]: finding the game and Mod Tools folders ([`detect_paths`], [`initial_paths`]).
//! - [`steam`]: the Steam registry values, library folders and app manifests.
//! - [`language`]: the language the game runs in.
//! - [`project`]: maps and mods in a game folder, and map templates.
//! - [`validate`]: the Setup Doctor's checks.
//! - [`kv`]: a tolerant reader for Valve KeyValues text.
//!
//! Everything that decides takes a [`Probe`]. [`FsProbe`] is the real filesystem;
//! [`DetectInputs::from_system`] is the only place that reads the environment and the registry.

pub mod install;
pub mod kv;
pub mod language;
pub mod probe;
pub mod project;
pub mod steam;
pub mod validate;

pub use install::{
    DetectInputs, DetectionSource, InitialPaths, SetupDetection, detect_paths, initial_paths, is_game_path,
    is_tools_path,
};
pub use language::{GameLanguage, detect_game_language};
pub use probe::{FsProbe, Probe, normalize_path};
pub use project::{
    MOD_ZONES, Project, ProjectKey, ProjectKind, Zone, scan_map_templates, scan_maps, scan_mods, scan_projects,
};
pub use steam::{SteamLocations, SteamRegistry};
pub use validate::{SetupCheck, SetupCheckKind, SetupValidation, validate_setup};
