//! Dvars a launch passes to the game (BB-GAME-06): the catalogue embedded from the dvar dump, the Dev and Ship
//! launch configs and their presets, and the rules that turn saved values into `+set name value` arguments.
//!
//! Ported from `Models/Dvar.cs`, `Models/LaunchConfig.cs`, `ViewModels/DvarsDialogViewModel.cs` and the launch
//! config half of `MainWindowViewModel`.

use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Read};

use crate::build::text::{cmp_ignore_case, contains_ignore_case, group_thousands, read_lines};

/// The zipped CSVs of dvars set from GSC/CSC, one file per type (`dvar_bool.csv`, `dvar_int.csv`, …).
pub const EMBEDDED_CATALOGUE: &[u8] = include_bytes!("../../../../Blackbird/Data/Bo3_Dvars_Set_Via_Gsc_Csc_Only.zip");

/// Saved dvar values: name → the value text the dialog shows.
pub type DvarValues = BTreeMap<String, String>;

/// The two launch configs. Their names are the keys dvars and the build language are saved under.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LaunchConfig {
    #[default]
    Dev,
    Ship,
}

impl LaunchConfig {
    pub const ALL: [LaunchConfig; 2] = [LaunchConfig::Dev, LaunchConfig::Ship];

    /// `LaunchConfigIndex`: 1 is Ship, anything else Dev.
    pub fn from_index(index: i32) -> Self {
        if index == 1 { LaunchConfig::Ship } else { LaunchConfig::Dev }
    }

    pub fn name(self) -> &'static str {
        match self {
            LaunchConfig::Dev => "Dev",
            LaunchConfig::Ship => "Ship",
        }
    }

    /// The dvars a config starts with, and what Reset returns it to.
    pub fn preset(self) -> DvarValues {
        let (developer, on) = match self {
            LaunchConfig::Dev => ("2", "true"),
            LaunchConfig::Ship => ("0", "false"),
        };
        [("developer", developer), ("scr_mod_enable_devblock", on), ("com_clientfieldsDebug", on)]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    /// The dvars dialog's Reset button: "Reset to Dev defaults".
    pub fn reset_label(self) -> String {
        format!("Reset to {} defaults", self.name())
    }

    /// The Launch config button's face: "Dev · Offline".
    pub fn summary(self, online: bool) -> String {
        format!("{} · {}", self.name(), if online { "Online" } else { "Offline" })
    }
}

/// A config's saved dvars, seeded from its preset on first use (`ApplyEnvironmentDvars`).
pub fn values_for(saved: &HashMap<String, DvarValues>, config: LaunchConfig) -> DvarValues {
    saved.get(config.name()).cloned().unwrap_or_else(|| config.preset())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DvarType {
    Bool,
    Int,
    String,
}

/// One catalogue entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DvarDef {
    pub name: String,
    pub description: String,
    pub ty: DvarType,
    pub min: i32,
    pub max: i32,
    /// Passed as `+name value` rather than `+set name value`.
    pub is_cmd: bool,
    /// "bool", "int", "float", "cmd", …: the CSV it came from.
    pub kind: String,
}

impl DvarDef {
    fn manual(name: &str, description: &str, ty: DvarType, min: i32, max: i32, is_cmd: bool) -> Self {
        let kind = if is_cmd {
            "cmd".to_string()
        } else {
            match ty {
                DvarType::Bool => "bool",
                DvarType::Int => "int",
                DvarType::String => "string",
            }
            .to_string()
        };
        DvarDef { name: name.into(), description: description.into(), ty, min, max, is_cmd, kind }
    }

    /// The placeholder for an empty value: the accepted range, or "Not set".
    pub fn value_hint(&self) -> String {
        if self.ty == DvarType::Int && self.min < self.max {
            format!("{}–{}", self.min, self.max)
        } else {
            "Not set".to_string()
        }
    }

    /// What the dialog stores when `text` is typed (`Dvar.ValueText`'s setter).
    pub fn parse_value(&self, text: &str) -> DvarValue {
        if text.trim().is_empty() {
            return DvarValue::Text(String::new());
        }
        match self.ty {
            DvarType::Bool => DvarValue::Bool(matches!(text, "true" | "True" | "1")),
            DvarType::Int => match text.trim().parse::<i32>() {
                Ok(n) if self.min < self.max => DvarValue::Int(n.clamp(self.min, self.max)),
                Ok(n) => DvarValue::Int(n),
                Err(_) => DvarValue::Text(String::new()),
            },
            DvarType::String => DvarValue::Text(text.to_string()),
        }
    }

    /// The cleared value: false for a bool, empty otherwise.
    pub fn cleared(&self) -> DvarValue {
        if self.ty == DvarType::Bool { DvarValue::Bool(false) } else { DvarValue::Text(String::new()) }
    }

    /// Whether `value` reaches the command line: a true bool, or a non-empty value that isn't an int 0.
    pub fn is_set(&self, value: &DvarValue) -> bool {
        match value {
            DvarValue::Bool(b) => *b,
            other => {
                let text = other.text();
                !(text.is_empty() || self.ty == DvarType::Int && text == "0")
            }
        }
    }
}

/// A value in the dvars dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DvarValue {
    Bool(bool),
    Int(i32),
    Text(String),
}

impl DvarValue {
    /// `ValueText`: "true"/"false" for a bool.
    pub fn text(&self) -> String {
        match self {
            DvarValue::Bool(b) => if *b { "true" } else { "false" }.to_string(),
            DvarValue::Int(n) => n.to_string(),
            DvarValue::Text(t) => t.clone(),
        }
    }
}

/// The ten dvars Blackbird describes itself; the CSVs never replace them.
pub fn manual_defaults() -> Vec<DvarDef> {
    use DvarType::{Bool, Int, String as Str};
    vec![
        DvarDef::manual("ai_disableSpawn", "Disable AI from spawning", Bool, 0, 0, false),
        DvarDef::manual("developer", "Run developer mode", Int, 0, 2, false),
        DvarDef::manual("g_password", "Password for your server", Str, 0, 0, false),
        DvarDef::manual("logfile", "Console log information written to current fs_game", Int, 0, 2, false),
        DvarDef::manual("scr_mod_enable_devblock", "Developer blocks are executed in mods", Bool, 0, 0, false),
        DvarDef::manual("connect", "Connect to a specific server", Str, 0, 0, true),
        DvarDef::manual("set_gametype", "Set a gametype to load with map", Str, 0, 0, true),
        DvarDef::manual("com_clientfieldsDebug", "Enable client fields debug output", Bool, 0, 0, false),
        DvarDef::manual("splitscreen", "Enable splitscreen", Bool, 0, 0, false),
        DvarDef::manual(
            "splitscreen_playerCount",
            "Allocate the number of instances for splitscreen",
            Int,
            0,
            2,
            false,
        ),
    ]
}

fn sort_catalogue(dvars: &mut [DvarDef]) {
    dvars.sort_by(|a, b| b.is_cmd.cmp(&a.is_cmd).then_with(|| cmp_ignore_case(&a.name, &b.name)));
}

/// The dvar catalogue: commands first, then by name ignoring case. Shared read-only once loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Catalogue {
    pub dvars: Vec<DvarDef>,
}

impl Catalogue {
    /// The manual defaults alone: enough for [`build_command_args`] when every set dvar is one of them
    /// ([`needs_full_catalogue`]), without unzipping anything.
    pub fn manual() -> Self {
        let mut dvars = manual_defaults();
        sort_catalogue(&mut dvars);
        Catalogue { dvars }
    }

    /// The full catalogue from [`EMBEDDED_CATALOGUE`]. Takes tens of milliseconds: load it off the UI thread.
    pub fn embedded() -> Result<Self, String> {
        Self::from_zip(EMBEDDED_CATALOGUE)
    }

    /// The manual defaults plus every CSV in `zip`. A name seen twice (ignoring case) keeps the longer
    /// description; the manual defaults are never replaced.
    pub fn from_zip(zip: &[u8]) -> Result<Self, String> {
        let mut archive = zip::ZipArchive::new(Cursor::new(zip)).map_err(|e| e.to_string())?;
        let mut by_name: HashMap<String, DvarDef> = HashMap::new();
        for dvar in manual_defaults() {
            by_name.insert(dvar.name.to_uppercase(), dvar);
        }
        let protected: Vec<String> = by_name.keys().cloned().collect();
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
            let full_name = entry.name().to_string();
            if !full_name.to_ascii_lowercase().ends_with(".csv") {
                continue;
            }
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            let kind = csv_kind(&full_name);
            let ty = match kind.as_str() {
                "bool" => DvarType::Bool,
                "int" => DvarType::Int,
                _ => DvarType::String,
            };
            let text = String::from_utf8_lossy(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes)).into_owned();
            for line in read_lines(&text) {
                let fields = parse_csv_line(line);
                let Some(first) = fields.first().filter(|f| !f.trim().is_empty()) else {
                    continue;
                };
                let name = first.trim().to_string();
                let key = name.to_uppercase();
                if protected.contains(&key) {
                    continue;
                }
                let candidate = DvarDef {
                    description: pick_description(&fields),
                    name,
                    ty,
                    min: 0,
                    max: 0,
                    is_cmd: false,
                    kind: kind.clone(),
                };
                let replace = by_name
                    .get(&key)
                    .is_none_or(|existing| better_description(&candidate.description, &existing.description));
                if replace {
                    by_name.insert(key, candidate);
                }
            }
        }
        let mut dvars: Vec<DvarDef> = by_name.into_values().collect();
        sort_catalogue(&mut dvars);
        Ok(Catalogue { dvars })
    }

    pub fn len(&self) -> usize {
        self.dvars.len()
    }

    pub fn is_empty(&self) -> bool {
        self.dvars.is_empty()
    }

    /// The dialog's search field placeholder: "Search 4,210 dvars to add or change one".
    pub fn search_watermark(&self) -> String {
        format!("Search {} dvars to add or change one", group_thousands(i64::try_from(self.len()).unwrap_or(i64::MAX)))
    }
}

/// "dvar_int.csv" → "int"; every "dvar_" in the file's stem is dropped, ignoring case.
fn csv_kind(full_name: &str) -> String {
    let file = full_name.rsplit(['/', '\\']).next().unwrap_or(full_name);
    let stem = file.rfind('.').map_or(file, |i| &file[..i]);
    let mut out = String::new();
    let mut rest = stem;
    while let Some(i) = rest.to_ascii_lowercase().find("dvar_") {
        out.push_str(&rest[..i]);
        rest = &rest[i + 5..];
    }
    out.push_str(rest);
    out
}

fn parse_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            if in_quotes && chars.peek() == Some(&'"') {
                field.push('"');
                chars.next();
            } else {
                in_quotes = !in_quotes;
            }
        } else if c == ',' && !in_quotes {
            fields.push(std::mem::take(&mut field));
        } else {
            field.push(c);
        }
    }
    fields.push(field);
    fields
}

/// .NET string length (UTF-16 code units), which the description rules compare.
fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

fn is_useful_description(value: &str) -> bool {
    !value.trim().is_empty()
        && !value.chars().any(|c| c.is_control() || c == '\u{FFFD}')
        && value.chars().any(char::is_alphabetic)
}

/// The longest useful field after the name (the first of equal lengths).
fn pick_description(fields: &[String]) -> String {
    let mut best: Option<&str> = None;
    for field in fields.iter().skip(1).map(|f| f.trim()).filter(|f| is_useful_description(f)) {
        if best.is_none_or(|b| utf16_len(field) > utf16_len(b)) {
            best = Some(field);
        }
    }
    best.unwrap_or_default().to_string()
}

fn better_description(candidate: &str, existing: &str) -> bool {
    !candidate.trim().is_empty() && (existing.trim().is_empty() || utf16_len(candidate) > utf16_len(existing))
}

/// Whether `saved` sets a dvar beyond the manual defaults, so [`build_command_args`] needs the full catalogue.
pub fn needs_full_catalogue(saved: &DvarValues) -> bool {
    let manual = manual_defaults();
    saved.iter().filter(|(_, v)| !v.is_empty()).any(|(k, _)| !manual.iter().any(|d| d.name.eq_ignore_ascii_case(k)))
}

/// `Dvar.BuildCommandArgs`: the launch arguments for saved values, in catalogue order. False bools and int 0
/// are left out, true bools pass `1`, and a command dvar is `+name value`.
pub fn build_command_args(catalogue: &Catalogue, saved: &DvarValues) -> Vec<String> {
    let mut args = Vec::new();
    for def in &catalogue.dvars {
        let Some(raw) = saved.get(&def.name).filter(|v| !v.is_empty()) else {
            continue;
        };
        let value = match def.ty {
            DvarType::Bool if matches!(raw.as_str(), "true" | "True" | "1") => "1".to_string(),
            DvarType::Bool => continue,
            DvarType::Int if raw == "0" => continue,
            _ => raw.clone(),
        };
        if def.is_cmd {
            args.push(format!("+{}", def.name));
        } else {
            args.push("+set".to_string());
            args.push(def.name.clone());
        }
        args.push(value);
    }
    args
}

/// One launch config's dvars as the dvars dialog edits them (`DvarsDialogViewModel`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DvarSheet {
    values: Vec<DvarValue>,
    reset_values: DvarValues,
    pub reset_label: String,
}

impl DvarSheet {
    /// Every catalogue dvar, with `saved`'s value or cleared. `reset_label` None means "Clear all".
    pub fn load(
        catalogue: &Catalogue,
        saved: &DvarValues,
        reset_values: DvarValues,
        reset_label: Option<String>,
    ) -> Self {
        let values = catalogue
            .dvars
            .iter()
            .map(|d| saved.get(&d.name).map_or_else(|| d.cleared(), |s| d.parse_value(s)))
            .collect();
        DvarSheet { values, reset_values, reset_label: reset_label.unwrap_or_else(|| "Clear all".to_string()) }
    }

    pub fn value(&self, index: usize) -> Option<&DvarValue> {
        self.values.get(index)
    }

    pub fn set_text(&mut self, catalogue: &Catalogue, index: usize, text: &str) {
        if let (Some(def), Some(slot)) = (catalogue.dvars.get(index), self.values.get_mut(index)) {
            *slot = def.parse_value(text);
        }
    }

    /// Unsets a dvar (the row's remove button).
    pub fn remove(&mut self, catalogue: &Catalogue, index: usize) {
        if let (Some(def), Some(slot)) = (catalogue.dvars.get(index), self.values.get_mut(index)) {
            *slot = def.cleared();
        }
    }

    /// Back to the config's preset (or cleared).
    pub fn reset(&mut self, catalogue: &Catalogue) {
        for (def, slot) in catalogue.dvars.iter().zip(self.values.iter_mut()) {
            *slot = self.reset_values.get(&def.name).map_or_else(|| def.cleared(), |v| def.parse_value(v));
        }
    }

    /// The rows the list shows: the set dvars with no query, else every name or description match.
    pub fn visible(&self, catalogue: &Catalogue, query: &str) -> Vec<usize> {
        let query = query.trim();
        catalogue
            .dvars
            .iter()
            .zip(&self.values)
            .enumerate()
            .filter(|(_, (d, v))| {
                if query.is_empty() {
                    d.is_set(v)
                } else {
                    contains_ignore_case(&d.name, query) || contains_ignore_case(&d.description, query)
                }
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// What the list says when it's empty.
    pub fn empty_message(query: &str) -> String {
        let query = query.trim();
        if query.is_empty() {
            "No dvars set. Search above to add one.".to_string()
        } else {
            format!("No dvars match “{query}”.")
        }
    }

    /// What's saved for the config: every set dvar's value text.
    pub fn values(&self, catalogue: &Catalogue) -> DvarValues {
        catalogue
            .dvars
            .iter()
            .zip(&self.values)
            .filter(|(d, v)| d.is_set(v))
            .map(|(d, v)| (d.name.clone(), v.text()))
            .collect()
    }
}

#[cfg(test)]
#[path = "dvars_tests.rs"]
mod tests;
