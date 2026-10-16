//! Reading what a build needs from settings and disk, and handing it to bb-core's planner (BB-BUILD-01..08,
//! BB-GAME-01/05/08, BB-RUNMAP-05). Nothing here decides a rule: it gathers inputs.

use bb_core::build::dragon::{self, OVERRIDE_VARIABLE};
use bb_core::build::lang::BuildLanguage;
use bb_core::build::plan::{self, DragonSetup, PlanDecision, PlanInputs, Purpose};
use bb_core::build::steps::{CompileMode, LightQuality, MapSteps, ProjectSteps, Zone};
use bb_core::build::Command;
use bb_core::dvars::{self, Catalogue, LaunchConfig};
use bb_core::launch::{self, LaunchVia, RunTarget};
use bb_settings::{ProjectSettings, Settings};
use bo3::probe::FsProbe;
use bo3::project::{Project, ProjectKind};

/// The install a build runs against.
#[derive(Clone, Debug)]
pub struct Install {
    pub game: String,
    pub tools: String,
}

/// The steps a project builds, from its saved choices.
pub fn project_steps(project: &Project, ps: &ProjectSettings) -> ProjectSteps {
    match project.kind {
        ProjectKind::Map => ProjectSteps::Map {
            name: project.name.clone(),
            steps: MapSteps {
                compile: ps.is_compile_checked,
                compile_mode: CompileMode::from_index(ps.compile_mode.index()),
                light: ps.is_light_checked,
                light_quality: LightQuality::from_index(ps.light_quality.index()),
                link: ps.is_link_checked,
            },
        },
        ProjectKind::Mod => ProjectSteps::Mod {
            name: project.name.clone(),
            link: ps.is_link_checked,
            zones: project
                .zones
                .iter()
                .map(|z| Zone {
                    mod_name: project.name.clone(),
                    name: z.name.clone(),
                    checked: ps.checked_zones.as_ref().is_none_or(|c| c.iter().any(|n| n == &z.name)),
                })
                .collect(),
        },
    }
}

fn launch_config(ps: &ProjectSettings) -> LaunchConfig {
    LaunchConfig::from_index(ps.launch_config.index())
}

/// The language a build of this project uses: its config's saved choice, Default meaning the game's language.
pub fn effective_language(install: &Install, ps: &ProjectSettings) -> String {
    let config = launch_config(ps);
    let saved = ps.environment_build_languages.get(config.name()).map(String::as_str);
    let game_language = bo3::language::detect_game_language(&install.game, &FsProbe::new());
    BuildLanguage::from_setting(saved).effective(config, game_language.as_str())
}

/// The run target for one selected project: a map runs itself, a mod runs on its saved run map.
pub fn default_target(project: &Project, ps: &ProjectSettings) -> RunTarget {
    match project.kind {
        ProjectKind::Map => RunTarget::Map { map: project.name.clone() },
        ProjectKind::Mod => RunTarget::ModOnRunMap { mod_name: project.name.clone(), run_map: ps.quick_launch_map.clone() },
    }
}

/// The launch command for `target`, with the project's launch config dvars and run options.
pub fn launch_command(install: &Install, ps: &ProjectSettings, target: &RunTarget) -> Command {
    let config = launch_config(ps);
    let saved = ps
        .environment_dvars
        .get(config.name())
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_else(|| config.preset());
    let catalogue = if dvars::needs_full_catalogue(&saved) {
        Catalogue::embedded().unwrap_or_else(|_| Catalogue::manual())
    } else {
        Catalogue::manual()
    };
    let args = launch::run_args(&dvars::build_command_args(&catalogue, &saved), target, &ps.run_options);
    launch::game_command(&via(install, ps.launch_online), args)
}

/// How the game starts: offline from the game folder, or through the Steam on this machine.
pub fn via(install: &Install, online: bool) -> LaunchVia {
    if online {
        let steam_exe = bo3::steam::SteamLocations::from_system()
            .executable(&FsProbe::new())
            .map(|p| p.to_string_lossy().into_owned());
        LaunchVia::Online { steam_exe }
    } else {
        LaunchVia::Offline { game_path: install.game.clone() }
    }
}

/// Whether the configured launcher exists (BlackOps3.exe offline, Steam online).
pub fn can_launch(install: &Install, online: bool) -> bool {
    match via(install, online) {
        LaunchVia::Offline { game_path } => std::path::Path::new(&game_path).join(launch::GAME_EXE).is_file(),
        LaunchVia::Online { steam_exe } => steam_exe.is_some(),
    }
}

/// The Dragon to link with, when it exists.
pub fn dragon_exe(install: &Install) -> Option<String> {
    let override_var = std::env::var(OVERRIDE_VARIABLE).ok();
    let path = dragon::configured_path(override_var.as_deref(), &install.tools);
    std::path::Path::new(&path).is_file().then_some(path)
}

/// Plans one project's build. Reads the stock-carry markers and Dragon from disk, so call it off the UI thread
/// for a large batch.
pub fn decide(install: &Install, settings: &Settings, project: &Project, purpose: Purpose, link_stock_anyway: bool) -> PlanDecision {
    let ps = settings.project_or_default(&project.key().to_string());
    let steps = project_steps(project, &ps);
    let exe = dragon_exe(install);
    let stock_carry = |folder: &str, zone: &str| {
        let marker = dragon::carry_marker_path(folder, zone);
        let text = std::fs::read_to_string(&marker).ok();
        dragon::stock_dependency(&marker, text.as_deref())
    };
    let inputs = PlanInputs {
        game_path: &install.game,
        tools_path: &install.tools,
        project: &steps,
        purpose,
        dragon: DragonSetup { use_dragon: settings.use_dragon, exe: exe.as_deref() },
        stock_carry: &stock_carry,
        link_stock_anyway,
    };
    plan::decide(&inputs)
}
