//! Running a component's CLI (`dragon -check-update -json`, `stocklib status --json`, …) behind a trait, so tests
//! use fakes. The real runner puts the process in a kill-on-close job and kills the whole tree on timeout.

use std::path::Path;
use std::time::Duration;

/// How long a component's update check or verify may take.
pub const CLI_TIMEOUT: Duration = Duration::from_secs(20);
/// How long `stocklib status --json` may take.
pub const STATUS_TIMEOUT: Duration = Duration::from_secs(15);
/// How long `dragon -capabilities` may take. Long, as one that answers late mustn't look like an older Dragon.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(30);

/// What a CLI printed. `started` is false when the exe couldn't be run at all; a timeout is started with exit -1
/// and no output, as the C# reports it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CliResult {
    pub started: bool,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl CliResult {
    pub fn not_started() -> Self {
        CliResult { started: false, exit_code: -1, ..Default::default() }
    }

    /// stdout then stderr, as `ComponentUpdater.RunCli` returns it.
    pub fn output(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }
}

/// Runs an exe and collects what it printed.
pub trait ToolRunner: Send + Sync {
    fn run(&self, exe: &Path, args: &[String], env: &[(String, String)], timeout: Duration) -> CliResult;
}

/// The real runner: no window, stdout and stderr read on their own threads, the process in a kill-on-close job.
#[derive(Clone, Copy, Debug, Default)]
pub struct StdToolRunner;

#[cfg(windows)]
impl ToolRunner for StdToolRunner {
    fn run(&self, exe: &Path, args: &[String], env: &[(String, String)], timeout: Duration) -> CliResult {
        use std::io::Read;
        use std::process::{Command, Stdio};
        use std::sync::mpsc;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // Pipes a leaked grandchild still holds are given this long after the exit.
        const DRAIN: Duration = Duration::from_millis(1500);

        let Ok(job) = winx::jobs::JobObject::new(winx::jobs::OnClose::Kill) else { return CliResult::not_started() };
        let mut command = Command::new(exe);
        command
            .args(args)
            .envs(env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let Ok(mut child) = job.spawn(&mut command, CREATE_NO_WINDOW) else { return CliResult::not_started() };

        fn reader(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<String> {
            let (tx, rx) = mpsc::channel();
            if let Some(mut pipe) = pipe {
                std::thread::spawn(move || {
                    let mut bytes = Vec::new();
                    // A read error keeps what arrived before it.
                    drop(pipe.read_to_end(&mut bytes));
                    if tx.send(String::from_utf8_lossy(&bytes).into_owned()).is_err() {}
                });
            }
            rx
        }
        let stdout = reader(child.stdout.take());
        let stderr = reader(child.stderr.take());

        let (done_tx, done_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let exit_code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
            // Nobody listens after a timeout; the job was terminated then.
            if done_tx.send(exit_code).is_err() {}
        });
        match done_rx.recv_timeout(timeout) {
            Ok(exit_code) => CliResult {
                started: true,
                exit_code,
                stdout: stdout.recv_timeout(DRAIN).unwrap_or_default(),
                stderr: stderr.recv_timeout(DRAIN).unwrap_or_default(),
            },
            Err(_) => {
                // Already gone or not ours to kill: either way the answer is the timeout.
                drop(job.terminate(1));
                CliResult { started: true, exit_code: -1, ..Default::default() }
            }
        }
    }
}

#[cfg(not(windows))]
impl ToolRunner for StdToolRunner {
    fn run(&self, _exe: &Path, _args: &[String], _env: &[(String, String)], _timeout: Duration) -> CliResult {
        CliResult::not_started()
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn bb_comp_07_std_runner_collects_output_and_times_out() {
        let cmd = Path::new("cmd");
        let args = vec!["/c".to_string(), "echo current=%BB_X%".to_string()];
        let result = StdToolRunner.run(cmd, &args, &[("BB_X".into(), "1.2.3".into())], CLI_TIMEOUT);
        assert!(result.started);
        assert_eq!(result.exit_code, 0);
        assert_eq!(result.stdout.trim_end(), "current=1.2.3", "{result:?}");

        let slow = vec!["/c".to_string(), "ping -n 60 127.0.0.1 >nul".to_string()];
        let result = StdToolRunner.run(cmd, &slow, &[], Duration::from_millis(50));
        assert_eq!((result.started, result.exit_code, result.output().as_str()), (true, -1, ""));

        let missing = StdToolRunner.run(Path::new("C:\\nope\\missing.exe"), &[], &[], CLI_TIMEOUT);
        assert!(!missing.started);
    }
}
