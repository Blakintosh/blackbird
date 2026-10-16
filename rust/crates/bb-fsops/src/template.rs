//! New map from a Mod Tools template and new mod from the chosen zones (BB-OPS-01/02, C# `TemplateService`).
//!
//! Every target is planned before anything is written. Nothing is overwritten, and a failure part-way removes what
//! this call created.

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use crate::text::{self, is_text_like};
use crate::walk::files_recursive;

/// The zones a new mod may have, in the order the C# creates them (not `bo3::MOD_ZONES`' order).
pub const NEW_MOD_ZONES: [&str; 4] = ["core_mod", "zm_mod", "mp_mod", "cp_mod"];

/// Which setup folder is missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupFolder {
    Game,
    Tools,
}

/// Why a project wasn't created. Messages are the C# app's.
#[derive(Debug)]
pub enum CreateError {
    /// The game or Mod Tools folder isn't a full path, so nothing can be created relative to it.
    FolderNotSet(SetupFolder),
    TemplateMissing {
        template: String,
        templates_root: PathBuf,
    },
    TemplateHasNoZone {
        template: String,
    },
    FolderExists {
        name: String,
        kind: bo3::ProjectKind,
    },
    NoZonesChosen,
    WouldOverwrite(PathBuf),
    /// A copy failed; everything this call created has been removed again (as far as Windows allowed).
    Io {
        path: PathBuf,
        source: io::Error,
    },
}

impl fmt::Display for CreateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FolderNotSet(SetupFolder::Game) => {
                f.write_str("The Black Ops III folder isn't set. Choose it in Setup Doctor.")
            }
            Self::FolderNotSet(SetupFolder::Tools) => {
                f.write_str("The Mod Tools folder isn't set. Choose it in Setup Doctor.")
            }
            Self::TemplateMissing { template, templates_root } => {
                write!(f, "The “{template}” map template isn't in {}.", templates_root.display())
            }
            Self::TemplateHasNoZone { template } => {
                write!(f, "The “{template}” template has no usermaps\\template\\zone_source\\template.zone.")
            }
            Self::FolderExists { name, kind } => write!(f, "A {} folder named {name} already exists.", kind.as_str()),
            Self::NoZonesChosen => f.write_str("Choose at least one zone."),
            Self::WouldOverwrite(path) => {
                write!(f, "{} already exists, and creating the project would overwrite it.", path.display())
            }
            Self::Io { source, .. } => f.write_str(&text::describe("Couldn't create the project.", source)),
        }
    }
}

impl std::error::Error for CreateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

fn rooted(path: &Path, which: SetupFolder) -> Result<&Path, CreateError> {
    if path.is_absolute() { Ok(path) } else { Err(CreateError::FolderNotSet(which)) }
}

fn templates_root(tools: &Path) -> Result<PathBuf, CreateError> {
    Ok(rooted(tools, SetupFolder::Tools)?.join("rex").join("templates"))
}

/// One file to create: copied from `source`, or the fallback mod zone header when `None`.
struct PlannedFile {
    source: Option<PathBuf>,
    target: PathBuf,
}

/// Creates `usermaps\<name>` (and anything else the template holds) from `<tools>\rex\templates\<template>`.
/// Returns the files created, in the order they were written.
pub fn create_map_from_template(
    game: &Path,
    tools: &Path,
    name: &str,
    template: &str,
) -> Result<Vec<PathBuf>, CreateError> {
    let root = templates_root(tools)?;
    let source_root = root.join(template);
    if !source_root.is_dir() {
        return Err(CreateError::TemplateMissing { template: template.to_owned(), templates_root: root });
    }
    let game = rooted(game, SetupFolder::Game)?;
    let map_folder = game.join("usermaps").join(name);
    if map_folder.is_dir() {
        return Err(CreateError::FolderExists { name: name.to_owned(), kind: bo3::ProjectKind::Map });
    }

    let files =
        files_recursive(&source_root).map_err(|source| CreateError::Io { path: source_root.clone(), source })?;
    let plan: Vec<PlannedFile> = files
        .into_iter()
        .map(|file| {
            let relative = file.strip_prefix(&source_root).unwrap_or(&file).to_string_lossy().into_owned();
            PlannedFile { target: game.join(replace_template_token(&relative, name)), source: Some(file) }
        })
        .collect();

    let zone_file = map_folder.join("zone_source").join(format!("{name}.zone"));
    let zone_file = zone_file.to_string_lossy();
    if !plan.iter().any(|item| item.target.to_string_lossy().eq_ignore_ascii_case(&zone_file)) {
        return Err(CreateError::TemplateHasNoZone { template: template.to_owned() });
    }
    copy_all(&plan, name, &[])
}

/// Creates `mods\<name>` with `zone_source\<zone>.zone` for each chosen zone (from the Mod template, or a fallback
/// header when the install lacks it) and an empty `zone` folder. Zones match case-insensitively and are created in
/// [`NEW_MOD_ZONES`] order.
pub fn create_mod(game: &Path, tools: &Path, name: &str, zones: &[&str]) -> Result<Vec<PathBuf>, CreateError> {
    let selected: Vec<&str> =
        NEW_MOD_ZONES.into_iter().filter(|valid| zones.iter().any(|z| z.eq_ignore_ascii_case(valid))).collect();
    if selected.is_empty() {
        return Err(CreateError::NoZonesChosen);
    }
    let mod_folder = rooted(game, SetupFolder::Game)?.join("mods").join(name);
    if mod_folder.is_dir() {
        return Err(CreateError::FolderExists { name: name.to_owned(), kind: bo3::ProjectKind::Mod });
    }
    let template_zones = templates_root(tools)?.join("Mod").join("mods").join("template").join("zone_source");
    let zone_source = mod_folder.join("zone_source");
    let plan: Vec<PlannedFile> = selected
        .into_iter()
        .map(|zone| {
            let source = template_zones.join(format!("{zone}.zone"));
            PlannedFile { source: source.is_file().then_some(source), target: zone_source.join(format!("{zone}.zone")) }
        })
        .collect();
    copy_all(&plan, name, &[mod_folder.join("zone")])
}

/// What one call created, for rolling back.
#[derive(Default)]
struct Created {
    files: Vec<PathBuf>,
    folders: Vec<PathBuf>,
}

impl Created {
    fn roll_back(&self) {
        // Step by step: one entry that won't delete mustn't stop the rest, or hide the failure to report.
        for file in &self.files {
            let _ = fs::remove_file(file);
        }
        let mut folders: Vec<&PathBuf> = self.folders.iter().collect();
        folders.sort_by_key(|f| std::cmp::Reverse(f.as_os_str().len()));
        for folder in folders {
            if fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_none()) {
                let _ = fs::remove_dir(folder);
            }
        }
    }

    fn create_folder(&mut self, folder: &Path) -> io::Result<()> {
        if folder.is_dir() {
            return Ok(());
        }
        if let Some(parent) = folder.parent() {
            self.create_folder(parent)?;
        }
        fs::create_dir(folder)?;
        self.folders.push(folder.to_path_buf());
        Ok(())
    }
}

fn copy_all(plan: &[PlannedFile], name: &str, extra_folders: &[PathBuf]) -> Result<Vec<PathBuf>, CreateError> {
    if let Some(existing) = plan.iter().find(|item| item.target.is_file()) {
        return Err(CreateError::WouldOverwrite(existing.target.clone()));
    }
    let mut created = Created::default();
    let mut output = Vec::with_capacity(plan.len());
    let result = (|| {
        for item in plan {
            let parent = item.target.parent().unwrap_or(&item.target);
            created.create_folder(parent).map_err(|source| (parent.to_path_buf(), source))?;
            copy_file(item, name, &mut created.files).map_err(|source| (item.target.clone(), source))?;
            output.push(item.target.clone());
        }
        for folder in extra_folders {
            created.create_folder(folder).map_err(|source| (folder.clone(), source))?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => Ok(output),
        Err((path, source)) => {
            created.roll_back();
            Err(CreateError::Io { path, source })
        }
    }
}

/// Creates the target (never over an existing file) and records it the moment it exists, so a failed write is still
/// rolled back. Text keeps the template's encoding and BOM.
fn copy_file(item: &PlannedFile, name: &str, created: &mut Vec<PathBuf>) -> io::Result<()> {
    let bytes = match &item.source {
        None => {
            let zone = item.target.file_stem().map(|s| s.to_string_lossy()).unwrap_or_default();
            Some(fallback_mod_zone(&zone).into_bytes())
        }
        Some(source) if is_text_like(source) => {
            let content = text::read_text(source)?;
            let replaced = replace_template_token(&regenerate_guids(&content.text), name);
            Some(text::encode(&replaced, content.encoding))
        }
        Some(_) => None,
    };
    let mut output = OpenOptions::new().write(true).create_new(true).open(&item.target)?;
    created.push(item.target.clone());
    match (bytes, &item.source) {
        (Some(bytes), _) => output.write_all(&bytes),
        (None, Some(source)) => io::copy(&mut File::open(source)?, &mut output).map(|_| ()),
        (None, None) => Ok(()),
    }
}

/// The header from the Mod Tools' own mod template, for installs that lack the template.
#[must_use]
pub fn fallback_mod_zone(zone: &str) -> String {
    let mode = zone.split('_').next().unwrap_or(zone);
    format!(">mode,{mode}\r\n>type,common\r\n\r\n#include \"{zone}.class\"\r\n")
}

/// Replaces the lower-case word `template` where it stands on its own (C# `(?<![A-Za-z0-9_])template(?![A-Za-z0-9])`):
/// `template_fx.gsc` becomes `zm_x_fx.gsc`, but `templates`, `Template` and `my_template` are left alone.
#[must_use]
pub fn replace_template_token(value: &str, name: &str) -> String {
    const TOKEN: &str = "template";
    let bytes = value.as_bytes();
    let mut out = String::with_capacity(value.len());
    let mut last = 0;
    let mut i = 0;
    while let Some(found) = value[i..].find(TOKEN) {
        let start = i + found;
        let end = start + TOKEN.len();
        let before_ok = start == 0 || !(bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_');
        let after_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if before_ok && after_ok {
            out.push_str(&value[last..start]);
            out.push_str(name);
            last = end;
            i = end;
        } else {
            i = start + 1;
        }
    }
    out.push_str(&value[last..]);
    out
}

/// Gives every `guid "…"` a new upper-case braced GUID (C# `guid "\{?[0-9a-fA-F\-]+\}?"`).
#[must_use]
pub fn regenerate_guids(value: &str) -> String {
    replace_guids(value, || format!("{{{}}}", uuid::Uuid::new_v4().hyphenated()).to_uppercase())
}

fn replace_guids(value: &str, mut next: impl FnMut() -> String) -> String {
    const PREFIX: &str = "guid \"";
    let bytes = value.as_bytes();
    let mut out = String::with_capacity(value.len());
    let mut last = 0;
    let mut i = 0;
    while let Some(found) = value[i..].find(PREFIX) {
        let start = i + found;
        let mut k = start + PREFIX.len();
        if bytes.get(k) == Some(&b'{') {
            k += 1;
        }
        let digits = bytes[k..].iter().take_while(|b| b.is_ascii_hexdigit() || **b == b'-').count();
        k += digits;
        if bytes.get(k) == Some(&b'}') {
            k += 1;
        }
        if digits > 0 && bytes.get(k) == Some(&b'"') {
            out.push_str(&value[last..start]);
            out.push_str("guid \"");
            out.push_str(&next());
            out.push('"');
            last = k + 1;
            i = k + 1;
        } else {
            i = start + 1;
        }
    }
    out.push_str(&value[last..]);
    out
}

#[cfg(test)]
#[path = "template_tests.rs"]
mod tests;
