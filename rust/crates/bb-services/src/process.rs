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
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::time::{Duration, Instant};

use winx::jobs::{JobObject, OnClose};

/// How long output may wait to be coalesced into one batch.
pub const BATCH_WINDOW: Duration = Duration::from_millis(16);
/// How long pipes may keep draining after the process exits.
pub const DRAIN: Duration = Duration::from_millis(1500);

/// How often a running process is asked whether it has exited.
const EXIT_LOOK: Duration = Duration::from_millis(100);
/// A batch this big doesn't wait for its window.
const BATCH_BYTES: usize = 256 * 1024;
/// Reads waiting to be batched. Past this the tool waits for Blackbird instead of filling its memory.
const READS_AHEAD: usize = 64;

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
    let mut child = job
        .spawn(&mut command, CREATE_NO_WINDOW)
        .map_err(|e| format!("couldn't start {}: {e}", spec.program.display()))?;
    let pid = child.id();
    let (raw_tx, raw_rx) = mpsc::sync_channel::<Option<String>>(READS_AHEAD);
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

/// What to start without watching it: a tool, a pinned program, VS Code. It isn't in a job, so closing Blackbird
/// leaves it running.
#[derive(Clone, Debug, Default)]
pub struct Launch {
    pub program: PathBuf,
    /// The argument string as the user typed it (a pinned tool's Arguments), passed through as is.
    pub raw_args: String,
    pub cwd: Option<PathBuf>,
}

impl Launch {
    /// Starts `program` in its own folder (`UseShellExecute` with `WorkingDirectory`, as the C# starts tools).
    pub fn in_own_folder(program: impl Into<PathBuf>, raw_args: impl Into<String>) -> Self {
        let program = program.into();
        let cwd = program.parent().map(std::path::Path::to_path_buf);
        Launch { program, raw_args: raw_args.into(), cwd }
    }
}

/// Why a program didn't start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchError {
    /// It isn't there (any more).
    Missing,
    /// Windows wouldn't start it: the reason.
    Failed(String),
}

/// Starts a program detached (BB-TOOL-01/02/03). `.cmd` and `.bat` programs (VS Code's `code`) go through
/// `cmd /c` without a console window. Returns the pid.
pub fn launch_detached(launch: &Launch) -> Result<u32, LaunchError> {
    use std::os::windows::process::CommandExt as _;
    if !launch.program.is_file() {
        return Err(LaunchError::Missing);
    }
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    let is_script =
        launch.program.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    let mut command = if is_script {
        let mut c = Command::new("cmd.exe");
        c.raw_arg(format!("/d /c \"\"{}\" {}\"", launch.program.display(), launch.raw_args));
        c.creation_flags(CREATE_NO_WINDOW);
        c
    } else {
        let mut c = Command::new(&launch.program);
        if !launch.raw_args.trim().is_empty() {
            c.raw_arg(&launch.raw_args);
        }
        c.creation_flags(DETACHED_PROCESS);
        c
    };
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(cwd) = launch.cwd.as_ref().filter(|c| c.is_dir()) {
        command.current_dir(cwd);
    }
    command.spawn().map(|child| child.id()).map_err(|e| LaunchError::Failed(e.to_string()))
}

fn spawn_reader(mut pipe: impl Read + Send + 'static, tx: SyncSender<Option<String>>) {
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
/// drain window has passed. Returns the exit code if it was seen while draining. A tool that never stops talking
/// still gets its batches out on time and its exit noticed.
fn batch_until_closed(
    raw: Receiver<Option<String>>,
    mut open_readers: usize,
    sink: &impl OutputSink,
    mut exited: impl FnMut() -> Option<Option<i32>>,
) -> Option<Option<i32>> {
    let mut pending = String::new();
    let mut delivered = Instant::now().checked_sub(BATCH_WINDOW);
    let mut exit_seen: Option<(Instant, Option<i32>)> = None;
    let mut next_look = Instant::now() + EXIT_LOOK;
    while open_readers > 0 {
        let now = Instant::now();
        let due = delivered.is_none_or(|at| now.duration_since(at) >= BATCH_WINDOW);
        if !pending.is_empty() && (due || pending.len() >= BATCH_BYTES) {
            sink.deliver(Output::Text(std::mem::take(&mut pending)));
            delivered = Some(now);
        }
        if now >= next_look {
            next_look = now + EXIT_LOOK;
            match exit_seen {
                Some((at, _)) if at.elapsed() > DRAIN => break,
                Some(_) => {}
                None => exit_seen = exited().map(|code| (now, code)),
            }
        }
        match raw.recv_timeout(if pending.is_empty() { EXIT_LOOK } else { BATCH_WINDOW }) {
            Ok(Some(text)) => pending.push_str(&text),
            Ok(None) => open_readers -= 1,
            Err(RecvTimeoutError::Timeout) => {}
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
        let spec = Spec {
            program: "cmd".into(),
            args: vec!["/c".into(), "echo one&& echo two&& exit 3".into()],
            ..Spec::default()
        };
        let _run = spawn(&spec, tx).unwrap();
        let (text, code) = collect(rx);
        assert!(text.contains("one") && text.contains("two"), "{text:?}");
        assert_eq!(code, Some(3));
    }

    #[test]
    fn bb_build_12_kill_ends_the_tree_and_reports_exit() {
        let (tx, rx) = mpsc::channel();
        let spec =
            Spec { program: "cmd".into(), args: vec!["/c".into(), "ping -n 30 127.0.0.1".into()], ..Spec::default() };
        let run = spawn(&spec, tx).unwrap();
        // cmd's child is running once ping speaks.
        assert!(matches!(rx.recv_timeout(Duration::from_secs(20)), Ok(Output::Text(_))));
        run.kill();
        let started = Instant::now();
        let (_text, code) = collect(rx);
        assert!(started.elapsed() < Duration::from_secs(10), "ping outlived the job");
        assert_ne!(code, Some(0));
    }

    #[test]
    fn bb_tool_01_launches_detached_with_raw_arguments() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("touch.cmd");
        std::fs::write(&script, "@echo off\r\necho %~1> \"%~dp0out.txt\"\r\n").unwrap();
        launch_detached(&Launch::in_own_folder(&script, "\"hello there\"")).unwrap();
        let out = dir.path().join("out.txt");
        let started = Instant::now();
        while std::fs::read_to_string(&out).map_or(true, |t| t.trim().is_empty())
            && started.elapsed() < Duration::from_secs(10)
        {
            let (_t, r) = mpsc::channel::<()>();
            r.recv_timeout(Duration::from_millis(50)).ok();
        }
        assert_eq!(std::fs::read_to_string(&out).unwrap().trim(), "hello there");
        assert_eq!(
            launch_detached(&Launch::in_own_folder(dir.path().join("missing.exe"), "")),
            Err(LaunchError::Missing)
        );
    }

    #[test]
    fn a_tool_that_never_goes_quiet_is_batched_and_its_exit_noticed() {
        let (raw_tx, raw_rx) = mpsc::sync_channel(1);
        // A child that kept the pipe goes on talking after the process has exited.
        let talker = std::thread::spawn(move || while raw_tx.send(Some("line\n".to_string())).is_ok() {});
        let (tx, rx) = mpsc::channel();
        let started = Instant::now();
        assert_eq!(batch_until_closed(raw_rx, 1, &tx, || Some(Some(7))), Some(Some(7)));
        assert!(started.elapsed() < DRAIN * 5);
        talker.join().unwrap();
        let updates = rx.try_iter().count() as u128;
        assert!(
            (2..=started.elapsed().as_millis() / BATCH_WINDOW.as_millis() + 2).contains(&updates),
            "{updates} updates"
        );
    }

    #[test]
    fn utf8_split_sequences_wait_for_the_rest() {
        let bytes = "é".as_bytes();
        assert_eq!(utf8_prefix(&bytes[..1]), 0);
        assert_eq!(utf8_prefix(bytes), 2);
        assert_eq!(decode(&[0xE9]), "é");
    }
}
