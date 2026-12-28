//! The app updater's ten states as a reducer (BB-UPD-03): `(state, event) → (state, effects)`, plus every text the
//! title-bar control, its flyout and the Help > Updates submenu show. No IO: the effects are run by
//! [`super::AppUpdateIo`] and their results come back as events.

use std::path::PathBuf;

use super::{DOWNLOAD_TITLE, Release, UpdateError};
use crate::text::{compare_versions, megabytes};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    CheckFailed,
    Downloading,
    DownloadFailed,
    Ready,
    InstallOnClose,
    Installed,
    InstallFailed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateEvent {
    /// The automatic check, or Check now (`user_asked`).
    Check {
        user_asked: bool,
    },
    Checked(Result<Release, UpdateError>),
    Progress {
        received: u64,
        total: u64,
    },
    Downloaded(Result<PathBuf, UpdateError>),
    /// The flyout's Retry: the same release again, without checking first.
    Retry,
    InstallNow,
    /// Install on close, or its undo.
    InstallOnClose(bool),
    /// The swap's outcome: None, or why it failed in one line.
    Swapped(Option<String>),
    /// The flyout closed.
    Dismiss,
    /// The app is exiting.
    Exit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateEffect {
    /// Read the feed; answers with [`UpdateEvent::Checked`].
    Fetch,
    /// Download and verify the bundle; answers with `Progress` and then [`UpdateEvent::Downloaded`].
    Download(Release),
    /// Swap the bundle in; answers with [`UpdateEvent::Swapped`].
    Swap(PathBuf),
    /// Append to `updates.log`.
    Log(String),
    /// Install now worked: close the app (it relaunches on exit).
    RequestRestart,
    /// At exit while Install now is swapping: wait for it, or keep it from starting. No event follows.
    FinishSwap,
    /// At exit: swap the bundle in, logging a failure ("Install on close failed: …"). No event follows.
    SwapOnExit(PathBuf),
    /// At exit after Install now: start the new version with `GSCODE_UPDATE_PARENT`.
    Relaunch,
}

/// The updater's whole state. One per app.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct AppUpdater {
    display_name: String,
    current_version: String,
    /// Why this copy can't install (it isn't in a BO3 bin folder), or None.
    blocked_reason: Option<String>,
    state: UpdateState,
    release: Option<Release>,
    bundle: Option<PathBuf>,
    fail_title: String,
    fail_reason: String,
    fail_brief: String,
    user_watching: bool,
    installing: bool,
    relaunch_on_exit: bool,
    received: u64,
    total: u64,
    /// What a failed automatic check falls back to: an earlier up to date is still true.
    settled: UpdateState,
}

impl AppUpdater {
    pub fn new(display_name: &str, current_version: &str, blocked_reason: Option<String>) -> Self {
        Self {
            display_name: display_name.into(),
            current_version: current_version.into(),
            blocked_reason,
            ..Self::default()
        }
    }

    pub fn state(&self) -> UpdateState {
        self.state
    }

    pub fn release(&self) -> Option<&Release> {
        self.release.as_ref()
    }

    pub fn is_installing(&self) -> bool {
        self.installing
    }

    fn fail(&mut self, state: UpdateState, title: &str, reason: &str, brief: &str) {
        self.fail_title = title.into();
        self.fail_reason = reason.into();
        self.fail_brief = brief.into();
        self.state = state;
    }

    fn start_download(&mut self, effects: &mut Vec<UpdateEffect>) {
        if let Some(release) = &self.release {
            self.received = 0;
            self.total = release.bundle_size;
            self.state = UpdateState::Downloading;
            effects.push(UpdateEffect::Download(release.clone()));
        }
    }

    /// The reducer.
    pub fn reduce(&self, event: UpdateEvent) -> (Self, Vec<UpdateEffect>) {
        use UpdateState as S;
        let mut next = self.clone();
        let mut effects = Vec::new();
        match event {
            UpdateEvent::Check { user_asked } => {
                // Something is already under way or waiting: the submenu and the control just show it.
                if matches!(self.state, S::Checking | S::Downloading | S::Ready | S::InstallOnClose | S::Installed) {
                    next.user_watching |= user_asked;
                } else {
                    next.user_watching = user_asked;
                    next.settled = if self.state == S::UpToDate { S::UpToDate } else { S::Idle };
                    next.state = S::Checking;
                    effects.push(UpdateEffect::Fetch);
                }
            }
            UpdateEvent::Checked(result) if self.state == S::Checking => match result {
                Err(error) => {
                    let who = if self.user_watching { "Check" } else { "Automatic check" };
                    effects.push(UpdateEffect::Log(format!("{who} failed: {}", error.log_text())));
                    if self.user_watching {
                        next.fail(S::CheckFailed, &error.title, &error.message, &error.brief);
                    } else {
                        next.state = self.settled;
                    }
                }
                Ok(release) if compare_versions(&release.version, &self.current_version).is_le() => {
                    next.state = S::UpToDate
                }
                Ok(release) => {
                    next.release = Some(release);
                    next.start_download(&mut effects);
                }
            },
            UpdateEvent::Progress { received, total } if self.state == S::Downloading => {
                next.received = received;
                next.total = total;
            }
            UpdateEvent::Downloaded(result) if self.state == S::Downloading => match result {
                Ok(path) => {
                    next.bundle = Some(path);
                    next.state = S::Ready;
                }
                Err(error) => {
                    effects.push(UpdateEffect::Log(format!("Download failed: {}", error.log_text())));
                    next.fail(S::DownloadFailed, &error.title, &error.message, "");
                }
            },
            UpdateEvent::Retry if self.state == S::DownloadFailed => next.start_download(&mut effects),
            UpdateEvent::InstallNow => {
                if let Some(bundle) = &self.bundle
                    && self.can_install()
                    && !self.installing
                {
                    next.installing = true;
                    // This is the one install: a promise to install on close is spent.
                    next.state = S::Ready;
                    effects.push(UpdateEffect::Swap(bundle.clone()));
                }
            }
            UpdateEvent::Swapped(error) if self.installing => {
                next.installing = false;
                match error {
                    Some(reason) => next.fail(S::InstallFailed, "Couldn't install the update", &reason, ""),
                    None => {
                        next.relaunch_on_exit = true;
                        next.state = S::Installed;
                        effects.push(UpdateEffect::RequestRestart);
                    }
                }
            }
            UpdateEvent::InstallOnClose(on) => {
                if matches!(self.state, S::Ready | S::InstallOnClose) && self.install_enabled() {
                    next.state = if on { S::InstallOnClose } else { S::Ready };
                }
            }
            UpdateEvent::Dismiss => {
                if matches!(self.state, S::DownloadFailed | S::InstallFailed) {
                    next.state = S::Idle;
                }
            }
            UpdateEvent::Exit => {
                if self.installing {
                    effects.push(UpdateEffect::FinishSwap);
                } else if self.state == S::InstallOnClose
                    && let Some(bundle) = &self.bundle
                {
                    effects.push(UpdateEffect::SwapOnExit(bundle.clone()));
                } else if self.relaunch_on_exit {
                    effects.push(UpdateEffect::Relaunch);
                }
            }
            // A result for a state that has moved on.
            UpdateEvent::Checked(_)
            | UpdateEvent::Progress { .. }
            | UpdateEvent::Downloaded(_)
            | UpdateEvent::Retry
            | UpdateEvent::Swapped(_) => {}
        }
        (next, effects)
    }

    // ── What the control shows ──────────────────────────────────────────────

    fn product(&self) -> String {
        format!("{} {}", self.display_name, self.release.as_ref().map_or("", |r| r.version.as_str()))
    }

    /// The title-bar control is shown only while there is an update for the user.
    pub fn is_shown(&self) -> bool {
        use UpdateState as S;
        matches!(
            self.state,
            S::Downloading | S::DownloadFailed | S::Ready | S::InstallOnClose | S::Installed | S::InstallFailed
        )
    }

    /// An update waits on the user: the control takes the accent.
    pub fn is_pending(&self) -> bool {
        matches!(self.state, UpdateState::Ready | UpdateState::InstallOnClose | UpdateState::Installed)
    }

    pub fn chip_text(&self) -> &'static str {
        use UpdateState as S;
        match self.state {
            S::Downloading => "Downloading…",
            S::Ready => "Update ready",
            S::InstallOnClose => "Updates on close",
            S::Installed => "Restart to update",
            S::DownloadFailed | S::InstallFailed => "Update failed",
            S::Idle | S::Checking | S::UpToDate | S::CheckFailed => "",
        }
    }

    pub fn title(&self) -> String {
        use UpdateState as S;
        match self.state {
            S::Downloading => format!("Downloading {}…", self.product()),
            S::Ready | S::InstallOnClose => format!("{} is ready", self.product()),
            S::Installed => format!("{} is installed", self.product()),
            S::DownloadFailed | S::InstallFailed => self.fail_title.clone(),
            S::Idle | S::Checking | S::UpToDate | S::CheckFailed => String::new(),
        }
    }

    pub fn detail(&self) -> String {
        use UpdateState as S;
        match self.state {
            S::Downloading if self.total > 0 => format!("{} of {} MB", megabytes(self.received), megabytes(self.total)),
            S::Downloading => format!("{} MB", megabytes(self.received)),
            S::Ready => format!("You have {}.", self.current_version),
            S::InstallOnClose => format!("It installs when you close {}.", self.display_name),
            S::Installed => format!("Restart {} to start using it.", self.display_name),
            S::DownloadFailed | S::InstallFailed => self.fail_reason.clone(),
            S::Idle | S::Checking | S::UpToDate | S::CheckFailed => String::new(),
        }
    }

    /// The first lines of the release notes, while the update waits.
    pub fn notes(&self) -> &str {
        match self.state {
            UpdateState::Ready | UpdateState::InstallOnClose => {
                self.release.as_ref().and_then(|r| r.notes_preview.as_deref()).unwrap_or("")
            }
            _ => "",
        }
    }

    /// 0..=1, when the size is known.
    pub fn progress(&self) -> Option<f64> {
        #[allow(clippy::cast_precision_loss)]
        (self.total > 0).then(|| (self.received as f64 / self.total as f64).clamp(0.0, 1.0))
    }

    pub fn is_failed(&self) -> bool {
        matches!(self.state, UpdateState::DownloadFailed | UpdateState::InstallFailed)
    }

    pub fn can_retry(&self) -> bool {
        self.state == UpdateState::DownloadFailed
    }

    /// The flyout has a row of links and buttons under its text.
    pub fn has_actions(&self) -> bool {
        self.is_pending() || self.is_failed()
    }

    pub fn has_installer_link(&self) -> bool {
        self.is_failed() && self.release.is_some()
    }

    pub fn installer_link_text(&self) -> &'static str {
        if self.release.as_ref().is_some_and(|r| r.installer_url.is_some()) {
            "Download the installer"
        } else {
            "Open the release page"
        }
    }

    /// Where the installer link goes: the installer, else the release page.
    pub fn installer_url(&self) -> Option<&str> {
        self.release.as_ref().map(|r| r.installer_url.as_deref().unwrap_or(&r.page_url))
    }

    pub fn has_release_link(&self) -> bool {
        matches!(self.state, UpdateState::Ready | UpdateState::InstallOnClose) && self.release.is_some()
    }

    pub fn blocked_reason(&self) -> Option<&str> {
        self.blocked_reason.as_deref()
    }

    pub fn can_install(&self) -> bool {
        self.blocked_reason.is_none()
    }

    pub fn is_install_blocked(&self) -> bool {
        self.blocked_reason.is_some() && matches!(self.state, UpdateState::Ready | UpdateState::InstallOnClose)
    }

    /// Install now and Install on close are enabled.
    pub fn install_enabled(&self) -> bool {
        self.can_install() && !self.installing
    }

    // ── What the Updates submenu shows ──────────────────────────────────────

    pub fn menu_status(&self) -> String {
        use UpdateState as S;
        match self.state {
            S::Checking => "Checking…".into(),
            S::UpToDate => format!("Up to date · {}", self.current_version),
            S::CheckFailed => format!("Couldn't check · {}", self.fail_brief),
            S::Downloading => format!("Downloading {}…", self.product()),
            S::DownloadFailed => format!("Couldn't download {}", self.product()),
            S::Ready => format!("{} is ready", self.product()),
            S::InstallOnClose => format!("{} installs on close", self.product()),
            S::Installed => format!("{} is installed", self.product()),
            S::InstallFailed => format!("Couldn't install {}", self.product()),
            S::Idle => format!("Version {}", self.current_version),
        }
    }

    pub fn menu_shows_arrow(&self) -> bool {
        matches!(
            self.state,
            UpdateState::Downloading | UpdateState::Ready | UpdateState::InstallOnClose | UpdateState::Installed
        )
    }

    pub fn menu_shows_warning(&self) -> bool {
        matches!(self.state, UpdateState::CheckFailed | UpdateState::DownloadFailed | UpdateState::InstallFailed)
    }

    /// The whole reason a check failed, as the status line's tooltip.
    pub fn menu_status_tip(&self) -> Option<&str> {
        (self.state == UpdateState::CheckFailed).then_some(self.fail_reason.as_str())
    }

    pub fn shows_check_now(&self) -> bool {
        !self.is_shown()
    }

    pub fn check_now_text(&self) -> &'static str {
        if self.state == UpdateState::CheckFailed { "Retry" } else { "Check now" }
    }

    pub fn check_now_enabled(&self) -> bool {
        self.state != UpdateState::Checking
    }

    /// The outcome in one line, for the status bar (the palette's Check for updates).
    pub fn result_text(&self) -> String {
        match self.state {
            UpdateState::Idle => String::new(),
            UpdateState::Checking => "Checking for updates…".into(),
            UpdateState::UpToDate => format!("You're up to date · {}", self.current_version),
            UpdateState::CheckFailed => format!("{}. {}", self.fail_title, self.fail_reason),
            _ => self.menu_status(),
        }
    }
}

/// The title of a download failure, for the IO side.
pub(crate) fn download_error(message: &str) -> UpdateError {
    UpdateError::new(DOWNLOAD_TITLE, message)
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
