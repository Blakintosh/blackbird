//! The settings writer actor (BB-SET-03/04, BB-BOOT-09): one thread owns `settings.json`. Snapshots arrive in sequence
//! order, coalesce while changes keep coming, and the latest is written 400 ms after the last one. Exit flushes
//! synchronously.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use bb_settings::{Settings, to_json};

use super::load::{WritesBlocked, with_suffix};

/// C#'s `_settingsSaveTimer`: a save waits until changes have stopped for this long.
pub const DEBOUNCE: Duration = Duration::from_millis(400);

/// What happened to a snapshot, for whoever is listening (the status bar, tests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteEvent {
    /// Snapshot `seq`, and every earlier one it replaced, is on disk.
    Written { seq: u64 },
    /// Writing snapshot `seq` failed. It stays pending, so the next flush or snapshot tries again.
    Failed { seq: u64, error: String },
}

/// Hears about each write, on the writer's thread.
pub type Listener = Box<dyn Fn(WriteEvent) + Send>;

/// Why a flush didn't leave the latest settings on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveError {
    /// Writes are blocked for the session (see [`WritesBlocked`]).
    Blocked(WritesBlocked),
    /// The write failed.
    Io(String),
    /// The writer thread is gone.
    Stopped,
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Blocked(blocked) => write!(f, "settings writes are blocked for {}", blocked.path.display()),
            Self::Io(error) => write!(f, "couldn't save settings: {error}"),
            Self::Stopped => f.write_str("the settings writer has stopped"),
        }
    }
}

impl std::error::Error for SaveError {}

enum Command {
    Snapshot(u64, Arc<Settings>),
    Flush(Sender<Result<(), SaveError>>),
}

/// The handle to the writer thread. Dropping it writes anything pending and joins the thread.
pub struct SettingsWriter {
    /// The next sequence number and the channel, locked together so snapshots reach the actor in sequence order.
    sender: Mutex<(u64, Option<Sender<Command>>)>,
    thread: Option<JoinHandle<()>>,
    blocked: Option<WritesBlocked>,
}

impl SettingsWriter {
    /// Starts the writer for `path` (with its `.bak` beside it). `blocked` comes from the load: when set, nothing is
    /// ever written. `events` hears about each write.
    pub fn spawn(
        path: PathBuf,
        blocked: Option<WritesBlocked>,
        debounce: Duration,
        events: Option<Listener>,
    ) -> std::io::Result<Self> {
        let (sender, receiver) = mpsc::channel();
        let actor = Actor { path, blocked: blocked.clone(), debounce, events, pending: None, written: 0 };
        let thread = std::thread::Builder::new().name("settings-writer".into()).spawn(move || actor.run(&receiver))?;
        Ok(Self { sender: Mutex::new((0, Some(sender))), thread: Some(thread), blocked })
    }

    /// Why nothing will be written this session, if that's so.
    #[must_use]
    pub fn writes_blocked(&self) -> Option<&WritesBlocked> {
        self.blocked.as_ref()
    }

    /// Queues a snapshot taken at the moment of the change. Returns its sequence number. The write happens
    /// [`DEBOUNCE`] after the last snapshot, and only the newest is written.
    pub fn submit(&self, settings: Arc<Settings>) -> u64 {
        let mut guard = self.sender.lock().unwrap_or_else(PoisonError::into_inner);
        let (next, sender) = &mut *guard;
        *next += 1;
        if let Some(sender) = sender {
            // A send only fails once the actor has gone, and then flush reports `Stopped`.
            let _ = sender.send(Command::Snapshot(*next, settings));
        }
        *next
    }

    /// Writes the newest snapshot now, if it isn't on disk yet, and waits for it (exit, BB-BOOT-09).
    pub fn flush(&self) -> Result<(), SaveError> {
        let (reply, answer) = mpsc::channel();
        {
            let guard = self.sender.lock().unwrap_or_else(PoisonError::into_inner);
            let sender = guard.1.as_ref().ok_or(SaveError::Stopped)?;
            sender.send(Command::Flush(reply)).map_err(|_| SaveError::Stopped)?;
        }
        answer.recv().map_err(|_| SaveError::Stopped)?
    }
}

impl Drop for SettingsWriter {
    fn drop(&mut self) {
        // Closing the channel tells the actor to write what's pending and stop.
        self.sender.lock().unwrap_or_else(PoisonError::into_inner).1 = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Actor {
    path: PathBuf,
    blocked: Option<WritesBlocked>,
    debounce: Duration,
    events: Option<Listener>,
    /// The newest snapshot not yet on disk.
    pending: Option<(u64, Arc<Settings>)>,
    /// The newest sequence number on disk.
    written: u64,
}

impl Actor {
    fn run(mut self, commands: &Receiver<Command>) {
        let mut deadline: Option<Instant> = None;
        loop {
            let command = match deadline {
                Some(at) => match commands.recv_timeout(at.saturating_duration_since(Instant::now())) {
                    Ok(command) => Some(command),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                },
                None => match commands.recv() {
                    Ok(command) => Some(command),
                    Err(_) => break,
                },
            };
            match command {
                None => {
                    deadline = None;
                    let _ = self.write_pending();
                }
                Some(Command::Snapshot(seq, settings)) => {
                    // Sequence numbers arrive in order; the check keeps an older snapshot from ever replacing a newer
                    // one regardless.
                    let newest = self.pending.as_ref().map_or(self.written, |(pending, _)| *pending);
                    if seq > newest {
                        self.pending = Some((seq, settings));
                    }
                    deadline = Some(Instant::now() + self.debounce);
                }
                Some(Command::Flush(reply)) => {
                    deadline = None;
                    let _ = reply.send(self.write_pending());
                }
            }
        }
        let _ = self.write_pending();
    }

    fn write_pending(&mut self) -> Result<(), SaveError> {
        if let Some(blocked) = &self.blocked {
            self.pending = None;
            return Err(SaveError::Blocked(blocked.clone()));
        }
        let Some((seq, settings)) = self.pending.take() else { return Ok(()) };
        let backup = with_suffix(&self.path, ".bak");
        match write_settings(&self.path, &settings, &backup) {
            Ok(()) => {
                self.written = seq;
                self.emit(WriteEvent::Written { seq });
                Ok(())
            }
            Err(error) => {
                let error = error.to_string();
                self.emit(WriteEvent::Failed { seq, error: error.clone() });
                self.pending = Some((seq, settings));
                Err(SaveError::Io(error))
            }
        }
    }

    fn emit(&self, event: WriteEvent) {
        if let Some(events) = &self.events {
            events(event);
        }
    }
}

fn write_settings(path: &Path, settings: &Settings, backup: &Path) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    bb_fsops::atomic::write_with_backup(path, to_json(settings), backup)
}
