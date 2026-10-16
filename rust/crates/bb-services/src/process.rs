//! The process supervisor: every tool Blackbird runs goes through here (TI-ARCH-07).
//!
//! - Each run gets a Windows job object (kill-on-close), so Cancel or a Blackbird crash takes the whole tree down
//!   (BB-BUILD-12).
//! - stdout and stderr are read on their own threads, decoded and merged into one ordered stream.
//! - Output is batched for the UI: the first chunk after a quiet spell goes straight through, then chunks are
//!   coalesced for up to `BATCH_WINDOW` (Zed's terminal pattern), so the UI gets at most ~60 updates a second.
//! - After exit, pipes get `DRAIN` to finish, because some tools leak the handle to a child (BB-BUILD-11).

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use winx::jobs::{JobObject, OnClose};

/// How long output may wait to be coalesced into one batch.
pub const BATCH_WINDOW: Duration = Duration::from_millis(16);
/// How long pipes may keep draining after the process exits.
pub const DRAIN: Duration = Duration::from_millis(1500);

/// What to run.
#[derive(Clone, Debug, Default)]
pub struct Spec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: HashMap<String, String>,
}

/// What a run reports, in order.
#[derive(Debug, PartialEq, Eq)]
pub enum Output {
    /// Decoded text, possibly ending mid-line (the log store holds partial lines back).
    Text(String),
    /// The process ended. `code` is None when it couldn't be read (killed before it could report).
    Exited { code: Option<i32> },
    /// It couldn't start.
    Failed(String),
}

/// Where output goes: a std channel (tests, threads) or an async channel (the app's tasks).
pub trait OutputSink: Send + 'static {
    /// False when the receiver is gone.
    fn deliver(&self, output: Output) -> bool;
}

impl OutputSink for Sender<Output> {
    fn deliver(&self, output: Output) -> bool {
        self.send(output).is_ok()
    }
}

impl OutputSink for smol::channel::Sender<Output> {
    fn deliver(&self, output: Output) -> bool {
        self.send_blocking(output).is_ok()
    }
}

/// A running process tree. Dropping it kills the tree.
pub struct Running {
    job: JobObject,
    pid: u32,
}

impl Running {
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Kills the whole tree (Cancel).
    pub fn kill(&self) {
        self.job.terminate(1).ok();
    }
}

/// Starts `spec` and streams its output to `sink`, batched. Returns the handle that owns the process tree.
/// The reader threads end on their own once the pipes close; `sink` then receives `Exited`.
pub fn spawn(spec: &Spec, sink: impl OutputSink) -> Result<Running, String> {
    let job = JobObject::new(OnClose::Kill).map_err(|e| e.to_string())?;
    let mut command = Command::new(&spec.program);
    command.args(&spec.args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(cwd) = &spec.cwd {
        command.current_dir(cwd);
    }
    for (k, v) in &spec.env {
        command.env(OsString::from(k), OsString::from(v));
    }
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut child = job.spawn(&mut command, CREATE_NO_WINDOW).map_err(|e| format!("couldn't start {}: {e}", spec.program.display()))?;
    let pid = child.id();
    let (raw_tx, raw_rx) = mpsc::channel::<Option<String>>();
    let mut readers = 0;
    if let Some(out) = child.stdout.take() {
        readers += 1;
        spawn_reader(out, raw_tx.clone());
    }
    if let Some(err) = child.stderr.take() {
        readers += 1;
        spawn_reader(err, raw_tx.clone());
    }
    drop(raw_tx);
    std::thread::Builder::new()
        .name("process-batcher".into())
        .spawn(move || {
            let code = batch_until_closed(raw_rx, readers, &sink, || child.try_wait().ok().flatten().map(|s| s.code()));
            let code = match code {
                Some(code) => code,
                None => child.wait().ok().and_then(|s| s.code()),
            };
            sink.deliver(Output::Exited { code });
        })
        .map_err(|e| e.to_string())?;
    Ok(Running { job, pid })
}

/// Starts a program the user works in (VS Code), outside any job object: closing Blackbird leaves it open. Its
/// output isn't read. Returns once it has started.
pub fn start_detached(spec: &Spec) -> Result<(), String> {
    let mut command = Command::new(&spec.program);
    command.args(&spec.args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(cwd) = &spec.cwd {
        command.current_dir(cwd);
    }
    for (k, v) in &spec.env {
        command.env(OsString::from(k), OsString::from(v));
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.spawn().map(drop).map_err(|e| format!("couldn't start {}: {e}", spec.program.display()))
}

fn spawn_reader(mut pipe: impl Read + Send + 'static, tx: Sender<Option<String>>) {
    std::thread::Builder::new()
        .name("process-reader".into())
        .spawn(move || {
            let mut buf = vec![0u8; 16 * 1024];
            let mut carry: Vec<u8> = Vec::new();
            loop {
                match pipe.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        carry.extend_from_slice(&buf[..n]);
                        // Keep an incomplete UTF-8 sequence for the next read; tools also print ANSI code pages,
                        // which `decode` maps lossily.
                        let valid = utf8_prefix(&carry);
                        let text = decode(&carry[..valid]);
                        carry.drain(..valid);
                        if !text.is_empty() && tx.send(Some(text)).is_err() {
                            return;
                        }
                    }
                }
            }
            if !carry.is_empty() {
                tx.send(Some(decode(&carry))).ok();
            }
            tx.send(None).ok();
        })
        .ok();
}

/// The longest prefix that doesn't end inside a UTF-8 sequence.
fn utf8_prefix(bytes: &[u8]) -> usize {
    match std::str::from_utf8(bytes) {
        Ok(_) => bytes.len(),
        Err(e) if e.error_len().is_none() => e.valid_up_to(),
        Err(_) => bytes.len(),
    }
}

fn decode(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        // Mod Tools print in the console code page; Latin-1 maps every byte, which keeps paths readable.
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    }
}

/// Coalesces reader output into batches until every reader has closed, or until the process has exited and the
/// drain window has passed. Returns the exit code if it was seen while draining.
fn batch_until_closed(
    raw: Receiver<Option<String>>,
    mut open_readers: usize,
    sink: &impl OutputSink,
    mut exited: impl FnMut() -> Option<Option<i32>>,
) -> Option<Option<i32>> {
    let mut pending = String::new();
    let mut exit_seen: Option<(Instant, Option<i32>)> = None;
    while open_readers > 0 {
        let timeout = if pending.is_empty() { Duration::from_millis(100) } else { BATCH_WINDOW };
        match raw.recv_timeout(timeout) {
            Ok(Some(text)) => {
                let first = pending.is_empty();
                pending.push_str(&text);
                if first && pending.len() < 256 {
                    // Low latency for the first chunk after a quiet spell.
                    sink.deliver(Output::Text(std::mem::take(&mut pending)));
                }
            }
            Ok(None) => open_readers -= 1,
            Err(RecvTimeoutError::Timeout) => {
                if !pending.is_empty() {
                    sink.deliver(Output::Text(std::mem::take(&mut pending)));
                }
                if exit_seen.is_none()
                    && let Some(code) = exited()
                {
                    exit_seen = Some((Instant::now(), code));
                }
                if let Some((at, _)) = exit_seen
                    && at.elapsed() > DRAIN
                {
                    break;
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    if !pending.is_empty() {
        sink.deliver(Output::Text(pending));
    }
    exit_seen.map(|(_, code)| code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect(rx: Receiver<Output>) -> (String, Option<i32>) {
        let mut text = String::new();
        loop {
            match rx.recv_timeout(Duration::from_secs(20)) {
                Ok(Output::Text(t)) => text.push_str(&t),
                Ok(Output::Exited { code }) => return (text, code),
                Ok(Output::Failed(e)) => return (e, None),
                Err(_) => return (text, None),
            }
        }
    }

    #[test]
    fn bb_build_11_streams_output_and_exit_code() {
        let (tx, rx) = mpsc::channel();
        let spec = Spec { program: "cmd".into(), args: vec!["/c".into(), "echo one&& echo two&& exit 3".into()], ..Spec::default() };
        let _run = spawn(&spec, tx).unwrap();
        let (text, code) = collect(rx);
        assert!(text.contains("one") && text.contains("two"), "{text:?}");
        assert_eq!(code, Some(3));
    }

    #[test]
    fn bb_build_12_kill_ends_the_tree_and_reports_exit() {
        let (tx, rx) = mpsc::channel();
        let spec = Spec { program: "cmd".into(), args: vec!["/c".into(), "ping -n 30 127.0.0.1".into()], ..Spec::default() };
        let run = spawn(&spec, tx).unwrap();
        std::thread::Builder::new().spawn(move || {
            // allow: test-only pause before cancelling, via a channel timeout rather than sleep.
            let (_t, r) = mpsc::channel::<()>();
            r.recv_timeout(Duration::from_millis(500)).ok();
            run.kill();
        }).unwrap();
        let started = Instant::now();
        let (_text, _code) = collect(rx);
        assert!(started.elapsed() < Duration::from_secs(10), "killing the job should end the run quickly");
    }

    #[test]
    fn utf8_split_sequences_wait_for_the_rest() {
        let bytes = "é".as_bytes();
        assert_eq!(utf8_prefix(&bytes[..1]), 0);
        assert_eq!(utf8_prefix(bytes), 2);
        assert_eq!(decode(&[0xE9]), "é");
    }
}
