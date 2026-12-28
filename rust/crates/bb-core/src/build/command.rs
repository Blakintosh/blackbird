//! One process to run: what `Models/BuildCommand.cs` holds, minus the callbacks (they're effects now).

use super::crucible::Compiler;
use super::dragon::StockDependency;
use super::text::file_name;

/// Who updates what (gscode-installer's release contract): every process Blackbird starts carries this, so
/// Ultrasound's own updater (run by the linker through snd_convert) defers to Blackbird's.
pub const MANAGED_UPDATES_VARIABLE: &str = "BO3MT_UPDATES_MANAGED_BY";
pub const MANAGED_UPDATES_HOST: &str = "blackbird";

/// An executable and its arguments, as `BuildCommand.ToCommandLine` shows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub env: Vec<(String, String)>,
    pub exe: String,
    pub args: Vec<String>,
    /// "Compile zm_x", "Link castle_weapons/weapons (Dragon)", "Run game".
    pub description: String,
}

impl Command {
    pub fn new(exe: impl Into<String>, args: Vec<String>, description: impl Into<String>) -> Self {
        Command { env: Vec::new(), exe: exe.into(), args, description: description.into() }
    }

    /// A command described by its executable's file name (the C# default description).
    pub fn bare(exe: impl Into<String>, args: Vec<String>) -> Self {
        let exe = exe.into();
        let description = file_name(&exe).to_string();
        Command { env: Vec::new(), exe, args, description }
    }

    /// The working folder a step runs in: the executable's own folder.
    pub fn working_dir(&self) -> &str {
        match self.exe.rfind(['\\', '/']) {
            Some(i) => &self.exe[..i],
            None => "",
        }
    }

    pub fn to_command_line(&self) -> String {
        format_command(&self.exe, &self.args)
    }
}

impl std::fmt::Display for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_command_line())
    }
}

/// `BuildCommand.FormatCommand`: each part quoted when it holds whitespace, with `"` escaped as `\"`.
pub fn format_command(exe: &str, args: &[String]) -> String {
    let mut out = quote_part(exe);
    for arg in args {
        out.push(' ');
        out.push_str(&quote_part(arg));
    }
    out
}

fn quote_part(value: &str) -> String {
    if value.is_empty() {
        return "\"\"".to_string();
    }
    let escaped = value.replace('"', "\\\"");
    if escaped.chars().any(char::is_whitespace) { format!("\"{escaped}\"") } else { escaped }
}

/// Which linker a link step runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Linker {
    Dragon,
    Stock,
}

impl Linker {
    /// The name the component registry records (`LinkOutcome.Linker`).
    pub fn name(self) -> &'static str {
        match self {
            Linker::Dragon => "dragon",
            Linker::Stock => "stock",
        }
    }
}

/// How a link step ended (`Models/BuildCommand.cs` `LinkOutcome`), for the status line's note and the
/// component registry (BB-DRAG-06).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkOutcome {
    pub linker: Linker,
    /// It ran because Dragon handed over.
    pub fell_back: bool,
    pub exit_code: i32,
    /// False when the step was refused before any linker started.
    pub ran: bool,
}

/// What a link step is beyond its command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkStep {
    pub linker: Linker,
    /// The project folder's name, as the registry records it.
    pub project: String,
    /// Whether this step is the stock linker running in Dragon's place.
    pub fell_back: bool,
    /// The project's stock-carry dependency, when it has a `.stockcarry.json` (the C# `CarryMarker`).
    pub carry: Option<StockDependency>,
    /// Refused before anything runs, with this reason (a carry project with no linker for it).
    pub blocked: Option<String>,
    /// The line naming the linker, shown before a stock link runs. A Dragon step's comes from Dragon itself.
    pub header: Option<String>,
    /// Runs instead when Dragon exits with one of its "use the stock linker" codes.
    pub fallback: Option<Box<Step>>,
    /// What the stock linker can't do for this link ("add Livewire"): with this, nothing falls back to it.
    pub only_dragon: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepKind {
    /// `gdtdb /update`, skipped when the gdtdb gate says nothing changed (BB-BUILD-06).
    GdtDb,
    Compile(Compiler),
    Light,
    Link(LinkStep),
}

impl StepKind {
    /// The step as its checkbox names it.
    pub fn label(&self) -> &'static str {
        match self {
            StepKind::GdtDb => "GDT update",
            StepKind::Compile(_) => "Compile",
            StepKind::Light => "Light",
            StepKind::Link(_) => "Link",
        }
    }
}

/// A file a step reads that Blackbird writes just before it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepInput {
    pub path: String,
    pub contents: String,
}

/// One build step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub command: Command,
    pub kind: StepKind,
    /// The step's own environment (Dragon's install variables); see [`Step::environment`].
    pub env: Vec<(String, String)>,
    pub input: Option<StepInput>,
}

impl Step {
    pub fn new(command: Command, kind: StepKind, env: Vec<(String, String)>) -> Self {
        Step { command, kind, env, input: None }
    }

    pub fn link(&self) -> Option<&LinkStep> {
        match &self.kind {
            StepKind::Link(link) => Some(link),
            _ => None,
        }
    }

    pub fn compiler(&self) -> Option<&Compiler> {
        match &self.kind {
            StepKind::Compile(compiler) => Some(compiler),
            _ => None,
        }
    }

    /// Dragon links it: its header and whether it reports progress come from probing the exe first.
    pub fn is_dragon(&self) -> bool {
        self.link().is_some_and(|l| l.linker == Linker::Dragon)
    }

    /// Everything the process's environment gets on top of Blackbird's: the step's own, then
    /// `BO3MT_UPDATES_MANAGED_BY=blackbird` (applied last, as `ManagedUpdates.Apply` is).
    pub fn environment(&self) -> Vec<(String, String)> {
        let mut env: Vec<(String, String)> =
            self.env.iter().filter(|(k, _)| k != MANAGED_UPDATES_VARIABLE).cloned().collect();
        env.push((MANAGED_UPDATES_VARIABLE.to_string(), MANAGED_UPDATES_HOST.to_string()));
        env
    }
}

/// How a tool is told where to report progress. The log shows the command line without it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgressFlag {
    /// `-progress <pipe>`, after Dragon's arguments.
    Dragon,
    /// `--hx-progress <pipe>`, before cod2map's arguments, whose last is the map.
    Crucible,
}

impl ProgressFlag {
    pub fn add_to(self, args: &mut Vec<String>, pipe: &str) {
        match self {
            ProgressFlag::Dragon => args.extend(["-progress".to_string(), pipe.to_string()]),
            ProgressFlag::Crucible => drop(args.splice(0..0, ["--hx-progress".to_string(), pipe.to_string()])),
        }
    }
}

/// The pipe Dragon reports progress on: `\\.\pipe\blackbird-link-<pid>-<guid, 32 hex digits>`.
pub fn progress_pipe_name(process_id: u32, guid_hex: &str) -> String {
    format!(r"\\.\pipe\blackbird-link-{process_id}-{guid_hex}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_cru_03_the_progress_pipe_goes_where_each_tool_reads_it() {
        let with = |flag: ProgressFlag| {
            let mut args = vec!["-loadFrom".to_string(), "a.map".to_string()];
            flag.add_to(&mut args, "PIPE");
            args.join(" ")
        };
        assert_eq!(with(ProgressFlag::Dragon), "-loadFrom a.map -progress PIPE");
        assert_eq!(with(ProgressFlag::Crucible), "--hx-progress PIPE -loadFrom a.map");
    }

    #[test]
    fn bb_build_01_command_lines_quote_whitespace_and_escape_quotes() {
        let args =
            vec!["-loadFrom".to_string(), "C:\\Program Files\\x.map".to_string(), String::new(), "a\"b".to_string()];
        assert_eq!(
            format_command("C:\\t\\bin\\cod2map64.exe", &args),
            "C:\\t\\bin\\cod2map64.exe -loadFrom \"C:\\Program Files\\x.map\" \"\" a\\\"b"
        );
        assert_eq!(format_command("x", &["a b\"c".to_string()]), "x \"a b\\\"c\"");
        assert_eq!(Command::bare("C:\\t\\gdtdb\\gdtdb.exe", vec![]).description, "gdtdb.exe");
        assert_eq!(Command::bare("C:\\t\\gdtdb\\gdtdb.exe", vec![]).working_dir(), "C:\\t\\gdtdb");
    }

    #[test]
    fn bb_build_08_every_step_carries_managed_updates_last() {
        let env = vec![("TA_GAME_PATH".into(), "C:\\g\\".into())];
        let step = Step::new(Command::bare("d.exe", vec!["-x".into()]), StepKind::Compile(Compiler::default()), env);
        assert_eq!(
            step.environment(),
            vec![("TA_GAME_PATH".into(), "C:\\g\\".into()), ("BO3MT_UPDATES_MANAGED_BY".into(), "blackbird".into())]
        );
        assert_eq!(progress_pipe_name(42, "ab12"), r"\\.\pipe\blackbird-link-42-ab12");
    }
}
