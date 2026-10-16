//! Export2Rust's queue (BB-OPS-08, C# `Export2RustDialogViewModel`): which files a run takes, how each one ends,
//! and the footer line. Pure: the host checks the disk, runs `export2rust.exe` and feeds the answers back.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::log::group;

/// One `export2rust.exe` run takes at most this many characters of arguments, so a very large drop never passes
/// Windows' 32K command-line limit.
pub const MAX_COMMAND_LINE: usize = 30_000;

/// Where a queued file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JobStatus {
    Queued,
    Running,
    Complete,
    Failed,
    Skipped,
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
            JobStatus::Skipped => "Skipped",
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
    /// What went wrong ("Exit code 2", "File not found"); empty otherwise.
    pub detail: String,
    pub exit_code: Option<i32>,
    pub duration: Option<Duration>,
    /// What export2rust printed for this file, or the run's whole output.
    pub output: String,
}

impl Job {
    #[must_use]
    pub fn new(path: PathBuf, size: Option<u64>) -> Self {
        Job { path, size, status: JobStatus::Queued, detail: String::new(), exit_code: None, duration: None, output: String::new() }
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
        if length < 1024.0 * 1024.0 { format!("{} KB", one_decimal(length / 1024.0)) } else { format!("{} MB", one_decimal(length / (1024.0 * 1024.0))) }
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
        self.exit_code = None;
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
    pub fn can_run(&self, exporter_found: bool) -> bool {
        !self.running && exporter_found && self.jobs.iter().any(|j| j.status != JobStatus::Complete)
    }

    #[must_use]
    pub fn can_clear(&self) -> bool {
        !self.running && !self.jobs.is_empty()
    }

    /// Why Export is disabled, for its tooltip; `None` when it can run.
    #[must_use]
    pub fn run_disabled_reason(&self, exporter_found: bool) -> Option<&'static str> {
        if !exporter_found {
            Some("export2rust.exe wasn't found")
        } else if self.jobs.is_empty() {
            Some("Add files to export")
        } else if !self.can_run(exporter_found) && !self.running {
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
        let done = self.batch.iter().filter(|&&i| self.jobs.get(i).is_some_and(|j| j.status != JobStatus::Running)).count();
        done as f32 / self.batch.len() as f32
    }

    /// The footer line: what is queued, running, or how the last run went. `exporter_folder` is where
    /// export2rust.exe should be when it's missing.
    #[must_use]
    pub fn status_text(&self, exporter_found: bool, exporter_folder: &str) -> String {
        if let Some(problem) = &self.problem {
            return problem.clone();
        }
        if !exporter_found {
            return format!("export2rust.exe isn't in {exporter_folder}.");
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
            [(JobStatus::Complete, "exported"), (JobStatus::Failed, "failed"), (JobStatus::Skipped, "skipped"), (JobStatus::Stopped, "stopped")]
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

    /// The paths a run would take (everything not exported yet), for the host to check on disk.
    #[must_use]
    pub fn pending_paths(&self) -> Vec<PathBuf> {
        self.jobs.iter().filter(|j| j.status != JobStatus::Complete).map(|j| j.path.clone()).collect()
    }

    /// Starts a run over [`Self::pending_paths`]; `exists[i]` says whether the i-th is still on disk. Missing files
    /// are skipped. Returns the runs to make, each a list of paths that fits one command line, and the first job
    /// to select. Empty when nothing is left to run (the run is then already over).
    pub fn begin(&mut self, exists: &[bool], exporter: &Path) -> (Vec<Vec<PathBuf>>, Option<usize>) {
        self.problem = None;
        self.batch = (0..self.jobs.len()).filter(|&i| self.jobs[i].status != JobStatus::Complete).collect();
        let mut valid = Vec::new();
        for (n, &i) in self.batch.iter().enumerate() {
            let job = &mut self.jobs[i];
            job.reset_for_run();
            if !exists.get(n).copied().unwrap_or(false) {
                job.status = JobStatus::Skipped;
                job.detail = "File not found".into();
                job.output = format!("Skipped because the file no longer exists:\r\n{}", job.path.display());
                continue;
            }
            job.status = JobStatus::Running;
            valid.push(i);
        }
        if valid.is_empty() {
            return (Vec::new(), None);
        }
        self.running = true;
        let base = exporter.as_os_str().len() + 3;
        let mut chunks: Vec<Vec<PathBuf>> = Vec::new();
        let mut chunk = Vec::new();
        let mut length = base;
        for &i in &valid {
            let path = self.jobs[i].path.clone();
            let argument = path.as_os_str().len() + 3;
            if !chunk.is_empty() && length + argument > MAX_COMMAND_LINE {
                chunks.push(std::mem::take(&mut chunk));
                length = base;
            }
            length += argument;
            chunk.push(path);
        }
        chunks.push(chunk);
        (chunks, valid.first().copied())
    }

    fn running_job(&mut self, path: &str) -> Option<&mut Job> {
        self.jobs.iter_mut().find(|j| j.status == JobStatus::Running && same_path(&j.path.to_string_lossy(), path))
    }

    /// One line of stdout: export2rust prints `<input> -> <output>` per converted file.
    pub fn line(&mut self, line: &str) {
        let Some(arrow) = line.find(" -> ").filter(|&a| a > 0) else { return };
        let input = line[..arrow].trim().to_owned();
        if let Some(job) = self.running_job(&input) {
            job.output = line.to_owned();
            job.status = JobStatus::Complete;
        }
    }

    /// A run over `paths` exited with `code` after `duration`; `output` is everything it printed.
    pub fn chunk_exited(&mut self, paths: &[PathBuf], code: Option<i32>, duration: Duration, output: &str) {
        let per_job = duration / u32::try_from(paths.len().max(1)).unwrap_or(u32::MAX);
        let output = output.trim_end();
        for path in paths {
            let text = path.to_string_lossy().into_owned();
            let Some(job) = self.jobs.iter_mut().find(|j| same_path(&j.path.to_string_lossy(), &text)) else { continue };
            job.exit_code = code;
            job.duration = Some(per_job);
            if job.status == JobStatus::Running {
                if code == Some(0) {
                    job.status = JobStatus::Complete;
                } else {
                    job.status = JobStatus::Failed;
                    job.detail = format!("Exit code {}", code.map_or_else(|| "unknown".into(), |c| c.to_string()));
                }
            }
            if job.output.is_empty() {
                job.output = output.to_owned();
            }
        }
    }

    /// A run over `paths` couldn't start.
    pub fn chunk_failed(&mut self, paths: &[PathBuf], message: &str) {
        for path in paths {
            let text = path.to_string_lossy().into_owned();
            if let Some(job) = self.running_job(&text) {
                job.duration = Some(Duration::ZERO);
                job.status = JobStatus::Failed;
                job.detail = "Couldn't start export2rust".into();
                if job.output.is_empty() {
                    job.output = message.to_owned();
                }
            }
        }
    }

    /// Stop (or closing the window): files still running go back to the queue as stopped, so nothing is lost.
    pub fn stop(&mut self, duration: Duration, output: &str) {
        if !self.running {
            return;
        }
        self.stopping = true;
        let output = output.trim_end();
        for job in self.jobs.iter_mut().filter(|j| j.status == JobStatus::Running) {
            job.duration = Some(duration);
            job.status = JobStatus::Stopped;
            job.output = if output.is_empty() { "Stopped before export2rust reported this file.".into() } else { output.to_owned() };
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
        assert_eq!(q.status_text(true, ""), "2 files queued");
    }

    #[test]
    fn bb_ops_08_run_skips_missing_files_and_matches_output_lines() {
        let mut q = queue(&["C:\\a.bin", "C:\\b.bin", "C:\\c.bin"]);
        let (chunks, first) = q.begin(&[true, false, true], Path::new("C:\\tools\\bin\\export2rust.exe"));
        assert_eq!(chunks, vec![vec![PathBuf::from("C:\\a.bin"), PathBuf::from("C:\\c.bin")]]);
        assert_eq!(first, Some(0));
        assert_eq!(q.jobs[1].status, JobStatus::Skipped);
        assert_eq!(q.jobs[1].second_line(), "Skipped \u{00B7} File not found");
        assert_eq!(q.status_text(true, ""), "Exporting 3 files…");
        q.line("c:/a.bin -> C:\\out\\a.rust");
        assert_eq!(q.jobs[0].status, JobStatus::Complete);
        q.chunk_exited(&chunks[0], Some(3), Duration::from_secs(2), "all output\n");
        assert_eq!(q.jobs[2].status, JobStatus::Failed);
        assert_eq!(q.jobs[2].detail, "Exit code 3");
        assert_eq!(q.jobs[2].output, "all output");
        assert_eq!(q.jobs[0].output, "c:/a.bin -> C:\\out\\a.rust");
        assert_eq!(q.jobs[2].duration_text(), "1.0 s");
        q.finish();
        assert_eq!(q.status_text(true, ""), "1 exported, 1 failed, 1 skipped");
        assert!(q.can_run(true));
    }

    #[test]
    fn bb_ops_08_stop_keeps_unfinished_files_queued_as_stopped() {
        let mut q = queue(&["C:\\a.bin", "C:\\b.bin"]);
        q.begin(&[true, true], Path::new("e.exe"));
        q.stop(Duration::from_millis(500), "");
        assert_eq!(q.status_text(true, ""), "Stopping…");
        assert!(q.jobs.iter().all(|j| j.status == JobStatus::Stopped));
        assert_eq!(q.jobs[0].output, "Stopped before export2rust reported this file.");
        q.finish();
        assert_eq!(q.status_text(true, ""), "2 stopped");
    }

    #[test]
    fn bb_ops_08_reasons_and_chunking() {
        let q = Queue::new();
        assert_eq!(q.run_disabled_reason(false), Some("export2rust.exe wasn't found"));
        assert_eq!(q.run_disabled_reason(true), Some("Add files to export"));
        assert_eq!(q.status_text(false, "C:\\tools\\bin"), "export2rust.exe isn't in C:\\tools\\bin.");
        let long = "x".repeat(10_000);
        let mut q = queue(&[&format!("C:\\{long}1"), &format!("C:\\{long}2"), &format!("C:\\{long}3")]);
        let (chunks, _) = q.begin(&[true, true, true], Path::new("e.exe"));
        assert_eq!(chunks.iter().map(Vec::len).collect::<Vec<_>>(), vec![2, 1]);
    }

    #[test]
    fn bb_ops_08_sizes() {
        let size = |n| Job::new(PathBuf::from("a"), Some(n)).size_text();
        assert_eq!(size(812), "812 B");
        assert_eq!(size(3_500), "3.4 KB");
        assert_eq!(size(12 * 1024 * 1024), "12.0 MB");
    }
}
