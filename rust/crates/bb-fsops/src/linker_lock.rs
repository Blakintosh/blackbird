//! `linker.lock`, where Dragon records the files it put in a project's `zone` folder. Dragon owns the file: Blackbird
//! reads it, and moves its folders along with a project that is renamed or copied.

use std::io;
use std::path::Path;

use bb_core::build::modules::Deployed;
use serde_json::Value;

pub const FILE_NAME: &str = "linker.lock";

/// What Dragon left in the project's output that is still there.
#[must_use]
pub fn deployed(project: &Path) -> Deployed {
    let lock = match std::fs::read(project.join(FILE_NAME)) {
        Ok(bytes) => serde_json::from_slice::<Value>(&bytes).ok().filter(Value::is_object),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Deployed::default(),
        Err(_) => None,
    };
    let Some(lock) = lock else { return Deployed { unreadable: true, ..Deployed::default() } };
    let mut found = Deployed::default();
    for file in lock["deployed"]["files"].as_array().into_iter().flatten() {
        // A record without a module belongs to another of Dragon's features.
        let (module, dev) = (file["module"].is_string(), file["dev_only"] == true);
        found.modules |= module;
        // The folder that is published, whichever one the record names: a project moved by hand keeps its old paths.
        let Some(name) = file["file"].as_str().filter(|name| project.join("zone").join(name).is_file()) else {
            continue;
        };
        if module && file["user"] != true || dev {
            found.left.push(name.to_owned());
        }
        if dev {
            found.dev_only.push(name.to_owned());
        }
    }
    found
}

/// The lock with every folder under `old` moved under `new`, or `None` when there is nothing to change.
pub(crate) fn rebased(lock: &[u8], old: &Path, new: &Path) -> Option<Vec<u8>> {
    let mut lock: Value = serde_json::from_slice(lock).ok()?;
    let mut changed = false;
    for file in lock["deployed"].get_mut("files")?.as_array_mut()? {
        if let Some(zone) = file.get_mut("zone")
            && let Some(moved) = zone.as_str().and_then(|zone| moved(zone, old, new))
        {
            *zone = Value::String(moved);
            changed = true;
        }
    }
    changed.then(|| serde_json::to_vec_pretty(&lock).ok()).flatten()
}

fn moved(path: &str, old: &Path, new: &Path) -> Option<String> {
    let plain = |p: &str| p.replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase();
    let old = plain(&old.to_string_lossy());
    let inside = plain(path).strip_prefix(&old).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'));
    inside.then(|| format!("{}{}", new.display(), path.get(old.len()..).unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_left_is_what_the_zone_folder_still_has() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(deployed(dir.path()), Deployed::default());
        let zone = dir.path().join("zone");
        std::fs::create_dir_all(&zone).unwrap();
        for name in ["livewire.dll", "weapon_tech.dll", "weapon_tech.cfg"] {
            std::fs::write(zone.join(name), b"MZ").unwrap();
        }
        let file = |name: &str, dev: bool, user: bool| serde_json::json!({"module":"M","file":name,"zone":r"D:\moved since\zone","dev_only":dev,"user":user});
        let lock = serde_json::json!({"deployed":{"files":[
            file("livewire.dll", true, false), file("gone.dll", true, false), file("weapon_tech.dll", false, false),
            file("weapon_tech.cfg", false, true)
        ]}});
        std::fs::write(dir.path().join(FILE_NAME), lock.to_string()).unwrap();
        assert_eq!(
            deployed(dir.path()),
            Deployed {
                modules: true,
                left: vec!["livewire.dll".into(), "weapon_tech.dll".into()],
                dev_only: vec!["livewire.dll".into()],
                unreadable: false,
            }
        );
        std::fs::write(dir.path().join(FILE_NAME), "{ cut off").unwrap();
        assert!(deployed(dir.path()).unreadable);
    }

    #[test]
    fn only_folders_inside_the_project_move() {
        let lock = serde_json::json!({"deployed":{"files":[
            {"zone": r"C:\BO3\usermaps\ZM_old\zone"}, {"zone": "C:/BO3/usermaps/zm_old/zone"},
            {"zone": r"C:\BO3\usermaps\zm_older\zone"}, {"zone": r"D:\mirror\zone"}, {}
        ]}});
        let (old, new) = (Path::new(r"C:\BO3\usermaps\zm_old"), Path::new(r"C:\BO3\usermaps\zm_new"));
        let moved: Value = serde_json::from_slice(&rebased(lock.to_string().as_bytes(), old, new).unwrap()).unwrap();
        let zones: Vec<_> = (0..5).map(|i| moved["deployed"]["files"][i]["zone"].as_str()).collect();
        assert_eq!(
            zones,
            [
                Some(r"C:\BO3\usermaps\zm_new\zone"),
                Some(r"C:\BO3\usermaps\zm_new/zone"),
                Some(r"C:\BO3\usermaps\zm_older\zone"),
                Some(r"D:\mirror\zone"),
                None
            ]
        );
        assert_eq!(rebased(b"{}", old, new), None);
    }
}
