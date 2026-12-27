use std::fs;
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

use super::*;
use crate::archive::{check_path, join};
use crate::receipt::{Before, InstalledFile, Receipt, all};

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
        let mut tar = tar::Builder::new(Vec::new());
        for (path, text) in files {
            let mut header = tar::Header::new_ustar();
            header.set_size(text.len() as u64);
            header.set_mode(0o644);
            tar.append_data(&mut header, path, text.as_bytes()).unwrap();
        }
        let path = self.folder.path().join(format!("{name}.harvest"));
        let mut stream = zstd::Encoder::new(fs::File::create(&path).unwrap(), 3).unwrap();
        stream.include_checksum(true).unwrap();
        stream.write_all(&tar.into_inner().unwrap()).unwrap();
        stream.finish().unwrap();
        path
    }

    fn install(&self, package: &Path) -> Receipt {
        install(&self.tools, package, &Activity::default()).unwrap().receipt
    }

    fn error(&self, package: &Path) -> String {
        format!("{:#}", install(&self.tools, package, &Activity::default()).unwrap_err())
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
        fs::read_dir(self.tools.join(".blackbird/packages")).map_or(0, |d| d.count())
    }
}

#[test]
fn inspecting_says_what_would_change_and_changes_nothing() {
    let f = Fixture::new();
    f.put("texture_assets/same.png", "same");
    f.put("texture_assets/other.png", "mine");
    let before = f.files();
    let files = [("texture_assets/same.png", "same"), ("texture_assets/other.png", "theirs"), ("share/raw/new.gsc", "new")];
    let found = inspect(&f.tools, &f.package("Lickers", "1.2", &files), &Activity::default()).unwrap();
    assert_eq!((found.info.name.as_str(), found.info.version.as_deref()), ("Lickers", Some("1.2")));
    assert_eq!(found.readme.as_deref(), Some("# Read me"));
    assert_eq!(found.license, None);
    assert_eq!(found.files.iter().map(|x| x.state).collect::<Vec<_>>(), [FileState::Same, FileState::Replaces, FileState::New]);
    assert_eq!(found.installed, None);
    assert_eq!(f.files(), before);
    assert_eq!(f.leftovers(), 0);
}

#[test]
fn inspecting_lists_assets_another_gdt_defines() {
    let f = Fixture::new();
    f.put("source_data/mine.gdt", "{\n\t\"mtl_blood\" ( \"material.gdf\" )\n\t{\n\t}\n\t\"other\" ( \"material.gdf\" )\n\t{\n\t}\n}");
    f.put("source_data/pack.gdt", "{\n\t\"mtl_own\" ( \"material.gdf\" )\n\t{\n\t}\n}");
    let gdt = "{\n\t\"MTL_blood\" ( \"material.gdf\" )\n\t{\n\t}\n\t\"mtl_own\" ( \"material.gdf\" )\n\t{\n\t}\n\t\"mtl_blood\" ( \"image.gdf\" )\n\t{\n\t}\n}";
    let found = inspect(&f.tools, &f.package("Pack", "1", &[("source_data/pack.gdt", gdt)]), &Activity::default()).unwrap();
    let expected = Duplicate { kind: "material".into(), name: "MTL_blood".into(), file: "source_data/mine.gdt".into() };
    assert_eq!(found.duplicates, [expected]);
}

#[test]
fn removing_puts_back_what_was_there() {
    let f = Fixture::new();
    f.put("texture_assets/same.png", "same");
    f.put("texture_assets/other.png", "mine");
    let before = f.files();
    let files = [("texture_assets/same.png", "same"), ("texture_assets/other.png", "theirs"), ("share/raw/deep/new.gsc", "new")];
    let receipt = f.install(&f.package("Lickers", "1", &files));
    assert_eq!(f.get("texture_assets/other.png").as_deref(), Some("theirs"));
    assert_eq!(f.get("share/raw/deep/new.gsc").as_deref(), Some("new"));
    assert_eq!(f.get("README.md"), None);
    assert_eq!(installed(&f.tools), std::slice::from_ref(&receipt));
    assert!(!receipt.folder.join("files").exists());
    assert_eq!(remove(&f.tools, &receipt.folder).unwrap(), Removal::default());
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
    let receipt = f.install(&second);
    assert_eq!(f.get("texture_assets/a.png").as_deref(), Some("v2"));
    assert_eq!(f.get("texture_assets/old.png"), None);
    assert_eq!(installed(&f.tools).len(), 1);
    remove(&f.tools, &receipt.folder).unwrap();
    assert_eq!(f.files(), before);
}

#[test]
fn reinstalling_the_same_package_can_still_be_removed() {
    let f = Fixture::new();
    f.put("texture_assets/a.png", "mine");
    let before = f.files();
    let package = f.package("Pack", "1", &[("texture_assets/a.png", "v1"), ("texture_assets/b.png", "v1")]);
    f.install(&package);
    let receipt = f.install(&package);
    assert_eq!(installed(&f.tools).len(), 1);
    remove(&f.tools, &receipt.folder).unwrap();
    assert_eq!(f.files(), before);
}

#[test]
fn packages_that_share_files_can_be_removed_in_any_order() {
    for (second, first_out) in [("shared", 0), ("shared", 1), ("changed", 0), ("changed", 1)] {
        let f = Fixture::new();
        f.put("texture_assets/original.png", "mine");
        let before = f.files();
        let one = f.install(&f.package("One", "1", &[("texture_assets/original.png", "shared"), ("texture_assets/x.png", "shared")]));
        let two = f.install(&f.package("Two", "1", &[("texture_assets/original.png", second), ("texture_assets/x.png", second)]));
        let (out, stays) = if first_out == 0 { (&one, second) } else { (&two, "shared") };
        remove(&f.tools, &out.folder).unwrap();
        assert_eq!(f.get("texture_assets/original.png").as_deref(), Some(stays));
        assert_eq!(f.get("texture_assets/x.png").as_deref(), Some(stays));
        let left = installed(&f.tools).remove(0);
        remove(&f.tools, &left.folder).unwrap();
        assert_eq!(f.files(), before, "{second}, removing {first_out} first");
        assert_eq!(f.leftovers(), 0);
    }
}

#[test]
fn files_changed_since_are_kept_with_their_originals() {
    let f = Fixture::new();
    f.put("texture_assets/a.png", "mine");
    let receipt = f.install(&f.package("Pack", "1", &[("texture_assets/a.png", "theirs"), ("texture_assets/b.png", "theirs")]));
    f.put("texture_assets/a.png", "edited");
    f.put("texture_assets/b.png", "edited");
    let removal = remove(&f.tools, &receipt.folder).unwrap();
    assert_eq!(removal.kept, ["texture_assets/a.png", "texture_assets/b.png"]);
    assert_eq!(f.get("texture_assets/a.png").as_deref(), Some("edited"));
    assert_eq!(fs::read_to_string(removal.backups.unwrap().join("texture_assets/a.png")).unwrap(), "mine");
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
    assert!(f.error(&package).contains("Nothing was installed"));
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

    let damaged = f.folder.path().join("damaged.harvest");
    fs::write(&damaged, &bytes[..bytes.len() - 6]).unwrap();
    assert!(f.error(&damaged).contains("damaged"));
    let mut flipped = bytes.clone();
    *flipped.last_mut().unwrap() ^= 0xff;
    fs::write(&damaged, flipped).unwrap();
    assert!(f.error(&damaged).contains("damaged"));
    fs::write(&damaged, "not a package").unwrap();
    assert!(f.error(&damaged).contains("isn't a package"));

    let activity = Activity::default();
    activity.cancel();
    assert!(install(&f.tools, &package, &activity).is_err());
    assert_eq!(f.files(), before);
    assert_eq!(f.leftovers(), 0);
}

#[test]
fn packages_need_a_name_and_something_to_install() {
    let f = Fixture::new();
    assert!(f.error(&f.raw("a", &[("share/x.txt", "x")])).contains("no package.json"));
    assert!(f.error(&f.raw("b", &[("package.json", "{\"version\": \"1\"}"), ("share/x.txt", "x")])).contains("no name"));
    assert!(f.error(&f.raw("c", &[("package.json", "{\"name\": \"C\"}"), ("notes.txt", "x")])).contains("nothing to install"));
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
        "../a.txt", "share/../../a.txt", "/share/a.txt", "C:/a.txt", "share/a.txt:x", "share\\a.txt", "share//a.txt", "share/./a",
        "share/a.", "share/a ", "share/nul", "share/COM1.txt", "bin/a.txt", "BIN/a.txt", "gdtdb/gdt.db", ".blackbird/a.txt",
        "share/raw/a.dll", "share/raw/a.EXE", "",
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
    let folder = f.tools.join(".blackbird/packages/0001-cut");
    let names = ["share/raw/new.gsc", "texture_assets/a.png", "texture_assets/b.png"];
    let files = names.iter().enumerate().map(|(i, path)| InstalledFile {
        path: (*path).into(),
        sha256: String::new(),
        before: if i == 0 { Before::Nothing } else { Before::Backup },
    });
    let receipt = Receipt::new(folder.clone(), &PackageInfo { name: "Cut".into(), ..Default::default() }, files.collect());
    // The first file is in place, the second is only backed up, and the third wasn't reached.
    for path in names {
        let staged = receipt.staged(path);
        fs::create_dir_all(staged.parent().unwrap()).unwrap();
        fs::write(staged, "theirs").unwrap();
    }
    receipt.save().unwrap();
    crate::install::move_file(&receipt.staged(names[0]), &join(&f.tools, names[0])).unwrap();
    crate::install::move_file(&join(&f.tools, names[1]), &receipt.backup(names[1])).unwrap();
    assert!(installed(&f.tools).is_empty());

    f.install(&f.package("Next", "1", &[("share/raw/next.gsc", "next")]));
    assert_eq!(all(&f.tools).len(), 1);
    assert!(!folder.exists() || installed(&f.tools)[0].name == "Next");
    remove(&f.tools, &installed(&f.tools)[0].folder).unwrap();
    assert_eq!(f.files(), before);
}
