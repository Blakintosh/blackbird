//! Tools > Components (BB-COMP-03..05): the six rows (Blackbird, Apex, Dragon, Stock Library, Ultrasound, Radiant
//! integration) and the "Use directly" verdict, from the Stock Library when it answers, else the local rules.
//! Touches the disk and runs `dragon -capabilities` and `stocklib status`, so never on the UI thread.

use std::path::{Path, PathBuf};

use bb_core::build::dragon::{self, CARRY_CONTRACT, OVERRIDE_VARIABLE};
use serde_json::Value;

use super::io::ComponentIo;
use super::registry::read_text_field;
use super::spec::ULTRASOUND;
use crate::runner::STATUS_TIMEOUT;

/// Translate Dragon CLI names to versioned installer capability names.
pub fn module_capabilities(info: &dragon::DragonInfo) -> impl Iterator<Item = String> + '_ {
    info.capabilities.iter().map(|name| match name.as_str() {
        "runtime-modules" | "hotpatch" => format!("link.{name}@1"),
        _ => name.clone(),
    })
}

pub const APEX_URL: &str = "https://github.com/Blakintosh/apex/releases/latest";
pub const ULTRASOUND_URL: &str = "https://github.com/Blakintosh/ultrasound/releases/latest";
pub const DRAGON_URL: &str = "https://github.com/Blakintosh/dragon-releases/releases/latest";
pub const STOCK_LIBRARY_URL: &str = "https://github.com/Blakintosh/stocklib-releases/releases/latest";
pub const MT_PLUGINS_URL: &str = "https://github.com/Aidan601/MTPlugins";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    Ready,
    Attention,
    Missing,
}

/// One row of Tools > Components.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentRow {
    pub id: &'static str,
    pub name: &'static str,
    pub state: RowState,
    pub state_text: String,
    pub detail: String,
    /// "Get Dragon" and its page, for a missing component.
    pub action: Option<(&'static str, &'static str)>,
}

impl ComponentRow {
    fn new(
        id: &'static str,
        name: &'static str,
        state: RowState,
        state_text: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self { id, name, state, state_text: state_text.into(), detail: detail.into(), action: None }
    }

    fn get(mut self, label: &'static str, url: &'static str) -> Self {
        self.action = Some((label, url));
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentsReport {
    pub module_capabilities: Vec<String>,
    pub install_path: String,
    pub rows: Vec<ComponentRow>,
    /// Dragon is the linker builds use.
    pub use_dragon: bool,
    pub use_directly: bool,
    pub use_directly_reason: String,
}

/// The Crucible that would compile, when there is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrucibleFacts {
    pub version: Option<String>,
    pub dev_build: bool,
    /// Crucible is chosen as the compiler.
    pub chosen: bool,
}

/// Listed only where it's installed: it isn't released, so there's nothing to get.
fn crucible_row(crucible: &CrucibleFacts) -> ComponentRow {
    let kind = if crucible.dev_build { "dev build" } else { "installed" };
    let text = crucible.version.as_ref().map_or_else(|| kind.to_string(), |v| format!("{v} · {kind}"));
    let detail = if crucible.chosen {
        "Compiles your maps in place of cod2map64."
    } else {
        "A map compiler that can take cod2map64's place. Choose it beside a map's Compile step."
    };
    ComponentRow::new("crucible", "Crucible", RowState::Ready, text, detail)
}

/// What the Dragon row found, for the local "Use directly" rules.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DragonFacts {
    pub module_capabilities: Vec<String>,
    pub found: bool,
    pub can_carry: bool,
    pub dev_build: bool,
    pub carry_contract: Option<i32>,
}

/// What the Stock Library row found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StockFacts {
    pub installed: bool,
    pub has_index: bool,
    pub exe: Option<PathBuf>,
}

/// The local "Use directly" rules, used when the Stock Library can't answer (BB-COMP-05).
pub fn use_directly(dragon: &DragonFacts, stock: &StockFacts, use_dragon: bool) -> (bool, String) {
    let no = |text: String| (false, text);
    if !dragon.found && dragon.dev_build {
        return no(format!("{OVERRIDE_VARIABLE} names a Dragon that isn't there, so builds use the stock linker."));
    }
    if !dragon.found {
        return no("Dragon isn't installed, so only the stock linker is available.".into());
    }
    if let Some(contract) = dragon.carry_contract.filter(|c| *c != CARRY_CONTRACT) {
        return no(format!(
            "Dragon's carry contract is {contract}; Blackbird and the Stock Library need {CARRY_CONTRACT}. Update them to the same release."
        ));
    }
    if !dragon.can_carry {
        return no("This Dragon can't carry stock assets. Update it.".into());
    }
    if !stock.installed {
        return no("Stock Library isn't installed, so Dragon has no index of the stock assets.".into());
    }
    if !stock.has_index {
        return no("The Stock Library index isn't built yet.".into());
    }
    if !use_dragon {
        return no("Dragon isn't the linker in use. Choose it beside Link in the build steps. Until then, projects that use stock assets won't build.".into());
    }
    if dragon.dev_build {
        return (
            true,
            format!(
                "Stock assets link by name with the dev build of Dragon ({OVERRIDE_VARIABLE}); the Stock Library may judge the installed Dragon instead."
            ),
        );
    }
    (true, "Stock assets link by name; Dragon carries them, so there are no copies to make.".into())
}

/// `stocklib status --install <BO3> --json`'s `verdicts.use_directly`, from its stdout, when it exited 0.
pub fn parse_stock_verdict(exit_code: i32, stdout: &str) -> Option<(bool, String)> {
    if exit_code != 0 {
        return None;
    }
    let root: Value = serde_json::from_str(stdout.trim()).ok()?;
    let verdict = root.get("verdicts")?.get("use_directly")?;
    let ok = verdict.get("ok")?.as_bool()?;
    let reason = verdict.get("reason")?.as_str()?;
    let fix = verdict.get("fix").and_then(Value::as_str).filter(|f| !f.is_empty());
    Some((
        ok,
        match fix {
            Some(fix) => format!("{}. {}.", reason.trim_end_matches('.'), fix.trim_end_matches('.')),
            None => reason.to_string(),
        },
    ))
}

fn product_name_contains(exe: &Path, word: &str) -> bool {
    crate::win32::version_info(exe)
        .and_then(|v| v.product_name)
        .is_some_and(|n| n.to_lowercase().contains(&word.to_lowercase()))
}

fn product_version(exe: &Path) -> Option<String> {
    let version = crate::win32::version_info(exe)?.product_version?;
    let text = version.split('+').next().unwrap_or("").trim().to_string();
    (!text.is_empty()).then_some(text)
}

impl ComponentIo {
    /// Reads the install for Tools > Components. `app_version` is Blackbird's.
    pub fn scan(&self, use_dragon: bool, crucible: Option<&CrucibleFacts>, app_version: &str) -> ComponentsReport {
        let tools = if self.tools_path.trim().is_empty() { self.game_path.clone() } else { self.tools_path.clone() };
        let bin = Path::new(&tools).join("bin");
        let (dragon_row, dragon) = self.scan_dragon(&tools);
        let (stock_row, stock) = self.scan_stock(&bin);
        let mut rows = vec![
            ComponentRow::new(
                "blackbird",
                "Blackbird",
                RowState::Ready,
                format!("{app_version} · this app"),
                "Builds, runs and publishes your mods.",
            ),
            self.scan_apex(&bin),
        ];
        rows.extend(crucible.map(crucible_row));
        rows.extend([dragon_row, stock_row, self.scan_ultrasound(), radiant_row(&bin, stock.installed)]);
        // The Stock Library's verdict is the one Apex and Radiant show; when it answers, this view shows the same,
        // except a yes while builds here use the stock linker, which it can't know.
        let use_dragon_now = use_dragon && dragon.found;
        let (on, reason) = stock
            .exe
            .as_deref()
            .and_then(|exe| self.stock_verdict(exe, &tools))
            .filter(|(on, _)| use_dragon_now || !on)
            .unwrap_or_else(|| use_directly(&dragon, &stock, use_dragon));
        ComponentsReport {
            module_capabilities: dragon.module_capabilities,
            install_path: self.game_path.clone(),
            rows,
            use_dragon: use_dragon_now,
            use_directly: on,
            use_directly_reason: reason,
        }
    }

    fn stock_verdict(&self, exe: &Path, tools: &str) -> Option<(bool, String)> {
        let args = ["status", "--install", &self.game_path, "--json"].map(String::from);
        let env = dragon::install_environment(&self.game_path, tools);
        let result = self.runner.run(exe, &args, &env, STATUS_TIMEOUT);
        if !result.started {
            return None;
        }
        parse_stock_verdict(result.exit_code, &result.stdout)
    }

    fn scan_apex(&self, bin: &Path) -> ComponentRow {
        const DETAIL: &str = "Edit GDT assets with live previews, and make local copies of stock assets.";
        let alongside = bin.join("Apex.exe");
        let replacing = bin.join("asseteditor_modtools.exe");
        let exe = if alongside.is_file() {
            Some(alongside)
        } else if replacing.is_file() && product_name_contains(&replacing, "Apex") {
            Some(replacing)
        } else {
            None
        };
        let Some(exe) = exe else {
            return ComponentRow::new("apex", "Apex", RowState::Missing, "not installed", DETAIL)
                .get("Get Apex", APEX_URL);
        };
        let version = self.registry.entry_text(&self.game_path, "apex", "version").or_else(|| product_version(&exe));
        let text = version.map_or_else(|| "installed".to_string(), |v| format!("{v} · installed"));
        ComponentRow::new("apex", "Apex", RowState::Ready, text, DETAIL)
    }

    fn scan_dragon(&self, tools: &str) -> (ComponentRow, DragonFacts) {
        let override_var = self.dragon_override.as_deref();
        let configured = dragon::configured_path(override_var, tools);
        if configured.is_empty() || !Path::new(&configured).is_file() {
            let named = override_var.filter(|v| !v.is_empty());
            let row = ComponentRow::new(
                "dragon",
                "Dragon",
                RowState::Missing,
                if named.is_some() { "dev build missing" } else { "not installed" },
                match named {
                    Some(named) => format!(
                        "{OVERRIDE_VARIABLE} names {named}, which doesn't exist, so builds use the stock linker."
                    ),
                    None => "A faster linker, and it links stock assets by name so you don't have to copy them.".into(),
                },
            )
            .get("Get Dragon", DRAGON_URL);
            return (row, DragonFacts { dev_build: named.is_some(), ..DragonFacts::default() });
        }
        let exe = configured;
        let dev = dragon::is_override(override_var, &exe);
        let info = self.dragon_info(Path::new(&exe));
        let kind = if dev { "dev build" } else { "installed" };
        let prefix = match info.as_ref().and_then(|i| i.version.as_deref()) {
            Some(version) => format!("{version} · {kind}"),
            None => kind.to_string(),
        };
        let installed = dragon::installed_path(tools);
        let dev_note = if !dev {
            String::new()
        } else if Path::new(&installed).is_file() {
            format!(
                " This is the dev build {exe} ({OVERRIDE_VARIABLE}); the installed Dragon at {installed} isn't used."
            )
        } else {
            format!(" This is the dev build {exe} ({OVERRIDE_VARIABLE}), not an installed Dragon.")
        };
        let carries = info.as_ref().is_some_and(dragon::DragonInfo::has_stock_carry);
        let contract = info.as_ref().and_then(|i| i.carry_contract);
        let facts = |can_carry: bool, carry_contract: Option<i32>| DragonFacts {
            module_capabilities: info.iter().flat_map(module_capabilities).collect(),
            found: true,
            can_carry,
            dev_build: dev,
            carry_contract,
        };
        if carries && contract == Some(CARRY_CONTRACT) {
            let row = ComponentRow::new(
                "dragon",
                "Dragon",
                RowState::Ready,
                format!("{prefix} · stock-carry"),
                format!("Supports linking stock assets by name.{dev_note}"),
            );
            return (row, facts(true, contract));
        }
        if carries {
            let shown = contract.map_or_else(|| "unknown".to_string(), |c| c.to_string());
            let row = ComponentRow::new(
                "dragon",
                "Dragon",
                RowState::Attention,
                format!("{prefix} · carry contract {shown}"),
                format!(
                    "This Dragon speaks a different stock-carry contract than Blackbird and the Stock Library ({CARRY_CONTRACT}). Update both to the same release.{dev_note}"
                ),
            );
            return (row, facts(false, contract));
        }
        let row = ComponentRow::new(
            "dragon",
            "Dragon",
            RowState::Attention,
            format!("{prefix} · no stock-carry"),
            format!(
                "This version links faster but can't use stock assets directly. Update it to carry them.{dev_note}"
            ),
        );
        (row, facts(false, None))
    }

    fn scan_stock(&self, bin: &Path) -> (ComponentRow, StockFacts) {
        let exe = bin.join("stocklib").join("stocklib.exe");
        let found = if exe.is_file() {
            Some(exe.clone())
        } else {
            self.registry.entry_text(&self.game_path, "stocklib", "path").map(PathBuf::from).filter(|p| p.is_file())
        };
        let Some(found) = found else {
            let row = ComponentRow::new(
                "stocklib",
                "Stock Library",
                RowState::Missing,
                "not installed",
                "Every stock asset in search, previews and Create local copy, and what Dragon links by name.",
            )
            .get("Get Stock Library", STOCK_LIBRARY_URL);
            return (row, StockFacts::default());
        };
        let version =
            self.registry.entry_text(&self.game_path, "stocklib", "version").or_else(|| product_version(&exe));
        let prefix = version.map_or_else(|| "installed".to_string(), |v| format!("{v} · installed"));
        let db = std::fs::metadata(self.registry.stock_db(&self.game_path)).ok().filter(std::fs::Metadata::is_file);
        let Some(db) = db else {
            let row = ComponentRow::new(
                "stocklib",
                "Stock Library",
                RowState::Attention,
                format!("{prefix} · no index"),
                "The stock index isn't built yet. Apex and Radiant build it when they open.",
            );
            return (row, StockFacts { installed: true, has_index: false, exe: Some(found) });
        };
        let date = db
            .modified()
            .map(|m| chrono::DateTime::<chrono::Local>::from(m).format("%-d %b %Y").to_string())
            .unwrap_or_default();
        let row = ComponentRow::new(
            "stocklib",
            "Stock Library",
            RowState::Ready,
            format!("{prefix} · index {date}"),
            "Stock assets in search, previews and Create local copy.",
        );
        (row, StockFacts { installed: true, has_index: true, exe: Some(found) })
    }

    fn scan_ultrasound(&self) -> ComponentRow {
        const DETAIL: &str = "Replaces the Mod Tools sound converter.";
        let converter = Path::new(&self.game_path).join("sound").join("snd_convert.exe");
        if converter.is_file() && self.is_installed(&ULTRASOUND, &converter) {
            let version = product_version(&converter)
                .or_else(|| read_text_field(&self.registry.entry(&self.game_path, "ultrasound"), "version"));
            let text = version.map_or_else(|| "installed".to_string(), |v| format!("{v} · installed"));
            return ComponentRow::new("ultrasound", "Ultrasound", RowState::Ready, text, DETAIL);
        }
        ComponentRow::new("ultrasound", "Ultrasound", RowState::Missing, "not installed", DETAIL)
            .get("Get Ultrasound", ULTRASOUND_URL)
    }
}

/// The Radiant integration row: MTPlugins' `RadiantPlugins.dll` and the `StockLibrary` plugin.
pub fn radiant_row(bin: &Path, stock_installed: bool) -> ComponentRow {
    let plugins = bin.join("plugins");
    let host = plugins.join("RadiantPlugins.dll").is_file();
    let plugin = plugins.join("StockLibrary").join("StockLibrary.dll").is_file();
    let row =
        |state, text: &str, detail: &str| ComponentRow::new("radiant", "Radiant integration", state, text, detail);
    if host && plugin {
        return row(
            RowState::Ready,
            "MTPlugins + StockLibrary plugin",
            "Stock models in Radiant's model browser, and dragging one in links without a copy.",
        );
    }
    if host {
        return row(
            RowState::Attention,
            "MTPlugins found · no StockLibrary plugin",
            if stock_installed {
                "The StockLibrary plugin adds stock models to Radiant's model browser. Reinstall Stock Library to add it."
            } else {
                "The StockLibrary plugin comes with Stock Library and adds stock models to Radiant's model browser."
            },
        );
    }
    row(
        RowState::Attention,
        "MTPlugins not found",
        "Stock models in Radiant's model browser need MTPlugins, a free Radiant plugin host.",
    )
    .get("Get MTPlugins", MT_PLUGINS_URL)
}

#[cfg(test)]
#[path = "scan_tests.rs"]
mod tests;
