use super::*;

fn project() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("zm_test");
    let zone = project.join("zone");
    fs::create_dir_all(&zone).unwrap();
    (dir, project, zone)
}

#[test]
fn bb_proj_04_published_is_any_non_zero_publisher_id() {
    let (_dir, project, zone) = project();
    assert!(!is_published(&project));

    fs::write(zone.join(WORKSHOP_JSON_NAME), r#"{"PublisherID":"0","Title":null}"#).unwrap();
    assert!(!is_published(&project));
    fs::write(zone.join(WORKSHOP_JSON_NAME), r#"{"PublisherID":" 3141 "}"#).unwrap();
    assert!(is_published(&project));
    fs::write(zone.join(WORKSHOP_JSON_NAME), r#"{"PublisherID":2718}"#).unwrap();
    assert!(is_published(&project));
    fs::write(zone.join(WORKSHOP_JSON_NAME), r#"{"PublisherID":"-1"}"#).unwrap();
    assert!(!is_published(&project));

    // A version other than the active one counts too.
    fs::write(
        project.join(PROFILES_NAME),
        r#"{"activeProfileId":"beta","profiles":[{"id":"beta","name":"Beta","workshopJson":{"PublisherID":""}},{"id":"stable","name":"Stable","workshopJson":{"PublisherID":"99"}}]}"#,
    )
    .unwrap();
    assert!(is_published(&project));

    // A versions file that won't parse falls back to workshop.json.
    fs::write(project.join(PROFILES_NAME), "{ not json").unwrap();
    fs::write(zone.join(WORKSHOP_JSON_NAME), r#"{"PublisherID":"7"}"#).unwrap();
    assert!(is_published(&project));
}

#[test]
fn bb_ops_04_profiles_normalise_like_the_csharp() {
    let mut data: WorkshopProfiles = serde_json::from_str(
        r#"{"activeProfileId":"gone","profiles":[{"id":"","name":""},null,{"id":"STABLE","name":"Beta Two!"}]}"#,
    )
    .unwrap();
    data.normalize(None);
    let ids: Vec<&str> = data.profiles.iter().map(|p| p.id.as_str()).collect();
    let names: Vec<&str> = data.profiles.iter().map(|p| p.name.as_str()).collect();
    // A blank ID is made, then made again (the C# adds it to the set twice): "stable-2". "STABLE" then clashes with
    // the "stable" that left behind, so it's made from the name.
    assert_eq!(ids, ["stable-2", "beta-two"]);
    assert_eq!(names, ["Stable", "Beta Two!"]);
    assert_eq!(data.active_profile_id, "stable-2");
    assert!(data.profiles.iter().all(|p| p.workshop_json.is_some()));
}

#[test]
fn bb_ops_04_workshop_json_is_written_like_system_text_json() {
    let (_dir, _project, zone) = project();
    let item = WorkshopItem {
        publisher_id: "12".into(),
        title: "Zé <Map>".into(),
        kind: "map".into(),
        folder_name: "zm_test".into(),
        ..WorkshopItem::default()
    };
    write_workshop_json(&zone, &item).unwrap();
    assert_eq!(
        fs::read_to_string(zone.join(WORKSHOP_JSON_NAME)).unwrap(),
        "{\r\n  \"PublisherID\": \"12\",\r\n  \"Title\": \"Z\\u00E9 \\u003CMap\\u003E\",\r\n  \"Description\": \"\",\r\n  \"Thumbnail\": \"\",\r\n  \"Type\": \"map\",\r\n  \"FolderName\": \"zm_test\",\r\n  \"Tags\": \"\",\r\n  \"Visibility\": \"Private\",\r\n  \"Changelog\": \"\",\r\n  \"PreviewImages\": []\r\n}"
    );
    assert_eq!(read_workshop_json(&zone), Some(item));
}

#[test]
fn bb_ops_04_corrupt_workshop_files_are_never_overwritten() {
    let (_dir, project, zone) = project();
    fs::write(project.join(PROFILES_NAME), "{ broken").unwrap();
    let error = write_workshop_json(&zone, &WorkshopItem::default()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "workshop.profiles.json isn't valid JSON, so Blackbird won't overwrite it. Fix or delete it, then try again."
    );
    assert!(!zone.join(WORKSHOP_JSON_NAME).exists());
}

#[test]
fn bb_ops_04_profiles_move_out_of_zone_with_their_media() {
    let (_dir, project, zone) = project();
    fs::create_dir_all(zone.join(MEDIA_FOLDER_NAME)).unwrap();
    fs::write(zone.join(MEDIA_FOLDER_NAME).join("thumb.png"), b"png").unwrap();
    let thumb = zone.join(MEDIA_FOLDER_NAME).join("thumb.png").display().to_string();
    fs::write(
        zone.join(PROFILES_NAME),
        format!(r#"{{"activeProfileId":"stable","profiles":[{{"id":"stable","name":"Stable","workshopJson":{{"Thumbnail":{}}}}}]}}"#, serde_json::to_string(&thumb).unwrap()),
    )
    .unwrap();

    let data = read_workshop_profiles(&zone, None);
    write_workshop_profiles(&zone, &data).unwrap();

    assert!(!zone.join(PROFILES_NAME).exists());
    assert!(!zone.join(MEDIA_FOLDER_NAME).exists());
    let moved = project.join(MEDIA_FOLDER_NAME).join("thumb.png");
    assert!(moved.is_file());
    let written = read_workshop_profiles(&zone, None);
    assert_eq!(written.profiles[0].workshop_json.as_ref().unwrap().thumbnail, moved.display().to_string());
}
