//! Starting and tracking Black Ops III (BB-GAME-01..03). Ported from `MainWindowViewModel.LaunchGameCommand`,
//! `LaunchAndTrackGame`, `TrackSteamLaunchAsync`, `WaitForGameProcess` and `StopGameAsync`.
//!
//! - Offline: `BlackOps3.exe` starts in a job that closing Blackbird leaves running; Close game kills its tree.
//! - Steam: `steam.exe -applaunch` hands off; the game is the first of this install's `BlackOps3.exe` that starts
//!   after the request, looked for every second for 90 s, then put in its own job the same way.
//!
//! Everything here blocks: call it from background tasks.

use std::path::Path;
use std::process::Command as Process;
use std::time::{Duration, Instant, SystemTime};

use bb_core::build::command::{Command, MANAGED_UPDATES_HOST, MANAGED_UPDATES_VARIABLE};
use bb_core::launch::STEAM_LAUNCH_WAIT_SECONDS;
use winx::jobs::{JobObject, OnClose};

/// The game's process name, as `Process.GetProcessesByName` takes it.
pub const GAME_PROCESS: &str = "BlackOps3";

/// A tracked game: its process tree, which outlives Blackbird.
#[derive(Debug)]
pub struct Game {
    job: JobObject,
    pid: u32,
}

impl Game {
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Blocks until the game and everything it started have exited.
    pub fn wait(&self) {
        self.job.wait_until_empty(None).ok();
    }

    /// Kills the game's whole tree (Close game).
    pub fn close(&self) -> Result<(), String> {
        self.job.terminate(1).map_err(|e| e.to_string())
    }
}

/// Starts `command` (the offline game, or anything else that should outlive Blackbird) and tracks it.
pub fn launch_tracked(command: &Command) -> Result<Game, String> {
    let job = JobObject::new(OnClose::Leave).map_err(|e| e.to_string())?;
    let mut process = process(command);
    let child = job.spawn(&mut process, 0).map_err(|e| e.to_string())?;
    Ok(Game { pid: child.id(), job })
}

/// Hands `command` (`steam.exe -applaunch …`) to Steam; the game itself is found with [`wait_for_steam_game`].
pub fn hand_to_steam(command: &Command) -> Result<(), String> {
    process(command).spawn().map(drop).map_err(|e| e.to_string())
}

/// `folder`'s `BlackOps3.exe` when it starts at or after `requested`, looked for every second until `timeout` (90 s
/// for a Steam launch). A game run from anywhere else isn't this launch's. `cancelled` is checked between looks.
pub fn wait_for_steam_game(
    folder: &Path,
    requested: SystemTime,
    timeout: Duration,
    cancelled: impl Fn() -> bool,
) -> Option<Game> {
    wait_for(GAME_PROCESS, folder, requested, timeout, cancelled)
}

fn wait_for(
    name: &str,
    folder: &Path,
    requested: SystemTime,
    timeout: Duration,
    cancelled: impl Fn() -> bool,
) -> Option<Game> {
    let folder = folder.canonicalize().ok()?;
    let runs_here = |pid: u32| {
        let exe = winx::processes::exe_path(pid).ok().and_then(|p| p.canonicalize().ok());
        exe.is_some_and(|exe| exe.parent() == Some(&folder))
    };
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline && !cancelled() {
        let started = winx::processes::started_after(name, requested).unwrap_or_default();
        if let Some(found) = started.into_iter().find(|m| runs_here(m.pid))
            && let Ok(job) = JobObject::new(OnClose::Leave)
            && job.assign_pid(found.pid).is_ok()
        {
            return Some(Game { job, pid: found.pid });
        }
        std::thread::park_timeout(Duration::from_secs(1));
    }
    None
}

/// Whether the launch executable exists.
pub fn exists(exe: &str) -> bool {
    std::path::Path::new(exe).is_file()
}

/// How long a Steam launch is waited on.
pub fn steam_wait() -> Duration {
    Duration::from_secs(STEAM_LAUNCH_WAIT_SECONDS)
}

fn process(command: &Command) -> Process {
    let mut process = Process::new(&command.exe);
    process.args(&command.args).envs(command.env.iter().cloned()).env(MANAGED_UPDATES_VARIABLE, MANAGED_UPDATES_HOST);
    let dir = command.working_dir();
    if !dir.is_empty() {
        process.current_dir(dir);
    }
    process
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_game_03_a_tracked_launch_can_be_closed_and_waited_on() {
        let command = Command::bare("cmd", vec!["/c".into(), "ping -n 30 127.0.0.1 >nul".into()]);
        let game = launch_tracked(&command).unwrap();
        assert!(game.pid() > 0);
        game.close().unwrap();
        let started = Instant::now();
        game.wait();
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn bb_game_02_a_steam_wait_takes_only_this_installs_game() {
        let system = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        let requested = SystemTime::now();
        let game = launch_tracked(&Command::bare("ping", vec!["-n".into(), "30".into(), "127.0.0.1".into()])).unwrap();
        let elsewhere = std::env::temp_dir();
        assert!(wait_for("ping", &elsewhere, requested, Duration::from_millis(50), || false).is_none());
        let found = wait_for("ping", &system, requested, Duration::from_secs(20), || false);
        assert!(wait_for("ping", &system, requested, Duration::from_secs(20), || true).is_none(), "cancelled");
        game.close().unwrap();
        assert!(found.is_some());
    }
}
