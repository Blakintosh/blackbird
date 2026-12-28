//! The build plan (BB-BUILD-01..06, BB-BUILD-08, BB-DRAG-03/04): which tools run, in order, with which arguments.
//! Ported from `MainWindowViewModel.BuildCommandList`, `AddLinkCommands` and `PlanBuildAsync`.

use super::command::{Command, LinkStep, Linker, Step, StepKind};
use super::crucible::{self, Compiler};
use super::dragon::{self, StockDependency};
use super::lang::{ALL, language_args};
use super::steps::{CompileMode, MapSteps, ProjectSteps};
use super::text::{file_name, join};
use crate::dvars::LaunchConfig;
use crate::names::map_prefix_folder;

/// Asked before a carry project is linked with the stock linker (BB-DRAG-03).
pub const STOCK_ANYWAY_TITLE: &str = "Link without Dragon?";
pub const STOCK_ANYWAY_ACTION: &str = "Link with stock linker anyway";
/// The status line when the user declines.
pub const STOCK_ANYWAY_DECLINED: &str = "Build not started. This map needs Dragon for its stock assets.";

/// Why the plan is being made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// A normal build: the effective build language, then the game launch when the build mode runs it.
    Build { language: String, run: Option<Command> },
    /// Prepare for publish: link only, all languages, no launch, the stock linker unless the project needs Dragon.
    PreparePublish,
}

/// Dragon, as found before the build.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DragonSetup<'a> {
    /// Dragon chosen as the linker.
    pub use_dragon: bool,
    /// The Dragon that exists (`DragonLinker.Locate`), or None.
    pub exe: Option<&'a str>,
}

/// Everything the plan depends on; the caller read it from settings and disk.
pub struct PlanInputs<'a> {
    pub modules: ResolvedModuleEffects,
    pub game_path: &'a str,
    pub tools_path: &'a str,
    pub project: &'a ProjectSteps,
    pub purpose: Purpose,
    /// The project's launch config: Dev links get Dragon's `-debug -env dev`, Ship (and Prepare for publish) get
    /// `-release -env ship`. Only Dragon is told; the stock linker doesn't know these flags.
    pub config: LaunchConfig,
    pub dragon: DragonSetup<'a>,
    /// Which program compiles a map (BB-CRU-01). The default is cod2map64.
    pub compiler: Compiler,
    /// The zone's stock-carry dependency (`DragonLinker.StockDependencyOf(projectFolder, zone)`), given the
    /// project folder and zone name.
    pub stock_carry: &'a dyn Fn(&str, &str) -> Option<StockDependency>,
    /// The user chose "Link with stock linker anyway".
    pub link_stock_anyway: bool,
}

/// The steps a build runs, and the game launch that rides after them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildPlan {
    pub steps: Vec<Step>,
    pub run: Option<Command>,
}

/// What Build does next: run the plan, or first ask whether to link a carry project without Dragon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanDecision {
    Ready(BuildPlan),
    AskStockAnyway(StockAnywayQuestion),
}

/// "Link without Dragon?" and its button. Accepting plans again with `link_stock_anyway`; declining leaves the
/// status line at [`STOCK_ANYWAY_DECLINED`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StockAnywayQuestion {
    pub title: &'static str,
    pub message: String,
    pub action: &'static str,
}

impl BuildPlan {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty() && self.run.is_none()
    }

    /// The first refused link's question, when any link is refused before running.
    pub fn stock_anyway_question(&self) -> Option<StockAnywayQuestion> {
        let refused = self.steps.iter().filter_map(Step::link).find(|l| l.blocked.is_some())?;
        Some(StockAnywayQuestion {
            title: STOCK_ANYWAY_TITLE,
            message: dragon::stock_anyway_message(refused.carry.as_ref()),
            action: STOCK_ANYWAY_ACTION,
        })
    }

    /// "Copy build commands": `# description` then the command line for each step and the launch, a blank line
    /// between them (Windows line endings, as `Environment.NewLine`).
    pub fn commands_text(&self) -> String {
        self.steps
            .iter()
            .map(|s| (&s.command, &s.env))
            .chain(self.run.iter().map(|c| (c, &c.env)))
            .map(|(command, env)| {
                let mut text = format!("# {}\r\n", command.description);
                for (name, value) in env {
                    if !matches!(name.as_str(), "TA_GAME_PATH" | "TA_TOOLS_PATH" | "BBL_REAL_BUILD") {
                        text.push_str(&format!("# {name}={value:?}\r\n"));
                    }
                }
                text + &command.to_command_line()
            })
            .collect::<Vec<_>>()
            .join("\r\n\r\n")
    }
}

/// `PlanBuildAsync`: the plan, unless a carry project would be refused, in which case ask first.
pub fn decide(inputs: &PlanInputs<'_>) -> PlanDecision {
    let plan = plan(inputs);
    match plan.stock_anyway_question() {
        Some(question) if !inputs.link_stock_anyway => PlanDecision::AskStockAnyway(question),
        _ => PlanDecision::Ready(plan),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolvedModuleEffects {
    pub modules: std::collections::BTreeMap<String, serde_json::Value>,
    pub overlay_path: Option<String>,
    pub compile_env: Vec<(String, String)>,
    pub link_env: Vec<(String, String)>,
    pub run_env: Vec<(String, String)>,
    pub features: std::collections::BTreeMap<String, bool>,
}

impl ResolvedModuleEffects {
    pub fn overlay(&self) -> Option<String> {
        (!self.modules.is_empty()).then(|| serde_json::json!({"modules": self.modules}).to_string())
    }
}

/// `BuildCommandList`.
pub fn plan(inputs: &PlanInputs<'_>) -> BuildPlan {
    let link_only = matches!(inputs.purpose, Purpose::PreparePublish);
    let language = match &inputs.purpose {
        Purpose::Build { language, .. } => language.as_str(),
        Purpose::PreparePublish => ALL,
    };
    let languages = language_args(language);
    let mut planner = Planner { inputs, steps: Vec::new(), gdtdb_added: false, link_only };
    match inputs.project {
        ProjectSteps::Map { name, steps } => planner.map(name, steps, &languages),
        ProjectSteps::Mod { link, zones, .. } => {
            if link_only || *link {
                for zone in zones.iter().filter(|z| z.checked) {
                    planner.add_gdtdb();
                    let folder = join(&[inputs.game_path, "mods", &zone.mod_name]);
                    let extra = ["-fs_game".to_string(), zone.mod_name.clone()];
                    let description = format!("Link {}/{}", zone.mod_name, zone.name);
                    planner.add_link(&folder, &zone.name, &languages, &extra, &description);
                }
            }
        }
    }
    let mut run = match &inputs.purpose {
        Purpose::Build { run, .. } => run.clone(),
        Purpose::PreparePublish => None,
    };
    if let Some(command) = &mut run {
        command.env.clone_from(&inputs.modules.run_env);
    }
    BuildPlan { steps: planner.steps, run }
}

/// The path radiant and cod2map read a map from: `<game>\map_source\zm\zm_x.map`.
pub fn map_source_path(game_path: &str, map: &str) -> String {
    join(&[game_path, "map_source", map_prefix_folder(map), &format!("{map}.map")])
}

struct Planner<'p, 'a> {
    inputs: &'p PlanInputs<'a>,
    steps: Vec<Step>,
    gdtdb_added: bool,
    link_only: bool,
}

impl Planner<'_, '_> {
    fn add_gdtdb(&mut self) {
        if self.gdtdb_added {
            return;
        }
        let exe = join(&[self.inputs.tools_path, "gdtdb", "gdtdb.exe"]);
        self.steps.push(Step {
            command: Command::new(exe, vec!["/update".into()], "Update GDT Database"),
            kind: StepKind::GdtDb,
            env: Vec::new(),
        });
        self.gdtdb_added = true;
    }

    fn map(&mut self, name: &str, steps: &MapSteps, languages: &[String]) {
        let (game, tools) = (self.inputs.game_path, self.inputs.tools_path);
        if !self.link_only && steps.compile {
            self.add_gdtdb();
            let mut args: Vec<String> = vec!["-platform".into(), "pc".into()];
            match steps.compile_mode {
                CompileMode::Ents => args.push("-onlyents".into()),
                CompileMode::Full => args.extend(["-navmesh".into(), "-navvolume".into()]),
            }
            args.push("-loadFrom".into());
            args.push(map_source_path(game, name));
            args.push(join(&[game, "share", "raw", "maps", map_prefix_folder(name), &format!("{name}.d3dbsp")]));
            let compiler = self.inputs.compiler.clone();
            let (exe, description) = match &compiler {
                Compiler::Stock { .. } => (join(&[tools, "bin", crucible::STOCK_EXE]), format!("Compile {name}")),
                Compiler::Crucible { exe, .. } => (exe.clone(), format!("Compile {name} (Crucible)")),
            };
            self.steps.push(Step { command: Command::new(exe, args, description), kind: StepKind::Compile(compiler), env: self.inputs.modules.compile_env.clone() });
        }
        if !self.link_only && steps.light {
            self.add_gdtdb();
            let mut args: Vec<String> = vec!["-ledSilent".into(), steps.light_quality.switch().into()];
            args.extend(["+localprobes", "+forceclean", "+recompute"].map(String::from));
            args.push(map_source_path(game, name));
            let exe = join(&[tools, "bin", "radiant_modtools.exe"]);
            self.steps.push(Step { command: Command::new(exe, args, format!("Light {name}")), kind: StepKind::Light, env: Vec::new() });
        }
        if self.link_only || steps.link {
            self.add_gdtdb();
            let folder = join(&[game, "usermaps", name]);
            self.add_link(&folder, name, languages, &[], &format!("Link {name}"));
        }
    }

    /// Dragon's build-info flags (`bb-linker/docs/buildinfo.md`): a ship build is `-release -env ship`, a dev build
    /// `-debug -env dev`. Prepare for publish is always a ship build, whatever the project's launch config.
    fn build_info_args(&self) -> [String; 3] {
        let ship = self.link_only || self.inputs.config == LaunchConfig::Ship;
        let (profile, env) = if ship { ("-release", "ship") } else { ("-debug", "dev") };
        [profile.to_string(), "-env".to_string(), env.to_string()]
    }

    /// `AddLinkCommands`: Dragon when installed and on, otherwise the stock linker; always one command per zone.
    fn add_link(&mut self, folder: &str, zone: &str, languages: &[String], extra: &[String], description: &str) {
        let inputs = self.inputs;
        let linker = join(&[inputs.tools_path, "bin", "linker_modtools.exe"]);
        let project = file_name(folder).to_string();
        let dependency = (inputs.stock_carry)(folder, zone);
        let depends = dependency.is_some();
        let use_dragon = inputs.dragon.use_dragon && inputs.dragon.exe.is_some();
        let mut args: Vec<String> = languages.to_vec();
        args.extend(extra.iter().cloned());
        args.extend(["-modsource".to_string(), zone.to_string()]);

        // The first stock link of a build names the linker, once.
        let any_header = self.steps.iter().filter_map(Step::link).any(|l| l.header.is_some());
        let stock_header = |note: Option<&str>| (!any_header).then(|| dragon::stock_header(&linker, note));
        let switched_off = (inputs.dragon.exe.is_some() && !inputs.dragon.use_dragon).then_some(dragon::SWITCHED_OFF_NOTE);
        let blocked = || {
            dragon::carry_blocked_reason(true, inputs.dragon.use_dragon, inputs.dragon.exe.is_some(), true, dependency.as_ref())
        };
        let link = |linker: Linker, header: Option<String>, carry: Option<StockDependency>, blocked: Option<String>| LinkStep {
            linker,
            project: project.clone(),
            fell_back: false,
            carry,
            blocked,
            header,
            fallback: None,
        };

        let needs_dragon = depends || !inputs.modules.modules.is_empty() || !inputs.modules.features.is_empty();
        let (command, kind, mut env) = if self.link_only && !(needs_dragon && use_dragon) {
            let header = if depends { None } else { stock_header(if use_dragon { Some(dragon::PUBLISH_NOTE) } else { switched_off }) };
            let blocked = if depends { blocked() } else { None };
            (Command::new(&linker, args, description), link(Linker::Stock, header, dependency.clone(), blocked), Vec::new())
        } else if let (true, Some(dragon_exe)) = (use_dragon, inputs.dragon.exe) {
            let mut env = dragon::install_environment(inputs.game_path, inputs.tools_path);
            env.push(("BBL_REAL_BUILD".to_string(), "1".to_string()));
            // The stock fallback gets the plain args: `linker_modtools.exe` doesn't know the build-info flags.
            let fallback = Step {
                command: Command::new(&linker, args.clone(), description),
                kind: StepKind::Link(LinkStep { fell_back: true, ..link(Linker::Stock, None, None, None) }),
                env: inputs.modules.link_env.clone(),
            };
            let step = LinkStep { fallback: Some(Box::new(fallback)), ..link(Linker::Dragon, None, dependency.clone(), None) };
            let mut dragon_args = args;
            dragon_args.extend(self.build_info_args());
            if let Some(path) = &inputs.modules.overlay_path {
                dragon_args.extend(["-modules".into(), path.clone()]);
            }
            // Dragon switches are environment variables, not arbitrary CLI flags.
            for (feature, enabled) in &inputs.modules.features {
                let key = match feature.as_str() {
                    "luadebug" => "BO3_LUA_DEBUG",
                    "tessellation" => "BO3_TESSELLATION",
                    "alphaCoverageMips" => "BO3_ALPHA_COVERAGE",
                    "weapontech" => "BO3_WEAPONTECH",
                    "devruntime" => "BO3_DEVRUNTIME",
                    _ => continue,
                };
                env.push((key.into(), u8::from(*enabled).to_string()));
            }
            (Command::new(dragon_exe, dragon_args, format!("{description} (Dragon)")), step, env)
        } else if depends && inputs.link_stock_anyway {
            let header = Some(dragon::stock_anyway_header(&linker, dependency.as_ref()));
            (Command::new(&linker, args, description), link(Linker::Stock, header, None, None), Vec::new())
        } else if depends {
            (Command::new(&linker, args, description), link(Linker::Stock, None, dependency.clone(), blocked()), Vec::new())
        } else {
            (Command::new(&linker, args, description), link(Linker::Stock, stock_header(switched_off), None, None), Vec::new())
        };
        env.extend(inputs.modules.link_env.clone());
        self.steps.push(Step { command, kind: StepKind::Link(kind), env });
    }
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
