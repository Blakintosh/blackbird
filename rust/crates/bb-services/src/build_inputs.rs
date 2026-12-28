//! What a build or a launch needs from settings and disk, gathered for bb-core's planner (BB-BUILD-01..08,
//! BB-GAME-01/05/08, BB-RUNMAP-05). Nothing here decides a rule: it reads inputs. Everything that touches disk is
//! blocking, so the app calls it from background tasks and caches [`LaunchEnv`] instead of checking in render.

use std::collections::HashMap;
use std::path::Path;

use bb_core::build::dragon::{self, OVERRIDE_VARIABLE};
use bb_core::build::lang::BuildLanguage;
use bb_core::build::plan::{self, PlanDecision, PlanInputs, Purpose, StockAnywayQuestion};
use bb_core::build::run::ProjectPlan;
use bb_core::build::steps::{CompileMode, LightQuality, MapSteps, ProjectSteps, Zone};
use bb_core::build::{Command, batch};
use bb_core::dvars::{self, Catalogue, LaunchConfig};
use bb_core::launch::{self, LaunchVia, RunTarget};
use bb_core::runmap::{MapFiles, RunMapState};
use bb_settings::{ProjectSettings, Settings};
use bo3::probe::FsProbe;
use bo3::project::{Project, ProjectKind};

use crate::modules;

/// The install a build runs against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Install {
    pub game: String,
    pub tools: String,
}

/// What launching depends on, read from disk once and cached by the app (refreshed when the install, the
/// selection or settings change).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LaunchEnv {
    pub modules: bb_modules::ContributionCatalogue,
    /// The Dragon that exists, whether or not it's the linker.
    pub dragon: Option<String>,
    /// `<game>\BlackOps3.exe` exists.
    pub offline_exe: bool,
    /// The Steam on this machine, if any.
    pub steam_exe: Option<String>,
    /// What Steam runs the game in ("english" until read).
    pub game_language: String,
    /// Each mod's run map and whether it exists, by project key.
    pub run_maps: HashMap<String, RunMapState>,
}

/// The run-map rules' view of the disk.
pub struct DiskMapFiles;
impl MapFiles for DiskMapFiles {
    fn is_dir(&self, path: &str) -> bool {
        Path::new(path).is_dir()
    }
    fn is_file(&self, path: &str) -> bool {
        Path::new(path).is_file()
    }
}

impl LaunchEnv {
    /// Reads the launch environment. `mods` are (project key, saved run map).
    pub fn probe(install: &Install, mods: &[(String, String)]) -> Self {
        let probe = FsProbe::new();
        LaunchEnv {
            modules: modules::catalogue(install),
            dragon: dragon_exe(install),
            offline_exe: Path::new(&install.game).join(launch::GAME_EXE).is_file(),
            steam_exe: bo3::steam::SteamLocations::from_system()
                .executable(&probe)
                .map(|p| p.to_string_lossy().into_owned()),
            game_language: bo3::language::detect_game_language(&install.game, &probe).as_str().to_string(),
            run_maps: mods
                .iter()
                .map(|(key, map)| (key.clone(), RunMapState::check(&install.game, map, &DiskMapFiles)))
                .collect(),
        }
    }

    /// Whether the configured launcher exists (BlackOps3.exe offline, Steam online).
    pub fn can_launch(&self, online: bool) -> bool {
        if online { self.steam_exe.is_some() } else { self.offline_exe }
    }

    /// Why this project's modules can't link, as far as what's installed and chosen can tell.
    pub fn modules_blocked(&self, kind: ProjectKind, ps: &ProjectSettings, use_dragon: bool) -> Option<String> {
        let context = modules::context(kind, ps);
        self.modules
            .resolve(context)
            .blocked(modules::dragon_setup(use_dragon, self.dragon.as_deref(), &self.modules), context.ship)
    }

    pub fn via(&self, install: &Install, online: bool) -> LaunchVia {
        if online {
            LaunchVia::Online { steam_exe: self.steam_exe.clone() }
        } else {
            LaunchVia::Offline { game_path: install.game.clone() }
        }
    }
}

/// The modes a mod plays in (BB-RUNMAP-03): its `scripts\zm`/`scripts\mp` folders and the first 64 KB of each zone.
pub fn mod_modes(mod_path: &Path) -> Vec<bb_core::runmap::MapMode> {
    let zones: Vec<bb_core::runmap::ZoneHead> = std::fs::read_dir(mod_path.join("zone_source"))
        .map(|dir| {
            dir.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("zone")))
                .map(|e| {
                    let path = e.path();
                    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    let bytes = std::fs::read(&path).unwrap_or_default();
                    let head: String =
                        String::from_utf8_lossy(&bytes).chars().take(bb_core::runmap::ZONE_HEAD_CHARS).collect();
                    bb_core::runmap::ZoneHead { name, head }
                })
                .collect()
        })
        .unwrap_or_default();
    let scripts = mod_path.join("scripts");
    bb_core::runmap::modes_of(scripts.join("zm").is_dir(), scripts.join("mp").is_dir(), &zones)
}

/// The user's maps for the picker: (code name, display name), each with when its fastfile was last built.
pub fn user_maps(install: &Install, maps: &[(String, String)]) -> Vec<bb_core::runmap::picker::UserMap> {
    maps.iter()
        .map(|(name, display)| {
            let ff = bb_core::runmap::user_map_fastfile(&install.game, name);
            let built = std::fs::metadata(&ff).and_then(|m| m.modified()).ok().map(crate::dragon_probe::local_stamp);
            bb_core::runmap::picker::UserMap { name: name.clone(), display_name: display.clone(), built }
        })
        .collect()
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
                    checked: ps.builds_zone(&z.name),
                })
                .collect(),
        },
    }
}

pub(crate) fn launch_config(ps: &ProjectSettings) -> LaunchConfig {
    LaunchConfig::from_index(ps.launch_config.index())
}

/// The language a build of this project uses: its config's saved choice, Default meaning the game's language.
pub fn effective_language(env: &LaunchEnv, ps: &ProjectSettings) -> String {
    let config = launch_config(ps);
    let saved = ps.environment_build_languages.get(config.name()).map(String::as_str);
    let game = if env.game_language.is_empty() { "english" } else { &env.game_language };
    BuildLanguage::from_setting(saved).effective(config, game)
}

/// The run target for one selected project: a map runs itself, a mod runs on its saved run map.
pub fn default_target(project: &Project, ps: &ProjectSettings) -> RunTarget {
    match project.kind {
        ProjectKind::Map => RunTarget::Map { map: project.name.clone() },
        ProjectKind::Mod => {
            RunTarget::ModOnRunMap { mod_name: project.name.clone(), run_map: ps.quick_launch_map.clone() }
        }
    }
}

/// The launch command for `target`, with the project's launch config dvars and run options. Pure: the dvar
/// catalogue is embedded.
pub fn launch_command(install: &Install, env: &LaunchEnv, ps: &ProjectSettings, target: &RunTarget) -> Command {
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
    let mut command = launch::game_command(&env.via(install, ps.launch_online), args);
    let kind = match target {
        RunTarget::ModOnRunMap { .. } => ProjectKind::Mod,
        _ => ProjectKind::Map,
    };
    command.env = env.modules.resolve(modules::context(kind, ps)).run_env;
    command
}

/// The Dragon to link with, when it exists.
pub fn dragon_exe(install: &Install) -> Option<String> {
    let override_var = std::env::var(OVERRIDE_VARIABLE).ok();
    let path = dragon::configured_path(override_var.as_deref(), &install.tools);
    Path::new(&path).is_file().then_some(path)
}

/// A zone's stock-carry dependency (`DragonLinker.StockDependencyOf`): none without a marker file; a marker that
/// exists but can't be read still counts.
pub fn stock_carry(folder: &str, zone: &str) -> Option<bb_core::build::dragon::StockDependency> {
    let marker = dragon::carry_marker_path(folder, zone);
    if !Path::new(&marker).is_file() {
        return None;
    }
    let text = std::fs::read_to_string(&marker).ok();
    dragon::stock_dependency(&marker, text.as_deref())
}

/// Plans one project's build, reading its stock-carry markers and modules. `stock_anyway` names the links the user
/// agreed to run without Dragon.
fn decide(
    install: &Install,
    settings: &Settings,
    catalogue: &bb_modules::ContributionCatalogue,
    project: &Project,
    purpose: Purpose,
    stock_anyway: &[String],
) -> PlanDecision {
    let ps = settings.project_or_default(&project.key().to_string());
    let steps = project_steps(project, &ps);
    let exe = dragon_exe(install);
    // Only a map's compile step asks which compiler runs.
    let compiles =
        matches!(&steps, ProjectSteps::Map { steps, .. } if steps.compile) && purpose != Purpose::PreparePublish;
    let compiler = crate::crucible_probe::compiler(&install.tools, settings.use_crucible && compiles);
    let mut context = modules::context(project.kind, &ps);
    context.ship |= purpose == Purpose::PreparePublish;
    let project_modules = modules::for_link(catalogue, context, project, install);
    let mut dragon = modules::dragon_setup(settings.use_dragon, exe.as_deref(), catalogue);
    dragon.runtime_modules |= modules::can_remove(&project_modules.deployed, install);
    plan::decide(&PlanInputs {
        modules: project_modules,
        game_path: &install.game,
        tools_path: &install.tools,
        project: &steps,
        purpose,
        config: launch_config(&ps),
        dragon,
        compiler,
        stock_carry: &stock_carry,
        stock_anyway,
    })
}

/// What Build does with a selection: run these plans (then `launch`), first ask about linking without Dragon, or say
/// why it can't.
#[derive(Clone, Debug)]
pub enum BatchDecision {
    Ready { plans: Vec<ProjectPlan>, launch: Option<Command> },
    Ask(StockAnywayQuestion),
    Refused(String),
}

/// What to plan: these projects in tree order (BB-BATCH-05).
pub struct Selection<'a> {
    pub selected: &'a [Project],
    pub tree_order: &'a [String],
    /// Run the game after; only a single project's own target. A batch's comes in `batch_launch` (BB-BATCH-03).
    pub run_after: bool,
    pub batch_launch: Option<Command>,
    /// The links the user agreed to run without Dragon.
    pub stock_anyway: &'a [String],
}

pub fn plan_selection(install: &Install, env: &LaunchEnv, settings: &Settings, what: Selection<'_>) -> BatchDecision {
    let keys: Vec<String> = what.selected.iter().map(|p| p.key().to_string()).collect();
    let ordered = batch::in_tree_order(&keys, what.tree_order);
    let catalogue = modules::catalogue(install);
    let mut plans = Vec::new();
    let mut launch = what.batch_launch;
    let mut carried = Vec::new();
    for key in &ordered {
        let Some(project) = what.selected.iter().find(|p| &p.key().to_string() == key) else { continue };
        let ps = settings.project_or_default(key);
        let run = (what.run_after && ordered.len() == 1)
            .then(|| launch_command(install, env, &ps, &default_target(project, &ps)));
        let purpose = Purpose::Build { language: effective_language(env, &ps), run };
        match decide(install, settings, &catalogue, project, purpose, what.stock_anyway) {
            PlanDecision::Ready(plan) => {
                launch = launch.or(plan.run);
                plans.push(ProjectPlan { key: key.clone(), name: project.name.clone(), steps: plan.steps });
            }
            // One question covers every link in the batch.
            PlanDecision::AskStockAnyway(question) => carried.extend(question.links),
            PlanDecision::Refused(why) if ordered.len() > 1 => {
                return BatchDecision::Refused(format!("{}: {why}", project.name));
            }
            PlanDecision::Refused(why) => return BatchDecision::Refused(why),
        }
    }
    if carried.is_empty() {
        BatchDecision::Ready { plans, launch }
    } else {
        BatchDecision::Ask(StockAnywayQuestion { links: carried })
    }
}

/// Writes a file a step reads. One already there with the same contents is left alone: another link may be reading it.
pub fn write_input(input: &bb_core::build::command::StepInput) -> std::io::Result<()> {
    let path = Path::new(&input.path);
    if std::fs::read(path).is_ok_and(|there| there == input.contents.as_bytes()) {
        return Ok(());
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    bb_fsops::atomic::write(path, &input.contents)
}

/// Prepare for publish (BB-DRAG-04, BB-WS): link only, all languages, no launch, the stock linker unless the project
/// needs Dragon.
pub fn plan_publish(
    install: &Install,
    settings: &Settings,
    project: &Project,
    stock_anyway: &[String],
) -> BatchDecision {
    let catalogue = modules::catalogue(install);
    match decide(install, settings, &catalogue, project, Purpose::PreparePublish, stock_anyway) {
        PlanDecision::AskStockAnyway(question) => BatchDecision::Ask(question),
        PlanDecision::Refused(why) => BatchDecision::Refused(why),
        PlanDecision::Ready(plan) if plan.steps.is_empty() => {
            BatchDecision::Refused(if project.kind == ProjectKind::Mod {
                "Select at least one mod zone before preparing for publish.".to_string()
            } else {
                "Couldn't create a publish-ready link command.".to_string()
            })
        }
        PlanDecision::Ready(plan) if let Some(why) = cant_carry(&plan) => BatchDecision::Refused(why),
        PlanDecision::Ready(plan) => BatchDecision::Ready {
            plans: vec![ProjectPlan { key: project.key().to_string(), name: project.name.clone(), steps: plan.steps }],
            launch: None,
        },
    }
}

/// Why the installed Dragon can't carry what a link needs. A build finds out as it starts; a publish asks before it
/// cleans anything.
fn cant_carry(plan: &plan::BuildPlan) -> Option<String> {
    plan.steps.iter().filter(|step| step.is_dragon()).find_map(|step| {
        let carry = step.link()?.carry.as_ref()?;
        let info = crate::dragon_probe::probe_dragon(&step.command.exe, &step.environment()).info;
        let has = info.is_some_and(|info| info.has(carry.capability()));
        dragon::carry_blocked_reason(true, true, true, has, Some(carry))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_drag_02_no_marker_is_no_carry() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_string_lossy().into_owned();
        assert!(stock_carry(&folder, "zm_a").is_none());
        let marker = dragon::carry_marker_path(&folder, "zm_a");
        std::fs::create_dir_all(std::path::Path::new(&marker).parent().unwrap()).unwrap();
        std::fs::write(&marker, r#"{"carried":["a"],"sound_aliases":0}"#).unwrap();
        assert!(stock_carry(&folder, "zm_a").is_some());
    }
}
