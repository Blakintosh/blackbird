//! Crucible, the Rust map compiler (BB-CRU-01..04): which program compiles, and every line the launcher says about it.
//! The process run and file reads stay in bb-services, which hands the text in.
//!
//! Crucible installs beside `cod2map64.exe` and takes cod2map's command line unchanged. With Compile with Crucible on
//! and Crucible there, the compile step runs it with the same arguments, working folder and environment; otherwise
//! cod2map64 compiles.

use serde_json::Value;

use super::command::ProgressFlag;
use super::dragon;
use super::text::{Stamp, eq_ignore_case, join};

/// The stock compiler's file name in the Mod Tools' `bin`.
pub const STOCK_EXE: &str = "cod2map64.exe";
/// Its name where a toolchain is shown.
pub const STOCK_NAME: &str = "cod2map64";
/// Crucible's file names in `bin`, the first that exists wins. Its own builds are still called `hexagon.exe`.
pub const EXE_NAMES: [&str; 2] = ["crucible.exe", "hexagon.exe"];
/// Names a Crucible to use instead of the installed one (a developer's own build).
pub const OVERRIDE_VARIABLE: &str = "BLACKBIRD_CRUCIBLE";
/// Prints `{"id":"hexagon","version":…,"capabilities":[…]}`.
pub const CAPABILITIES_FLAG: &str = "--hx-capabilities";
/// The capability Crucible lists when it takes `--hx-progress`.
const PROGRESS_CAPABILITY: &str = "progress";

/// The program a map's compile step runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Compiler {
    /// cod2map64. `missing` is why Crucible didn't compile though it was chosen.
    Stock { missing: Option<String> },
    Crucible {
        exe: String,
        /// The line its log opens with ([`header`]).
        header: String,
        /// It takes `--hx-progress`.
        progress: bool,
    },
}

impl Default for Compiler {
    fn default() -> Self {
        Compiler::Stock { missing: None }
    }
}

impl Compiler {
    /// The line before the compile's own: Crucible's, or why cod2map64 compiled in its place.
    pub fn log_header(&self) -> Option<String> {
        match self {
            Compiler::Stock { missing } => {
                missing.as_ref().map(|why| format!("[launcher] Compiling with the stock compiler ({STOCK_EXE}). {why}"))
            }
            Compiler::Crucible { header, .. } => Some(header.clone()),
        }
    }

    pub fn progress_flag(&self) -> Option<ProgressFlag> {
        matches!(self, Compiler::Crucible { progress: true, .. }).then_some(ProgressFlag::Crucible)
    }

    /// The line after a compile that failed. Crucible's failure stands, since cod2map64's output would differ; the
    /// log says how to switch.
    pub fn failure_note(&self, exit_code: i32) -> Option<String> {
        matches!(self, Compiler::Crucible { .. }).then(|| {
            format!("[launcher] Crucible stopped (exit {exit_code}). To use the stock compiler, choose cod2map64 beside Compile.")
        })
    }
}

/// Where Crucible may be, best first: only the override when it's set.
pub fn candidates(override_var: Option<&str>, tools_path: &str) -> Vec<String> {
    match override_var.filter(|v| !v.is_empty()) {
        Some(path) => vec![path.to_string()],
        None if tools_path.is_empty() => Vec::new(),
        None => EXE_NAMES.iter().map(|name| join(&[tools_path, "bin", name])).collect(),
    }
}

/// Whether `exe` is the Crucible the override names.
pub fn is_override(override_var: Option<&str>, exe: &str) -> bool {
    override_var.is_some_and(|path| !path.is_empty() && eq_ignore_case(path, exe))
}

/// Why Crucible can't compile.
pub fn missing_reason(override_var: Option<&str>, tools_path: &str) -> String {
    match override_var.filter(|v| !v.is_empty()) {
        Some(path) => format!("{OVERRIDE_VARIABLE} names {path}, which doesn't exist."),
        None => format!("Crucible isn't installed in {}.", join(&[tools_path, "bin"])),
    }
}

/// `hexagon.install.json` beside `hexagon.exe`: the commit and install time its deploy records.
pub fn manifest_path(exe: &str) -> String {
    format!("{}.install.json", exe.strip_suffix(".exe").unwrap_or(exe))
}

/// What `--hx-capabilities` said, and what the install manifest records.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrucibleInfo {
    pub version: Option<String>,
    pub progress: bool,
    pub commit: Option<String>,
    pub installed: Option<String>,
}

/// None for a Crucible that predates the flag: it prints cod2map's usage, and compiles without progress.
pub fn parse_info(capabilities: &str, manifest: Option<&str>) -> Option<CrucibleInfo> {
    let said = dragon::parse_capabilities(capabilities)?;
    let manifest: Option<Value> = manifest.and_then(|text| serde_json::from_str(text).ok());
    let text = |name: &str| manifest.as_ref()?.get(name)?.as_str().map(str::to_string);
    let progress = said.has(PROGRESS_CAPABILITY);
    Some(CrucibleInfo { version: said.version, progress, commit: text("commit"), installed: text("installed_utc") })
}

/// `^4Crucible 0.1.0 (3cf4748e1, installed 2026-11-15T20:04:11Z), compiling in place of cod2map64.exe`. The exe's
/// write time stands in for a missing manifest, and a dev build names its path.
pub fn header(exe: &str, info: Option<&CrucibleInfo>, dev_build: bool, written: Option<Stamp>) -> String {
    let said =
        |field: fn(&CrucibleInfo) -> &Option<String>| info.and_then(|i| field(i).as_deref()).filter(|v| !v.is_empty());
    let mut details = Vec::new();
    if dev_build {
        details.push(format!("dev build: {exe}"));
    }
    details.extend(said(|i| &i.commit).map(|commit| commit.chars().take(9).collect()));
    if let Some(installed) = said(|i| &i.installed) {
        details.push(format!("installed {installed}"));
    } else if let Some(stamp) = written {
        details.push(format!("built {}", stamp.date_time()));
    }
    let version = said(|i| &i.version).unwrap_or("(version unknown)");
    format!("^4Crucible {version} ({}), compiling in place of {STOCK_EXE}", details.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\BO3\bin\hexagon.exe";
    const CAPABILITIES: &str = r#"{"id":"hexagon","version":"0.1.0","capabilities":["progress"]}"#;

    #[test]
    fn bb_cru_01_the_override_replaces_the_installed_names() {
        assert_eq!(candidates(None, r"C:\BO3"), [r"C:\BO3\bin\crucible.exe", EXE]);
        assert_eq!(candidates(Some(r"D:\c.exe"), r"C:\BO3"), [r"D:\c.exe"]);
        assert_eq!(candidates(None, ""), [""; 0]);
    }

    #[test]
    fn bb_cru_02_the_header_names_the_build_that_compiles() {
        assert_eq!(manifest_path(EXE), r"C:\BO3\bin\hexagon.install.json");
        let manifest =
            r#"{"commit":"f8822a620f345809f64947b5c553027a1c26e172","installed_utc":"2026-12-01T02:05:19Z"}"#;
        let info = parse_info(CAPABILITIES, Some(manifest)).unwrap();
        assert!(info.progress);
        assert_eq!(
            header(EXE, Some(&info), false, None),
            "^4Crucible 0.1.0 (f8822a620, installed 2026-12-01T02:05:19Z), compiling in place of cod2map64.exe"
        );
        let stamp = Stamp { year: 2026, month: 12, day: 1, hour: 2, minute: 5 };
        assert_eq!(
            header(r"D:\c.exe", parse_info(CAPABILITIES, None).as_ref(), true, Some(stamp)),
            format!(
                r"^4Crucible 0.1.0 (dev build: D:\c.exe, built {}), compiling in place of cod2map64.exe",
                stamp.date_time()
            )
        );
        assert_eq!(parse_info("usage: cod2map [options] mapname", Some(manifest)), None, "it predates the flag");
    }
}
