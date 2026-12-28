//! The launcher's end of Dragon's `-progress` pipe (BB-BUILD-10). Ported from `LinkerProgressListener`.
//!
//! The pipe exists before the linker starts. Its reader parses each line with bb-core's [`ProgressParser`] and hands
//! events to `sink`; reading never blocks the build. Dropping the listener ends the reader, whether the linker never
//! connected, went quiet, or left the pipe open in a child.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bb_core::build::command::progress_pipe_name;
use bb_core::build::progress::{LinkerEvent, ProgressParser};
use winx::pipes::Server;

/// The longest progress line taken: a zone name and a label.
const MAX_LINE: usize = 64 * 1024;
/// A link may think for hours between lines, so only dropping the listener ends the reading.
const READ_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// The open pipe and its reader.
pub struct Listener {
    target: String,
    _server: Server,
}

impl Listener {
    /// Creates the pipe and starts the reader.
    pub fn start(sink: impl Fn(LinkerEvent) + Send + Sync + 'static) -> Result<Self, String> {
        let target = match stable_tag() {
            Some(tag) => progress_pipe_name(0, &format!("{tag}{:04x}", next())),
            None => progress_pipe_name(std::process::id(), &unique_hex()),
        };
        let parser = Mutex::new(ProgressParser::default());
        let server = Server::with_read_timeout(&target, 1, MAX_LINE, READ_FOR, move |line| {
            let event = parser.lock().ok().and_then(|mut p| p.apply(&line));
            if let Some(event) = event {
                sink(event);
            }
        })
        .map_err(|e| e.to_string())?;
        Ok(Listener { target, _server: server })
    }

    /// The value for the linker's `-progress` argument.
    pub fn target(&self) -> &str {
        &self.target
    }
}

/// 32 hex digits, unique per call in this process (a GUID's "N" format in shape).
/// `BLACKBIRD_STABLE_PIPE=<tag>` (screenshot comparisons): the name is the tag and a per-process counter instead
/// of the pid and the clock, so the logged Dragon command line is the same on every run. The tag keeps it unique
/// across worktrees (Chase derives it from the checkout path; chase.toml [stable]); pipes are machine-wide.
fn stable_tag() -> Option<String> {
    std::env::var("BLACKBIRD_STABLE_PIPE")
        .ok()
        .filter(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric()))
}

fn next() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    COUNTER.fetch_add(1, Ordering::Relaxed)
}

fn unique_hex() -> String {
    let n = next();
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    #[allow(clippy::cast_possible_truncation)]
    let low = nanos as u64;
    format!("{low:016x}{n:016x}")
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    #[test]
    fn bb_build_10_progress_lines_become_events() {
        let (tx, rx) = mpsc::channel();
        let listener = Listener::start(move |e| drop(tx.send(e))).unwrap();
        let mut client = std::fs::OpenOptions::new().write(true).open(listener.target()).unwrap();
        for line in [
            r#"{"event":"run","zones":1}"#,
            r#"{"event":"zone","zone":"zm_a","index":0}"#,
            r#"{"event":"progress","pct":42.0,"done":42,"total":100,"label":"Linking"}"#,
        ] {
            writeln!(client, "{line}").unwrap();
        }
        drop(client);
        let event = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let told =
            matches!(&event, LinkerEvent::Progress(p) if p.zone == "zm_a" && p.label == "Linking" && p.percent > 0.0);
        assert!(told, "{event:?}");
    }

    #[test]
    fn dropping_the_listener_ends_its_reader_with_or_without_a_silent_linker() {
        for connects in [false, true] {
            let (tx, rx) = mpsc::channel();
            let listener = Listener::start(move |e| drop(tx.send(e))).unwrap();
            let target = listener.target().to_string();
            let silent = connects.then(|| {
                let mut client = std::fs::OpenOptions::new().write(true).open(&target).unwrap();
                writeln!(client, r#"{{"event":"progress","pct":1.0,"done":1,"total":100}}"#).unwrap();
                rx.recv_timeout(Duration::from_secs(20)).unwrap();
                client
            });
            drop(listener);
            // The reader owned the only sender, and held the pipe's name.
            assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected)), "the reader is still there");
            drop(Server::new(&target, 1, MAX_LINE, |_| {}).unwrap());
            drop(silent);
        }
    }
}
