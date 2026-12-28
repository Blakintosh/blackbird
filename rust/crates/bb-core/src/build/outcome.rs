//! How a build ended (BB-BUILD-13) and how that's said: the stored status, the status line, the log's last line
//! and the "linked with" note. Ported from `BuildService.cs` and `MainWindowViewModel.RunBuildAsync`/
//! `ApplyBuildStatus`/`DescribeLinkers`/`FormatDuration`.

use super::command::{LinkOutcome, Linker};
use super::text::round_half_even;

/// The linker's closing line, `done: 0m46.40s` (ignoring case and surrounding whitespace). It prints it even when
/// it reported asset errors, then exits non-zero for them.
pub fn is_done_line(line: &str) -> bool {
    let line = line.trim();
    let Some(rest) = line.get(..5).filter(|p| p.eq_ignore_ascii_case("done:")).map(|_| &line[5..]) else {
        return false;
    };
    let rest = rest.trim_start();
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let n = digits(rest);
    if n == 0 {
        return false;
    }
    let rest = &rest[n..];
    let Some(rest) = rest.strip_prefix(['m', 'M']) else {
        return false;
    };
    let n = digits(rest);
    if n == 0 {
        return false;
    }
    let mut rest = &rest[n..];
    if let Some(fraction) = rest.strip_prefix('.') {
        let n = digits(fraction);
        if n == 0 {
            return false;
        }
        rest = &fraction[n..];
    }
    matches!(rest.strip_prefix(['s', 'S']), Some(tail) if tail.trim().is_empty())
}

/// Whether a step's exit fails the build: non-zero, unless its last non-blank line was `done: …` (it ran to
/// the end and only reported errors, which the log counts).
pub fn step_failed(exit_code: i32, last_line: Option<&str>) -> bool {
    exit_code != 0 && !last_line.is_some_and(is_done_line)
}

/// A build's result, as `ProjectSettings.LastBuildStatus` stores it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BuildStatus {
    Succeeded,
    CompletedWithErrors,
    Failed,
    Cancelled,
    PublishPrepSucceeded,
    PublishPrepWithErrors,
    PublishPrepFailed,
    PublishPrepCancelled,
}

/// The status bar's outcome (its glyph).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Outcome {
    #[default]
    None,
    Succeeded,
    CompletedWithErrors,
    Failed,
    Cancelled,
}

impl BuildStatus {
    pub fn stored(self) -> &'static str {
        match self {
            BuildStatus::Succeeded => "succeeded",
            BuildStatus::CompletedWithErrors => "completed with errors",
            BuildStatus::Failed => "failed",
            BuildStatus::Cancelled => "cancelled",
            BuildStatus::PublishPrepSucceeded => "publish prep succeeded",
            BuildStatus::PublishPrepWithErrors => "publish prep completed with errors",
            BuildStatus::PublishPrepFailed => "publish prep failed",
            BuildStatus::PublishPrepCancelled => "publish prep cancelled",
        }
    }

    pub fn from_stored(value: &str) -> Option<Self> {
        [
            BuildStatus::Succeeded,
            BuildStatus::CompletedWithErrors,
            BuildStatus::Failed,
            BuildStatus::Cancelled,
            BuildStatus::PublishPrepSucceeded,
            BuildStatus::PublishPrepWithErrors,
            BuildStatus::PublishPrepFailed,
            BuildStatus::PublishPrepCancelled,
        ]
        .into_iter()
        .find(|s| s.stored() == value)
    }

    pub fn outcome(self) -> Outcome {
        match self {
            BuildStatus::Succeeded | BuildStatus::PublishPrepSucceeded => Outcome::Succeeded,
            BuildStatus::CompletedWithErrors | BuildStatus::PublishPrepWithErrors => Outcome::CompletedWithErrors,
            BuildStatus::Failed | BuildStatus::PublishPrepFailed => Outcome::Failed,
            BuildStatus::Cancelled | BuildStatus::PublishPrepCancelled => Outcome::Cancelled,
        }
    }

    /// The status line: "Build succeeded", "Prepare for publish complete".
    pub fn label(self) -> &'static str {
        match self {
            BuildStatus::Succeeded => "Build succeeded",
            BuildStatus::CompletedWithErrors => "Build completed with errors",
            BuildStatus::Failed => "Build failed",
            BuildStatus::Cancelled => "Build cancelled",
            BuildStatus::PublishPrepSucceeded => "Prepare for publish complete",
            BuildStatus::PublishPrepWithErrors => "Prepare for publish completed with errors",
            BuildStatus::PublishPrepFailed => "Prepare for publish failed",
            BuildStatus::PublishPrepCancelled => "Prepare for publish cancelled",
        }
    }

    /// The log's closing line, with the blank lines around it.
    pub fn log_line(self) -> &'static str {
        match self {
            BuildStatus::Succeeded => "\nBuild completed successfully.\n",
            BuildStatus::CompletedWithErrors => "\nBuild completed, but errors were reported in the log.\n",
            BuildStatus::Failed => "\nBuild failed.\n",
            BuildStatus::Cancelled => "\nBuild cancelled.\n",
            BuildStatus::PublishPrepSucceeded => "\nPrepare for publish completed successfully.\n",
            BuildStatus::PublishPrepWithErrors => {
                "\nPrepare for publish completed, but errors were reported in the log.\n"
            }
            BuildStatus::PublishPrepFailed => "\nPrepare for publish failed.\n",
            BuildStatus::PublishPrepCancelled => "\nPrepare for publish cancelled.\n",
        }
    }
}

/// The log line when a step failed but errors were ignored.
pub const FINISHED_WITH_FAILED_STEP: &str = "\nBuild finished, but at least one step failed.\n";

/// A normal build's status from how its steps went (`success`: they all ran to the end) and whether any reported
/// errors: a `^1` line, or a non-zero exit after `done:`. The tools sometimes exit 0 despite printing errors, so a
/// clean exit alone isn't "succeeded".
pub fn build_status(success: bool, errors: bool, ignore_errors: bool) -> (BuildStatus, &'static str) {
    if success && !errors {
        (BuildStatus::Succeeded, BuildStatus::Succeeded.log_line())
    } else if success {
        (BuildStatus::CompletedWithErrors, BuildStatus::CompletedWithErrors.log_line())
    } else if ignore_errors {
        (BuildStatus::CompletedWithErrors, FINISHED_WITH_FAILED_STEP)
    } else {
        (BuildStatus::Failed, BuildStatus::Failed.log_line())
    }
}

/// Prepare for publish's status: a failed step always fails it. Reported errors don't (most maps have some), but
/// they aren't passed off as clean either.
pub fn publish_prep_status(success: bool, errors: bool) -> BuildStatus {
    match (success, errors) {
        (true, false) => BuildStatus::PublishPrepSucceeded,
        (true, true) => BuildStatus::PublishPrepWithErrors,
        (false, _) => BuildStatus::PublishPrepFailed,
    }
}

/// A tool that failed to start: "\nBuild failed to run: <message>\n".
pub fn failed_to_run_line(publish: bool, message: &str) -> String {
    if publish {
        format!("\nPrepare for publish failed to run: {message}\n")
    } else {
        format!("\nBuild failed to run: {message}\n")
    }
}

/// The status line for a stored status, with the linker note: "Build succeeded · linked with Dragon". An
/// unknown or missing status is "Ready" with no outcome.
pub fn status_line(status: Option<BuildStatus>, linker_note: Option<&str>) -> (Outcome, String) {
    match status {
        None => (Outcome::None, "Ready".to_string()),
        Some(s) => {
            let label = s.label();
            (s.outcome(), linker_note.map_or_else(|| label.to_string(), |n| format!("{label} · {n}")))
        }
    }
}

/// The outcome glyph, shown only while the outcome's own status line is.
pub fn status_kind(outcome: Outcome, errors: usize, warnings: usize) -> &'static str {
    match outcome {
        Outcome::Failed | Outcome::CompletedWithErrors => "error",
        Outcome::Cancelled => "",
        _ if errors > 0 => "error",
        Outcome::Succeeded if warnings > 0 => "warning",
        Outcome::Succeeded => "success",
        _ => "",
    }
}

/// Which linker linked the build that just ended, or None when nothing linked.
pub fn describe_linkers(links: &[LinkOutcome]) -> Option<&'static str> {
    let ran: Vec<&LinkOutcome> = links.iter().filter(|l| l.ran).collect();
    if ran.is_empty() {
        return None;
    }
    let dragon = ran.iter().any(|l| l.linker == Linker::Dragon);
    let fell_back = ran.iter().any(|l| l.fell_back);
    let stock = ran.iter().any(|l| l.linker != Linker::Dragon && !l.fell_back);
    Some(if dragon && !fell_back && !stock {
        "linked with Dragon"
    } else if fell_back && !dragon && !stock {
        "linked with the stock linker (Dragon fell back)"
    } else if !dragon && !fell_back {
        "linked with the stock linker"
    } else if fell_back {
        "linked with Dragon and the stock linker (Dragon fell back)"
    } else {
        "linked with Dragon and the stock linker"
    })
}

/// The Last build duration: "2m 5s", or "42s" (at least "1s").
#[allow(clippy::cast_precision_loss)]
pub fn format_duration(elapsed_ms: u64) -> String {
    if elapsed_ms >= 60_000 {
        format!("{}m {}s", elapsed_ms / 60_000, elapsed_ms / 1000 % 60)
    } else {
        format!("{}s", round_half_even(elapsed_ms as f64 / 1000.0).max(1))
    }
}

/// "Last build 3 May 2026 at 14:02 · 0:42", or empty when there's no result.
pub fn last_build_summary(timestamp: &str, duration: &str) -> String {
    match (timestamp.is_empty(), duration.is_empty()) {
        (true, _) => String::new(),
        (false, true) => format!("Last build {timestamp}"),
        (false, false) => format!("Last build {timestamp} · {duration}"),
    }
}

/// Counts `^1` (error) and `^3` (warning) lines in build output arriving in chunks. A line split across
/// chunks waits until it completes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiagnosticCounter {
    carry: String,
    pub errors: usize,
    pub warnings: usize,
}

impl DiagnosticCounter {
    pub fn push(&mut self, chunk: &str) {
        let text = if self.carry.is_empty() { chunk.to_string() } else { std::mem::take(&mut self.carry) + chunk };
        let Some(last_break) = text.rfind('\n') else {
            self.carry = text;
            return;
        };
        for line in text[..last_break].split(['\r', '\n']) {
            if crate::log::is_error(line) {
                self.errors += 1;
            } else if crate::log::is_warning(line) {
                self.warnings += 1;
            }
        }
        self.carry = text[last_break + 1..].to_string();
    }
}

#[cfg(test)]
#[path = "outcome_tests.rs"]
mod tests;
