//! A project's runtime modules as they are on disk: the installed ones, what Dragon left in the project on its last
//! link, and where the request for the next link goes. The rules are bb-core's and bb-modules'.

use std::path::{Path, PathBuf};

use bb_core::build::dragon;
use bb_core::build::modules::{Deployed, ProjectModules};
use bb_core::build::plan::DragonSetup;
use bb_modules::ContributionCatalogue;
use bb_settings::ProjectSettings;
use bo3::project::{Project, ProjectKind};
use sha2::{Digest as _, Sha256};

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

/// Whether BO3 Mod Tools Setup is changing the Mod Tools right now.
pub fn is_setup_busy() -> bool {
    local_dir().is_some_and(|local| bb_modules::Manager::is_setup_busy(&local))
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

/// Whether the installed Dragon can take out what an earlier link left, asked when no module is installed.
pub fn can_remove(deployed: &Deployed, install: &Install) -> bool {
    deployed.modules && takes_modules(&with_dragon(ContributionCatalogue::default(), install))
}

fn takes_modules(catalogue: &ContributionCatalogue) -> bool {
    catalogue.capabilities.contains("link.runtime-modules@1")
}

/// Dragon as the plan sees it: `exe` is the one that exists.
pub fn dragon_setup<'a>(use_dragon: bool, exe: Option<&'a str>, catalogue: &ContributionCatalogue) -> DragonSetup<'a> {
    DragonSetup { use_dragon, exe, runtime_modules: takes_modules(catalogue) }
}

/// A project's modules with what is in its output from earlier links, and where its request to Dragon goes. The
/// request's name comes from what it says, so a command keeps meaning what it did when it was planned or copied.
pub fn for_link(
    catalogue: &ContributionCatalogue,
    context: bb_modules::Context<'_>,
    project: &Project,
    install: &Install,
) -> ProjectModules {
    let mut modules = catalogue.resolve(context);
    modules.deployed = bb_fsops::linker_lock::deployed(&project.path);
    if let Some(request) = modules.request(&install.tools) {
        let hash = format!("{:x}", Sha256::digest(request.as_bytes()));
        let key = crate::logs::safe_file_name(project.key().as_str());
        let file = format!("{key}-{}.json", hash.get(..12).unwrap_or_default());
        modules.request_path = crate::logs::data_dir().join("modules").join(file).to_string_lossy().into_owned();
    }
    modules
}
