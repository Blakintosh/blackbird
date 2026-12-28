use super::*;

fn values(pairs: &[(&str, &str)]) -> DvarValues {
    pairs.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect()
}

#[test]
fn bb_game_06_presets_give_the_csharp_arguments() {
    let manual = Catalogue::manual();
    assert_eq!(
        build_command_args(&manual, &LaunchConfig::Dev.preset()),
        vec!["+set", "com_clientfieldsDebug", "1", "+set", "developer", "2", "+set", "scr_mod_enable_devblock", "1"]
    );
    // Ship: false bools and int 0 are left out.
    assert!(build_command_args(&manual, &LaunchConfig::Ship.preset()).is_empty());
    assert!(!needs_full_catalogue(&LaunchConfig::Dev.preset()));
    assert_eq!(LaunchConfig::Dev.reset_label(), "Reset to Dev defaults");
    assert_eq!(LaunchConfig::Ship.summary(true), "Ship · Online");
    assert_eq!(LaunchConfig::from_index(1), LaunchConfig::Ship);
    assert_eq!(LaunchConfig::from_index(7), LaunchConfig::Dev);
}

#[test]
fn bb_game_06_argument_rules() {
    let manual = Catalogue::manual();
    let saved = values(&[
        ("connect", "1.2.3.4"),
        ("set_gametype", "zclassic"),
        ("ai_disableSpawn", "True"),
        ("splitscreen", "false"),
        ("logfile", "0"),
        ("splitscreen_playerCount", "2"),
        ("g_password", "pw d"),
        ("Developer", "2"),
    ]);
    // Commands first, then by name ignoring case; lookups are exact ("Developer" isn't "developer").
    assert_eq!(
        build_command_args(&manual, &saved),
        vec![
            "+connect",
            "1.2.3.4",
            "+set_gametype",
            "zclassic",
            "+set",
            "ai_disableSpawn",
            "1",
            "+set",
            "g_password",
            "pw d",
            "+set",
            "splitscreen_playerCount",
            "2",
        ]
    );
    assert!(needs_full_catalogue(&values(&[("cg_draw2d", "1")])));
    assert!(!needs_full_catalogue(&values(&[("cg_draw2d", "")])));
}

#[test]
fn bb_game_06_embedded_catalogue_loads() {
    let full = Catalogue::embedded().unwrap();
    assert!(full.len() > 3000, "{}", full.len());
    // Commands first, then names ignoring case.
    assert_eq!(full.dvars[0].name, "connect");
    assert_eq!(full.dvars[1].name, "set_gametype");
    assert!(full.dvars[2..].iter().all(|d| !d.is_cmd));
    assert!(full.dvars[2..].windows(2).all(|w| crate::build::text::cmp_ignore_case(&w[0].name, &w[1].name).is_le()));
    // The manual defaults keep their own description over the CSV's.
    let spawn = full.dvars.iter().find(|d| d.name == "ai_disableSpawn").unwrap();
    assert_eq!(spawn.description, "Disable AI from spawning");
    assert_eq!(spawn.kind, "bool");
    let developer = full.dvars.iter().find(|d| d.name == "developer").unwrap();
    assert_eq!((developer.ty, developer.min, developer.max), (DvarType::Int, 0, 2));
    let arena = full.dvars.iter().find(|d| d.name == "arena_enableListenHosting").unwrap();
    assert_eq!((arena.ty, arena.kind.as_str()), (DvarType::Bool, "bool"));
    assert_eq!(arena.description, "Enable listen servers for arena matchmaking");
    // An empty field and a non-description: the longest useful one wins.
    let hls = full.dvars.iter().find(|d| d.name == "hls_quality").unwrap();
    assert_eq!(hls.description, "The hls stream quality to use.");
    assert_eq!(hls.ty, DvarType::String);
    assert!(full.dvars.iter().any(|d| d.kind == "float" && d.ty == DvarType::String));
    // Every name once, ignoring case.
    let mut names: Vec<String> = full.dvars.iter().map(|d| d.name.to_uppercase()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), full.len());
    // Full catalogue and manual give the same args for manual names.
    assert_eq!(
        build_command_args(&full, &LaunchConfig::Dev.preset()),
        build_command_args(&Catalogue::manual(), &LaunchConfig::Dev.preset())
    );
}

#[test]
fn bb_game_06_csv_rules() {
    assert_eq!(parse_csv_line(r#""a","b ""q"", c",x"#), vec!["a", "b \"q\", c", "x"]);
    assert_eq!(parse_csv_line(""), vec![""]);
    assert_eq!(csv_kind("dvar_int.csv"), "int");
    assert_eq!(csv_kind("sub/DVAR_bool.csv"), "bool");
    assert_eq!(read_lines("a\r\nb\rc\n\nd"), vec!["a", "b", "c", "", "d"]);
    assert_eq!(pick_description(&["n".into(), " ".into(), "123".into(), "Ab".into(), "Cd".into()]), "Ab");
}

#[test]
fn bb_game_06_dialog_values() {
    let manual = Catalogue::manual();
    let developer = manual.dvars.iter().position(|d| d.name == "developer").unwrap();
    let def = &manual.dvars[developer];
    assert_eq!(def.parse_value("9"), DvarValue::Int(2));
    assert_eq!(def.parse_value("x"), DvarValue::Text(String::new()));
    assert_eq!(def.value_hint(), "0–2");
    assert!(!def.is_set(&DvarValue::Int(0)));
    let mut sheet = DvarSheet::load(
        &manual,
        &LaunchConfig::Ship.preset(),
        LaunchConfig::Ship.preset(),
        Some(LaunchConfig::Ship.reset_label()),
    );
    assert!(sheet.values(&manual).is_empty());
    assert_eq!(sheet.visible(&manual, ""), Vec::<usize>::new());
    sheet.set_text(&manual, developer, "1");
    assert_eq!(sheet.values(&manual), values(&[("developer", "1")]));
    assert_eq!(sheet.visible(&manual, ""), vec![developer]);
    let devblock = manual.dvars.iter().position(|d| d.name == "scr_mod_enable_devblock").unwrap();
    sheet.set_text(&manual, devblock, "1");
    assert_eq!(sheet.values(&manual), values(&[("developer", "1"), ("scr_mod_enable_devblock", "true")]));
    sheet.remove(&manual, developer);
    sheet.reset(&manual);
    assert!(sheet.values(&manual).is_empty());
    assert_eq!(sheet.visible(&manual, "SPLIT").len(), 2);
    assert_eq!(DvarSheet::empty_message(" q "), "No dvars match “q”.");
    assert_eq!(DvarSheet::empty_message(""), "No dvars set. Search above to add one.");
    assert_eq!(DvarSheet::load(&manual, &DvarValues::new(), DvarValues::new(), None).reset_label, "Clear all");
    let mut saved = HashMap::new();
    assert_eq!(values_for(&saved, LaunchConfig::Dev), LaunchConfig::Dev.preset());
    saved.insert("Dev".to_string(), DvarValues::new());
    assert!(values_for(&saved, LaunchConfig::Dev).is_empty());
}
