use super::*;
use crate::recycle::fake::FakeBin;
use bo3::Zone;
use std::fs;

struct Fixture {
    _dir: tempfile::TempDir,
    game: PathBuf,
    project: Project,
}

fn put(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("game");
    let folder = game.join(r"usermaps\zm_test");
    let zone = folder.join(r"zone_source\zm_test.zone");
    put(
        &zone,
        b">mode,zm\r\n#include \"common_zm\"\r\ninclude,zm_extra\r\nscriptparsetree,scripts/zm/zm_test.gsc\r\nscriptparsetree,scripts/zm/missing.gsc // gone\r\nrawfile,maps/zm_test.txt\r\nrawfile,not_a_file\r\nstringtable,gamedata/x.csv\r\n",
    );
    put(&folder.join(r"zone_source\zm_extra.zone"), b"");
    put(&folder.join(r"maps\zm_test.txt"), b"");
    put(
        &folder.join(r"scripts\zm\zm_test.gsc"),
        b"#using scripts\\zm\\zm_test_fx;\r\n#using scripts\\shared\\nowhere;\r\n  #using local_helper;\r\n",
    );
    put(&folder.join(r"scripts\zm\zm_test_fx.gsc"), b"");
    put(&folder.join(r"scripts\zm\local_helper.csc"), b"");
    put(&folder.join(r"gdts\a.gdt"), b"{\r\n\"door\" ( \"xmodel.gdf\" )\r\n{\r\n\"k\" \"1\"\r\n}\r\n\r\n\"door\" ( \"xmodel.gdf\" )\n{\n\"k\" \"1\"\n}\n\"sign\" ( \"material.gdf\" )\r\n{\r\n}\r\n}\r\n");
    put(&folder.join(r"gdts\b.gdt"), b"{\r\n\"sign\" ( \"material.gdf\" )\r\n{\r\n\"k\" \"2\"\r\n}\r\n}\r\n");
    put(&folder.join(r"zone\zm_test.xpak"), b"x");
    let project = Project {
        kind: ProjectKind::Map,
        name: "zm_test".into(),
        path: folder,
        zones: vec![Zone { name: "zm_test".into(), file: zone }],
    };
    Fixture { _dir: dir, game, project }
}

fn input(f: &Fixture) -> AnalysisInput<'_> {
    AnalysisInput { project: &f.project, display_name: "Test Map", game: &f.game, tools: Path::new("") }
}

fn summary(result: &AnalysisResult) -> Vec<String> {
    result
        .issues
        .iter()
        .map(|i| format!("{:?} | {} | {} | {}", i.status, i.check, i.detail, i.location_label()))
        .collect()
}

#[test]
fn bb_ops_07_analysis_reports_references_duplicates_map_source_and_xpaks() {
    let f = fixture();
    let result = analyze_project(input(&f), &AtomicBool::new(false)).unwrap();
    let map = f.game.join(r"map_source\zm\zm_test.map");
    assert_eq!(
        summary(&result),
        [
            "Warning | Zone include | Include target wasn't found: common_zm | zm_test.zone:2".to_owned(),
            "Blocker | Script in zone | Script referenced by zone wasn't found: scripts/zm/missing.gsc | zm_test.zone:5".into(),
            "Warning | File in zone | stringtable reference wasn't found: gamedata/x.csv | zm_test.zone:8".into(),
            "Warning | #using path | Script include target wasn't found: scripts\\shared\\nowhere | zm_test.gsc:2".into(),
            "Warning | Duplicate GDT asset | material.gdf “sign” appears 2 times: a.gdt:11, b.gdt:2 | a.gdt:11".into(),
            "Warning | Duplicate GDT asset | xmodel.gdf “door” appears 2 times: a.gdt:2, a.gdt:7 | a.gdt:2".into(),
            format!("Warning | Map source | Map source wasn't found: {} | zm_test.map", map.display()),
            "Info | Generated XPaks | Generated .xpak files are present. Clean XPaks before publishing if you need a fresh upload. | zm_test".into(),
        ]
    );
    assert_eq!(result.kind_label(), "Map");
    assert_eq!(result.project_name, "Test Map");
    assert_eq!(result.status_text(), "1 blocker, 6 warnings found.");
    assert_eq!(
        result.issues[1].vscode_args(),
        ["--goto".to_owned(), format!("{}:5", f.project.zones[0].file.display())]
    );
    assert_eq!(result.issues[7].vscode_args(), [f.project.path.display().to_string()]);
}

#[test]
fn bb_ops_07_a_clean_project_is_ok_and_a_missing_one_is_a_blocker() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(r"mods\my_mod");
    let zone = folder.join(r"zone_source\core_mod.zone");
    put(&zone, b">mode,core\r\n");
    let mut project = Project {
        kind: ProjectKind::Mod,
        name: "my_mod".into(),
        path: folder,
        zones: vec![Zone { name: "core_mod".into(), file: zone }],
    };
    let run = |p: &Project| {
        analyze_project(
            AnalysisInput { project: p, display_name: "m", game: dir.path(), tools: Path::new("") },
            &AtomicBool::new(false),
        )
        .unwrap()
    };
    let result = run(&project);
    assert_eq!(
        summary(&result),
        [
            "Ok | Project analysis | Zone files, script references, GDT assets, and common project files look consistent. | "
        ]
    );
    assert_eq!(result.status_text(), "No project issues found.");

    put(&project.zones[0].file, b"// nothing\r\n\r\n");
    assert_eq!(summary(&run(&project)), ["Warning | Zone file | Zone file is empty. | core_mod.zone"]);

    let cancelled = analyze_project(
        AnalysisInput { project: &project, display_name: "m", game: dir.path(), tools: Path::new("") },
        &AtomicBool::new(true),
    );
    assert_eq!(cancelled, Err(Cancelled));

    project.path = dir.path().join("gone");
    assert_eq!(run(&project).issues[0].check, "Project folder");
}

#[test]
fn bb_ops_07_cleanup_sends_originals_to_the_recycle_bin() {
    let f = fixture();
    let bin = FakeBin::default();

    let result = clean_duplicate_gdt_assets(input(&f), &bin);

    let a = f.project.path.join(r"gdts\a.gdt");
    assert_eq!(
        fs::read(&a).unwrap(),
        b"{\r\n\"door\" ( \"xmodel.gdf\" )\r\n{\r\n\"k\" \"1\"\r\n}\r\n\r\n\"sign\" ( \"material.gdf\" )\r\n{\r\n}\r\n}\r\n"
    );
    let sent = bin.sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    let sent_name = sent[0].file_name().unwrap().to_string_lossy().into_owned();
    assert!(sent_name.starts_with("a.gdt.") && sent_name.ends_with(".blackbird-original"), "{sent_name}");
    assert!(!f.project.path.join(r"gdts\a.gdt.blackbird-tmp").exists());

    let lines = summary(&result);
    assert_eq!(
        lines[0],
        "Info | GDT duplicate cleanup | Removed 1 duplicate GDT asset block from 1 file. The original is in the Recycle Bin. | a.gdt"
    );
    // The differing "sign" duplicate is still reported, never removed.
    assert!(lines.iter().any(|l| l.contains("material.gdf “sign” appears 2 times")));
    assert!(!lines.iter().any(|l| l.contains("“door”")));

    let again = clean_duplicate_gdt_assets(input(&f), &bin);
    assert_eq!(
        summary(&again)[0],
        "Info | GDT duplicate cleanup | No safely removable duplicate GDT asset blocks were found. | zm_test"
    );
}

#[test]
fn bb_ops_07_a_declined_recycle_leaves_the_original_beside_the_cleaned_file() {
    let f = fixture();
    let bin = FakeBin { decline: true, ..FakeBin::default() };
    let result = clean_duplicate_gdt_assets(input(&f), &bin);
    let lines = summary(&result);
    assert!(lines[0].starts_with("Warning | GDT duplicate cleanup | Cleaned, but the original couldn't go to the Recycle Bin, so it's beside it as a.gdt."), "{lines:?}");
    let gdts: Vec<String> = fs::read_dir(f.project.path.join("gdts"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(gdts.len(), 3, "{gdts:?}");
}
