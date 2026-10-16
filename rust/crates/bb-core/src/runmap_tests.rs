use super::picker::{Picker, Row, RowKind, UserMap, best_match, commit, initial_selection};
use super::*;
use crate::build::text::Stamp;

struct Disk {
    dirs: Vec<&'static str>,
    files: Vec<&'static str>,
}

impl MapFiles for Disk {
    fn is_dir(&self, path: &str) -> bool {
        self.dirs.iter().any(|d| d.eq_ignore_ascii_case(path))
    }
    fn is_file(&self, path: &str) -> bool {
        self.files.iter().any(|f| f.eq_ignore_ascii_case(path))
    }
}

fn disk() -> Disk {
    Disk { dirs: vec!["C:\\BO3\\usermaps\\zm_cascade"], files: vec!["C:\\BO3\\zone\\zm_chronicles.ff"] }
}

fn user_maps() -> Vec<UserMap> {
    vec![
        UserMap { name: "zm_cascade".into(), display_name: "Cascade".into(), built: Some(Stamp { year: 2026, month: 5, day: 3, hour: 1, minute: 2 }) },
        UserMap { name: "zm_alpha".into(), display_name: "zm_alpha".into(), built: None },
        UserMap { name: "mp_yard".into(), display_name: "mp_yard".into(), built: Some(Stamp { year: 2026, month: 1, day: 9, hour: 0, minute: 0 }) },
    ]
}

fn titles(rows: &[Row]) -> Vec<String> {
    rows.iter().map(|r| if r.kind == RowKind::Header { format!("# {}", r.title) } else { r.title.clone() }).collect()
}

#[test]
fn bb_runmap_02_rows_for_a_zombies_mod() {
    let picker = Picker::load("C:\\BO3", vec![MapMode::Zombies], &user_maps(), "zm_castle");
    let rows = picker.rows("", &disk());
    assert_eq!(
        titles(&rows),
        vec![
            "Main menu", "# Your maps", "Cascade", "zm_alpha", "# Zombies", "Der Eisendrache", "Gorod Krovi", "Revelations",
            "Shadows of Evil", "The Giant", "Zetsubou No Shima",
        ]
    );
    assert_eq!(rows[0].note, "Loads the mod, no map");
    assert_eq!(rows[0].code_name.as_deref(), Some(""));
    let cascade = &rows[2];
    assert_eq!((cascade.code_line.as_str(), cascade.note.as_str(), cascade.note_text().as_str()), ("zm_cascade", "Built 3 May", "· Built 3 May"));
    assert!(!cascade.is_title_code && cascade.selectable);
    let alpha = &rows[3];
    assert!(alpha.is_title_code && !alpha.selectable);
    assert_eq!(alpha.note_text(), "Not built");
    assert_eq!(alpha.disabled_reason.as_deref(), Some("zm_alpha hasn't been built. Build it once to run into it."));
    assert!(rows[5].is_current);
    assert_eq!(initial_selection(&rows, ""), Some(5));
    assert_eq!(picker.footer_text(), "Zombies maps · type to search every mode");
    // zm_levelcommon is a shared zone, not a map.
    assert!(!rows.iter().any(|r| r.code_name.as_deref() == Some("zm_levelcommon")));
}

#[test]
fn bb_runmap_03_modes_from_scripts_and_zones() {
    let zone = |name: &str, head: &str| ZoneHead { name: name.into(), head: head.into() };
    assert_eq!(modes_of(true, false, &[]), vec![MapMode::Zombies]);
    assert_eq!(modes_of(false, true, &[]), vec![MapMode::Multiplayer]);
    assert_eq!(modes_of(false, false, &[]), vec![MapMode::Zombies, MapMode::Multiplayer]);
    assert_eq!(modes_of(true, true, &[]), vec![MapMode::Zombies, MapMode::Multiplayer]);
    assert_eq!(modes_of(false, false, &[zone("mp_guns", "")]), vec![MapMode::Multiplayer]);
    assert_eq!(modes_of(false, false, &[zone("weapons", "scriptparsetree,SCRIPTS\\ZM\\_load.gsc")]), vec![MapMode::Zombies]);
    assert_eq!(modes_of(false, false, &[zone("weapons", "scriptparsetree,scripts/mp/x.gsc")]), vec![MapMode::Multiplayer]);
    let both = Picker::load("C:\\BO3", vec![MapMode::Zombies, MapMode::Multiplayer], &user_maps(), "");
    assert_eq!(both.footer_text(), "Type to search maps");
    let mp = Picker::load("C:\\BO3", vec![MapMode::Multiplayer], &[], "");
    assert_eq!(mp.footer_text(), "Multiplayer maps · type to search every mode");
}

#[test]
fn bb_runmap_04_search() {
    let picker = Picker::load("C:\\BO3", vec![MapMode::Zombies], &user_maps(), "");
    let files = disk();
    // Title or code name; other modes only while searching.
    let rows = picker.rows(" spire", &files);
    assert_eq!(titles(&rows), vec!["# Multiplayer · other mode", "Breach", "Spire"]);
    assert_eq!(rows[1].code_line, "mp_spire");
    assert_eq!(initial_selection(&rows, "spire"), Some(1));
    // The other mode's group includes the user's maps of that mode.
    assert_eq!(titles(&picker.rows("yard", &files)), vec!["# Multiplayer · other mode", "mp_yard"]);
    assert_eq!(titles(&picker.rows("MAIN", &files)), vec!["Main menu"]);
    // A typed name the list doesn't have.
    let rows = picker.rows("zm_Chronicles", &files);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "Use zm_chronicles");
    assert_eq!(rows[0].note, "Found in the game's zone folder");
    assert!(rows[0].selectable);
    let rows = picker.rows("zm_nowhere", &files);
    assert_eq!(rows[0].note, "Not in usermaps or the game's zone folder");
    assert_eq!(rows[0].disabled_reason.as_deref(), Some("The game has no map named zm_nowhere."));
    assert_eq!(best_match(&rows, "zm_nowhere", None), None);
    assert_eq!(commit(rows.first()), None);
    // A listed name isn't offered again.
    assert!(!picker.rows("zm_castle", &files).iter().any(|r| r.kind == RowKind::UseTyped));
    assert!(picker.rows("qqq", &files).is_empty());
    assert_eq!(Picker::empty_text(" qqq "), "No map matches “qqq”. Map names start with zm_ or mp_.");
    // Enter picks the first selectable match; headers and disabled rows can't be committed.
    let rows = picker.rows("zm_", &files);
    let best = best_match(&rows, "zm_", None).unwrap();
    assert_eq!(rows[best].title, "Cascade");
    assert_eq!(commit(Some(&rows[best])).as_deref(), Some("zm_cascade"));
    assert_eq!(commit(Some(&rows[0])), None);
    assert!(looks_like_map_name("ZM_x1_2") && !looks_like_map_name("zm_") && !looks_like_map_name("zm-x") && !looks_like_map_name("cp_x"));
}

#[test]
fn bb_runmap_01_06_run_map_state() {
    let files = disk();
    let main = RunMapState::check("C:\\BO3", "", &files);
    assert_eq!((main.face(), main.tooltip().as_str()), ("Main menu", "Runs at the main menu. Pick a map to load straight into it."));
    assert_eq!(main.accessible_name(), "Map to run into: Main menu");
    let castle = RunMapState::check("C:\\BO3", "zm_castle", &files);
    assert_eq!(castle.tooltip(), "Runs in zm_castle (Der Eisendrache). Pick another map.");
    let user = RunMapState::check("C:\\BO3", "zm_cascade", &files);
    assert!(user.found);
    assert_eq!(user.tooltip(), "Runs in zm_cascade. Pick another map.");
    assert!(RunMapState::check("C:\\BO3", "zm_chronicles", &files).found);
    let gone = RunMapState::check("C:\\BO3", "zm_gone", &files);
    assert!(gone.is_missing());
    assert_eq!(gone.tooltip(), "zm_gone wasn't found. Pick another map to run.");
    assert!(!exists("C:\\BO3", "zm_levelcommon", &files));
    assert!(exists("C:\\BO3", "MP_SPIRE", &files));
    assert_eq!(user_map_fastfile("C:\\BO3", "zm_x"), "C:\\BO3\\usermaps\\zm_x\\zone\\zm_x.ff");
}

#[test]
fn bb_runmap_05_rename_rewrites_references() {
    assert_eq!(renamed_reference("ZM_Old", "zm_old", "zm_new").as_deref(), Some("zm_new"));
    assert_eq!(renamed_reference("zm_other", "zm_old", "zm_new"), None);
    assert_eq!(renamed_reference("", "zm_old", "zm_new"), None);
}

#[test]
fn bb_runmap_07_palette_entry() {
    let entry = palette_entry(&RunMapState { map: "zm_castle".into(), found: true });
    assert_eq!((entry.id, entry.title), ("run-in-map", "Run in map…"));
    assert_eq!(entry.description, "Pick the map this mod runs into (zm_castle now)");
}
