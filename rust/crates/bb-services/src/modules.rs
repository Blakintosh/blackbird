//! A project's runtime modules as they are on disk: the installed ones, what Dragon left in the project on its last
//! link, and where the request for the next link goes. The rules are bb-core's and bb-modules'.

use std::path::{Path, PathBuf};

use bb_core::build::dragon;
use bb_core::build::modules::Deployed;
use bb_core::build::plan::DragonSetup;
use bb_modules::ContributionCatalogue;
use bb_settings::ProjectSettings;
use bo3::project::{Project, ProjectKind};
use serde_json::Value;

use crate::build_inputs::{Install, dragon_exe, launch_config};

/// The installed modules, with what the installed Dragon can do for them. With none installed Dragon isn't asked.
pub fn catalogue(install: &Install) -> ContributionCatalogue {
    let catalogue = installed(install);
    if catalogue.installed.is_empty() { catalogue } else { with_dragon(catalogue, install) }
}

/// [`catalogue`] for installing modules, which asks Dragon even before there are any.
pub fn catalogue_for_setup(install: &Install) -> ContributionCatalogue {
    with_dragon(installed(install), install)
}

/// The installed modules as declared, without asking Dragon what it can do.
pub fn installed(install: &Install) -> ContributionCatalogue {
    local_dir().map(|local| ContributionCatalogue::load(&local, Path::new(&install.tools))).unwrap_or_default()
}

/// The folder that holds `BO3ModTools`: `%LOCALAPPDATA%`, or the data folder when `BLACKBIRD_DATA_DIR` sets it (as
/// the components registry does), so a test's modules are its own.
pub fn local_dir() -> Option<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    set("BLACKBIRD_DATA_DIR").or_else(|| set("LOCALAPPDATA"))
}

fn with_dragon(mut catalogue: ContributionCatalogue, install: &Install) -> ContributionCatalogue {
    if let Some(exe) = dragon_exe(install)
        && let Some(info) =
            crate::dragon_probe::probe_dragon(&exe, &dragon::install_environment(&install.game, &install.tools)).info
    {
        catalogue.add_dragon(&info);
    }
    catalogue
}

pub fn context(kind: ProjectKind, ps: &ProjectSettings) -> bb_modules::Context<'_> {
    bb_modules::Context {
        kind: match kind {
            ProjectKind::Map => bb_modules::ProjectKind::Map,
            ProjectKind::Mod => bb_modules::ProjectKind::Mod,
        },
        ship: launch_config(ps) == bb_core::dvars::LaunchConfig::Ship,
        settings: &ps.module_settings,
    }
}

/// Dragon as the plan sees it: `exe` is the one that exists.
pub fn dragon_setup<'a>(use_dragon: bool, exe: Option<&'a str>, catalogue: &ContributionCatalogue) -> DragonSetup<'a> {
    let runtime_modules = catalogue.capabilities.contains("link.runtime-modules@1");
    DragonSetup { use_dragon, exe, runtime_modules }
}

/// What `linker.lock` says Dragon put in the project's output folders, and which development files are still there.
pub fn deployed(project: &Path) -> Deployed {
    let lock = std::fs::read(project.join("linker.lock")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let Some(files) = lock.as_ref().and_then(|l| l["deployed"]["files"].as_array()) else { return Deployed::default() };
    let left = |f: &&Value| {
        let zone = f["zone"].as_str().map_or_else(|| project.join("zone"), Into::into);
        f["dev_only"] == true && f["file"].as_str().is_some_and(|name| zone.join(name).is_file())
    };
    Deployed {
        // A record without a module belongs to another of Dragon's features.
        any: files.iter().any(|f| f["module"].is_string()),
        dev_only: files.iter().filter(left).filter_map(|f| f["file"].as_str()).map(str::to_string).collect(),
    }
}

/// Where a project's request to Dragon is written: one file per project, rewritten by each link.
pub fn request_path(project: &Project) -> String {
    let key = project.key().to_string();
    let file = format!("{}.json", crate::logs::safe_file_name(&key));
    crate::logs::data_dir().join("modules").join(file).to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deployed_reads_what_dragon_recorded_and_what_is_still_there() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(deployed(dir.path()), Deployed::default());
        let zone = dir.path().join("zone");
        std::fs::create_dir_all(&zone).unwrap();
        std::fs::write(zone.join("livewire.dll"), b"MZ").unwrap();
        let file = |name: &str, dev: bool| serde_json::json!({"module":"M","file":name,"zone":zone,"dev_only":dev});
        let lock = serde_json::json!({"deployed":{"files":[
            file("livewire.dll", true), file("gone.dll", true), file("weapon_tech.dll", false)
        ]}});
        std::fs::write(dir.path().join("linker.lock"), lock.to_string()).unwrap();
        assert_eq!(deployed(dir.path()), Deployed { any: true, dev_only: vec!["livewire.dll".into()] });
    }
}
