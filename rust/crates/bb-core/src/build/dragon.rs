//! Dragon, the Rust linker: its exit codes, the stock-carry marker, `-capabilities`, and every line the
//! launcher says about it. Ported from `Services/DragonLinker.cs`; the process runs and file reads stay in
//! bb-services, which hand the text in.

use serde_json::Value;

use super::text::{Stamp, eq_ignore_case, file_name, join};

/// An input Dragon can't convert yet; the stock linker should link instead.
pub const EXIT_UNSUPPORTED: i32 = 0x0BB1_0001;
/// Dragon failed or crashed; the stock linker should link instead.
pub const EXIT_INTERNAL: i32 = 0x0BB1_0002;
/// A carried stock asset failed. Never a fallback: the stock linker can't link stock-only assets.
pub const EXIT_STOCK_CARRY: i32 = 0x0BB1_0003;
/// The game holds the link's outputs. Dragon's own failed build, never a fallback.
pub const EXIT_OUTPUTS_HELD: i32 = 0x0BB1_0004;

pub const STOCK_CARRY_CAPABILITY: &str = "stock-carry";
pub const STOCK_SOUND_CAPABILITY: &str = "stock-sound";
/// The stock-carry contract this launcher and the Stock Library understand.
pub const CARRY_CONTRACT: i32 = 1;

pub const CARRY_HINT: &str = "Create a local copy in Apex, or choose Dragon as the linker.";
pub const SOUND_HINT: &str = "Apex's Stock sounds view can make local copies of them, or choose Dragon as the linker.";
pub const SWITCHED_OFF_NOTE: &str = "Dragon is installed, but the stock linker is chosen.";
pub const PUBLISH_NOTE: &str = "Prepare for publish always links with it.";
/// Names a Dragon to use instead of the installed one (a developer's own build).
pub const OVERRIDE_VARIABLE: &str = "BLACKBIRD_DRAGON";

/// `0x0BB10001` as the launcher prints exit codes (`{code:X8}`).
pub fn hex_exit(code: i32) -> String {
    format!("0x{:08X}", code.cast_unsigned())
}

/// The marker Dragon writes beside a zone's source when a link carried stock assets.
pub fn carry_marker_path(project_folder: &str, zone: &str) -> String {
    join(&[project_folder, "zone_source", &format!("{zone}.stockcarry.json")])
}

/// What a map needs Dragon for, read from its marker (BB-DRAG-02).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StockDependency {
    pub marker: String,
    /// Carried assets; -1 when the marker can't be read (still a dependency).
    pub assets: i32,
    pub sound_aliases: i32,
}

impl StockDependency {
    /// Only stock sounds: no carried asset, at least one carried alias.
    pub fn sound_only(&self) -> bool {
        self.assets == 0 && self.sound_aliases > 0
    }

    pub fn capability(&self) -> &'static str {
        if self.sound_only() { STOCK_SOUND_CAPABILITY } else { STOCK_CARRY_CAPABILITY }
    }

    /// "stock assets", or "3 stock sounds" for a sound-only map.
    pub fn what(&self) -> String {
        if !self.sound_only() {
            return "stock assets".to_string();
        }
        let n = self.sound_aliases;
        format!("{n} stock sound{}", if n == 1 { "" } else { "s" })
    }

    pub fn hint(&self) -> &'static str {
        if self.sound_only() { SOUND_HINT } else { CARRY_HINT }
    }
}

fn what_of(dependency: Option<&StockDependency>) -> String {
    dependency.map_or_else(|| "stock assets".to_string(), StockDependency::what)
}

fn hint_of(dependency: Option<&StockDependency>) -> &'static str {
    dependency.map_or(CARRY_HINT, StockDependency::hint)
}

fn sound_only(dependency: Option<&StockDependency>) -> bool {
    dependency.is_some_and(StockDependency::sound_only)
}

/// `StockDependencyOf` for a marker that exists: `text` is its contents, or None when it couldn't be read.
/// It counts when `carried` isn't an empty array or `sound_aliases` isn't 0; anything unreadable counts.
pub fn stock_dependency(marker: &str, text: Option<&str>) -> Option<StockDependency> {
    let (assets, sound_aliases) = text.map_or((-1, 0), read_carry_marker);
    (assets != 0 || sound_aliases != 0).then(|| StockDependency { marker: marker.to_string(), assets, sound_aliases })
}

fn read_carry_marker(text: &str) -> (i32, i32) {
    let Ok(root) = serde_json::from_str::<Value>(text) else {
        return (-1, 0);
    };
    let Some(root) = root.as_object() else {
        return (-1, 0);
    };
    let assets = match root.get("carried") {
        Some(Value::Array(items)) => i32::try_from(items.len()).unwrap_or(i32::MAX),
        _ => -1,
    };
    let aliases = root.get("sound_aliases").and_then(Value::as_i64).and_then(|n| i32::try_from(n).ok()).unwrap_or(0);
    (assets, aliases)
}

/// `TA_GAME_PATH` and `TA_TOOLS_PATH` (each with a trailing `\`) for the install a Dragon run is for. The tools
/// path falls back to the game path.
pub fn install_environment(game_path: &str, tools_path: &str) -> Vec<(String, String)> {
    fn folder(path: &str) -> Option<String> {
        if path.trim().is_empty() {
            return None;
        }
        let is_root = path.len() == 3 && path.as_bytes()[1] == b':';
        let trimmed = if is_root { path } else { path.trim_end_matches(['\\', '/']) };
        Some(format!("{trimmed}\\"))
    }
    let game = folder(game_path);
    let tools = folder(tools_path).or_else(|| game.clone());
    let mut env = Vec::new();
    if let Some(game) = game {
        env.push(("TA_GAME_PATH".to_string(), game));
    }
    if let Some(tools) = tools {
        env.push(("TA_TOOLS_PATH".to_string(), tools));
    }
    env
}

/// The installed Dragon's place, `<tools>\bin\dragon.exe`, or "" without a tools path.
pub fn installed_path(tools_path: &str) -> String {
    if tools_path.is_empty() { String::new() } else { join(&[tools_path, "bin", "dragon.exe"]) }
}

/// `BLACKBIRD_DRAGON` when set and non-empty, else the installed path (BB-BUILD-08).
pub fn configured_path(override_var: Option<&str>, tools_path: &str) -> String {
    match override_var {
        Some(path) if !path.is_empty() => path.to_string(),
        _ => installed_path(tools_path),
    }
}

/// Why Dragon can't be chosen as the linker, or None when the configured Dragon exists.
pub fn missing_reason(override_var: Option<&str>, configured: &str, exists: bool) -> Option<String> {
    if exists {
        return None;
    }
    Some(if override_var.is_some_and(|v| !v.is_empty()) {
        format!("{OVERRIDE_VARIABLE} names {configured}, which doesn't exist. The stock linker links every build.")
    } else {
        format!("Dragon isn't installed (Blackbird looks for {configured}). The stock linker links every build.")
    })
}

/// Whether `exe` is the Dragon `BLACKBIRD_DRAGON` names (a developer's build).
pub fn is_override(override_var: Option<&str>, exe: &str) -> bool {
    override_var.is_some_and(|path| !path.is_empty() && eq_ignore_case(path, exe))
}

/// Whether the usage text Dragon prints when run bare lists `option` (`-progress`, BB-BUILD-10).
pub fn supports_option(usage: &str, option: &str) -> bool {
    usage.contains(option)
}

/// What `dragon -capabilities` said (BB-DRAG-05).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DragonInfo {
    pub version: Option<String>,
    pub capabilities: Vec<String>,
    pub commit: Option<String>,
    /// `build_date`, else `built`.
    pub built: Option<String>,
    pub carry_contract: Option<i32>,
}

impl DragonInfo {
    pub fn has(&self, capability: &str) -> bool {
        self.capabilities.iter().any(|c| c == capability)
    }

    pub fn has_stock_carry(&self) -> bool {
        self.has(STOCK_CARRY_CAPABILITY)
    }
}

/// Reads `-capabilities` output: the JSON object from the first `{` (trailing commas allowed). None for a
/// linker that predates `-capabilities` (its usage text isn't JSON).
pub fn parse_capabilities(output: &str) -> Option<DragonInfo> {
    let start = output.find('{')?;
    let root: Value = serde_json::from_str(&strip_trailing_commas(&output[start..])).ok()?;
    let root = root.as_object()?;
    let text = |name: &str| root.get(name).and_then(Value::as_str).map(str::to_string);
    let capabilities = match root.get("capabilities") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        _ => Vec::new(),
    };
    Some(DragonInfo {
        version: text("version"),
        capabilities,
        commit: text("commit"),
        built: text("build_date").or_else(|| text("built")),
        carry_contract: root.get("carry_contract").and_then(Value::as_i64).and_then(|n| i32::try_from(n).ok()),
    })
}

/// `JsonDocumentOptions.AllowTrailingCommas`: drops a comma that only whitespace separates from `}` or `]`.
fn strip_trailing_commas(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let (mut in_string, mut escaped) = (false, false);
    for (i, &c) in chars.iter().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
        } else if c == ',' && chars[i + 1..].iter().find(|c| !c.is_whitespace()).is_some_and(|n| matches!(n, '}' | ']'))
        {
            continue;
        }
        out.push(c);
    }
    out
}

/// The coloured line before Dragon's output (BB-DRAG-01):
/// `^4Dragon 1.0.0 (dev build: <path>, a1b2c3d4e, built 12 Oct 2026 21:04)`. `written` is the exe's local write
/// time, used when the linker doesn't report its build date.
pub fn header(exe: &str, info: Option<&DragonInfo>, dev_build: bool, written: Option<Stamp>) -> String {
    let mut details = Vec::new();
    if dev_build {
        details.push(format!("dev build: {exe}"));
    }
    if let Some(commit) = info.and_then(|i| i.commit.as_deref()).filter(|c| !c.is_empty()) {
        let short = if commit.chars().count() > 12 { commit.chars().take(9).collect() } else { commit.to_string() };
        details.push(short);
    }
    if let Some(built) = info.and_then(|i| i.built.as_deref()).filter(|b| !b.is_empty()) {
        details.push(format!("built {built}"));
    } else if let Some(stamp) = written {
        details.push(format!("built {}", stamp.date_time()));
    }
    let version = info.and_then(|i| i.version.as_deref()).filter(|v| !v.is_empty()).unwrap_or("(version unknown)");
    format!("^4Dragon {version} ({})", details.join(", "))
}

/// The plain line before the stock linker's first link of a build.
pub fn stock_header(linker_exe: &str, note: Option<&str>) -> String {
    let note = note.map(|n| format!(" {n}")).unwrap_or_default();
    format!("[launcher] Linking with the stock linker ({}).{note}", file_name(linker_exe))
}

/// The warning line before a carry map's link when the user chose the stock linker anyway (BB-DRAG-03).
pub fn stock_anyway_header(linker_exe: &str, dependency: Option<&StockDependency>) -> String {
    format!(
        "^3[launcher] Linking with the stock linker ({}) anyway: the {} Dragon carried for this map are left out.",
        file_name(linker_exe),
        what_of(dependency)
    )
}

/// The question before linking a map that needs Dragon with the stock linker.
pub fn stock_anyway_message(dependency: Option<&StockDependency>) -> String {
    let sounds = sound_only(dependency);
    format!(
        "This map uses {} carried by Dragon. Install Dragon or switch it on; linking with the stock linker will leave {} out.{}",
        what_of(dependency),
        if sounds { "those sounds" } else { "those assets" },
        if sounds { " Apex's Stock sounds view can make local copies of them." } else { "" }
    )
}

/// What happens after a Dragon step ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Its result stands (success, or errors the log shows).
    Accept,
    /// The stock linker links this instead.
    UseStockLinker,
    /// The build fails here: the stock linker would drop the carried assets.
    FailStockCarry,
    /// The build fails here: the stock linker would leave the project's modules out.
    FailModules,
}

pub fn means_use_stock(exit_code: i32) -> bool {
    matches!(exit_code, EXIT_UNSUPPORTED | EXIT_INTERNAL)
}

/// The one fallback rule (BB-BUILD-09).
pub fn after_step(exit_code: i32, depends_on_carry: bool, only_dragon: bool) -> Next {
    if exit_code == EXIT_STOCK_CARRY {
        Next::FailStockCarry
    } else if !means_use_stock(exit_code) {
        Next::Accept
    } else if depends_on_carry {
        Next::FailStockCarry
    } else if only_dragon {
        Next::FailModules
    } else {
        Next::UseStockLinker
    }
}

/// The line after Dragon couldn't link a project the stock linker can't stand in for. `what` is
/// [`only_dragon_can`](super::modules::ProjectModules::only_dragon_can).
pub fn modules_failure_message(exit_code: i32, what: &str) -> String {
    format!(
        "Dragon couldn't link this project (exit {}), and the stock linker can't {what}, so it wasn't used.",
        hex_exit(exit_code)
    )
}

/// Why a carry project can't be linked with the linker about to run, or None when it can.
pub fn carry_blocked_reason(
    depends_on_carry: bool,
    use_dragon: bool,
    linker_found: bool,
    has_stock_carry: bool,
    dependency: Option<&StockDependency>,
) -> Option<String> {
    if !depends_on_carry {
        return None;
    }
    let head = format!("This project uses {} that only Dragon can link", what_of(dependency));
    let hint = hint_of(dependency);
    let why = if !use_dragon {
        "Dragon isn't chosen as the linker".to_string()
    } else if !linker_found {
        "Dragon isn't installed".to_string()
    } else if !has_stock_carry {
        format!("this Dragon can't carry {}", if sound_only(dependency) { "stock sounds" } else { "stock assets" })
    } else {
        return None;
    };
    Some(format!("{head}, and {why}, so the stock linker would drop them. {hint}"))
}

/// The line after a failed link of a carry project.
pub fn carry_failure_message(exit_code: i32, dependency: Option<&StockDependency>) -> String {
    let hint = hint_of(dependency);
    let code = hex_exit(exit_code);
    let carry = exit_code == EXIT_STOCK_CARRY;
    match dependency.filter(|d| d.sound_only()) {
        Some(_) if carry => format!(
            "Dragon couldn't carry every stock sound this project uses (exit {code}). The stock linker can't link them, so it wasn't used. {hint}"
        ),
        Some(d) => format!(
            "Dragon couldn't link this project (exit {code}), and it uses {} only Dragon can link, so the stock linker wasn't used. {hint}",
            d.what()
        ),
        None if carry => format!(
            "Dragon couldn't carry every stock asset this project uses (exit {code}). The stock linker can't link them, so it wasn't used. {hint}"
        ),
        None => format!(
            "Dragon couldn't link this project (exit {code}), and it uses stock assets only Dragon can link, so the stock linker wasn't used. {hint}"
        ),
    }
}

#[cfg(test)]
#[path = "dragon_tests.rs"]
mod tests;
