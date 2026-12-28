use super::*;

/// `<tmp>\mods\demo\zone`, created.
fn project() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let zone = dir.path().join("mods").join("demo").join("zone");
    fs::create_dir_all(&zone).unwrap();
    (dir, zone)
}

/// Writes `path` `minutes` after everything else, whatever the clock's ticks.
fn write_later(path: &Path, text: &str, minutes: u64) {
    fs::write(path, text).unwrap();
    let at = SystemTime::now() + std::time::Duration::from_secs(60 * minutes);
    fs::File::options().write(true).open(path).unwrap().set_modified(at).unwrap();
}

fn item(id: &str, title: &str) -> WorkshopItem {
    let mut item = WorkshopItem { publisher_id: id.into(), title: title.into(), ..WorkshopItem::default() };
    item.set_tag_list(&["Zombies", "Map"]);
    item.set_visibility(Visibility::Unlisted);
    item
}

#[test]
fn bb_ws_05_profiles_round_trip_beside_zone() {
    let (_dir, zone) = project();
    let mut profiles = Profiles::from_workshop_json(Some(&item("42", "Stable build")));
    profiles.profiles.push(Profile {
        id: "canary".into(),
        name: "Canary".into(),
        workshop_json: Some(item("", "Canary build")),
    });
    profiles.active_profile_id = "canary".into();
    let mut active = profiles.profiles[1].item();

    let (draft, _) = DraftFiles::open(&zone).unwrap();
    let saved = draft.save(&mut profiles, &mut active).unwrap();
    assert_eq!(saved.moved, MovedMedia::default());
    assert!(profiles_path(&zone).is_file(), "versions file sits beside zone");
    assert!(!legacy_profiles_path(&zone).exists());

    let read_back = read_profiles(&zone);
    assert_eq!(read_back, profiles);
    assert_eq!(read_workshop_json(&zone).unwrap().title, "Canary build");
}

#[cfg(windows)]
#[test]
fn bb_ws_05_locked_versions_are_an_error_and_never_replaced_by_one_version() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let (_dir, zone) = project();
    let mut profiles = Profiles::from_workshop_json(Some(&item("42", "Stable build")));
    profiles.profiles.push(Profile {
        id: "canary".into(),
        name: "Canary".into(),
        workshop_json: Some(item("43", "Canary build")),
    });
    let mut active = profiles.profiles[0].item();
    let (draft, _) = DraftFiles::open(&zone).unwrap();
    draft.save(&mut profiles, &mut active).unwrap();

    for name in [profiles_path(&zone), zone.join(WORKSHOP_JSON_NAME)] {
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(&name).unwrap();
        let refused = |r: Option<WorkshopFileError>| {
            assert!(matches!(r, Some(WorkshopFileError::Unreadable { path, .. }) if path == name));
        };
        refused(DraftFiles::open(&zone).err());
        refused(draft.save(&mut Profiles::default(), &mut active).err());
        drop(held);
    }
    assert_eq!(read_profiles(&zone), profiles);
    // Once it's let go, the same draft saves: its own earlier save isn't somebody else's change.
    active.title = "Kept".into();
    *profiles.profiles[0].item_mut() = active.clone();
    draft.save(&mut profiles, &mut active).unwrap();
    assert_eq!(read_profiles(&zone), profiles);
}

#[test]
fn bb_ws_05_a_draft_never_replaces_somebody_elses_change() {
    let (_dir, zone) = project();
    let saved = |title: &str| {
        let (draft, mut profiles) = DraftFiles::open(&zone).unwrap();
        let mut active = item("42", title);
        *profiles.active().item_mut() = active.clone();
        draft.save(&mut profiles, &mut active).unwrap();
    };
    saved("Before");
    let on_disk = || [profiles_path(&zone), zone.join(WORKSHOP_JSON_NAME)].map(|p| fs::read_to_string(p).unwrap());

    for name in [profiles_path(&zone), zone.join(WORKSHOP_JSON_NAME)] {
        let (draft, mut profiles) = DraftFiles::open(&zone).unwrap();
        fs::write(&name, fs::read_to_string(&name).unwrap().replace("Before", "From disk")).unwrap();
        let theirs = on_disk();
        let mut mine = item("42", "Mine");
        *profiles.active().item_mut() = mine.clone();
        let refused = draft.save(&mut profiles, &mut mine);
        assert!(matches!(refused, Err(WorkshopFileError::ChangedOutside)));
        assert_eq!(on_disk(), theirs);

        // The user's choice is about what was there then: a change after it is refused again.
        draft.allow_replacing();
        fs::write(&name, fs::read_to_string(&name).unwrap().replace("From disk", "Later")).unwrap();
        assert!(matches!(draft.save(&mut profiles, &mut mine), Err(WorkshopFileError::ChangedOutside)));
        draft.allow_replacing();
        draft.save(&mut profiles, &mut mine).unwrap();
        assert_eq!(read_workshop_json(&zone).unwrap().title, "Mine");
        saved("Before");
    }
}

#[test]
fn bb_ws_05_the_active_version_is_what_the_newer_file_says() {
    let (_dir, zone) = project();
    let mut profiles = Profiles::from_workshop_json(Some(&item("1000", "Stable")));
    profiles.profiles.push(Profile {
        id: "canary".into(),
        name: "Canary".into(),
        workshop_json: Some(item("2000", "Canary")),
    });
    let mut active = profiles.active().item();
    let (draft, _) = DraftFiles::open(&zone).unwrap();
    draft.save(&mut profiles, &mut active).unwrap();

    // Another tool published to a new item, which it wrote to workshop.json alone.
    write_later(&zone.join(WORKSHOP_JSON_NAME), &to_dotnet_json(&item("3000", "From outside")), 1);
    let (draft, mut loaded) = DraftFiles::open(&zone).unwrap();
    assert_eq!(loaded.profiles[0].item(), item("3000", "From outside"));
    assert_eq!(loaded.profiles[1], profiles.profiles[1]);
    assert_eq!(published_file_id(&project_folder_of(&zone)), Some(3000));
    // The next edit keeps it.
    let mut edited = WorkshopItem { title: "Edited".into(), ..loaded.active().item() };
    *loaded.active().item_mut() = edited.clone();
    draft.save(&mut loaded, &mut edited).unwrap();
    assert_eq!((read_profiles(&zone), read_workshop_json(&zone)), (loaded, Some(item("3000", "Edited"))));

    // A versions file written since, as by a save that couldn't write workshop.json, is right as it is.
    profiles.active_profile_id = "canary".into();
    write_later(&profiles_path(&zone), &to_dotnet_json(&profiles), 2);
    assert_eq!(read_profiles(&zone), profiles);
    // An empty workshop.json says nothing about the item.
    write_later(&zone.join(WORKSHOP_JSON_NAME), "{}", 3);
    assert_eq!(read_profiles(&zone), profiles);
}

#[test]
fn bb_ws_05_missing_profiles_read_as_one_stable_version_of_workshop_json() {
    let (_dir, zone) = project();
    fs::write(zone.join(WORKSHOP_JSON_NAME), r#"{"PublisherID":"7","Title":"T"}"#).unwrap();
    let profiles = read_profiles(&zone);
    assert_eq!(profiles.profiles.len(), 1);
    assert_eq!(profiles.profiles[0].id, "stable");
    assert_eq!(profiles.profiles[0].name, "Stable");
    assert_eq!(profiles.profiles[0].item().publisher_id, "7");
}

#[test]
fn bb_ws_05_legacy_copies_in_zone_are_read_then_migrated() {
    // An older build kept the versions file in zone too, or had moved it already.
    for versions_path in [legacy_profiles_path, profiles_path] {
        let (_dir, zone) = project();
        let legacy_media = legacy_media_folder(&zone);
        fs::create_dir_all(legacy_media.join("sub")).unwrap();
        fs::write(legacy_media.join("thumb.png"), b"png").unwrap();
        fs::write(legacy_media.join("sub").join("g.jpg"), b"jpg").unwrap();
        // A file of the same name already in the new folder is never overwritten.
        fs::create_dir_all(media_folder(&zone)).unwrap();
        fs::write(media_folder(&zone).join("thumb.png"), b"other").unwrap();

        let thumb = legacy_media.join("thumb.png").to_string_lossy().into_owned();
        let gallery = legacy_media.join("sub").join("g.jpg").to_string_lossy().into_owned();
        let legacy_json = format!(
            r#"{{"activeProfileId":"stable","profiles":[{{"id":"stable","name":"Stable","workshopJson":{{"PublisherID":"9","Thumbnail":{},"PreviewImages":[{}]}}}}]}}"#,
            serde_json::to_string(&thumb).unwrap(),
            serde_json::to_string(&gallery).unwrap()
        );
        fs::write(versions_path(&zone), &legacy_json).unwrap();

        assert_eq!(read_profiles(&zone).profiles[0].item().publisher_id, "9");

        #[cfg(windows)]
        {
            // A save that can't replace the versions file, then Publish closed without saving: the images the files on
            // disk name are still the ones they were.
            use std::os::windows::fs::OpenOptionsExt as _;
            const SHARE_READ: u32 = 1;
            let held = fs::OpenOptions::new().read(true).share_mode(SHARE_READ).open(versions_path(&zone)).unwrap();
            let (draft, mut profiles) = DraftFiles::open(&zone).unwrap();
            let mut active = profiles.active().item();
            let failed = draft.save(&mut profiles, &mut active);
            assert!(matches!(failed, Err(WorkshopFileError::Io { .. })), "{failed:?}");
            assert_eq!(fs::read(read_profiles(&zone).active().item().thumbnail).unwrap(), b"png");
            drop(held);
        }
        // Save: media and versions move out of zone, and the paths follow.
        let (draft, mut profiles) = DraftFiles::open(&zone).unwrap();
        let mut active = profiles.active().item();
        let saved = draft.save(&mut profiles, &mut active).unwrap();
        assert_eq!(saved.moved.0.len(), 2);
        assert!(!legacy_media.exists(), "the emptied legacy folder is removed");
        assert!(!legacy_profiles_path(&zone).exists());
        let moved_thumb = media_folder(&zone).join("thumb (2).png");
        assert_eq!(fs::read(&moved_thumb).unwrap(), b"png");
        assert_eq!(fs::read(media_folder(&zone).join("thumb.png")).unwrap(), b"other");
        assert_eq!(active.thumbnail, moved_thumb.to_string_lossy());
        assert_eq!(profiles.profiles[0].item().thumbnail, moved_thumb.to_string_lossy());
        assert_eq!(
            active.preview_images,
            vec![media_folder(&zone).join("sub").join("g.jpg").to_string_lossy().into_owned()]
        );
        assert_eq!(saved.media_folder, Some(media_folder(&zone)));
        assert_eq!(fs::read_dir(media_folder(&zone)).unwrap().count(), 3, "trying again makes no more copies");
    }
}

#[test]
fn bb_ws_05_legacy_versions_file_is_kept_when_project_already_has_one() {
    let (_dir, zone) = project();
    fs::write(profiles_path(&zone), r#"{"activeProfileId":"stable","profiles":[]}"#).unwrap();
    fs::write(legacy_profiles_path(&zone), r#"{"activeProfileId":"old","profiles":[]}"#).unwrap();
    let (draft, mut profiles) = DraftFiles::open(&zone).unwrap();
    let mut active = profiles.active().item();
    draft.save(&mut profiles, &mut active).unwrap();
    assert!(!legacy_profiles_path(&zone).exists());
    let kept = project_folder_of(&zone).join("workshop.profiles (2).json");
    assert!(fs::read_to_string(kept).unwrap().contains("\"old\""));
}

#[test]
fn bb_ws_06_corrupt_json_blocks_every_write() {
    for (name, in_project) in [(WORKSHOP_JSON_NAME, false), (PROFILES_NAME, true), (PROFILES_NAME, false)] {
        let (_dir, zone) = project();
        let path = if in_project { project_folder_of(&zone).join(name) } else { zone.join(name) };
        let (draft, _) = DraftFiles::open(&zone).unwrap();
        fs::write(&path, "{ \"PublisherID\": \"123\", ").unwrap();
        assert_eq!(find_corrupt_file(&zone), Some(path.clone()));

        let mut profiles = Profiles::default();
        let mut active = WorkshopItem::default();
        for result in [write_workshop_json(&zone, &active).err(), draft.save(&mut profiles, &mut active).err()] {
            let error = result.expect("a corrupt file blocks the write");
            assert!(matches!(&error, WorkshopFileError::Corrupt { path: p } if *p == path));
            assert_eq!(
                error.to_string(),
                format!("{name} isn't valid JSON, so Blackbird won't overwrite it. Fix or delete it, then try again.")
            );
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ \"PublisherID\": \"123\", ", "left exactly as it was");
    }
}

#[test]
fn bb_ws_06_null_and_type_mismatch() {
    let (_dir, zone) = project();
    let corrupt = |path: PathBuf, text: &str| {
        fs::write(&path, text).unwrap();
        let found = find_corrupt_file(&zone).is_some();
        fs::remove_file(path).unwrap();
        found
    };
    let item = || zone.join(WORKSHOP_JSON_NAME);
    assert!(!corrupt(item(), "null"));
    assert!(corrupt(item(), "[]"));
    assert!(corrupt(item(), r#"{"Tags": ["a"]}"#));
    assert!(!corrupt(profiles_path(&zone), r#"{"profiles": null}"#));
    assert!(corrupt(profiles_path(&zone), r#"{"profiles": {}}"#));
}

#[test]
fn bb_ws_06_prepare_zone_moves_blackbirds_files_out() {
    let (_dir, zone) = project();
    let project = project_folder_of(&zone);
    fs::write(zone.join("core_mod.ff"), b"ff").unwrap();
    fs::write(zone.join(WORKSHOP_JSON_NAME), "{}").unwrap();
    fs::write(zone.join("workshop.json.abc.tmp"), "").unwrap();
    fs::write(zone.join("workshop.json.corrupt-1"), "bad").unwrap();
    fs::write(legacy_profiles_path(&zone), "{}").unwrap();
    fs::create_dir_all(legacy_media_folder(&zone)).unwrap();

    // Media is moved by the draft's save. Any still there would ship.
    let stuck = prepare_zone_for_upload(&zone);
    assert!(matches!(stuck, Err(WorkshopFileError::StillInZone { name }) if name == MEDIA_FOLDER_NAME));
    fs::remove_dir(legacy_media_folder(&zone)).unwrap();
    prepare_zone_for_upload(&zone).unwrap();
    let mut left: Vec<String> =
        fs::read_dir(&zone).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into()).collect();
    left.sort();
    assert_eq!(left, ["core_mod.ff", "workshop.json"]);
    assert!(project.join("workshop.json.corrupt-1").is_file());
    assert!(project.join(PROFILES_NAME).is_file());
}

#[test]
fn bb_ws_06_blackbird_file_names() {
    assert!(is_blackbird_file("workshop.profiles.json"));
    assert!(is_blackbird_file("WORKSHOP.json.1234.tmp"));
    assert!(is_blackbird_file("workshop.json.corrupt-20240101"));
    assert!(is_blackbird_file("workshop_media\\a.png"));
    assert!(is_blackbird_file("Workshop_Media/sub/a.png"));
    assert!(!is_blackbird_file("workshop.json"));
    assert!(!is_blackbird_file("workshop_media"));
    assert!(!is_blackbird_file("other\\workshop.profiles.json"));
}

#[test]
fn unique_paths_number_clashes() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.png"), "").unwrap();
    fs::write(dir.path().join("a (2).png"), "").unwrap();
    assert_eq!(unique_file_path(dir.path(), "a.png"), dir.path().join("a (3).png"));
    assert_eq!(unique_file_path(dir.path(), "b.png"), dir.path().join("b.png"));
}

#[test]
fn workshop_image_extensions() {
    assert!(is_workshop_image("C:\\x\\a.JPEG"));
    assert!(!is_workshop_image("a.bmp"));
    assert!(!is_workshop_image("dir.png\\a"));
}

#[test]
fn bb_proj_04_the_page_is_the_active_versions_then_workshop_jsons_then_any() {
    let (_dir, zone) = project();
    let project = project_folder_of(&zone);
    let mut minutes = 0..;
    let mut later = |path: &Path, text: &str| write_later(path, text, minutes.next().unwrap());
    assert_eq!(published_file_id(&project), None);
    for (text, id) in [
        (r#"{"PublisherID":"0","Title":null}"#, None),
        (r#"{"PublisherID":" 3141 "}"#, Some(3141)),
        (r#"{"PublisherID":2718}"#, Some(2718)),
        (r#"{"PublisherID":"-1"}"#, None),
    ] {
        later(&zone.join(WORKSHOP_JSON_NAME), text);
        assert_eq!(published_file_id(&project), id, "{text}");
    }

    let versions = |active: &str| {
        let text = r#"{"activeProfileId":"ACTIVE","profiles":[
            {"id":"beta","name":"Beta","workshopJson":{"PublisherID":""}},
            {"id":"stable","name":"Stable","workshopJson":{"PublisherID":"99"}}]}"#;
        text.replace("ACTIVE", active)
    };
    later(&project.join(PROFILES_NAME), &versions("beta"));
    assert_eq!(published_file_id(&project), Some(99), "no other has an ID");
    later(&zone.join(WORKSHOP_JSON_NAME), r#"{"PublisherID":"7"}"#);
    assert_eq!(published_file_id(&project), Some(7));
    later(&project.join(PROFILES_NAME), &versions("stable"));
    assert_eq!(published_file_id(&project), Some(99));
    fs::write(project.join(PROFILES_NAME), "{ not json").unwrap();
    assert_eq!(published_file_id(&project), Some(7), "a versions file that won't parse is as good as none");
}

#[test]
fn bb_ops_04_workshop_json_is_written_like_system_text_json() {
    let (_dir, zone) = project();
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
