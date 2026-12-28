use std::fs;
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use tempfile::TempDir;
use time::OffsetDateTime;
use zip::write::SimpleFileOptions;
use zip::{DateTime, ZipWriter};

use super::*;
use crate::archive::{check_path, join};
use crate::change::{Lock, Step, commit, move_file};
use crate::inspect::hash_bytes;
use crate::state::{State, store, stored};

/// Later than any file the tests write.
const NEW: u64 = 4_000_000_000;
const OLD: u64 = 1_000_000_000;

struct Fixture {
    folder: TempDir,
    tools: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let tools = folder.path().join("tools");
        fs::create_dir_all(tools.join("source_data")).unwrap();
        Self { folder, tools }
    }

    fn put(&self, path: &str, text: &str) {
        let path = join(&self.tools, path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn get(&self, path: &str) -> Option<String> {
        fs::read_to_string(join(&self.tools, path)).ok()
    }

    fn package(&self, name: &str, version: &str, files: &[(&str, &str)]) -> PathBuf {
        let json = format!("{{\n // made by hand\n \"name\": \"{name}\", \"version\": \"{version}\",\n}}");
        let mut all = vec![("package.json", json.as_str()), ("README.md", "# Read me")];
        all.extend(files);
        self.raw(&format!("{name}-{version}"), &all)
    }

    fn raw(&self, name: &str, files: &[(&str, &str)]) -> PathBuf {
        self.dated(name, NEW, files)
    }

    fn dated(&self, name: &str, modified: u64, files: &[(&str, &str)]) -> PathBuf {
        self.zip(name, &files.iter().map(|(path, text)| (*path, *text, modified)).collect::<Vec<_>>())
    }

    fn zip(&self, name: &str, files: &[(&str, &str, u64)]) -> PathBuf {
        let path = self.folder.path().join(format!("{name}.zip"));
        let mut zip = ZipWriter::new(fs::File::create(&path).unwrap());
        for (path, text, modified) in files {
            let date = OffsetDateTime::from_unix_timestamp(*modified as i64).unwrap();
            let options = SimpleFileOptions::default().last_modified_time(DateTime::try_from(date).unwrap());
            zip.start_file(*path, options).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    /// A package with this name and nothing else but its files.
    fn pack(&self, name: &str, modified: u64, files: &[(&str, &str)]) -> PathBuf {
        let json = format!("{{\"name\": \"{name}\"}}");
        let mut all = vec![("package.json", json.as_str())];
        all.extend(files);
        self.dated(name, modified, &all)
    }

    fn install(&self, package: &Path) -> Package {
        self.prefer(package, Prefer::Newest)
    }

    fn prefer(&self, package: &Path, prefer: Prefer) -> Package {
        let outcome = self.confirm(&self.inspect(package), prefer);
        let Outcome::Installed(done) = outcome else { unreachable!("nothing changed, but it says {outcome:?}") };
        done.package
    }

    fn confirm(&self, reviewed: &Inspection, prefer: Prefer) -> Outcome {
        install(&self.tools, reviewed, prefer, &Activity::default()).unwrap()
    }

    /// What Install says when it's no longer what was reviewed.
    fn changed(&self, reviewed: &Inspection, prefer: Prefer) -> Inspection {
        let before = self.files();
        let Outcome::Changed(now) = self.confirm(reviewed, prefer) else { unreachable!("it was installed") };
        assert_eq!(self.files(), before);
        *now
    }

    fn inspect(&self, package: &Path) -> Inspection {
        inspect(&self.tools, package, &Activity::default()).unwrap()
    }

    fn remove(&self, package: &Package) -> Removal {
        remove(&self.tools, package).unwrap()
    }

    fn error(&self, package: &Path) -> String {
        let activity = Activity::default();
        let result = inspect(&self.tools, package, &activity)
            .and_then(|reviewed| install(&self.tools, &reviewed, Prefer::Newest, &activity));
        format!("{:#}", result.unwrap_err())
    }

    /// Everything under the Mod Tools folder except Blackbird's own records.
    fn files(&self) -> Vec<(String, String)> {
        fn walk(root: &Path, folder: &Path, out: &mut Vec<(String, String)>) {
            for entry in fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if entry.file_name() != ".blackbird" {
                        walk(root, &path, out);
                    }
                } else {
                    let name = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                    out.push((name, fs::read_to_string(&path).unwrap()));
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.tools, &self.tools, &mut out);
        out.sort();
        out
    }

    fn leftovers(&self) -> usize {
        fs::read_dir(store(&self.tools)).map_or(0, |d| d.count())
    }
}

/// A conflict over `name`, where the package's version is the newer one or not.
fn shared(name: &str, newer: bool) -> Shared {
    let package_for = if newer { vec![Prefer::Newest, Prefer::Package] } else { vec![Prefer::Package] };
    Shared { name: name.into(), package_for }
}

#[test]
fn inspecting_says_what_would_change_and_changes_nothing() {
    let f = Fixture::new();
    f.put("texture_assets/same.png", "same");
    f.put("texture_assets/other.png", "mine");
    let before = f.files();
    let files =
        [("texture_assets/same.png", "same"), ("texture_assets/other.png", "theirs"), ("share/raw/new.gsc", "new")];
    let found = inspect(&f.tools, &f.package("Lickers", "1.2", &files), &Activity::default()).unwrap();
    assert_eq!((found.info.name.as_str(), found.info.version.as_deref()), ("Lickers", Some("1.2")));
    assert_eq!(found.readme.as_deref(), Some("# Read me"));
    assert_eq!(found.license, None);
    assert_eq!(
        found.files.iter().map(|x| x.state).collect::<Vec<_>>(),
        [FileState::Same, FileState::Differs, FileState::New]
    );
    assert_eq!(found.shared, [shared("texture_assets/other.png", true)]);
    assert_eq!(found.installed, None);
    assert_eq!(f.files(), before);
    assert_eq!(f.leftovers(), 0);
}

#[test]
fn inspecting_lists_assets_another_gdt_defines() {
    let f = Fixture::new();
    f.put(
        "source_data/mine.gdt",
        "{\n\t\"mtl_blood\" ( \"material.gdf\" )\n\t{\n\t}\n\t\"other\" ( \"material.gdf\" )\n\t{\n\t}\n}",
    );
    f.put("source_data/pack.gdt", "{\n\t\"mtl_own\" ( \"material.gdf\" )\n\t{\n\t}\n}");
    let gdt = "{\n\t\"MTL_blood\" ( \"material.gdf\" )\n\t{\n\t}\n\t\"mtl_own\" ( \"material.gdf\" )\n\t{\n\t}\n\t\"mtl_blood\" ( \"image.gdf\" )\n\t{\n\t}\n}";
    let found =
        inspect(&f.tools, &f.package("Pack", "1", &[("source_data/pack.gdt", gdt)]), &Activity::default()).unwrap();
    let expected = Duplicate {
        kind: "material".into(),
        name: "MTL_blood".into(),
        file: "source_data/mine.gdt".into(),
        left_out_for: Prefer::ALL.into(),
    };
    assert_eq!(found.duplicates, [expected]);
}

#[test]
fn removing_puts_back_what_was_there() {
    let f = Fixture::new();
    f.put("texture_assets/same.png", "same");
    f.put("texture_assets/other.png", "mine");
    let before = f.files();
    let files = [
        ("texture_assets/same.png", "same"),
        ("texture_assets/other.png", "theirs"),
        ("share/raw/deep/new.gsc", "new"),
    ];
    let package = f.install(&f.package("Lickers", "1", &files));
    assert_eq!(f.get("texture_assets/other.png").as_deref(), Some("theirs"));
    assert_eq!(f.get("share/raw/deep/new.gsc").as_deref(), Some("new"));
    assert_eq!(f.get("README.md"), None);
    assert_eq!(installed(&f.tools).unwrap(), std::slice::from_ref(&package));
    assert_eq!(f.leftovers(), 2, "the user's originals");
    assert_eq!(f.remove(&package), Removal::default());
    assert_eq!(f.files(), before);
    assert!(!f.tools.join("share/raw").exists());
    assert_eq!(f.leftovers(), 0);
}

#[test]
fn an_update_drops_old_files_and_still_remembers_the_original() {
    let f = Fixture::new();
    f.put("texture_assets/a.png", "mine");
    let before = f.files();
    f.install(&f.package("Pack", "1", &[("texture_assets/a.png", "v1"), ("texture_assets/old.png", "v1")]));
    let second = f.package("PACK", "2", &[("texture_assets/a.png", "v2"), ("texture_assets/new.png", "v2")]);
    assert_eq!(inspect(&f.tools, &second, &Activity::default()).unwrap().installed.as_deref(), Some("1"));
    let package = f.install(&second);
    assert_eq!(f.get("texture_assets/a.png").as_deref(), Some("v2"));
    assert_eq!(f.get("texture_assets/old.png"), None);
    assert_eq!(installed(&f.tools).unwrap().len(), 1);
    f.remove(&package);
    assert_eq!(f.files(), before);
}

#[test]
fn reinstalling_the_same_package_can_still_be_removed() {
    let f = Fixture::new();
    f.put("texture_assets/a.png", "mine");
    let before = f.files();
    let package = f.package("Pack", "1", &[("texture_assets/a.png", "v1"), ("texture_assets/b.png", "v1")]);
    f.install(&package);
    let package = f.install(&package);
    assert_eq!(installed(&f.tools).unwrap().len(), 1);
    f.remove(&package);
    assert_eq!(f.files(), before);
}

#[test]
fn packages_that_share_files_can_be_removed_in_any_order() {
    for (second, first_out) in [("shared", 0), ("shared", 1), ("changed", 0), ("changed", 1)] {
        let f = Fixture::new();
        f.put("texture_assets/original.png", "mine");
        let before = f.files();
        let one = f.install(&f.package(
            "One",
            "1",
            &[("texture_assets/original.png", "shared"), ("texture_assets/x.png", "shared")],
        ));
        let two = f.install(&f.package(
            "Two",
            "1",
            &[("texture_assets/original.png", second), ("texture_assets/x.png", second)],
        ));
        let (out, stays) = if first_out == 0 { (&one, second) } else { (&two, "shared") };
        f.remove(out);
        assert_eq!(f.get("texture_assets/original.png").as_deref(), Some(stays));
        assert_eq!(f.get("texture_assets/x.png").as_deref(), Some(stays));
        let left = installed(&f.tools).unwrap().remove(0);
        f.remove(&left);
        assert_eq!(f.files(), before, "{second}, removing {first_out} first");
        assert_eq!(f.leftovers(), 0);
    }
}

#[test]
fn files_changed_since_are_kept_with_their_originals() {
    // The package's version replaced the original, is the same, or was left out for it.
    for (text, prefer) in [("theirs", Prefer::Package), ("mine", Prefer::Newest), ("theirs", Prefer::Installed)] {
        let f = Fixture::new();
        f.put("texture_assets/a.png", "mine");
        let files = [("texture_assets/a.png", text), ("texture_assets/b.png", "theirs")];
        let package = f.prefer(&f.package("Pack", "1", &files), prefer);
        f.put("texture_assets/a.png", "edited");
        f.put("texture_assets/b.png", "edited");
        let removal = f.remove(&package);
        assert_eq!(removal.kept, ["texture_assets/a.png", "texture_assets/b.png"]);
        assert_eq!(f.get("texture_assets/a.png").as_deref(), Some("edited"));
        assert_eq!(fs::read_to_string(removal.backups.unwrap().join("texture_assets/a.png")).unwrap(), "mine");
        assert_eq!(removal.missing, [""; 0]);
        assert_eq!(f.leftovers(), 0);
    }
}

#[test]
fn a_missing_original_doesnt_stop_a_removal() {
    for (edited, left) in [(true, Some("edited")), (false, None)] {
        let f = Fixture::new();
        let path = "texture_assets/a.png";
        f.put(path, "mine");
        let package = f.install(&f.pack("Pack", NEW, &[(path, "theirs")]));
        if edited {
            f.put(path, "edited");
        }
        for kept in fs::read_dir(store(&f.tools)).unwrap().flatten() {
            fs::remove_file(kept.path()).unwrap();
        }
        let removal = f.remove(&package);
        assert_eq!((removal.missing, removal.backups), (vec![path.to_owned()], None));
        assert_eq!(f.get(path).as_deref(), left);
    }
}

#[test]
fn a_file_in_use_puts_everything_back() {
    let f = Fixture::new();
    f.put("texture_assets/a.png", "mine");
    f.put("texture_assets/z.png", "mine");
    let before = f.files();
    let files = [("share/raw/new.gsc", "new"), ("texture_assets/a.png", "theirs"), ("texture_assets/z.png", "theirs")];
    let package = f.package("Pack", "1", &files);
    // Readable by others but not movable, as a program that has it open leaves it.
    let open = fs::OpenOptions::new().read(true).share_mode(1).open(join(&f.tools, "texture_assets/z.png")).unwrap();
    assert!(f.error(&package).contains("Nothing was changed"));
    drop(open);
    assert_eq!(f.files(), before);
    assert_eq!(f.leftovers(), 0);
}

#[test]
fn a_damaged_or_cancelled_package_changes_nothing() {
    let f = Fixture::new();
    f.put("texture_assets/a.png", "mine");
    let before = f.files();
    let package = f.package("Pack", "1", &[("texture_assets/a.png", "theirs")]);
    let bytes = fs::read(&package).unwrap();

    let damaged = f.folder.path().join("damaged.zip");
    fs::write(&damaged, &bytes[..bytes.len() - 6]).unwrap();
    assert!(f.error(&damaged).contains("damaged"));
    let mut flipped = bytes.clone();
    let name = b"texture_assets/a.png";
    let data = bytes.windows(name.len()).position(|window| window == name).unwrap() + name.len();
    flipped[data + 2] ^= 0xff;
    fs::write(&damaged, flipped).unwrap();
    assert!(f.error(&damaged).contains("damaged"));
    fs::write(&damaged, "not a package").unwrap();
    assert!(f.error(&damaged).contains("isn't a package"));

    let reviewed = f.inspect(&package);
    let activity = Activity::default();
    activity.cancel();
    assert!(install(&f.tools, &reviewed, Prefer::Newest, &activity).is_err());
    assert_eq!(f.files(), before);
    assert_eq!(f.leftovers(), 0);
}

#[test]
fn packages_need_a_name_and_something_to_install() {
    let f = Fixture::new();
    assert!(f.error(&f.raw("a", &[("share/x.txt", "x")])).contains("no package.json"));
    assert!(
        f.error(&f.raw("b", &[("package.json", "{\"version\": \"1\"}"), ("share/x.txt", "x")])).contains("no name")
    );
    assert!(
        f.error(&f.raw("c", &[("package.json", "{\"name\": \"C\"}"), ("notes.txt", "x")]))
            .contains("nothing to install")
    );
    let twice = [("package.json", "{\"name\": \"D\"}"), ("share/x.txt", "x"), ("share/X.txt", "x")];
    assert!(f.error(&f.raw("d", &twice)).contains("twice"));
    assert_eq!(f.leftovers(), 0);
}

#[test]
fn only_paths_inside_the_asset_folders_are_allowed() {
    for path in ["share/raw/a.gsc", "source_data/my pack/a.gdt", "texture_assets/é/a.b.png", "README.md"] {
        assert!(check_path(path).is_ok(), "{path}");
    }
    let bad = [
        "../a.txt",
        "share/../../a.txt",
        "/share/a.txt",
        "C:/a.txt",
        "share/a.txt:x",
        "share\\a.txt",
        "share//a.txt",
        "share/./a",
        "share/a.",
        "share/a ",
        "share/nul",
        "share/COM1.txt",
        "bin/a.txt",
        "BIN/a.txt",
        "gdtdb/gdt.db",
        ".blackbird/a.txt",
        "share/raw/a.dll",
        "share/raw/a.EXE",
        "",
    ];
    for path in bad {
        assert!(check_path(path).is_err(), "{path}");
    }
}

#[test]
fn an_install_cut_off_part_way_is_undone_next_time() {
    let f = Fixture::new();
    f.put("texture_assets/a.png", "mine");
    f.put("texture_assets/b.png", "mine");
    let before = f.files();
    let names = ["share/raw/new.gsc", "texture_assets/a.png", "texture_assets/b.png"];
    let step = |(i, path): (usize, &&str)| Step {
        path: (*path).into(),
        from: (i > 0).then(|| hash_bytes(b"mine")),
        to: Some(hash_bytes(b"theirs")),
        touch: false,
    };
    let (mine, theirs) = (hash_bytes(b"mine"), hash_bytes(b"theirs"));
    let mut state = State::default();
    state.change = names.iter().enumerate().map(step).collect();
    let cut_off = || {
        state.save(&f.tools).unwrap();
        for path in names {
            fs::write(stored(&f.tools, path, &theirs), "theirs").unwrap();
        }
        // The first file is in place, the second is only put away, and the third wasn't reached.
        move_file(&stored(&f.tools, names[0], &theirs), &join(&f.tools, names[0])).unwrap();
        move_file(&join(&f.tools, names[1]), &stored(&f.tools, names[1], &mine)).unwrap();
    };
    cut_off();
    recover(&f.tools).unwrap();
    assert_eq!(f.files(), before);
    assert_eq!(f.leftovers(), 0);

    // Edited before Packages was opened again: neither edit is lost.
    cut_off();
    move_file(&stored(&f.tools, names[1], &theirs), &join(&f.tools, names[1])).unwrap();
    f.put(names[0], "edited");
    f.put(names[1], "edited");
    recover(&f.tools).unwrap();
    assert_eq!(f.get(names[0]).as_deref(), Some("edited"));
    assert_eq!(f.get(names[1]).as_deref(), Some("mine"));
    assert_eq!(f.get(".blackbird/backups/Edited/texture_assets/a.png").as_deref(), Some("edited"));
    assert_eq!(f.leftovers(), 0);

    // Saved before the package's version was put there.
    cut_off();
    f.put(names[1], "saved since");
    let backup = join(&f.tools, ".blackbird/backups/Edited-2/texture_assets/a.png");
    assert_eq!(recover(&f.tools).unwrap(), std::slice::from_ref(&backup));
    assert_eq!(f.get(names[1]).as_deref(), Some("mine"));
    assert_eq!(fs::read_to_string(&backup).unwrap(), "saved since");
    assert!(recover(&f.tools).unwrap().is_empty());
}

#[test]
fn a_file_saved_over_a_cut_off_removal_is_kept() {
    let f = Fixture::new();
    let (path, old) = ("texture_assets/camo.png", hash_bytes(b"old"));
    let step = Step { path: path.into(), from: Some(old.clone()), to: None, touch: false };
    let mut state = State::default();
    state.change = vec![step];
    state.save(&f.tools).unwrap();
    fs::write(stored(&f.tools, path, &old), "old").unwrap();
    f.put(path, "new work");
    let kept = recover(&f.tools).unwrap();
    assert_eq!(f.get(path).as_deref(), Some("old"));
    assert_eq!(fs::read_to_string(&kept[0]).unwrap(), "new work");
}

#[test]
fn a_package_that_changed_since_it_was_checked_isnt_installed() {
    let f = Fixture::new();
    let package = f.package("a", "1", &[("texture_assets/foo.png", "looked at")]);
    let reviewed = f.inspect(&package);
    f.package("a", "1", &[("texture_assets/foo.png", "something else")]);
    let now = f.changed(&reviewed, Prefer::Newest);
    assert_eq!(f.leftovers(), 0);
    assert!(matches!(f.confirm(&now, Prefer::Newest), Outcome::Installed(_)));
    assert_eq!(f.get("texture_assets/foo.png").as_deref(), Some("something else"));
}

#[test]
fn a_file_the_review_didnt_know_of_isnt_overwritten() {
    let f = Fixture::new();
    let path = "texture_assets/a.png";
    let package = f.pack("A", NEW, &[(path, "package"), (A, &gdt(&["shared=a", "own=1"]))]);
    let reviewed = f.inspect(&package);
    f.put(path, "mine");
    let reviewed = f.changed(&reviewed, Prefer::Newest);
    assert_eq!(reviewed.shared, [shared(path, true)]);
    // Still a conflict, but over newer work than the review was about.
    f.put(path, "mine, edited");
    let reviewed = f.changed(&reviewed, Prefer::Newest);
    f.put("source_data/mine.gdt", &gdt(&["shared=mine"]));
    let reviewed = f.changed(&reviewed, Prefer::Newest);
    assert_eq!(reviewed.duplicates.len(), 1);
    f.install(&f.pack("B", OLD, &[(B, &gdt(&["own=b"]))]));
    let reviewed = f.changed(&reviewed, Prefer::Package);
    // The choice of version isn't a change to what was reviewed.
    assert!(matches!(f.confirm(&reviewed, Prefer::Installed), Outcome::Installed(_)));
    assert_eq!(f.get(path).as_deref(), Some("mine, edited"));
}

#[test]
fn a_package_installed_again_isnt_removed_for_the_one_before() {
    let f = Fixture::new();
    let path = "texture_assets/a.png";
    let old = f.install(&f.pack("A", OLD, &[(path, "old")]));
    // As a Blackbird without the next id wrote it.
    let records = f.tools.join(".blackbird/packages/packages.json");
    let mut json: serde_json::Value = serde_json::from_slice(&fs::read(&records).unwrap()).unwrap();
    json.as_object_mut().unwrap().remove("next_id").unwrap();
    fs::write(&records, json.to_string()).unwrap();
    f.remove(&old);
    let new = f.install(&f.pack("A", NEW, &[(path, "new")]));
    assert_eq!((&old.name, &old.version, &old.files), (&new.name, &new.version, &new.files));
    let error = remove(&f.tools, &old).unwrap_err();
    assert!(format!("{error:#}").contains("isn't installed any more"), "{error:#}");
    assert_eq!(f.get(path).as_deref(), Some("new"));
}

#[test]
fn a_file_saved_while_a_change_runs_stops_it() {
    let f = Fixture::new();
    f.put("texture_assets/a.png", "looked at");
    f.put("texture_assets/b.png", "saved since");
    let removed = |path: &str| Step { path: path.into(), from: Some(hash_bytes(b"looked at")), to: None, touch: false };
    let (steps, before) = (vec![removed("texture_assets/a.png"), removed("texture_assets/b.png")], f.files());
    let error = commit(&f.tools, &State::default(), &State::default(), steps, || Ok(())).unwrap_err();
    assert!(format!("{error:#}").contains("b.png was changed while this ran"), "{error:#}");
    assert_eq!(f.files(), before);

    let _held = Lock::take(&f.tools).unwrap();
    assert!(Lock::take(&f.tools).is_err(), "one change at a time");
}

#[test]
fn the_newest_shared_file_wins_whatever_the_order() {
    let path = "share/raw/scripts/shared.gsc";
    for (first, second) in [(OLD, NEW), (NEW, OLD)] {
        for first_out in [true, false] {
            let f = Fixture::new();
            let text = |date| if date == NEW { "new" } else { "old" };
            let one = f.install(&f.pack("One", first, &[(path, text(first)), ("share/raw/one.gsc", "one")]));
            let two = f.pack("Two", second, &[(path, text(second)), ("share/raw/two.gsc", "two")]);
            assert_eq!(f.inspect(&two).shared, [shared(path, second == NEW)]);
            let two = f.install(&two);
            assert_eq!(f.get(path).as_deref(), Some("new"));
            let (out, stays) = if first_out { (&one, second) } else { (&two, first) };
            assert_eq!(f.remove(out), Removal::default());
            assert_eq!(f.get(path).as_deref(), Some(text(stays)));
            f.remove(if first_out { &two } else { &one });
            assert!(f.files().is_empty());
            assert_eq!(f.leftovers(), 0);
        }
    }
}

#[test]
fn the_choice_overrides_the_dates() {
    let path = "share/raw/shared.gsc";
    let f = Fixture::new();
    f.install(&f.pack("One", NEW, &[(path, "new")]));
    let two = f.pack("Two", OLD, &[(path, "old")]);
    let old = f.prefer(&two, Prefer::Package);
    assert_eq!(f.get(path).as_deref(), Some("old"));
    f.remove(&old);
    assert_eq!(f.get(path).as_deref(), Some("new"));
    f.prefer(&f.pack("Three", NEW + 1, &[(path, "newer")]), Prefer::Installed);
    assert_eq!(f.get(path).as_deref(), Some("new"));
}

#[test]
fn an_update_keeps_its_place_and_isnt_a_conflict() {
    let path = "share/raw/shared.gsc";
    let f = Fixture::new();
    f.install(&f.pack("One", OLD, &[(path, "one")]));
    f.install(&f.pack("Two", OLD + 5, &[(path, "two")]));
    let update = f.pack("Two", OLD + 1, &[(path, "two again")]);
    assert_eq!(f.inspect(&update).shared, []);
    let two = f.install(&update);
    assert_eq!(f.get(path).as_deref(), Some("two again"));
    f.remove(&two);
    assert_eq!(f.get(path).as_deref(), Some("one"));
}

#[test]
fn a_file_the_user_changed_last_stays() {
    let path = "share/raw/shared.gsc";
    let f = Fixture::new();
    let one = f.install(&f.pack("One", OLD, &[(path, "one")]));
    f.put(path, "edited");
    let two = f.install(&f.pack("Two", OLD + 1, &[(path, "two")]));
    assert_eq!(f.get(path).as_deref(), Some("edited"));
    f.remove(&one);
    f.remove(&two);
    assert_eq!(f.get(path).as_deref(), Some("edited"));

    // Deleted after an edit that a change has seen: the version it was made from isn't kept, and nothing needs it.
    f.put(path, "mine");
    let one = f.install(&f.pack("One", NEW, &[(path, "one")]));
    f.put(path, "edited");
    let two = f.prefer(&f.pack("Two", NEW, &[(path, "two")]), Prefer::Installed);
    fs::remove_file(join(&f.tools, path)).unwrap();
    f.remove(&two);
    f.remove(&one);
    assert_eq!(f.get(path).as_deref(), Some("mine"));
}

/// A GDT of materials, each `name=value`, or `name<parent=value` when derived.
fn gdt(assets: &[&str]) -> String {
    let asset = |a: &&str| {
        let (name, value) = a.split_once('=').unwrap();
        let header = match name.split_once('<') {
            Some((name, parent)) => format!("\"{name}\" [ \"{parent}\" ]"),
            None => format!("\"{name}\" ( \"material.gdf\" )"),
        };
        format!("\t{header}\r\n\t{{\r\n\t\t\"v\" \"{value}\"\r\n\t}}\r\n")
    };
    format!("{{\r\n{}}}\r\n", assets.iter().map(asset).collect::<String>())
}

const A: &str = "source_data/a.gdt";
const B: &str = "source_data/b.gdt";

#[test]
fn assets_two_packages_share_are_in_one_gdt() {
    for (first, second) in [(OLD, NEW), (NEW, OLD)] {
        let f = Fixture::new();
        let a = f.install(&f.pack("A", first, &[(A, &gdt(&["shared=a", "same=1", "own_a=1"]))]));
        let pack = f.pack("B", second, &[(B, &gdt(&["shared=b", "same=1", "own_b=1"]))]);
        let found = f.inspect(&pack);
        assert_eq!(found.shared, [shared("material shared", second == NEW)]);
        assert_eq!(found.duplicates, []);
        let b = f.install(&pack);
        let expected = if second == NEW {
            (gdt(&["own_a=1"]), gdt(&["shared=b", "same=1", "own_b=1"]))
        } else {
            (gdt(&["shared=a", "same=1", "own_a=1"]), gdt(&["own_b=1"]))
        };
        assert_eq!((f.get(A).unwrap(), f.get(B).unwrap()), expected);
        f.remove(&a);
        assert_eq!(f.get(A), None);
        assert_eq!(f.get(B).unwrap(), gdt(&["shared=b", "same=1", "own_b=1"]));
        f.remove(&b);
        assert!(f.files().is_empty());
        assert_eq!(f.leftovers(), 0);
    }
}

#[test]
fn the_review_names_the_asset_the_merge_uses() {
    // The package's other GDT is newer than what is installed, but the one with the shared asset isn't.
    for prefer in Prefer::ALL {
        let f = Fixture::new();
        f.install(&f.pack("First", OLD + 5000, &[(A, &gdt(&["shared=first"]))]));
        let second = f.zip(
            "Second",
            &[
                ("package.json", r#"{"name": "Second"}"#, OLD),
                (B, &gdt(&["shared=second"]), OLD),
                ("source_data/c.gdt", &gdt(&["other=1"]), NEW),
            ],
        );
        let reviewed = f.inspect(&second);
        assert_eq!(reviewed.shared, [shared("material shared", false)]);
        f.confirm(&reviewed, prefer);
        let is_second = f.get(B).unwrap().contains("second");
        assert_eq!(is_second, reviewed.shared[0].package_for.contains(&prefer), "{prefer:?}");
        assert_eq!(f.get(A).unwrap().contains("first"), !is_second, "{prefer:?}");
    }
}

#[test]
fn a_gdt_update_only_offers_the_choices_it_keeps() {
    for prefer in Prefer::ALL {
        let f = Fixture::new();
        f.put(A, &gdt(&["mine=1"]));
        f.install(&f.pack("First", OLD, &[(A, &gdt(&["below=first"]))]));
        f.install(&f.pack("Second", OLD + 5000, &[(A, &gdt(&["a=1"])), (B, &gdt(&["below=1", "above=1"]))]));
        f.install(&f.pack("Third", NEW, &[("source_data/c.gdt", &gdt(&["above=third"]))]));
        let update = f.pack("Second", OLD + 5000, &[(B, &gdt(&["below=2", "above=2"]))]);
        let reviewed = f.inspect(&update);
        assert_eq!(reviewed.shared, [shared("material above", false)]);
        f.confirm(&reviewed, prefer);
        let expected = if prefer == Prefer::Package { gdt(&["below=2", "above=2"]) } else { gdt(&["below=2"]) };
        assert_eq!(f.get(B).unwrap(), expected, "{prefer:?}");
    }

    // The update leaves the user's GDT to them, so its own copy of their asset is never used.
    let f = Fixture::new();
    f.put(A, &gdt(&["mine=1"]));
    f.install(&f.pack("Pack", NEW, &[(A, &gdt(&["a=1"]))]));
    let update = f.pack("Pack", NEW, &[(B, &gdt(&["mine=2", "b=1"]))]);
    assert_eq!(f.inspect(&update).shared, []);
    f.prefer(&update, Prefer::Package);
    assert_eq!((f.get(A).unwrap(), f.get(B).unwrap()), (gdt(&["mine=1"]), gdt(&["b=1"])));
}

#[test]
fn gdts_with_the_same_path_are_merged() {
    let f = Fixture::new();
    f.put(A, &gdt(&["shared=mine", "mine=1"]));
    let before = f.files();
    let one = f.install(&f.pack("One", NEW, &[(A, &gdt(&["shared=one", "one=1"]))]));
    let two = f.install(&f.pack("Two", OLD, &[(A, &gdt(&["shared=two", "two=1"]))]));
    assert_eq!(f.get(A).unwrap(), gdt(&["shared=one", "one=1", "two=1", "mine=1"]));
    f.remove(&one);
    assert_eq!(f.get(A).unwrap(), gdt(&["shared=mine", "mine=1", "two=1"]));
    assert_eq!(f.remove(&two), Removal::default());
    assert_eq!(f.files(), before);
}

#[test]
fn derived_assets_follow_their_parent() {
    let f = Fixture::new();
    f.install(&f.pack("A", NEW, &[(A, &gdt(&["base=new", "x<base=1"]))]));
    let b = gdt(&["other=1", "base=old", "x<base=1", "y<base=1", "z<y=1"]);
    let pack = f.install(&f.pack("B", OLD, &[(B, &b)]));
    assert_eq!(f.get(A).unwrap(), gdt(&["base=new", "x<base=1", "y<base=1", "z<y=1"]));
    assert_eq!(f.get(B).unwrap(), gdt(&["other=1"]));
    f.remove(&installed(&f.tools).unwrap()[0]);
    assert_eq!(f.get(B).unwrap(), b);
    f.remove(&pack);
    assert!(f.files().is_empty());

    // Also when another package's version of one in the middle of the chain doesn't derive from anything.
    let chain = gdt(&["base=1", "x<base=1", "y<x=1", "z<y=1"]);
    f.install(&f.pack("A", OLD, &[(A, &chain)]));
    let b = f.prefer(&f.pack("B", NEW, &[(B, &gdt(&["x=2"]))]), Prefer::Package);
    assert_eq!((f.get(A).unwrap(), f.get(B).unwrap()), (gdt(&["base=1"]), gdt(&["x=2", "y<x=1", "z<y=1"])));
    f.remove(&b);
    assert_eq!(f.files(), [(A.to_string(), chain)]);
}

#[test]
fn a_replaced_parent_stays_before_what_derives_from_it() {
    let f = Fixture::new();
    f.install(&f.pack("One", OLD, &[(A, &gdt(&["base=old", "x<base=1"]))]));
    f.install(&f.pack("Two", NEW, &[(A, &gdt(&["two=1", "base=new", "w<base=1"]))]));
    assert_eq!(f.get(A).unwrap(), gdt(&["two=1", "base=new", "w<base=1", "x<base=1"]));
}

#[test]
fn assets_in_the_users_gdts_are_left_out_with_their_whole_family() {
    let f = Fixture::new();
    f.put("source_data/mine.gdt", &gdt(&["shared=mine", "base=1", "x<base=1"]));
    let pack = f.pack("A", NEW, &[(A, &gdt(&["shared=a", "base=1", "x<base=1", "y<base=1", "own=1"]))]);
    let left_out: Vec<_> =
        f.inspect(&pack).duplicates.into_iter().map(|d| (d.name, !d.left_out_for.is_empty())).collect();
    assert_eq!(left_out, [("base".into(), false), ("shared".into(), true), ("x".into(), false)]);
    let reviewed = f.inspect(&pack);
    // One that can't be read stops both, rather than count as one without these assets.
    let mine = join(&f.tools, "source_data/mine.gdt");
    let open = fs::OpenOptions::new().read(true).share_mode(0).open(&mine).unwrap();
    assert!(f.error(&pack).contains("mine.gdt"));
    let error = install(&f.tools, &reviewed, Prefer::Newest, &Activity::default()).unwrap_err();
    assert!(format!("{error:#}").contains("mine.gdt"), "{error:#}");
    drop(open);
    assert_eq!(f.get(A), None);
    let a = f.install(&pack);
    assert_eq!(f.get(A).unwrap(), gdt(&["base=1", "x<base=1", "y<base=1", "own=1"]));
    f.install(&f.pack("B", NEW, &[(B, &gdt(&["b=1"]))]));
    assert_eq!(f.get(A).unwrap(), gdt(&["base=1", "x<base=1", "y<base=1", "own=1"]));
    f.remove(&a);
    assert_eq!(f.get("source_data/mine.gdt").unwrap(), gdt(&["shared=mine", "base=1", "x<base=1"]));
}

#[test]
fn an_asset_the_users_gdt_no_longer_has_comes_back() {
    for user_keeps_theirs in [true, false] {
        let f = Fixture::new();
        f.put("source_data/mine.gdt", &gdt(&["base=mine", "keep=mine"]));
        let one = f.install(&f.pack("One", OLD, &[(A, &gdt(&["base=one"]))]));
        assert_eq!(f.get(A).unwrap(), gdt(&[]));
        let two = f.install(&f.pack("Two", NEW, &[(B, &gdt(&["base=two", "x<base=two"]))]));
        if !user_keeps_theirs {
            f.put("source_data/mine.gdt", &gdt(&["keep=mine"]));
        }
        f.remove(&two);
        assert_eq!(f.get(A).unwrap(), if user_keeps_theirs { gdt(&[]) } else { gdt(&["base=one"]) });
        f.remove(&one);
        assert_eq!(f.files().len(), 1);
    }
}

#[test]
fn the_review_says_which_choices_leave_an_asset_out() {
    for prefer in Prefer::ALL {
        let f = Fixture::new();
        f.put("source_data/mine.gdt", &gdt(&["x=mine"]));
        let chain = gdt(&["base=1", "x<base=1"]);
        f.install(&f.pack("One", OLD, &[(A, &chain)]));
        let reviewed = f.inspect(&f.pack("Two", NEW, &[(B, &gdt(&["x=2"]))]));
        f.confirm(&reviewed, prefer);
        let is_left_out = reviewed.duplicates[0].left_out_for.contains(&prefer);
        assert_eq!(is_left_out, prefer != Prefer::Installed);
        assert_eq!(f.get(A).unwrap(), if is_left_out { gdt(&["base=1"]) } else { chain });
        assert_eq!(f.get(B).unwrap(), gdt(&[]));
    }
}

#[test]
fn assets_the_user_changed_are_kept() {
    let f = Fixture::new();
    let a = f.install(&f.pack("A", OLD, &[(A, &gdt(&["shared=a", "plain=1", "gone=1"]))]));
    f.put(A, &gdt(&["shared=edited", "plain=1", "added=1"]));
    let pack = f.pack("B", NEW, &[(B, &gdt(&["shared=b", "plain=2", "own_b=1"]))]);
    let b = f.prefer(&pack, Prefer::Package);
    assert_eq!(f.get(A).unwrap(), gdt(&["shared=edited", "added=1"]));
    assert_eq!(f.get(B).unwrap(), gdt(&["plain=2", "own_b=1"]));
    assert_eq!(f.remove(&a).kept, [A]);
    assert_eq!(f.get(A).unwrap(), gdt(&["shared=edited", "added=1"]));
    assert_eq!(f.get(B).unwrap(), gdt(&["plain=2", "own_b=1"]));
    assert_eq!(f.remove(&b), Removal::default());
    assert_eq!(f.files(), [(A.to_string(), gdt(&["shared=edited", "added=1"]))]);
}

#[test]
fn a_changed_asset_doesnt_hold_back_its_parent() {
    let f = Fixture::new();
    let c = "source_data/c.gdt";
    f.install(&f.pack("Pack", OLD, &[(A, &gdt(&["base=1", "x<base=1"])), (c, &gdt(&["c=1"]))]));
    f.put(A, &gdt(&["base=1", "x<base=mine"]));
    let update = f.pack("Pack", OLD, &[(A, &gdt(&["base=2", "x<base=2"])), (c, &gdt(&["c=1"]))]);
    let reviewed = f.inspect(&update);
    let edits: Vec<_> = reviewed.duplicates.iter().map(|d| (d.name.as_str(), d.left_out_for.as_slice())).collect();
    assert_eq!(edits, [("x", Prefer::ALL.as_slice())]);
    f.confirm(&reviewed, Prefer::Package);
    assert_eq!(f.get(A).unwrap(), gdt(&["base=2", "x<base=mine"]));

    // The edit goes along when the parent moves to another GDT, and can be deleted there.
    let moved = f.pack("Pack", OLD, &[(A, &gdt(&["a=1"])), (c, &gdt(&["base=3", "x<base=3"]))]);
    let pack = f.install(&moved);
    assert_eq!((f.get(A).unwrap(), f.get(c).unwrap()), (gdt(&["a=1"]), gdt(&["base=3", "x<base=mine"])));
    f.put(A, &gdt(&["a=1", "added=1"]));
    f.remove(&pack);
    assert_eq!((f.get(A).unwrap(), f.get(c).unwrap()), (gdt(&["added=1"]), gdt(&["base=3", "x<base=mine"])));
}

#[test]
fn a_changed_asset_keeps_its_parent_when_they_swap() {
    let f = Fixture::new();
    f.install(&f.pack("Pack", OLD, &[(A, &gdt(&["base=1", "x<base=1", "other=1"]))]));
    f.put(A, &gdt(&["base=1", "x<base=mine", "other=mine"]));
    // Its new parent is another asset the user changed, which comes after it.
    f.install(&f.pack("Pack", OLD, &[(A, &gdt(&["other=2", "base<other=2", "x<base=2"]))]));
    assert_eq!(f.get(A).unwrap(), gdt(&["other=mine", "base<other=2", "x<base=mine"]));
    f.install(&f.pack("Pack", OLD, &[(A, &gdt(&["x=3", "base<x=3", "other=3"]))]));
    assert_eq!(f.get(A).unwrap(), gdt(&["other=mine", "base<other=2", "x<base=mine"]));
}

#[test]
fn assets_the_user_deleted_stay_deleted() {
    let f = Fixture::new();
    f.put(A, &gdt(&["mine=1", "old=1", "base=1", "x<base=1"]));
    let a = f.install(&f.pack("A", NEW, &[(A, &gdt(&["shared=a", "theirs=1"]))]));
    let b = f.install(&f.pack("B", OLD, &[(B, &gdt(&["shared=b", "own_b=1"]))]));
    f.put(A, &gdt(&["mine=changed", "theirs=1"]));
    // Remembered by a change that has nothing to do with them.
    let c = f.install(&f.pack("C", NEW, &[("source_data/c.gdt", &gdt(&["c=1"]))]));
    f.remove(&c);
    assert_eq!(f.remove(&a).kept, [A]);
    assert_eq!((f.get(A).unwrap(), f.get(B).unwrap()), (gdt(&["mine=changed"]), gdt(&["own_b=1"])));
    f.remove(&b);
    assert_eq!(f.files(), [(A.to_string(), gdt(&["mine=changed"]))]);
}

#[test]
fn a_gdt_the_user_deleted_stays_deleted() {
    let f = Fixture::new();
    f.put(A, &gdt(&["mine=1"]));
    let a = f.install(&f.pack("A", NEW, &[(A, &gdt(&["shared=a", "own_a=1"]))]));
    f.install(&f.pack("B", OLD, &[(B, &gdt(&["shared=b"]))]));
    fs::remove_file(join(&f.tools, A)).unwrap();
    // The other package's GDT gets its own copy back.
    f.install(&f.pack("C", NEW, &[("source_data/c.gdt", &gdt(&["c=1"]))]));
    assert_eq!((f.get(A), f.get(B)), (None, Some(gdt(&["shared=b"]))));
    f.remove(&a);
    assert_eq!((f.get(A), f.get(B)), (None, Some(gdt(&["shared=b"]))));
}

#[test]
fn a_gdt_saved_again_without_changes_is_left_alone() {
    let f = Fixture::new();
    f.install(&f.pack("A", OLD, &[(A, &gdt(&["a=1", "b=1"]))]));
    let saved = gdt(&["b=1", "a=1"]).replace('\t', "    ");
    f.put(A, &saved);
    let b = f.install(&f.pack("B", NEW, &[(B, &gdt(&["c=1"]))]));
    f.remove(&b);
    assert_eq!(f.get(A).unwrap(), saved);
}

#[test]
fn a_gdt_the_user_emptied_stays_empty() {
    let f = Fixture::new();
    let a = f.install(&f.pack("A", OLD, &[(A, &gdt(&["a=1"]))]));
    f.put(A, "{\r\n}\r\n");
    f.install(&f.pack("B", NEW, &[(B, &gdt(&["b=1"]))]));
    assert_eq!(f.get(A).as_deref(), Some("{\r\n}\r\n"));
    f.remove(&a);
    assert_eq!(f.get(A), None);
}

#[test]
fn missing_records_stop_everything() {
    let f = Fixture::new();
    f.put("texture_assets/a.png", "mine");
    f.install(&f.package("Pack", "1", &[("texture_assets/a.png", "theirs")]));
    fs::remove_file(f.tools.join(".blackbird/packages/packages.json")).unwrap();
    assert!(recover(&f.tools).is_err());
    assert_eq!(f.leftovers(), 1);
}
