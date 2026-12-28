//! The game a build or Run starts (BB-GAME-01..03): offline it's Blackbird's own process; through Steam it's found
//! once Steam has started it. Each launch is an attempt, so an answer that comes late (the game was closed, or
//! started again) can't change what a newer one shows.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bb_core::build::command::Command;
use bb_core::build::run::BuildEvent;
use bb_core::launch::{self, LaunchResult};
use bb_services::game::{self, Game};
use bb_services::settings::Clock as _;
use titanium::prelude::*;

use crate::build_session::{BuildSession, SessionEvent};
use crate::guard::GuardedSpawn as _;

/// The game, as the status bar shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GameState {
    #[default]
    Idle,
    /// Being started, or handed to Steam and waiting for `BlackOps3` to appear.
    Starting,
    Running,
    Stopping,
}

#[derive(Default)]
pub struct GameRun {
    pub state: GameState,
    handle: Option<Arc<Game>>,
    /// The newest launch. A Steam wait for an older one gives up.
    attempt: Arc<AtomicU64>,
    task: Option<Task<()>>,
}

impl GameRun {
    pub fn is_running(&self) -> bool {
        self.state != GameState::Idle
    }
}

/// How a launch went.
enum Started {
    Game(Game),
    HandedToSteam,
    /// The exe isn't there: only the status line says so.
    Missing(String),
    Failed(String),
}

impl BuildSession {
    /// Run: starts the game with `command` (BB-GAME-01/02). `folder` is the install's game folder. `log_to` writes the
    /// launch lines to that project's log.
    pub fn launch(&mut self, folder: &str, command: Command, log_to: Option<String>, cx: &mut Context<Self>) {
        if self.game.is_running() {
            cx.emit(SessionEvent::Status(launch::ALREADY_RUNNING.to_string()));
            return;
        }
        if self.state.is_running() {
            cx.emit(SessionEvent::Status(launch::WAIT_FOR_BUILD.to_string()));
            return;
        }
        let online = command.args.first().is_some_and(|a| a == "-applaunch");
        if let Some(project) = &log_to {
            let text = launch::launch_log_lines(online, &command);
            self.append(project, &text, cx);
        }
        let requested = self.clock.now();
        let folder = PathBuf::from(folder);
        self.game.state = GameState::Starting;
        let newest = self.game.attempt.clone();
        let attempt = newest.fetch_add(1, Ordering::Relaxed) + 1;
        let start = cx.guarded_spawn(async move {
            if online {
                game::hand_to_steam(&command).map_or_else(Started::Failed, |()| Started::HandedToSteam)
            } else if !game::exists(&command.exe) {
                Started::Missing(launch::executable_missing(&command.exe))
            } else {
                game::launch_tracked(&command).map_or_else(Started::Failed, Started::Game)
            }
        });
        let task = cx.spawn(async move |this, cx| {
            let started = start.await;
            this.update(cx, |this, cx| this.report_launch(online, &started, log_to.as_deref(), cx)).ok();
            let found = match started {
                Started::Game(game) => Some(game),
                Started::Missing(_) | Started::Failed(_) => None,
                Started::HandedToSteam => {
                    let given_up = move || newest.load(Ordering::Relaxed) != attempt;
                    let found = cx
                        .guarded_spawn(async move {
                            game::wait_for_steam_game(&folder, requested, game::steam_wait(), given_up)
                        })
                        .await;
                    if found.is_none() {
                        this.update(cx, |this, cx| {
                            if this.game.state == GameState::Starting
                                && this.game.attempt.load(Ordering::Relaxed) == attempt
                            {
                                cx.emit(SessionEvent::Status(launch::STEAM_DIDNT_START.to_string()));
                            }
                        })
                        .ok();
                    }
                    found
                }
            };
            let exited = this.update(cx, |this, cx| this.track(attempt, found, cx));
            if let Ok(Some(exited)) = exited {
                exited.await;
                this.update(cx, |this, cx| this.game_ended(cx)).ok();
            }
        });
        if let Some(closed) = self.game.task.replace(task) {
            // detach: a launch closed while it was starting still has its game to close when it's there.
            closed.detach();
        }
        cx.notify();
    }

    /// The launch's status and log lines.
    fn report_launch(&mut self, online: bool, started: &Started, log_to: Option<&str>, cx: &mut Context<Self>) {
        let result = match started {
            Started::Missing(why) => {
                cx.emit(SessionEvent::Status(why.clone()));
                return;
            }
            Started::Game(_) => LaunchResult::Tracked,
            Started::HandedToSteam => LaunchResult::HandedToSteam,
            Started::Failed(message) => LaunchResult::Failed { why: message.clone(), message: message.clone() },
        };
        let (status, line) = launch::launch_result_texts(online, &result);
        if let Some(project) = log_to {
            self.append(project, &line, cx);
            self.save_log(project);
        }
        if let Some(status) = status {
            cx.emit(SessionEvent::Status(status));
        }
    }

    /// Tracks the game this launch started, or notes that there's none; the returned task ends when it exits.
    fn track(&mut self, attempt: u64, game: Option<Game>, cx: &mut Context<Self>) -> Option<Task<()>> {
        if self.game.state != GameState::Starting || self.game.attempt.load(Ordering::Relaxed) != attempt {
            // Closed while it was starting: it goes now it's here, whether or not another has started since.
            if let Some(game) = game {
                cx.guarded_spawn(async move { game.close().ok() }).detach();
            }
            return None;
        }
        let Some(game) = game.map(Arc::new) else {
            self.game.state = GameState::Idle;
            cx.notify();
            return None;
        };
        self.game.state = GameState::Running;
        self.game.handle = Some(game.clone());
        self.dispatch(BuildEvent::GameRunning(true), cx);
        Some(cx.guarded_spawn(async move { game.wait() }))
    }

    fn game_ended(&mut self, cx: &mut Context<Self>) {
        self.game.state = GameState::Idle;
        self.game.handle = None;
        self.dispatch(BuildEvent::GameRunning(false), cx);
    }

    /// Close game (BB-GAME-03): kills its tree; while it's still starting, closes it when it appears.
    pub fn close_game(&mut self, cx: &mut Context<Self>) {
        match (self.game.state, self.game.handle.clone()) {
            (GameState::Starting, _) => self.game.state = GameState::Idle,
            (GameState::Running, Some(game)) => {
                self.game.state = GameState::Stopping;
                let close = cx.guarded_spawn(async move { game.close() });
                cx.spawn(async move |this, cx| {
                    if close.await.is_err() {
                        this.update(cx, |this, cx| {
                            // It may have exited by itself meanwhile.
                            if this.game.state == GameState::Stopping {
                                this.game.state = GameState::Running;
                                cx.emit(SessionEvent::Status("Couldn't close the game.".to_string()));
                                cx.notify();
                            }
                        })
                        .ok();
                    }
                })
                .detach();
            }
            _ => {}
        }
        cx.notify();
    }
}
