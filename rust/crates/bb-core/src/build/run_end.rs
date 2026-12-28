//! How a project of a batch ends, and what follows: the next project, or the end of the batch and the run
//! after it (BB-BUILD-14, BB-BATCH-03/05).

use super::super::outcome::{self, BuildStatus, describe_linkers};
use super::{BatchReport, BuildEffect, BuildKind, BuildState, End, ProjectResult, log, start_project};

/// The log line when errors keep the game from running.
pub const NOT_LAUNCHED_LINE: &str =
    "\nGame not launched because the build reported errors. Use Build & run (ignore errors) to launch anyway.\n";
pub const ALREADY_RUNNING_LINE: &str = "\nGame is already running; skipped launch step.\n";

pub(super) fn end_project(state: &mut BuildState, fx: &mut Vec<BuildEffect>, end: End, at_ms: u64) {
    let Some(batch) = state.batch.as_ref() else { return };
    let publish = matches!(batch.kind, BuildKind::PreparePublish { .. });
    let ignore = matches!(batch.kind, BuildKind::Build { ignore_errors: true });
    let cancelled = matches!(end, End::Cancelled);
    let (status, line) = match end {
        End::Cancelled => {
            let status = if publish { BuildStatus::PublishPrepCancelled } else { BuildStatus::Cancelled };
            (status, status.log_line().to_string())
        }
        End::FailedToRun(message) => {
            let status = if publish { BuildStatus::PublishPrepFailed } else { BuildStatus::Failed };
            (status, outcome::failed_to_run_line(publish, &message))
        }
        // Nothing was linked, so there's nothing to ignore errors about: what's on disk is the last build's.
        End::Refused => {
            let status = if publish { BuildStatus::PublishPrepFailed } else { BuildStatus::Failed };
            (status, status.log_line().to_string())
        }
        End::Steps(success) if publish => {
            let status = outcome::publish_prep_status(success, batch.current.reported_errors());
            (status, status.log_line().to_string())
        }
        End::Steps(success) => {
            let (status, line) = outcome::build_status(success, batch.current.reported_errors(), ignore);
            (status, line.to_string())
        }
    };
    log(state, fx, line);

    let Some(batch) = state.batch.as_mut() else { return };
    let index = batch.current.project;
    let stopped_at = batch.current.queue.get(batch.current.step).map(|s| s.kind.label());
    let failed = matches!(status, BuildStatus::Failed | BuildStatus::PublishPrepFailed);
    let key = batch.projects.get(index).map(|p| p.key.clone()).unwrap_or_default();
    let result = ProjectResult {
        status,
        errors: batch.current.diagnostics.errors,
        warnings: batch.current.diagnostics.warnings,
        duration_ms: at_ms.saturating_sub(batch.current.started_ms),
        linker_note: describe_linkers(&batch.current.links).map(str::to_string),
        failed_step: batch.current.failed_step.or(stopped_at.filter(|_| failed)),
    };
    let last = cancelled || index + 1 >= batch.projects.len();
    let mut not_run = None;

    if last && let Some(command) = batch.launch.clone().filter(|_| batch.run_after) {
        let statuses: Vec<BuildStatus> =
            batch.results.iter().filter_map(|(_, r)| r.as_ref().map(|r| r.status)).chain([status]).collect();
        if statuses.iter().any(|s| matches!(s, BuildStatus::Failed | BuildStatus::Cancelled)) {
            // A failed or cancelled build never runs the game. One failure among several projects isn't an obvious
            // reason for that, so it is said.
            not_run = (!cancelled && batch.projects.len() > 1).then_some("Game not started");
        } else if !ignore && statuses.contains(&BuildStatus::CompletedWithErrors) {
            not_run = Some("Game not started");
            log(state, fx, NOT_LAUNCHED_LINE.to_string());
        } else if state.game_running {
            not_run = Some("Game was already running");
            log(state, fx, ALREADY_RUNNING_LINE.to_string());
        } else {
            fx.push(BuildEffect::Launch { command, log_to: Some(key.clone()) });
        }
    }
    fx.push(BuildEffect::PersistResult { project: key.clone(), result: result.clone() });

    let Some(batch) = state.batch.as_mut() else { return };
    batch.results.push((key, Some(result)));
    if !last {
        start_project(state, fx, index + 1, at_ms);
        return;
    }
    let mut results = std::mem::take(&mut batch.results);
    results.extend(batch.projects.iter().skip(index + 1).map(|p| (p.key.clone(), None)));
    state.last = Some(BatchReport { kind: batch.kind, results, not_run });
    state.batch = None;
}

impl BatchReport {
    /// The status line when a batch of more than one ends (BB-BATCH-08): "Built 3 projects · 2 succeeded ·
    /// 1 with errors", or "Cancelled · finished 1 of 3 projects · 1 succeeded". Counts that are 0 are left out. A single project's line is [`outcome::status_line`].
    pub fn summary(&self) -> String {
        let result = self.result();
        match self.not_run {
            Some(why) => format!("{result} · {why}"),
            None => result,
        }
    }

    fn result(&self) -> String {
        let failure = |key: &str, result: &ProjectResult| {
            let name = key.split_once(':').map_or(key, |(_, name)| name);
            result.failed_step.map(|step| format!("{name} · {step} failed"))
        };
        if let [(key, Some(only))] = self.results.as_slice() {
            return failure(key, only)
                .unwrap_or_else(|| outcome::status_line(Some(only.status), only.linker_note.as_deref()).1);
        }
        let count = |pred: &dyn Fn(Option<BuildStatus>) -> bool| {
            self.results.iter().filter(|(_, r)| pred(r.as_ref().map(|r| r.status))).count()
        };
        let succeeded = count(&|s| matches!(s, Some(BuildStatus::Succeeded | BuildStatus::PublishPrepSucceeded)));
        let with_errors =
            count(&|s| matches!(s, Some(BuildStatus::CompletedWithErrors | BuildStatus::PublishPrepWithErrors)));
        let failed = count(&|s| matches!(s, Some(BuildStatus::Failed | BuildStatus::PublishPrepFailed)));
        let n = self.results.len();
        let finished = succeeded + with_errors + failed;
        // Only Cancel leaves projects unfinished.
        let mut parts = vec![if finished < n {
            format!("Cancelled · finished {finished} of {n} projects")
        } else {
            format!("Built {n} projects")
        }];
        for (count, what) in [(succeeded, "succeeded"), (with_errors, "with errors"), (failed, "failed")] {
            if count > 0 {
                parts.push(format!("{count} {what}"));
            }
        }
        // Where to look first.
        parts.extend(self.results.iter().find_map(|(key, r)| failure(key, r.as_ref()?)));
        parts.join(" · ")
    }
}
