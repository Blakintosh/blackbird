//! The build plan (BB-BUILD-01..06, BB-BUILD-08, BB-DRAG-03/04): which tools run, in order, with which arguments.
//! Ported from `MainWindowViewModel.BuildCommandList`, `AddLinkCommands` and `PlanBuildAsync`.

use super::command::{Command, LinkStep, Linker, Step, StepInput, StepKind};
use super::crucible::{self, Compiler};
use super::dragon::{self, StockDependency};
use super::lang::{ALL, language_args};
use super::modules::{self, ProjectModules};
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
    /// It takes `-modules`.
    pub runtime_modules: bool,
}

/// Everything the plan depends on; the caller read it from settings and disk.
pub struct PlanInputs<'a> {
    pub modules: ProjectModules,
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
    /// The links (their step descriptions) the user agreed to run with the stock linker anyway.
    pub stock_anyway: &'a [String],
}

/// The steps a build runs, and the game launch that rides after them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildPlan {
    pub steps: Vec<Step>,
    pub run: Option<Command>,
}

/// What Build does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanDecision {
    Ready(BuildPlan),
    /// Ask whether to link these without Dragon.
    AskStockAnyway(StockAnywayQuestion),
    /// It can't be built as it is, and why.
    Refused(String),
}

/// "Link without Dragon?" and its button. Accepting plans again with these links in `stock_anyway`; declining leaves
/// the status line at [`STOCK_ANYWAY_DECLINED`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StockAnywayQuestion {
    /// Each link it covers, by its step's description, with what it would lose.
    pub links: Vec<(String, StockDependency)>,
}

impl StockAnywayQuestion {
    pub fn message(&self) -> String {
        match self.links.as_slice() {
            [(_, only)] => dragon::stock_anyway_message(Some(only)),
            many => {
                let lines: Vec<String> = many.iter().map(|(link, d)| format!("{link}: {}", d.what())).collect();
                format!(
                    "These links use stock assets or sounds carried by Dragon. Install Dragon or switch it on; linking with the stock linker will leave them out.\n\n{}",
                    lines.join("\n")
                )
            }
        }
    }
}

impl BuildPlan {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty() && self.run.is_none()
    }

    /// The question for every link refused because the stock linker would drop what it carries.
    fn stock_anyway_question(&self) -> Option<StockAnywayQuestion> {
        let links: Vec<_> = self
            .steps
            .iter()
            .filter_map(|step| {
                let link = step.link().filter(|l| l.blocked.is_some())?;
                Some((step.command.description.clone(), link.carry.clone()?))
            })
            .collect();
        (!links.is_empty()).then_some(StockAnywayQuestion { links })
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

/// `PlanBuildAsync`: the plan, unless its modules can't be linked, or the stock linker would drop carried assets.
pub fn decide(inputs: &PlanInputs<'_>) -> PlanDecision {
    let plan = plan(inputs);
    let links = plan.steps.iter().any(|s| s.link().is_some());
    if links && let Some(why) = inputs.modules.blocked(inputs.dragon, inputs.is_ship()) {
        return PlanDecision::Refused(why);
    }
    match plan.stock_anyway_question() {
        Some(question) => PlanDecision::AskStockAnyway(question),
        None => PlanDecision::Ready(plan),
    }
}

impl PlanInputs<'_> {
    /// Prepare for publish is always a ship build, whatever the project's launch config.
    fn is_ship(&self) -> bool {
        self.purpose == Purpose::PreparePublish || self.config == LaunchConfig::Ship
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
        let command = Command::new(exe, vec!["/update".into()], "Update GDT Database");
        self.steps.push(Step::new(command, StepKind::GdtDb, Vec::new()));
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
            let env = self.inputs.modules.compile_env.clone();
            self.steps.push(Step::new(Command::new(exe, args, description), StepKind::Compile(compiler), env));
        }
        if !self.link_only && steps.light {
            self.add_gdtdb();
            let mut args: Vec<String> = vec!["-ledSilent".into(), steps.light_quality.switch().into()];
            args.extend(["+localprobes", "+forceclean", "+recompute"].map(String::from));
            args.push(map_source_path(game, name));
            let exe = join(&[tools, "bin", "radiant_modtools.exe"]);
            self.steps.push(Step::new(Command::new(exe, args, format!("Light {name}")), StepKind::Light, Vec::new()));
        }
        if self.link_only || steps.link {
            self.add_gdtdb();
            let folder = join(&[game, "usermaps", name]);
            self.add_link(&folder, name, languages, &[], &format!("Link {name}"));
        }
    }

    /// Dragon's build-info flags (`bb-linker/docs/buildinfo.md`): a ship build is `-release -env ship`, a dev build
    /// `-debug -env dev`.
    fn build_info_args(&self) -> [String; 3] {
        let (profile, env) = if self.inputs.is_ship() { ("-release", "ship") } else { ("-debug", "dev") };
        [profile.to_string(), "-env".to_string(), env.to_string()]
    }

    /// One link per zone: Dragon when it's chosen and installed, otherwise the stock linker. Prepare for publish uses
    /// the stock linker unless the project needs Dragon.
    fn add_link(&mut self, folder: &str, zone: &str, languages: &[String], extra: &[String], description: &str) {
        let inputs = self.inputs;
        let project = file_name(folder).to_string();
        let carry = (inputs.stock_carry)(folder, zone);
        let mut args: Vec<String> = languages.to_vec();
        args.extend(extra.iter().cloned());
        args.extend(["-modsource".to_string(), zone.to_string()]);
        let needed = !self.link_only || carry.is_some() || inputs.modules.wants_dragon();
        let step = match inputs.dragon.exe.filter(|_| inputs.dragon.use_dragon && needed) {
            Some(exe) => self.dragon_link(exe, project, carry, args, description),
            None => self.stock_link(project, carry, args, description),
        };
        self.steps.push(step);
    }

    fn stock_exe(&self) -> String {
        join(&[self.inputs.tools_path, "bin", "linker_modtools.exe"])
    }

    fn stock_link(
        &self,
        project: String,
        carry: Option<StockDependency>,
        args: Vec<String>,
        description: &str,
    ) -> Step {
        let dragon = self.inputs.dragon;
        let linker = self.stock_exe();
        let agreed = self.inputs.stock_anyway.iter().any(|link| link == description);
        let (header, carry, blocked) = match carry {
            Some(carry) if agreed => (Some(dragon::stock_anyway_header(&linker, Some(&carry))), None, None),
            Some(carry) => {
                let why =
                    dragon::carry_blocked_reason(true, dragon.use_dragon, dragon.exe.is_some(), true, Some(&carry));
                (None, Some(carry), why)
            }
            None => {
                let note = match (dragon.exe.is_some(), dragon.use_dragon) {
                    (true, true) => Some(dragon::PUBLISH_NOTE),
                    (true, false) => Some(dragon::SWITCHED_OFF_NOTE),
                    (false, _) => None,
                };
                // The first stock link of a build names the linker, once.
                let named = self.steps.iter().filter_map(Step::link).any(|l| l.header.is_some());
                ((!named).then(|| dragon::stock_header(&linker, note)), None, None)
            }
        };
        let link = LinkStep {
            linker: Linker::Stock,
            project,
            fell_back: false,
            carry,
            blocked,
            header,
            fallback: None,
            only_dragon: None,
        };
        Step::new(Command::new(linker, args, description), StepKind::Link(link), self.inputs.modules.link_env.clone())
    }

    fn dragon_link(
        &self,
        exe: &str,
        project: String,
        carry: Option<StockDependency>,
        mut args: Vec<String>,
        description: &str,
    ) -> Step {
        let modules = &self.inputs.modules;
        let link = LinkStep {
            linker: Linker::Dragon,
            project,
            fell_back: false,
            carry,
            blocked: None,
            header: None,
            fallback: None,
            only_dragon: modules.only_dragon_can(self.inputs.is_ship()),
        };
        // The stock fallback gets the plain args: `linker_modtools.exe` doesn't know Dragon's.
        let fallback =
            LinkStep { linker: Linker::Stock, fell_back: true, carry: None, only_dragon: None, ..link.clone() };
        let fallback = Step::new(
            Command::new(self.stock_exe(), args.clone(), description),
            StepKind::Link(fallback),
            modules.link_env.clone(),
        );

        let request = modules.request(self.inputs.tools_path).filter(|_| self.inputs.dragon.runtime_modules);
        let input = request.map(|contents| StepInput { path: modules.request_path.clone(), contents });
        args.extend(self.build_info_args());
        if let Some(input) = &input {
            args.extend(["-modules".to_string(), input.path.clone()]);
        }
        let mut env = dragon::install_environment(self.inputs.game_path, self.inputs.tools_path);
        env.push(("BBL_REAL_BUILD".to_string(), "1".to_string()));
        for (feature, enabled) in &modules.features {
            if let Some(variable) = modules::feature_variable(feature) {
                env.push((variable.to_string(), u8::from(*enabled).to_string()));
            }
        }
        env.extend(modules.link_env.clone());
        let link = LinkStep { fallback: Some(Box::new(fallback)), ..link };
        let command = Command::new(exe, args, format!("{description} (Dragon)"));
        Step { input, ..Step::new(command, StepKind::Link(link), env) }
    }
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
