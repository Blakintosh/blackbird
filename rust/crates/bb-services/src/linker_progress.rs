//! The launcher's end of Dragon's `-progress` pipe (BB-BUILD-10). Ported from `LinkerProgressListener`.
//!
//! The pipe is created before the linker starts; a reader thread waits for the linker to connect, parses each
//! line with bb-core's [`ProgressParser`] and hands events to `sink`. Reading never blocks the build: a linker
//! that never connects costs a parked thread until the listener is dropped.

use std::io::{BufRead, BufReader};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use bb_core::build::command::progress_pipe_name;
use bb_core::build::progress::{LinkerEvent, ProgressParser};
use winx::pipes::{self, InboundPipe};

/// Owns the pipe's name; dropping it releases a reader still waiting for a client.
pub struct Listener {
    target: String,
    connected: Arc<AtomicBool>,
}

impl Listener {
    /// Creates the pipe and starts the reader. `sink` returns false when nobody is listening any more.
    pub fn start(sink: impl Fn(LinkerEvent) -> bool + Send + 'static) -> Result<Self, String> {
        let target = match stable_tag() {
            Some(tag) => progress_pipe_name(0, &format!("{tag}{:04x}", next())),
            None => progress_pipe_name(std::process::id(), &unique_hex()),
        };
        let pipe = InboundPipe::create(&target).map_err(|e| e.to_string())?;
        let connected = Arc::new(AtomicBool::new(false));
        let flag = connected.clone();
        std::thread::Builder::new()
            .name("linker-progress".into())
            .spawn(move || {
                let Ok(file) = pipe.accept() else { return };
                flag.store(true, Ordering::Release);
                let mut parser = ProgressParser::default();
                for line in BufReader::new(file).lines() {
                    let Ok(line) = line else { break };
                    if let Some(event) = parser.apply(&line)
                        && !sink(event)
                    {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Listener { target, connected })
    }

    /// The value for the linker's `-progress` argument.
    pub fn target(&self) -> &str {
        &self.target
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        if !self.connected.load(Ordering::Acquire) {
            pipes::release(&self.target);
        }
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
        let listener = Listener::start(move |e| tx.send(e).is_ok()).unwrap();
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
        assert!(matches!(event, LinkerEvent::Progress(_)), "{event:?}");
    }

    #[test]
    fn dropping_an_unconnected_listener_ends_its_reader() {
        let listener = Listener::start(|_| true).unwrap();
        let target = listener.target().to_string();
        drop(listener);
        // The name is free again once the reader's handle closes.
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while InboundPipe::create(&target).is_err() {
            assert!(std::time::Instant::now() < deadline, "the reader still holds the pipe");
            std::thread::park_timeout(Duration::from_millis(1));
        }
    }
}
