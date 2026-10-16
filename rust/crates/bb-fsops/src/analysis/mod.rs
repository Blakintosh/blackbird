//! Analyze a project (BB-OPS-07, C# `ProjectAnalysisService`): zone includes, script and asset references, `#using`
//! paths, the map source, generated XPaks and duplicate GDT assets; and clean identical later GDT duplicates through
//! the Recycle Bin.
//!
//! Parsing is pure ([`parse`], [`gdt`]); this module only lists and reads files.

pub mod gdt;
pub mod parse;
pub mod report;

mod cleanup;
mod issue;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use bo3::{Project, ProjectKind};

pub use cleanup::clean_duplicate_gdt_assets;
pub use issue::{AnalysisIssue, AnalysisResult, IssueStatus};
use parse::{ZoneLine, candidate_paths, looks_like_file_reference, parse_script_using, parse_zone_line};

use crate::text::{self, describe, dotnet_lines};

const SCRIPT_EXTENSIONS: [&str; 3] = [".gsc", ".csc", ".gsh"];
const TEXT_REFERENCE_ASSET_TYPES: [&str; 6] =
    ["rawfile", "stringtable", "luafile", "menufile", "font", "structuredtable"];

/// What the analysis looks at.
#[derive(Debug, Clone, Copy)]
pub struct AnalysisInput<'a> {
    pub project: &'a Project,
    /// The name shown in the result's title.
    pub display_name: &'a str,
    pub game: &'a Path,
    pub tools: &'a Path,
}

/// The analysis was cancelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

struct Run<'a> {
    input: AnalysisInput<'a>,
    files: Vec<PathBuf>,
    exists: HashMap<String, bool>,
    cancel: &'a AtomicBool,
    result: AnalysisResult,
}

impl Run<'_> {
    fn check_cancel(&self) -> Result<(), Cancelled> {
        if self.cancel.load(Ordering::Relaxed) { Err(Cancelled) } else { Ok(()) }
    }

    fn file_exists(&mut self, path: &Path) -> bool {
        let key = path.to_string_lossy().to_lowercase();
        *self.exists.entry(key).or_insert_with(|| path.is_file())
    }

    fn any_exists(&mut self, candidates: Vec<PathBuf>) -> bool {
        candidates.iter().any(|c| self.file_exists(c))
    }

    fn add(&mut self, status: IssueStatus, check: &str, detail: String, file: &Path, line: usize) {
        self.result.issues.push(AnalysisIssue::new(status, check, detail, file, line));
    }

    fn files_with(&self, extensions: &[&str]) -> Vec<PathBuf> {
        self.files
            .iter()
            .filter(|f| {
                let name = f.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
                extensions.contains(&text::extension_of(&name))
            })
            .cloned()
            .collect()
    }

    /// The project folder, its zone_source, the game folder and its zone_source, then the Mod Tools folder, raw,
    /// share\raw and share\raw\zone_source. A blank game or tools folder adds nothing (the C# would have searched
    /// the working directory).
    fn search_roots(&self) -> Vec<String> {
        let folder = &self.input.project.path;
        let mut roots = vec![folder.display().to_string(), folder.join("zone_source").display().to_string()];
        if !self.input.game.as_os_str().is_empty() {
            roots.push(self.input.game.display().to_string());
            roots.push(self.input.game.join("zone_source").display().to_string());
        }
        if !self.input.tools.as_os_str().is_empty() {
            let tools = self.input.tools;
            roots.push(tools.display().to_string());
            roots.push(tools.join("raw").display().to_string());
            roots.push(tools.join("share").join("raw").display().to_string());
            roots.push(tools.join("share").join("raw").join("zone_source").display().to_string());
        }
        roots
    }
}

/// Analyzes the project. Every finding is an issue; a clean project gets one "OK".
pub fn analyze_project(input: AnalysisInput<'_>, cancel: &AtomicBool) -> Result<AnalysisResult, Cancelled> {
    let mut result = AnalysisResult::new(input.display_name, input.project.kind);
    analyze_into(input, cancel, &mut result)?;
    if result.issues.is_empty() {
        result.issues.push(AnalysisIssue::new(
            IssueStatus::Ok,
            "Project analysis",
            "Zone files, script references, GDT assets, and common project files look consistent.".to_owned(),
            Path::new(""),
            0,
        ));
    }
    Ok(result)
}

fn analyze_into(input: AnalysisInput<'_>, cancel: &AtomicBool, result: &mut AnalysisResult) -> Result<(), Cancelled> {
    let folder = &input.project.path;
    if !folder.is_dir() {
        result.issues.push(AnalysisIssue::new(
            IssueStatus::Blocker,
            "Project folder",
            format!("Folder doesn't exist: {}", folder.display()),
            folder,
            0,
        ));
        return Ok(());
    }
    let (files, failure) = crate::walk::files_skipping_inaccessible(folder);
    let mut run = Run { input, files, exists: HashMap::new(), cancel, result: std::mem::take(result) };
    if let Some(error) = failure {
        let detail = describe("Some of the project's files couldn't be listed, so they weren't checked.", &error);
        run.add(IssueStatus::Warning, "Project files", detail, folder, 0);
    }
    let outcome = (|| {
        analyze_zone_files(&mut run)?;
        analyze_script_usings(&mut run)?;
        analyze_gdt_duplicates(&mut run)?;
        analyze_project_shape(&mut run);
        Ok(())
    })();
    *result = run.result;
    outcome
}

fn analyze_zone_files(run: &mut Run<'_>) -> Result<(), Cancelled> {
    let zone_files: Vec<PathBuf> = run.input.project.zones.iter().map(|z| z.file.clone()).collect();
    if zone_files.is_empty() {
        let folder = run.input.project.path.clone();
        run.add(IssueStatus::Blocker, "Zone files", "No zone files were found for this project.".into(), &folder, 0);
        return Ok(());
    }
    for zone_file in zone_files {
        run.check_cancel()?;
        analyze_zone_file(run, &zone_file);
    }
    Ok(())
}

fn analyze_zone_file(run: &mut Run<'_>, zone_file: &Path) {
    if !run.file_exists(zone_file) {
        run.add(IssueStatus::Blocker, "Zone file", format!("Missing zone file: {}", zone_file.display()), zone_file, 0);
        return;
    }
    let content = match text::read_text(zone_file) {
        Ok(content) => content.text,
        Err(error) => {
            run.add(IssueStatus::Blocker, "Zone file", describe("Couldn't read the zone file.", &error), zone_file, 0);
            return;
        }
    };
    let lines = dotnet_lines(&content);
    if lines.iter().all(|l| parse::remove_line_comment(l).trim().is_empty()) {
        run.add(IssueStatus::Warning, "Zone file", "Zone file is empty.".into(), zone_file, 0);
    }
    let roots = run.search_roots();
    for (i, line) in lines.iter().enumerate() {
        match parse_zone_line(line) {
            Some(ZoneLine::Include(target)) if !run.any_exists(candidate_paths(&target, &[".zone"], &roots)) => {
                let detail = format!("Include target wasn't found: {target}");
                run.add(IssueStatus::Warning, "Zone include", detail, zone_file, i + 1);
            }
            Some(ZoneLine::Asset { kind, value })
                if kind == "scriptparsetree"
                    && !run.any_exists(candidate_paths(&value, &SCRIPT_EXTENSIONS, &roots)) =>
            {
                let detail = format!("Script referenced by zone wasn't found: {value}");
                run.add(IssueStatus::Blocker, "Script in zone", detail, zone_file, i + 1);
            }
            Some(ZoneLine::Asset { kind, value })
                if TEXT_REFERENCE_ASSET_TYPES.contains(&kind.as_str())
                    && looks_like_file_reference(&value)
                    && !run.any_exists(candidate_paths(&value, &[], &roots)) =>
            {
                let detail = format!("{kind} reference wasn't found: {value}");
                run.add(IssueStatus::Warning, "File in zone", detail, zone_file, i + 1);
            }
            _ => {}
        }
    }
}

fn analyze_script_usings(run: &mut Run<'_>) -> Result<(), Cancelled> {
    let roots = run.search_roots();
    for script in run.files_with(&SCRIPT_EXTENSIONS) {
        run.check_cancel()?;
        let content = match text::read_text(&script) {
            Ok(content) => content.text,
            Err(error) => {
                run.add(IssueStatus::Warning, "Script scan", describe("Couldn't read the script.", &error), &script, 0);
                continue;
            }
        };
        let mut script_roots = vec![script.parent().unwrap_or(&run.input.project.path).display().to_string()];
        script_roots.extend(roots.iter().cloned());
        for (i, line) in dotnet_lines(&content).iter().enumerate() {
            let Some(path) = parse_script_using(line) else { continue };
            if !run.any_exists(candidate_paths(&path, &SCRIPT_EXTENSIONS, &script_roots)) {
                let detail = format!("Script include target wasn't found: {path}");
                run.add(IssueStatus::Warning, "#using path", detail, &script, i + 1);
            }
        }
    }
    Ok(())
}

fn analyze_gdt_duplicates(run: &mut Run<'_>) -> Result<(), Cancelled> {
    let mut assets = Vec::new();
    for file in run.files_with(&[".gdt"]) {
        run.check_cancel()?;
        match text::read_text(&file) {
            Ok(content) => assets.extend(gdt::gdt_assets(&file, &content.text)),
            Err(error) => {
                let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let detail =
                    format!("Couldn't read {name}, so its assets weren't checked. {}", text::describe_io(&error));
                run.add(IssueStatus::Warning, "Unreadable GDT", detail, &file, 0);
            }
        }
    }
    for duplicate in gdt::duplicate_assets(&assets) {
        run.add(IssueStatus::Warning, "Duplicate GDT asset", duplicate.detail, &duplicate.file, duplicate.line);
    }
    Ok(())
}

fn analyze_project_shape(run: &mut Run<'_>) {
    let project = run.input.project;
    if project.kind == ProjectKind::Map {
        let map_file = crate::rename::map_source_path(run.input.game, &project.name);
        if !map_file.is_file() {
            let detail = format!("Map source wasn't found: {}", map_file.display());
            run.add(IssueStatus::Warning, "Map source", detail, &map_file, 0);
        }
    }
    if !run.files_with(&[".xpak"]).is_empty() {
        let detail =
            "Generated .xpak files are present. Clean XPaks before publishing if you need a fresh upload.".to_owned();
        let folder = project.path.clone();
        run.add(IssueStatus::Info, "Generated XPaks", detail, &folder, 0);
    }
}

#[cfg(test)]
mod tests;
