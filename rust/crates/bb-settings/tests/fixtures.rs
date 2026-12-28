//! Settings files as C# wrote them, read and written back.

use bb_settings::{
    BuildMode, BuildStatus, CompileMode, LaunchConfig, LightQuality, ParseError, ProjectType, ProjectTypeTag, Settings,
    Theme, migrate_name_only_keys, parse, to_json,
};
use serde_json::Value;

/// A real `%APPDATA%\Blackbird\settings.json` written by C# (Blackbird 1.0.0 with the branch-era `UseBbLinker`),
/// anonymised byte-for-byte: the library path and one project name were replaced, nothing else changed.
const REAL: &str = include_str!("fixtures/settings.real.json");

fn keys(value: &Value, path: &str, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let child_path = format!("{path}/{key}");
                out.push(child_path.clone());
                keys(child, &child_path, out);
            }
        }
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                keys(child, &format!("{path}/{index}"), out);
            }
        }
        _ => {}
    }
}

#[test]
fn bb_set_01_real_file_round_trips() {
    let settings = parse(REAL).unwrap();
    assert_eq!(settings.game_path, r"D:\Steam\steamapps\common\Call of Duty Black Ops III");
    assert_eq!(settings.window_width, 1290.0);
    assert_eq!(settings.last_active_project_key().as_deref(), Some("map:zm_repl"));
    assert_eq!(settings.recent_projects.len(), 7);
    assert_eq!(settings.cached_projects.len(), 62);
    assert_eq!(settings.projects.len(), 18);
    assert!(settings.use_dragon, "UseBbLinker: true carries over");
    assert!(settings.check_component_updates, "missing reads as true");
    assert!(settings.extra.is_empty(), "every key in a C# file is modelled");
    assert!(settings.validate().is_empty());

    let written = to_json(&settings);
    assert_eq!(parse(&written).unwrap(), settings, "parse → write → parse is stable");
    assert_eq!(to_json(&parse(&written).unwrap()), written, "writing is deterministic");

    // Every key survives, except UseBbLinker, which is now UseDragon; CheckComponentUpdates gains its default.
    let original: Value = serde_json::from_str(REAL).unwrap();
    let rewritten: Value = serde_json::from_str(&written).unwrap();
    let (mut before, mut after) = (Vec::new(), Vec::new());
    keys(&original, "", &mut before);
    keys(&rewritten, "", &mut after);
    let missing: Vec<_> = before.iter().filter(|key| !after.contains(key) && *key != "/UseBbLinker").collect();
    assert!(missing.is_empty(), "keys lost: {missing:?}");
}

#[test]
fn bb_set_07_real_file_is_written_back_byte_for_byte_as_csharp_would() {
    // C# 1.0.0 would read this file and write it back with UseDragon in UseBbLinker's place and CheckComponentUpdates
    // appended. Everything else, down to the CRLFs and the escaping, is unchanged.
    let expected = REAL.replace("\"UseBbLinker\": true", "\"UseDragon\": true");
    let expected = format!("{},\r\n  \"CheckComponentUpdates\": true\r\n}}", expected.strip_suffix("\r\n}").unwrap());
    assert_same_text(&to_json(&parse(REAL).unwrap()), &expected);
}

/// Equal text, reporting where it first differs rather than dumping 40 KB.
fn assert_same_text(actual: &str, expected: &str) {
    let at = actual.bytes().zip(expected.bytes()).position(|(a, b)| a != b);
    let at = at.unwrap_or_else(|| actual.len().min(expected.len()));
    let same = actual.len() == expected.len() && at == actual.len();
    let window = |text: &str| text.get(at.saturating_sub(80)..(at + 80).min(text.len())).unwrap_or("").to_owned();
    assert!(
        same,
        "differs at byte {at}:
  actual: {:?}
expected: {:?}",
        window(actual),
        window(expected)
    );
}

#[test]
fn bb_set_02_real_project_settings_read_as_enums() {
    let settings = parse(REAL).unwrap();
    let reactor = settings.project("map:zm_reactorfour").unwrap();
    assert_eq!(reactor.last_build_status, Some(BuildStatus::Failed));
    assert_eq!(reactor.last_build_error_count, 2);
    assert_eq!(reactor.launch_config, LaunchConfig::Dev);
    assert_eq!(reactor.compile_mode, CompileMode::Full);
    assert_eq!(reactor.light_quality, LightQuality::Medium);
    assert_eq!(reactor.build_mode, BuildMode::Build);
    assert_eq!(reactor.environment_dvars["Ship"]["developer"], "0");
    assert_eq!(reactor.environment_build_languages["Dev"], LaunchConfig::DEFAULT_BUILD_LANGUAGE);
    assert!(reactor.last_build_timestamp.as_ref().and_then(|at| at.unix_ticks()).is_some());

    let mod_project = settings.project("mod:zm_worldatwar").unwrap();
    assert_eq!(mod_project.checked_zones.as_deref(), Some(&["core_mod".to_owned(), "zm_mod".to_owned()][..]));
    assert_eq!(settings.cached_projects[0].project_type, ProjectTypeTag::Map);
}

#[test]
fn bb_set_05_empty_file_is_damaged() {
    assert_eq!(parse(include_str!("fixtures/settings.empty.json")), Err(ParseError::Empty));
}

#[test]
fn bb_set_01_missing_fields_take_csharp_defaults() {
    let settings = parse(include_str!("fixtures/settings.missing-fields.json")).unwrap();
    assert_eq!(settings, Settings { game_path: r"C:\BO3".into(), ..Settings::default() });
    assert_eq!((settings.window_width, settings.window_height), (1024.0, 640.0));
    assert_eq!((settings.window_x, settings.window_y), (200.0, 200.0));
    assert!(settings.use_dragon);
    assert!(settings.check_component_updates);
    assert_eq!(settings.theme, Theme::System);
    assert_eq!(parse("{}").unwrap(), Settings::default());
}

#[test]
fn bb_set_01_null_values_read_as_defaults() {
    let settings = parse(include_str!("fixtures/settings.null-values.json")).unwrap();
    assert!(settings.use_dragon, "UseDragon: null reads true");
    assert!(settings.check_component_updates);
    assert_eq!(settings.theme, Theme::System);
    assert_eq!(settings.window_width, 1024.0);
    assert_eq!(settings.last_update_check_utc, None);
    let project = settings.project("map:zm_a").unwrap();
    assert_eq!(project.compile_mode, CompileMode::Full);
    assert!(project.display_name.is_empty() && project.environment_dvars.is_empty());
    assert_eq!(project.checked_zones, None);

    // C# writes the nullable ones back as null.
    let written: Value = serde_json::from_str(&to_json(&settings)).unwrap();
    assert_eq!(written["LastUpdateCheckUtc"], Value::Null);
    assert_eq!(written["Projects"]["map:zm_a"]["LastBuildStatus"], Value::Null);
    assert_eq!(written["Projects"]["map:zm_a"]["CheckedZones"], Value::Null);
    assert_eq!(written["UseDragon"], Value::Bool(true));
}

#[test]
fn bb_set_07_use_bb_linker_false_becomes_use_dragon_false() {
    let settings = parse(include_str!("fixtures/settings.usebblinker-false.json")).unwrap();
    assert!(!settings.use_dragon);
    assert_eq!(settings.theme, Theme::Slate);
    let written = to_json(&settings);
    assert!(written.contains("\"UseDragon\": false") && !written.contains("UseBbLinker"));

    // UseDragon wins when both are there.
    assert!(parse(r#"{"UseDragon": true, "UseBbLinker": false}"#).unwrap().use_dragon);
    assert!(!parse(r#"{"UseDragon": false, "UseBbLinker": true}"#).unwrap().use_dragon);
}

#[test]
fn bb_set_07_unknown_keys_and_values_survive() {
    let source = include_str!("fixtures/settings.future.json");
    let settings = parse(source).unwrap();
    assert_eq!(settings.theme, Theme::Other("Neon".into()));
    assert_eq!(settings.theme.effective(), Theme::System);
    assert_eq!(settings.selected_projects, ["map:zm_a", "mod:zm_b"]);
    assert_eq!(settings.cached_projects[0].project_type, ProjectTypeTag::Other("workshop".into()));
    let project = settings.project("map:zm_a").unwrap();
    assert_eq!(project.build_mode, BuildMode::Other(7));
    assert_eq!(project.launch_config, LaunchConfig::Ship);
    assert_eq!(project.last_build_status, Some(BuildStatus::Other("linked with Dragon".into())));
    assert_eq!(project.build_presets[0].light_quality, LightQuality::High);

    let original: Value = serde_json::from_str(source).unwrap();
    let written: Value = serde_json::from_str(&to_json(&settings)).unwrap();
    let (mut before, mut after) = (Vec::new(), Vec::new());
    keys(&original, "", &mut before);
    keys(&written, "", &mut after);
    let missing: Vec<_> = before.iter().filter(|key| !after.contains(key)).collect();
    assert!(missing.is_empty(), "keys lost: {missing:?}");
    for pointer in [
        "/FutureTopLevel",
        "/Theme",
        "/SelectedProjects",
        "/CachedProjects/0/Type",
        "/CachedProjects/0/FutureCached",
        "/ToolShortcuts/0/FutureShortcut",
        "/Projects/map:zm_a/BuildModeIndex",
        "/Projects/map:zm_a/LastBuildStatus",
        "/Projects/map:zm_a/FutureProject",
        "/Projects/map:zm_a/BuildPresets/0/FuturePreset",
    ] {
        assert_eq!(written.pointer(pointer), original.pointer(pointer), "{pointer}");
    }
}

#[test]
fn bb_batch_09_selection_is_left_out_while_empty() {
    assert!(!to_json(&Settings::default()).contains("SelectedProjects"));
    let selected = Settings { selected_projects: vec!["map:zm_a".into()], ..Settings::default() };
    assert_eq!(parse(&to_json(&selected)).unwrap().selected_projects, ["map:zm_a"]);
}

#[test]
fn bb_set_06_name_only_keys_move_to_typed_keys() {
    let settings = parse(include_str!("fixtures/settings.name-only-keys.json")).unwrap();
    let on_disk = [
        (ProjectType::Mod, "zm_old"),
        (ProjectType::Map, "zm_old"),
        (ProjectType::Mod, "zm_both"),
        (ProjectType::Map, "zm_keyed"),
    ];
    let migration = migrate_name_only_keys(&settings, &on_disk);
    assert!(migration.changed);
    assert_eq!(
        migration.moved,
        [("zm_old".to_owned(), "map:zm_old".to_owned()), ("zm_both".to_owned(), "mod:zm_both".to_owned())],
        "a map wins over a mod of the same name"
    );

    let migrated = &migration.settings;
    let keys: Vec<&str> = migrated.projects.keys().map(String::as_str).collect();
    assert_eq!(keys, ["map:zm_keyed", "mod:zm_both", "zm_gone", "map:zm_old"]);
    assert_eq!(migrated.project("map:zm_old").unwrap().notes, "from before keys had types");
    assert_eq!(migrated.project("mod:zm_both").unwrap().notes, "legacy, built later", "the newer build wins");
    assert_eq!(migrated.recent_projects, ["map:zm_old", "map:zm_keyed", "mod:zm_both", "zm_gone"]);

    // Running it again changes nothing.
    let again = migrate_name_only_keys(migrated, &on_disk);
    assert!(!again.changed);
    assert_eq!(&again.settings, migrated);
}

#[test]
fn bb_cru_01_crucible_is_off_until_chosen_and_the_old_key_carries_over() {
    let settings = parse("{}").unwrap();
    assert!(!settings.use_crucible);
    assert!(!to_json(&settings).contains("UseCrucible"));

    let on = parse(r#"{"UseHexagon": true}"#).unwrap();
    assert!(on.use_crucible);
    let written = to_json(&on);
    assert!(written.contains("\"UseCrucible\": true") && !written.contains("UseHexagon"));
    assert!(parse(&written).unwrap().use_crucible);
}
