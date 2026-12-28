use std::collections::HashMap;
use std::path::PathBuf;

use super::*;

fn snapshot() -> PreflightSnapshot {
    PreflightSnapshot {
        setup_healthy: true,
        steam_initialized: true,
        steam_detail: String::new(),
        corrupt_file: None,
        project_folder: PathBuf::from(r"C:\BO3\mods\demo"),
        zone: PathBuf::from(r"C:\BO3\mods\demo\zone"),
        zone_exists: true,
        zone_has_content: true,
        last_publish_prep: LastPrep::Clean(LocalTime { year: 2026, month: 3, day: 5, hour: 9, minute: 7 }),
        ship_language: "All".into(),
        xpak_count: 0,
        deployed: Deployed::default(),
        project: ProjectFacts::Mod {
            zones: vec![ModZone { name: "core_mod".into(), selected: true, file_exists: true }],
        },
    }
}

/// `severity | title | detail | tooltip | primary(kind) | secondary(kind)` per row.
fn render(checks: &[Check]) -> Vec<String> {
    checks
        .iter()
        .map(|c| {
            let act =
                |a: &Option<Action>| a.as_ref().map(|a| format!("{}({})", a.label, a.kind.id())).unwrap_or_default();
            format!(
                "{} | {} | {} | {} | {} | {}",
                c.severity.as_str(),
                c.title,
                c.detail,
                c.tooltip.clone().unwrap_or_default(),
                act(&c.primary),
                act(&c.secondary)
            )
        })
        .collect()
}

#[test]
fn bb_ws_07_healthy_mod_has_only_the_prep_row() {
    assert_eq!(
        render(&build(&snapshot())),
        ["OK | Prepare for publish | Last completed 5 Mar 2026 at 09:07. |  |  | "]
    );
}

#[test]
fn bb_ws_07_every_project_row_golden() {
    let s = PreflightSnapshot {
        setup_healthy: false,
        steam_initialized: false,
        steam_detail: "SteamAPI.Init() returned false.".into(),
        corrupt_file: Some(PathBuf::from(r"C:\BO3\mods\demo\zone\workshop.json")),
        zone_has_content: false,
        last_publish_prep: LastPrep::None,
        ship_language: "english".into(),
        xpak_count: 1234,
        project: ProjectFacts::Mod {
            zones: vec![
                ModZone { name: "core_mod".into(), selected: true, file_exists: false },
                ModZone { name: "zm_mod".into(), selected: true, file_exists: false },
            ],
        },
        ..snapshot()
    };
    assert_eq!(
        render(&build(&s)),
        [
            "Blocker | Setup | Some of the Mod Tools Blackbird needs are missing. |  | Run Setup Doctor(setup-doctor) | ",
            "Blocker | Steam | Steam isn't running. Start Steam and sign in to publish. | SteamAPI.Init() returned false. | Try again(retry-steam) | ",
            r"Blocker | Workshop files | workshop.json isn't valid JSON, so Blackbird can't tell which Workshop item this is. Fix the file, then open Publish again. | C:\BO3\mods\demo\zone\workshop.json | Open file(open-file) | ",
            "Blocker | Published output | The zone folder has nothing to upload. Build (link) the project first. |  | Build now(build-now) | Open folder(open-folder)",
            "Warning | Prepare for publish | Prepare for publish hasn't been run since the last build. It cleans generated XPaks and links all languages with the Ship launch config. |  | Prepare now(ready-for-publish) | ",
            "Warning | Ship language | The Ship launch config builds \u{201C}english\u{201D} only. Public releases usually build all languages. |  |  | ",
            "Blocker | Selected zone files | Missing from zone_source: core_mod.zone, zm_mod.zone |  |  | ",
            "Warning | XPak cleanup | 1,234 XPaks from earlier builds are in the project folder. Clean them if they're outdated. |  | Clean XPaks(clean-xpaks) | Open folder(open-folder)",
        ]
    );
}

#[test]
fn bb_ws_07_missing_zone_map_rows_and_one_xpak() {
    let s = PreflightSnapshot {
        zone_exists: false,
        zone_has_content: false,
        xpak_count: 1,
        project: ProjectFacts::Map {
            name: "zm_demo".into(),
            zone_source_exists: false,
            map_source: PathBuf::from(r"C:\BO3\map_source\zm\zm_demo.map"),
            map_source_exists: false,
            szc: PathBuf::from(r"C:\BO3\usermaps\zm_demo\sound\zoneconfig\zm_demo.szc"),
            szc_exists: false,
        },
        ..snapshot()
    };
    assert_eq!(
        render(&build(&s)),
        [
            r"Blocker | Publish folder | The zone folder is missing. Build the project first. | C:\BO3\mods\demo\zone | Build now(build-now) | Open project folder(open-folder)",
            "OK | Prepare for publish | Last completed 5 Mar 2026 at 09:07. |  |  | ",
            "Blocker | Map zone source | The map's zone source file is missing. |  | Open folder(open-folder) | ",
            r"Warning | Map source | zm_demo.map isn't in map_source. | C:\BO3\map_source\zm\zm_demo.map |  | ",
            r"Warning | Sound zone config | zm_demo.szc isn't in sound\zoneconfig. | C:\BO3\usermaps\zm_demo\sound\zoneconfig\zm_demo.szc |  | ",
            "Warning | XPak cleanup | 1 XPak from an earlier build is in the project folder. Clean it if it's outdated. |  | Clean XPaks(clean-xpaks) | Open folder(open-folder)",
        ]
    );
}

#[test]
fn bb_ws_07_mod_zone_rows() {
    let none = PreflightSnapshot { project: ProjectFacts::Mod { zones: vec![] }, ..snapshot() };
    assert_eq!(
        render(&build(&none))[1],
        "Blocker | Mod zones | No mod zone source files were found. |  | Open folder(open-folder) | "
    );
    let unselected = PreflightSnapshot {
        project: ProjectFacts::Mod {
            zones: vec![ModZone { name: "core_mod".into(), selected: false, file_exists: true }],
        },
        ..snapshot()
    };
    assert_eq!(
        render(&build(&unselected))[1],
        "Warning | Selected zones | No zones are selected for the build. |  |  | "
    );
}

struct Files(HashMap<&'static str, FileStat>);

impl MediaProbe for Files {
    fn stat(&self, path: &str) -> FileStat {
        self.0.get(path).cloned().unwrap_or(FileStat::Missing)
    }
}

fn probe() -> Files {
    Files(HashMap::from([
        (r"C:\m\ok.png", FileStat::Size(1000)),
        (r"C:\m\big.jpg", FileStat::Size(PREVIEW_MAX_BYTES)),
        (r"C:\m\locked.gif", FileStat::Unreadable("A file is open in another program. Close it and try again.".into())),
    ]))
}

#[test]
fn bb_ws_07_section_rows_golden() {
    let p = probe();
    let form = FormFields {
        title: String::new(),
        description: " ".into(),
        thumbnail: String::new(),
        changelog: String::new(),
        gallery: vec![],
    };
    assert_eq!(
        render(&section_checks(&form, &p)),
        [
            "Warning | Thumbnail | No thumbnail set. The Workshop shows a placeholder. |  |  | ",
            "Blocker | Title | Workshop title is required. |  |  | ",
            "Warning | Description | Workshop description is empty. |  |  | ",
        ]
    );

    let form = FormFields {
        title: "é".repeat(65),
        description: "€".repeat(2667),
        thumbnail: r"C:\m\big.jpg".into(),
        changelog: "a".repeat(8001),
        gallery: vec![
            r"C:\m\ok.png".into(),
            r"C:\m\a.bmp".into(),
            r"C:\m\gone.png".into(),
            r"C:\m\big.jpg".into(),
            r"C:\m\locked.gif".into(),
        ],
    };
    assert_eq!(
        render(&section_checks(&form, &p)),
        [
            "Blocker | Thumbnail | Thumbnail must be under 1 MB. |  |  | ",
            "Blocker | Title | Workshop title is 130 bytes. Steam allows 128 (accented letters and symbols take more than one). |  |  | ",
            "Blocker | Description | Workshop description is 8,001 bytes. Steam allows 8,000 (accented letters and symbols take more than one). |  |  | ",
            "Blocker | Changelog | Upload changelog is 8,001 bytes. Steam allows 8,000 (accented letters and symbols take more than one). |  |  | ",
            "Blocker | Gallery images | a.bmp isn't a PNG, JPG, or GIF.\ngone.png isn't there any more.\nGallery image big.jpg must be under 1 MB.\nCouldn't read locked.gif. A file is open in another program. Close it and try again. |  |  | ",
        ]
    );
}

#[test]
fn bb_ws_07_byte_limits_count_utf8_not_characters() {
    assert!(title_check(&"a".repeat(128)).is_none());
    assert!(title_check(&"é".repeat(64)).is_none());
    assert!(title_check(&"😀".repeat(33)).is_some(), "33 emoji are 132 bytes");
    assert!(changelog_check(&"a".repeat(8000)).is_none());
    assert!(description_check(&"a".repeat(8000)).is_none());
}

#[test]
fn bb_ws_07_thumbnail_rows() {
    let p = probe();
    assert!(thumbnail_check(r"C:\m\ok.png", &p).is_none());
    assert_eq!(validate_thumbnail(r"C:\m\a.tga", &p).unwrap(), "Use a PNG, JPG, or GIF for the thumbnail.");
    assert_eq!(validate_thumbnail(r"C:\m\gone.png", &p).unwrap(), "gone.png isn't there any more.");
}

#[test]
fn bb_ws_07_replace_section_check_keeps_one_row_in_place() {
    let mut checks = vec![
        publish_prep_check(LastPrep::None),
        title_check("").unwrap(),
        Check::new(Severity::Warning, "Ship language", "x"),
        title_check("").unwrap(),
    ];
    assert!(replace_section_check(&mut checks, Section::Title, title_check(&"a".repeat(200))));
    assert_eq!(checks.len(), 3);
    assert!(checks[1].detail.starts_with("Workshop title is 200 bytes"));
    assert!(!replace_section_check(&mut checks, Section::Title, title_check(&"a".repeat(200))));
    assert!(replace_section_check(&mut checks, Section::Title, None));
    assert_eq!(checks.len(), 2);
    assert!(replace_section_check(&mut checks, Section::PublishPrep, Some(publish_prep_running_check())));
    assert_eq!(checks[0].severity, Severity::Info);
}

#[test]
fn bb_ws_07_ship_language() {
    assert_eq!(ship_build_language(None), "All");
    assert_eq!(ship_build_language(Some("Default")), "All");
    assert_eq!(ship_build_language(Some(" ")), "All");
    assert_eq!(ship_build_language(Some("french")), "french");
}

#[test]
fn bb_ws_07_gather_reads_zone_content() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mods").join("demo");
    let zone = path.join("zone");
    std::fs::create_dir_all(zone.join("workshop_media")).unwrap();
    std::fs::write(zone.join("workshop.json"), "{").unwrap();
    std::fs::write(zone.join("workshop_media").join("a.png"), "").unwrap();
    let project = bo3::Project {
        kind: bo3::ProjectKind::Mod,
        name: "demo".into(),
        path: path.clone(),
        zones: vec![bo3::Zone { name: "core_mod".into(), file: path.join("zone_source").join("core_mod.zone") }],
    };
    let input = GatherInput {
        project: &project,
        game_path: dir.path(),
        builds_zone: &|zone| zone == "core_mod",
        setup_healthy: true,
        steam_initialized: true,
        steam_detail: String::new(),
        last_publish_prep: LastPrep::None,
        ship_language: "All".into(),
        xpak_count: 0,
    };
    let s = gather(&input);
    assert!(s.zone_exists);
    assert!(!s.zone_has_content, "workshop.json and Blackbird's media don't count");
    assert_eq!(s.corrupt_file.as_deref().map(|p| p.ends_with("workshop.json")), Some(true));
    std::fs::write(zone.join("core_mod.ff"), "").unwrap();
    assert!(gather(&input).zone_has_content);
}

#[test]
fn a_development_dll_left_in_the_zone_folder_blocks_publishing() {
    let row = |deployed| {
        build(&PreflightSnapshot { deployed, ..snapshot() }).into_iter().find(|c| c.title == "Development modules")
    };
    let left = row(Deployed { dev_only: vec!["livewire.dll".into()], ..Deployed::default() }).unwrap();
    assert_eq!((left.severity, left.primary.unwrap().kind), (Severity::Blocker, ActionKind::ReadyForPublish));
    // What isn't known isn't clean.
    assert_eq!(row(Deployed { unreadable: true, ..Deployed::default() }).unwrap().severity, Severity::Blocker);
    // What the stock linker ships is fine.
    assert!(row(Deployed { modules: true, left: vec!["weapon_tech.dll".into()], ..Deployed::default() }).is_none());
}

#[test]
fn a_prepare_that_reported_errors_still_warns() {
    let at = LocalTime { year: 2026, month: 3, day: 5, hour: 9, minute: 7 };
    let row = publish_prep_check(LastPrep::WithErrors(at));
    assert_eq!(row.severity, Severity::Warning);
    assert!(row.detail.starts_with("It finished with errors 5 Mar 2026 at 09:07."), "{}", row.detail);
}
