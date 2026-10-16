//! The map a mod runs into (BB-RUNMAP-01..07, from f2f7e07): Treyarch's maps and their titles, which mode a mod
//! plays in, whether a map exists, the run map's face and tooltips, and the searchable picker.
//! Ported from `Models/RunMaps.cs`, `ViewModels/RunMapPickerViewModel.cs` and the run-map half of
//! `MainWindowViewModel` on feat/run-into-map.

use crate::build::text::{contains_ignore_case, eq_ignore_case, join};
use crate::names::BUILT_IN_MAPS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MapMode {
    Zombies,
    Multiplayer,
}

impl MapMode {
    pub fn label(self) -> &'static str {
        match self {
            MapMode::Zombies => "Zombies",
            MapMode::Multiplayer => "Multiplayer",
        }
    }
}

/// The names players know Treyarch's maps by. Only names we're sure of; a map without one shows its code name.
pub const TITLES: [(&str, &str); 28] = [
    ("zm_castle", "Der Eisendrache"),
    ("zm_factory", "The Giant"),
    ("zm_genesis", "Revelations"),
    ("zm_island", "Zetsubou No Shima"),
    ("zm_stalingrad", "Gorod Krovi"),
    ("zm_zod", "Shadows of Evil"),
    ("mp_aerospace", "Spire"),
    ("mp_apartments", "Evac"),
    ("mp_arena", "Rumble"),
    ("mp_biodome", "Aquarium"),
    ("mp_conduit", "Rift"),
    ("mp_crucible", "Gauntlet"),
    ("mp_cryogen", "Cryogen"),
    ("mp_ethiopia", "Hunted"),
    ("mp_havoc", "Havoc"),
    ("mp_infection", "Infection"),
    ("mp_kung_fu", "Knockout"),
    ("mp_metro", "Metro"),
    ("mp_nuketown_x", "Nuk3town"),
    ("mp_redwood", "Redwood"),
    ("mp_rise", "Rise"),
    ("mp_rome", "Empire"),
    ("mp_sector", "Combine"),
    ("mp_skyjacked", "Skyjacked"),
    ("mp_spire", "Breach"),
    ("mp_stronghold", "Stronghold"),
    ("mp_veiled", "Fringe"),
    ("mp_waterpark", "Splash"),
];

/// Treyarch's maps a mod can load. `zm_levelcommon` is a shared zone, not a map.
pub fn built_in() -> impl Iterator<Item = &'static str> {
    BUILT_IN_MAPS.into_iter().filter(|m| !m.eq_ignore_ascii_case("zm_levelcommon"))
}

pub fn is_built_in(name: &str) -> bool {
    built_in().any(|m| eq_ignore_case(m, name))
}

pub fn title_of(code_name: &str) -> Option<&'static str> {
    TITLES.iter().find(|(c, _)| eq_ignore_case(c, code_name)).map(|(_, t)| *t)
}

pub fn mode_of(map: &str) -> Option<MapMode> {
    let prefix = map.get(..3)?;
    if prefix.eq_ignore_ascii_case("zm_") {
        Some(MapMode::Zombies)
    } else if prefix.eq_ignore_ascii_case("mp_") {
        Some(MapMode::Multiplayer)
    } else {
        None
    }
}

/// A name `+devmap` could take as typed: `^(zm|mp)_[a-z0-9_]+$`, ignoring case.
pub fn looks_like_map_name(text: &str) -> bool {
    mode_of(text).is_some() && text.len() > 3 && text[3..].chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// How much of a zone file is read for its script lines: 64 K characters.
pub const ZONE_HEAD_CHARS: usize = 64 * 1024;

/// One `<mod>\zone_source\*.zone`: its name without extension, and the first [`ZONE_HEAD_CHARS`] of its text
/// ("" when unreadable).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZoneHead {
    pub name: String,
    pub head: String,
}

/// The modes a mod plays in (BB-RUNMAP-03): `scripts\zm` and `zm_` zones (or zones that pull in zombies
/// scripts) mean Zombies, the mp equivalents Multiplayer. Neither or both gives both, Zombies first.
pub fn modes_of(has_scripts_zm: bool, has_scripts_mp: bool, zones: &[ZoneHead]) -> Vec<MapMode> {
    let (mut zm, mut mp) = (has_scripts_zm, has_scripts_mp);
    for zone in zones {
        zm |= mode_of(&zone.name) == Some(MapMode::Zombies);
        mp |= mode_of(&zone.name) == Some(MapMode::Multiplayer);
        if zm && mp {
            break;
        }
        zm |= contains_ignore_case(&zone.head, "scripts/zm/") || contains_ignore_case(&zone.head, "scripts\\zm\\");
        mp |= contains_ignore_case(&zone.head, "scripts/mp/") || contains_ignore_case(&zone.head, "scripts\\mp\\");
    }
    match (zm, mp) {
        (true, false) => vec![MapMode::Zombies],
        (false, true) => vec![MapMode::Multiplayer],
        _ => vec![MapMode::Zombies, MapMode::Multiplayer],
    }
}

/// What the run-map rules need from the disk.
pub trait MapFiles {
    fn is_dir(&self, path: &str) -> bool;
    fn is_file(&self, path: &str) -> bool;
}

/// `usermaps\<map>\zone\<map>.ff`: a user map the game can load.
pub fn user_map_fastfile(game_path: &str, map: &str) -> String {
    join(&[game_path, "usermaps", map, "zone", &format!("{map}.ff")])
}

/// Whether the game can find the map (BB-RUNMAP-06): Treyarch's, a `usermaps\<map>` folder, or
/// `<game>\zone\<map>.ff` (DLC and Chronicles maps).
pub fn exists(game_path: &str, map: &str, files: &dyn MapFiles) -> bool {
    is_built_in(map) || files.is_dir(&join(&[game_path, "usermaps", map])) || files.is_file(&join(&[game_path, "zone", &format!("{map}.ff")]))
}

/// After renaming map `old` to `new`, a mod's saved run map that named `old` (ignoring case) names `new`.
pub fn renamed_reference(stored: &str, old: &str, new: &str) -> Option<String> {
    eq_ignore_case(stored, old).then(|| new.to_string())
}

/// A mod's run map (`ProjectSettings.QuickLaunchMap`; "" is the main menu; a map's is always "") and whether it
/// was there when last checked: on switching to the mod, on picking a map, and on each rescan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunMapState {
    pub map: String,
    pub found: bool,
}

impl RunMapState {
    pub fn check(game_path: &str, map: &str, files: &dyn MapFiles) -> Self {
        RunMapState { map: map.to_string(), found: map.is_empty() || exists(game_path, map, files) }
    }

    pub fn is_main_menu(&self) -> bool {
        self.map.is_empty()
    }

    /// Missing maps disable Run and Build & run; Blackbird never falls back to another.
    pub fn is_missing(&self) -> bool {
        !self.is_main_menu() && !self.found
    }

    /// The map half's face: the code name `+devmap` gets, or "Main menu".
    pub fn face(&self) -> &str {
        if self.is_main_menu() { "Main menu" } else { &self.map }
    }

    pub fn accessible_name(&self) -> String {
        format!("Map to run into: {}", self.face())
    }

    pub fn missing_reason(&self) -> String {
        format!("{} wasn't found. Pick another map to run.", self.map)
    }

    pub fn tooltip(&self) -> String {
        if self.is_missing() {
            self.missing_reason()
        } else if self.is_main_menu() {
            "Runs at the main menu. Pick a map to load straight into it.".to_string()
        } else if let Some(title) = title_of(&self.map) {
            format!("Runs in {} ({title}). Pick another map.", self.map)
        } else {
            format!("Runs in {}. Pick another map.", self.map)
        }
    }
}

/// The command palette's "Run in map…" (BB-RUNMAP-07), offered for a mod.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteEntry {
    pub id: &'static str,
    pub title: &'static str,
    pub description: String,
    pub keywords: &'static str,
}

pub fn palette_entry(state: &RunMapState) -> PaletteEntry {
    PaletteEntry {
        id: "run-in-map",
        title: "Run in map…",
        description: format!("Pick the map this mod runs into ({} now)", state.face()),
        keywords: "run map devmap level launch start quick",
    }
}

#[path = "runmap_picker.rs"]
pub mod picker;

#[cfg(test)]
#[path = "runmap_tests.rs"]
mod tests;

