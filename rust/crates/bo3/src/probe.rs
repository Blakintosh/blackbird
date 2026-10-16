//! The filesystem and environment seen through one small trait, so detection and discovery are
//! pure functions over a probe: tests hand them a temporary folder and a fixed environment.

use std::collections::HashMap;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};

/// What detection and discovery need from the machine. Every method answers "no" (or nothing)
/// rather than failing: an unreadable file counts the same as a missing one.
pub trait Probe {
    /// Whether `path` is an existing file (C# `File.Exists`).
    fn is_file(&self, path: &Path) -> bool;
    /// Whether `path` is an existing directory (C# `Directory.Exists`).
    fn is_dir(&self, path: &Path) -> bool;
    /// The file's text with a leading BOM removed and invalid UTF-8 replaced, or `None` when it
    /// can't be read (C# `File.ReadAllText`).
    fn read_to_string(&self, path: &Path) -> Option<String>;
    /// The directories directly inside `path`, in the order the filesystem lists them
    /// (C# `Directory.GetDirectories`). Empty when `path` can't be listed.
    fn subdirectories(&self, path: &Path) -> Vec<PathBuf>;
    /// An environment variable, used only to expand `%NAME%` references in paths.
    fn env_var(&self, name: &str) -> Option<String>;
}

/// Where a [`FsProbe`] reads environment variables from.
#[derive(Debug, Clone)]
enum EnvSource {
    System,
    Fixed(HashMap<String, String>),
}

/// The real filesystem. Environment variables come from the process, or from a fixed set for
/// tests ([`FsProbe::with_vars`]).
#[derive(Debug, Clone)]
pub struct FsProbe {
    env: EnvSource,
}

impl Default for FsProbe {
    fn default() -> Self {
        Self::new()
    }
}

impl FsProbe {
    /// The real filesystem with the process environment.
    #[must_use]
    pub fn new() -> Self {
        Self { env: EnvSource::System }
    }

    /// The real filesystem with only these environment variables (names match case-insensitively,
    /// as on Windows).
    #[must_use]
    pub fn with_vars<I, K, V>(vars: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        let vars = vars.into_iter().map(|(k, v)| (k.into().to_lowercase(), v.into())).collect();
        Self { env: EnvSource::Fixed(vars) }
    }
}

impl Probe for FsProbe {
    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn read_to_string(&self, path: &Path) -> Option<String> {
        let bytes = std::fs::read(path).ok()?;
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
        Some(String::from_utf8_lossy(bytes).into_owned())
    }

    fn subdirectories(&self, path: &Path) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(path) else {
            return Vec::new();
        };
        entries.filter_map(Result::ok).map(|entry| entry.path()).filter(|p| p.is_dir()).collect()
    }

    fn env_var(&self, name: &str) -> Option<String> {
        match &self.env {
            EnvSource::System => std::env::var(name).ok(),
            EnvSource::Fixed(vars) => vars.get(&name.to_lowercase()).cloned(),
        }
    }
}

/// Replaces each `%NAME%` whose variable is set with its value, leaving unknown references
/// exactly as written (C# `Environment.ExpandEnvironmentVariables`).
#[must_use]
pub fn expand_env_vars(text: &str, probe: &dyn Probe) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('%') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('%') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let name = &after[..close];
        match (!name.is_empty()).then(|| probe.env_var(name)).flatten() {
            Some(value) => out.push_str(&value),
            None => {
                out.push('%');
                out.push_str(name);
                out.push('%');
            }
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    out
}

/// Normalises a path the way every saved or detected BO3 path is (C# `NormalizePath`):
/// environment references expanded, whitespace and surrounding quotes trimmed, both slash kinds
/// turned into the platform separator, trailing separators removed, except that a drive root stays
/// `D:\` (bare `D:` would mean "the current folder on D:"). Blank input gives `""`.
#[must_use]
pub fn normalize_path(path: &str, probe: &dyn Probe) -> String {
    if path.trim().is_empty() {
        return String::new();
    }
    let expanded = expand_env_vars(path, probe);
    let unified: String = expanded
        .trim()
        .trim_matches('"')
        .chars()
        .map(|c| if c == '\\' || c == '/' { MAIN_SEPARATOR } else { c })
        .collect();
    let trimmed = unified.trim_end_matches(MAIN_SEPARATOR);
    let mut chars = trimmed.chars();
    let is_bare_drive = trimmed.chars().count() == 2 && chars.nth(1) == Some(':');
    if is_bare_drive { format!("{trimmed}{MAIN_SEPARATOR}") } else { trimmed.to_owned() }
}

/// Case-insensitive path equality, as Windows and the C# (`OrdinalIgnoreCase`) compare them.
pub(crate) fn path_key(path: &str) -> String {
    path.to_lowercase()
}
