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
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline && !cancelled() {
        if let Some(game) = find(name, folder, requested) {
            return Some(game);
        }
        std::thread::park_timeout(Duration::from_secs(1));
    }
    None
}

/// `folder`'s `name`, started at or after `requested`, now tracked.
fn find(name: &str, folder: &Path, requested: SystemTime) -> Option<Game> {
    let folder = folder.canonicalize().ok()?;
    let runs_here = |pid: u32| {
        let exe = winx::processes::exe_path(pid).ok().and_then(|p| p.canonicalize().ok());
        exe.is_some_and(|exe| exe.parent() == Some(&folder))
    };
    let started = winx::processes::started_after(name, requested).unwrap_or_default();
    let found = started.into_iter().find(|m| runs_here(m.pid))?;
    let job = JobObject::new(OnClose::Leave).ok()?;
    job.assign_pid(found.pid).ok()?;
    Some(Game { job, pid: found.pid })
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
    fn bb_game_02_03_a_steam_wait_takes_only_this_installs_game_and_can_close_it() {
        // A name no other test or program runs under.
        let (install, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let name = format!("bb-game-{}", std::process::id());
        let exe = install.path().join(format!("{name}.exe"));
        let ping = Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32").join("ping.exe");
        std::fs::copy(ping, &exe).unwrap();

        let requested = SystemTime::now();
        let command =
            Command::bare(exe.to_string_lossy().into_owned(), vec!["-n".into(), "60".into(), "127.0.0.1".into()]);
        let game = launch_tracked(&command).unwrap();
        assert!(find(&name, elsewhere.path(), requested).is_none());
        assert!(find(&name, install.path(), SystemTime::now() + Duration::from_secs(60)).is_none(), "an earlier game");
        let wait = |cancelled| wait_for(&name, install.path(), requested, Duration::from_secs(20), move || cancelled);
        assert!(wait(true).is_none());
        let found = wait(false).unwrap();
        assert_eq!(found.pid(), game.pid());
        found.close().unwrap();
        game.wait();
        assert_eq!(game.job.active_processes().unwrap(), 0);
    }
}
