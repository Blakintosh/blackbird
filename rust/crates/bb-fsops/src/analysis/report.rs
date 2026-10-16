//! What the analysis window shows (C# `ProjectAnalysisDialogViewModel`): findings sorted by severity, the severity
//! filter and search, the subtitle summary, locations relative to the project, and the copied report. Pure.

use std::path::Path;

use super::issue::{AnalysisIssue, AnalysisResult, IssueStatus};
use super::parse::{plural, thousands};

/// The finding Clean GDT duplicates fixes.
pub const DUPLICATE_GDT_CHECK: &str = "Duplicate GDT asset";

/// The severity filter's choices, in menu order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IssueFilter {
    #[default]
    All,
    Blockers,
    Warnings,
    Info,
}

impl IssueFilter {
    pub const ALL: [IssueFilter; 4] = [IssueFilter::All, IssueFilter::Blockers, IssueFilter::Warnings, IssueFilter::Info];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            IssueFilter::All => "All",
            IssueFilter::Blockers => "Blockers",
            IssueFilter::Warnings => "Warnings",
            IssueFilter::Info => "Info",
        }
    }

    fn accepts(self, status: IssueStatus) -> bool {
        match self {
            IssueFilter::All => true,
            IssueFilter::Blockers => status == IssueStatus::Blocker,
            IssueFilter::Warnings => status == IssueStatus::Warning,
            IssueFilter::Info => status == IssueStatus::Info,
        }
    }
}

/// The C# status name: "Blocker", "Warning", "Info", "OK".
#[must_use]
pub fn status_name(status: IssueStatus) -> &'static str {
    match status {
        IssueStatus::Ok => "OK",
        IssueStatus::Warning => "Warning",
        IssueStatus::Blocker => "Blocker",
        IssueStatus::Info => "Info",
    }
}

fn severity_rank(status: IssueStatus) -> u8 {
    match status {
        IssueStatus::Blocker => 0,
        IssueStatus::Warning => 1,
        IssueStatus::Info => 2,
        IssueStatus::Ok => 3,
    }
}

/// Blockers first, then warnings, info and OK; then by check, file and line.
#[must_use]
pub fn sorted(issues: &[AnalysisIssue]) -> Vec<AnalysisIssue> {
    let mut issues = issues.to_vec();
    issues.sort_by(|a, b| {
        severity_rank(a.status)
            .cmp(&severity_rank(b.status))
            .then_with(|| a.check.cmp(&b.check))
            .then_with(|| a.file.cmp(&b.file))
            .then_with(|| a.line.cmp(&b.line))
    });
    issues
}

/// "1 warning", "2 blockers · 1 warning", "3 info", or "No issues".
#[must_use]
pub fn summarize(result: &AnalysisResult) -> String {
    let mut parts = Vec::new();
    let (blockers, warnings, info) = (result.blocker_count(), result.warning_count(), result.info_count());
    if blockers > 0 {
        parts.push(format!("{blockers} blocker{}", plural(blockers)));
    }
    if warnings > 0 {
        parts.push(format!("{warnings} warning{}", plural(warnings)));
    }
    if parts.is_empty() && info > 0 {
        parts.push(format!("{info} info"));
    }
    if parts.is_empty() { "No issues".into() } else { parts.join(" \u{00B7} ") }
}

/// The location column: the path relative to the project folder when it's inside it, plus `:line`.
#[must_use]
pub fn relative_location(issue: &AnalysisIssue, project_folder: &Path) -> String {
    if !issue.has_location() {
        return String::new();
    }
    let path = match issue.file.strip_prefix(project_folder) {
        Ok(relative) if !project_folder.as_os_str().is_empty() && !relative.as_os_str().is_empty() => relative.display().to_string(),
        _ => issue.file.display().to_string(),
    };
    if issue.line > 0 { format!("{path}:{}", issue.line) } else { path }
}

/// Whether a finding passes the severity filter and the search (status, check, detail, path or location label,
/// ignoring case).
#[must_use]
pub fn matches(issue: &AnalysisIssue, filter: IssueFilter, query: &str) -> bool {
    if !filter.accepts(issue.status) {
        return false;
    }
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    [status_name(issue.status).to_owned(), issue.check.clone(), issue.detail.clone(), issue.file.display().to_string(), issue.location_label()]
        .iter()
        .any(|field| field.to_lowercase().contains(&query))
}

/// "12 findings", "1 finding", or "3 of 12" when filtered.
#[must_use]
pub fn filter_summary(shown: usize, total: usize) -> String {
    if shown == total {
        format!("{} finding{}", thousands(shown), plural(shown))
    } else {
        format!("{} of {}", thousands(shown), thousands(total))
    }
}

/// The copied report: one line per shown finding, `Status: Check [path:line] - Detail`.
#[must_use]
pub fn report_text(issues: &[&AnalysisIssue]) -> String {
    issues
        .iter()
        .map(|issue| {
            let location = if issue.has_location() {
                let line = if issue.line > 0 { format!(":{}", issue.line) } else { String::new() };
                format!(" [{}{line}]", issue.file.display())
            } else {
                String::new()
            };
            format!("{}: {}{location} - {}", status_name(issue.status), issue.check, issue.detail)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether Clean GDT duplicates has anything to do.
#[must_use]
pub fn has_duplicate_gdt_findings(issues: &[AnalysisIssue]) -> bool {
    issues.iter().any(|i| i.check == DUPLICATE_GDT_CHECK)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bo3::ProjectKind;
    use std::path::PathBuf;

    fn issue(status: IssueStatus, check: &str, file: &str, line: usize) -> AnalysisIssue {
        AnalysisIssue::new(status, check, format!("{check} detail"), Path::new(file), line)
    }

    #[test]
    fn bb_ops_07_sorts_by_severity_then_check() {
        let issues = vec![
            issue(IssueStatus::Info, "Generated XPaks", "C:\\p", 0),
            issue(IssueStatus::Warning, "Zone include", "C:\\p\\a.zone", 3),
            issue(IssueStatus::Blocker, "Script in zone", "C:\\p\\a.zone", 9),
            issue(IssueStatus::Warning, "#using path", "C:\\p\\s.gsc", 1),
        ];
        let checks: Vec<_> = sorted(&issues).into_iter().map(|i| i.check).collect();
        assert_eq!(checks, ["Script in zone", "#using path", "Zone include", "Generated XPaks"]);
    }

    #[test]
    fn bb_ops_07_summary_filter_and_report() {
        let mut result = AnalysisResult::new("Castle", ProjectKind::Map);
        result.issues = vec![
            issue(IssueStatus::Blocker, "Zone file", "C:\\p\\zone_source\\a.zone", 0),
            issue(IssueStatus::Blocker, "Script in zone", "C:\\p\\zone_source\\a.zone", 4),
            issue(IssueStatus::Warning, DUPLICATE_GDT_CHECK, "C:\\p\\gdt\\a.gdt", 12),
        ];
        assert_eq!(summarize(&result), "2 blockers \u{00B7} 1 warning");
        assert!(has_duplicate_gdt_findings(&result.issues));
        let warning = &result.issues[2];
        assert_eq!(relative_location(warning, &PathBuf::from("C:\\p")), "gdt\\a.gdt:12");
        assert!(matches(warning, IssueFilter::Warnings, "A.GDT"));
        assert!(!matches(warning, IssueFilter::Blockers, ""));
        assert_eq!(filter_summary(1, 3), "1 of 3");
        assert_eq!(filter_summary(3, 3), "3 findings");
        assert_eq!(
            report_text(&[warning]),
            "Warning: Duplicate GDT asset [C:\\p\\gdt\\a.gdt:12] - Duplicate GDT asset detail"
        );
        let mut info = AnalysisResult::new("Castle", ProjectKind::Map);
        assert_eq!(summarize(&info), "No issues");
        info.issues.push(issue(IssueStatus::Info, "Generated XPaks", "C:\\p", 0));
        assert_eq!(summarize(&info), "1 info");
    }
}
