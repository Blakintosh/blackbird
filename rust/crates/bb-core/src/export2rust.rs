//! Export2Rust's queue (BB-OPS-08, C# `Export2RustDialogViewModel`): which files a run takes, how each one ends,
//! and the footer line. Pure: the host checks the disk, converts each file (`bb_export2rust`, built in) and feeds
//! the answers back.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::log::group;

/// Where a queued file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JobStatus {
    Queued,
    Running,
    Complete,
    Failed,
    Stopped,
}

impl JobStatus {
    /// The row's status text (its glyph's tooltip).
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            JobStatus::Queued => "Queued",
            JobStatus::Running => "Exporting…",
            JobStatus::Complete => "Exported",
            JobStatus::Failed => "Failed",
            JobStatus::Stopped => "Stopped",
        }
    }
}

/// One queued file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub path: PathBuf,
    /// The file's size when it was queued.
    pub size: Option<u64>,
    pub status: JobStatus,
    /// What went wrong ("line 12: invalid float", "File not found"); empty otherwise.
    pub detail: String,
    pub duration: Option<Duration>,
    /// What converting this file said: `<input> -> <output>`, or why it failed.
    pub output: String,
}

impl Job {
    #[must_use]
    pub fn new(path: PathBuf, size: Option<u64>) -> Self {
        Job { path, size, status: JobStatus::Queued, detail: String::new(), duration: None, output: String::new() }
    }

    #[must_use]
    pub fn file_name(&self) -> String {
        self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    #[must_use]
    pub fn folder(&self) -> String {
        self.path.parent().map(|p| p.display().to_string()).unwrap_or_default()
    }

    /// "812 B", "3.4 KB", "12.0 MB".
    #[must_use]
    pub fn size_text(&self) -> String {
        let Some(length) = self.size else { return String::new() };
        if length < 1024 {
            return format!("{} B", group(usize::try_from(length).unwrap_or(usize::MAX)));
        }
        let length = length as f64;
        if length < 1024.0 * 1024.0 {
            format!("{} KB", one_decimal(length / 1024.0))
        } else {
            format!("{} MB", one_decimal(length / (1024.0 * 1024.0)))
        }
    }

    /// "1.2 s" once the file has run.
    #[must_use]
    pub fn duration_text(&self) -> String {
        self.duration.map(|d| format!("{} s", one_decimal(d.as_secs_f64()))).unwrap_or_default()
    }

    /// The row's dim second line: what went wrong when something did, otherwise the folder.
    #[must_use]
    pub fn second_line(&self) -> String {
        if self.detail.is_empty() { self.folder() } else { format!("{} \u{00B7} {}", self.status.label(), self.detail) }
    }

    fn reset_for_run(&mut self) {
        self.duration = None;
        self.output.clear();
        self.detail.clear();
    }
}

/// `N1` formatting: one decimal, thousands grouped.
fn one_decimal(value: f64) -> String {
    let tenths = (value * 10.0).round();
    let tenths = tenths.max(0.0) as u64;
    format!("{}.{}", group(usize::try_from(tenths / 10).unwrap_or(usize::MAX)), tenths % 10)
}

/// Paths compare the way Windows does: case-insensitively, either slash.
fn same_path(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.trim().replace('/', "\\").to_lowercase();
    norm(a) == norm(b)
}

/// The same for an EXPORT and the BIN it converts to and from.
fn pair_key(path: &Path) -> String {
    let name = path.to_string_lossy().replace('/', "\\").to_lowercase();
    ["_export", "_bin"].iter().find_map(|end| name.strip_suffix(end)).unwrap_or(&name).to_owned()
}

/// The queue and the run over it.
#[derive(Clone, Debug, Default)]
pub struct Queue {
    pub jobs: Vec<Job>,
    running: bool,
    stopping: bool,
    /// Indices of the jobs this run took.
    batch: Vec<usize>,
    /// Why the last step outside a run failed (the file picker); cleared by the next change.
    problem: Option<String>,
}

impl Queue {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn is_running(&self) -> bool {
        self.running
    }

    #[must_use]
    pub fn is_stopping(&self) -> bool {
        self.stopping
    }

    pub fn report_problem(&mut self, message: impl Into<String>) {
        self.problem = Some(message.into());
    }

    /// Queues files that exist (the host passes only those) and aren't queued yet. Returns how many were added.
    pub fn add(&mut self, found: Vec<(PathBuf, Option<u64>)>) -> usize {
        self.problem = None;
        if self.running {
            return 0;
        }
        let mut added = 0;
        for (path, size) in found {
            let text = path.to_string_lossy();
            if self.jobs.iter().any(|j| same_path(&j.path.to_string_lossy(), &text)) {
                continue;
            }
            self.jobs.push(Job::new(path, size));
            added += 1;
        }
        added
    }

    /// Removes one file; returns the index to select next.
    pub fn remove(&mut self, index: usize) -> Option<usize> {
        if self.running || index >= self.jobs.len() {
            return None;
        }
        self.jobs.remove(index);
        self.batch.clear();
        (!self.jobs.is_empty()).then(|| index.min(self.jobs.len() - 1))
    }

    pub fn clear(&mut self) {
        if !self.running {
            self.jobs.clear();
            self.batch.clear();
        }
    }

    fn count(&self, status: JobStatus) -> usize {
        self.jobs.iter().filter(|j| j.status == status).count()
    }

    #[must_use]
    pub fn can_run(&self) -> bool {
        !self.running && self.jobs.iter().any(|j| j.status != JobStatus::Complete)
    }

    #[must_use]
    pub fn can_clear(&self) -> bool {
        !self.running && !self.jobs.is_empty()
    }

    /// Why Export is disabled, for its tooltip; `None` when it can run.
    #[must_use]
    pub fn run_disabled_reason(&self) -> Option<&'static str> {
        if self.jobs.is_empty() {
            Some("Add files to export")
        } else if !self.can_run() && !self.running {
            Some("Every file is already exported")
        } else {
            None
        }
    }

    /// 0–1: the share of this run's files that have finished.
    #[must_use]
    pub fn progress(&self) -> f32 {
        if self.batch.is_empty() {
            return 0.0;
        }
        let done =
            self.batch.iter().filter(|&&i| self.jobs.get(i).is_some_and(|j| j.status != JobStatus::Running)).count();
        done as f32 / self.batch.len() as f32
    }

    /// The footer line: what is queued, running, or how the last run went.
    #[must_use]
    pub fn status_text(&self) -> String {
        if let Some(problem) = &self.problem {
            return problem.clone();
        }
        if self.stopping {
            return "Stopping…".into();
        }
        if self.running {
            return match self.batch.as_slice() {
                [only] => format!("Exporting {}…", self.jobs.get(*only).map(Job::file_name).unwrap_or_default()),
                batch => format!("Exporting {} files…", group(batch.len())),
            };
        }
        let mut parts = Vec::new();
        for (status, word) in
            [(JobStatus::Complete, "exported"), (JobStatus::Failed, "failed"), (JobStatus::Stopped, "stopped")]
        {
            let n = self.count(status);
            if n > 0 {
                parts.push(format!("{} {word}", group(n)));
            }
        }
        let queued = self.count(JobStatus::Queued);
        if queued > 0 {
            parts.insert(0, format!("{} file{} queued", group(queued), if queued == 1 { "" } else { "s" }));
        }
        parts.join(", ")
    }

    /// Starts a run over everything not exported yet. Returns the files to convert and the first job to select; empty
    /// when nothing is left to run (the run is then already over). An EXPORT and the BIN it converts to can't both be
    /// in one run: each would overwrite the other, so neither is touched.
    pub fn begin(&mut self) -> (Vec<PathBuf>, Option<usize>) {
        self.problem = None;
        self.batch = (0..self.jobs.len()).filter(|&i| self.jobs[i].status != JobStatus::Complete).collect();
        let pairs: Vec<String> = self.jobs.iter().map(|j| pair_key(&j.path)).collect();
        let mut valid = Vec::new();
        for &i in &self.batch {
            let other = (0..pairs.len()).find(|&n| n != i && pairs[n] == pairs[i]).map(|n| self.jobs[n].file_name());
            let job = &mut self.jobs[i];
            job.reset_for_run();
            if let Some(other) = other {
                job.status = JobStatus::Failed;
                job.detail = format!("It would overwrite {other}, which is in the list too");
                job.output = format!("{}.\r\nRemove one of them, then export again.", job.detail);
                continue;
            }
            job.status = JobStatus::Running;
            valid.push(i);
        }
        self.running = !valid.is_empty();
        (valid.iter().map(|&i| self.jobs[i].path.clone()).collect(), valid.first().copied())
    }

    /// One file is done: `result` is the file written, or why it failed. A file that finishes after Stop still
    /// counts, since its output was written.
    pub fn file_done(&mut self, path: &Path, result: Result<&Path, &str>, duration: Duration) {
        let text = path.to_string_lossy();
        let Some(job) = self.jobs.iter_mut().find(|j| same_path(&j.path.to_string_lossy(), &text)) else { return };
        job.duration = Some(duration);
        match result {
            Ok(output) => {
                job.status = JobStatus::Complete;
                job.output = format!("{} -> {}", path.display(), output.display());
            }
            Err(message) => {
                job.status = JobStatus::Failed;
                job.detail = message.lines().next().unwrap_or_default().to_owned();
                job.output = message.to_owned();
            }
        }
    }

    /// Stop (or closing the window): files not converted yet go back to the queue as stopped, so nothing is lost.
    pub fn stop(&mut self) {
        if !self.running {
            return;
        }
        self.stopping = true;
        for job in self.jobs.iter_mut().filter(|j| j.status == JobStatus::Running) {
            job.status = JobStatus::Stopped;
            job.output = "Stopped before this file was converted.".into();
        }
    }

    /// The run is over (every chunk answered, or it stopped).
    pub fn finish(&mut self) {
        self.running = false;
        self.stopping = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(paths: &[&str]) -> Queue {
        let mut q = Queue::new();
        q.add(paths.iter().map(|p| (PathBuf::from(p), Some(10))).collect());
        q
    }

    #[test]
    fn bb_ops_08_adding_skips_files_already_queued() {
        let mut q = queue(&["C:\\a\\x.xmodel_bin"]);
        assert_eq!(q.add(vec![(PathBuf::from("c:/A/X.xmodel_bin"), None), (PathBuf::from("C:\\b.bin"), None)]), 1);
        assert_eq!(q.jobs.len(), 2);
        assert_eq!(q.status_text(), "2 files queued");
    }

    #[test]
    fn bb_ops_08_a_run_records_each_answer() {
        let mut q = queue(&["C:\\a.xmodel_export", "C:\\b.xmodel_export", "C:\\c.xmodel_export"]);
        let (files, first) = q.begin();
        assert_eq!(files.len(), 3);
        assert_eq!(first, Some(0));
        assert_eq!(q.status_text(), "Exporting 3 files\u{2026}");
        q.file_done(Path::new("c:/a.xmodel_export"), Ok(Path::new("C:\\a.XMODEL_BIN")), Duration::from_millis(40));
        assert_eq!(q.jobs[0].status, JobStatus::Complete);
        assert_eq!(q.jobs[0].output, "c:/a.xmodel_export -> C:\\a.XMODEL_BIN");
        q.file_done(Path::new("C:\\c.xmodel_export"), Err("line 3: invalid float \"x\""), Duration::from_secs(1));
        assert_eq!(q.jobs[2].status, JobStatus::Failed);
        assert_eq!(q.jobs[2].detail, "line 3: invalid float \"x\"");
        assert_eq!(q.jobs[2].duration_text(), "1.0 s");
        q.file_done(Path::new("C:\\b.xmodel_export"), Ok(Path::new("C:\\b.XMODEL_BIN")), Duration::ZERO);
        q.finish();
        assert_eq!(q.status_text(), "2 exported, 1 failed");
        assert!(q.can_run());
    }

    #[test]
    fn bb_ops_08_both_directions_of_one_file_are_refused() {
        let mut q = queue(&["C:\\gun.XMODEL_BIN", "C:\\other.xanim_export", "C:/Gun.xmodel_export"]);
        let (files, first) = q.begin();
        assert_eq!((files, first), (vec![PathBuf::from("C:\\other.xanim_export")], Some(1)));
        assert_eq!(q.jobs[0].detail, "It would overwrite Gun.xmodel_export, which is in the list too");
        assert_eq!(q.jobs[2].status, JobStatus::Failed);
    }

    #[test]
    fn bb_ops_08_stop_keeps_unfinished_files_queued_as_stopped() {
        let mut q = queue(&["C:\\a.bin", "C:\\b.bin"]);
        q.begin();
        q.stop();
        assert_eq!(q.status_text(), "Stopping\u{2026}");
        assert!(q.jobs.iter().all(|j| j.status == JobStatus::Stopped));
        assert_eq!(q.jobs[0].output, "Stopped before this file was converted.");
        // The file in flight when Stop came still lands.
        q.file_done(Path::new("C:\\a.bin"), Ok(Path::new("C:\\a.export")), Duration::ZERO);
        q.finish();
        assert_eq!(q.status_text(), "1 exported, 1 stopped");
    }

    #[test]
    fn bb_ops_08_reasons() {
        let q = Queue::new();
        assert_eq!(q.run_disabled_reason(), Some("Add files to export"));
    }

    #[test]
    fn bb_ops_08_sizes() {
        let size = |n| Job::new(PathBuf::from("a"), Some(n)).size_text();
        assert_eq!(size(812), "812 B");
        assert_eq!(size(3_500), "3.4 KB");
        assert_eq!(size(12 * 1024 * 1024), "12.0 MB");
    }
}
