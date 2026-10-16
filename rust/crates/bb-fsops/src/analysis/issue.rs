//! A finding and the analysis result (C# `ProjectAnalysisIssue`, `ProjectAnalysisResult`).

use std::path::{Path, PathBuf};

use bo3::ProjectKind;

/// How serious a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum IssueStatus {
    #[serde(rename = "OK")]
    Ok,
    Warning,
    Blocker,
    Info,
}

/// One finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisIssue {
    pub status: IssueStatus,
    /// What was checked ("Zone include", "Duplicate GDT asset", …).
    pub check: String,
    pub detail: String,
    /// Where; empty when the finding has no location.
    pub file: PathBuf,
    /// 1-based; 0 when the finding is about the whole file.
    pub line: usize,
}

impl AnalysisIssue {
    #[must_use]
    pub fn new(status: IssueStatus, check: &str, detail: String, file: &Path, line: usize) -> Self {
        Self { status, check: check.to_owned(), detail, file: file.to_path_buf(), line }
    }

    #[must_use]
    pub fn has_location(&self) -> bool {
        !self.file.to_string_lossy().trim().is_empty()
    }

    /// `file.gdt:12`, or the file name alone without a line.
    #[must_use]
    pub fn location_label(&self) -> String {
        if !self.has_location() {
            return String::new();
        }
        let name = self.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if self.line > 0 { format!("{name}:{}", self.line) } else { name }
    }

    /// The full path and line, for the location's tooltip.
    #[must_use]
    pub fn full_location(&self) -> String {
        if !self.has_location() {
            return String::new();
        }
        if self.line > 0 { format!("{}:{}", self.file.display(), self.line) } else { self.file.display().to_string() }
    }

    /// Arguments for `code` to open the finding: `--goto <file>:<line>`, or just the file without a line.
    #[must_use]
    pub fn vscode_args(&self) -> Vec<String> {
        if self.line > 0 {
            vec!["--goto".to_owned(), format!("{}:{}", self.file.display(), self.line)]
        } else {
            vec![self.file.display().to_string()]
        }
    }
}

/// Everything the analysis found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisResult {
    pub project_name: String,
    pub kind: ProjectKind,
    pub issues: Vec<AnalysisIssue>,
}

impl Default for AnalysisResult {
    fn default() -> Self {
        Self { project_name: String::new(), kind: ProjectKind::Map, issues: Vec::new() }
    }
}

impl AnalysisResult {
    #[must_use]
    pub fn new(project_name: &str, kind: ProjectKind) -> Self {
        Self { project_name: project_name.to_owned(), kind, issues: Vec::new() }
    }

    /// "Map" or "Mod".
    #[must_use]
    pub fn kind_label(&self) -> &'static str {
        match self.kind {
            ProjectKind::Map => "Map",
            ProjectKind::Mod => "Mod",
        }
    }

    fn count(&self, status: IssueStatus) -> usize {
        self.issues.iter().filter(|i| i.status == status).count()
    }

    #[must_use]
    pub fn blocker_count(&self) -> usize {
        self.count(IssueStatus::Blocker)
    }

    #[must_use]
    pub fn warning_count(&self) -> usize {
        self.count(IssueStatus::Warning)
    }

    #[must_use]
    pub fn info_count(&self) -> usize {
        self.count(IssueStatus::Info)
    }

    #[must_use]
    pub fn is_healthy(&self) -> bool {
        self.blocker_count() == 0 && self.warning_count() == 0
    }

    /// "2 blockers, 1 warning found." or "No project issues found."
    #[must_use]
    pub fn status_text(&self) -> String {
        if self.issues.is_empty() || self.is_healthy() {
            return "No project issues found.".to_owned();
        }
        let mut parts = Vec::new();
        let (blockers, warnings) = (self.blocker_count(), self.warning_count());
        if blockers > 0 {
            parts.push(format!("{blockers} blocker{}", super::parse::plural(blockers)));
        }
        if warnings > 0 {
            parts.push(format!("{warnings} warning{}", super::parse::plural(warnings)));
        }
        format!("{} found.", parts.join(", "))
    }
}
