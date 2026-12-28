//! The component updates' phases as a reducer (BB-COMP-10/11): Idle, Checking, Downloading, Ready, Waiting,
//! Installing, Installed, Failed. The C# watcher loop becomes `ProbeBlocker { after }` effects whose answers come back
//! as events, with the poll intervals as data. Also every text the title-bar chip, its flyout and the Components rows
//! show (BB-COMP-11/13).

use std::path::PathBuf;
use std::time::Duration;

use super::spec::ComponentSpec;
use crate::text::{capitalize, join_and};

/// How often the watcher looks again: every `poll` while something blocks or an install waits, `poll × 3` while an
/// update is ready and nothing blocks it; a check waits `busy` between looks at a running build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PollIntervals {
    pub poll: Duration,
    pub busy: Duration,
}

impl Default for PollIntervals {
    fn default() -> Self {
        Self { poll: Duration::from_secs(2), busy: Duration::from_secs(5) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ItemState {
    #[default]
    Available,
    Downloading,
    Ready,
    Installing,
    Installed,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ComponentPhase {
    #[default]
    Idle,
    Checking,
    Downloading,
    Ready,
    Waiting,
    Installing,
    Installed,
    Failed,
}

/// One component with a newer release.
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateItem {
    pub spec: &'static ComponentSpec,
    pub current: Option<String>,
    pub latest: String,
    pub notes: Option<String>,
    pub page_url: Option<String>,
    pub bundle_url: String,
    pub bundle_size: u64,
    pub digest: String,
    pub bundle_path: Option<PathBuf>,
    pub state: ItemState,
    /// 0..=1 while downloading.
    pub progress: f64,
    pub error: String,
}

impl UpdateItem {
    pub fn id(&self) -> &'static str {
        self.spec.id
    }

    pub fn name(&self) -> &'static str {
        self.spec.display_name
    }

    /// "Dragon 1.0.1".
    pub fn title(&self) -> String {
        format!("{} {}", self.name(), self.latest)
    }

    pub fn has_notes(&self) -> bool {
        self.notes.as_deref().is_some_and(|n| !n.trim().is_empty())
    }

    pub fn is_working(&self) -> bool {
        matches!(self.state, ItemState::Downloading | ItemState::Installing)
    }

    pub fn is_installed(&self) -> bool {
        self.state == ItemState::Installed
    }

    /// The row's Install button: downloaded, and nothing is working on it.
    pub fn can_install_now(&self) -> bool {
        self.bundle_path.is_some() && matches!(self.state, ItemState::Ready | ItemState::Failed)
    }

    /// The release notes link opens only https pages.
    pub fn notes_link(&self) -> Option<&str> {
        self.page_url.as_deref().filter(|u| u.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://")))
    }

    /// The badge on the component's row in Tools > Components.
    pub fn state_text(&self) -> String {
        match self.state {
            #[allow(clippy::cast_possible_truncation)]
            ItemState::Downloading => format!("Downloading… {}%", (self.progress * 100.0) as i32),
            ItemState::Installing => "Installing…".into(),
            ItemState::Installed => format!("Updated to {}", self.latest),
            ItemState::Failed => self.error.clone(),
            ItemState::Available | ItemState::Ready => match self.current.as_deref().filter(|c| !c.is_empty()) {
                Some(current) => format!("{} available · you have {current}", self.latest),
                None => format!("{} available", self.latest),
            },
        }
    }
}

/// What a blocker probe was for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbePurpose {
    /// Install was pressed (for one component, or all).
    Install { only: Option<String> },
    /// The watcher's next look. A look started before what is watched changed says nothing about it now.
    Watch { round: u32 },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ComponentEvent {
    /// The automatic check (`enabled` is Help > Updates' setting) or a check the user asked for.
    Check {
        user_asked: bool,
        enabled: bool,
    },
    /// Whether a build or upload runs (`BusyReason`), while a check waits to start.
    BusyProbed(Option<String>),
    /// The checks finished: the updates found and the one-line summary.
    Checked {
        updates: Vec<UpdateItem>,
        summary: String,
    },
    DownloadProgress {
        id: String,
        progress: f64,
    },
    /// A download finished: the bundle, or why not (a phrase: "the download stopped; check your connection").
    Downloaded {
        id: String,
        result: Result<PathBuf, String>,
    },
    /// Install (all, or one component from its row).
    Install {
        id: Option<String>,
    },
    /// What blocks installing now, as a sentence, or None.
    BlockerProbed {
        purpose: ProbePurpose,
        blocker: Option<String>,
    },
    /// One component's install finished: None, or why it failed in a sentence.
    Installed {
        id: String,
        error: Option<String>,
    },
    /// Later, Don't wait or Close.
    Later,
    /// The flyout closed.
    Dismiss,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ComponentEffect {
    /// After `after`, ask whether a build or upload runs; answer [`ComponentEvent::BusyProbed`].
    ProbeBusy {
        after: Duration,
    },
    /// Clean leftovers and check every installed component; answer [`ComponentEvent::Checked`].
    RunChecks {
        user_asked: bool,
    },
    /// Download and verify; answer `DownloadProgress` then [`ComponentEvent::Downloaded`].
    Download(UpdateItem),
    /// After `after`, ask what blocks installing these; answer [`ComponentEvent::BlockerProbed`].
    ProbeBlocker {
        ids: Vec<String>,
        after: Duration,
        purpose: ProbePurpose,
    },
    /// Install one; answer [`ComponentEvent::Installed`].
    Install(UpdateItem),
    Log(String),
    /// Files were replaced: look for Dragon again and rewrite `blackbird.json` (BB-COMP-14).
    NotifyInstalled,
}

/// The component updates' whole state. One per app.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ComponentUpdates {
    pub intervals: PollIntervals,
    phase: ComponentPhase,
    items: Vec<UpdateItem>,
    status_text: String,
    snoozed: bool,
    /// Counts what the watcher has been asked to look at, so an answer to an earlier question is dropped.
    watch_round: u32,
    blocker: String,
    fail_title: String,
    fail_reason: String,
    pending_id: Option<String>,
    check_user_asked: bool,
    /// What the current download or install round still has to do, and what it set out to do.
    queue: Vec<String>,
    round: Vec<String>,
}

impl ComponentUpdates {
    pub fn new(intervals: PollIntervals) -> Self {
        Self { intervals, ..Self::default() }
    }

    pub fn phase(&self) -> ComponentPhase {
        self.phase
    }

    pub fn items(&self) -> &[UpdateItem] {
        &self.items
    }

    pub fn find(&self, id: &str) -> Option<&UpdateItem> {
        self.items.iter().find(|i| i.id() == id)
    }

    fn item_mut(&mut self, id: &str) -> Option<&mut UpdateItem> {
        self.items.iter_mut().find(|i| i.id() == id)
    }

    /// One line on how the last check went, for the Components view.
    pub fn status_text(&self) -> &str {
        &self.status_text
    }

    pub fn reduce(&self, event: ComponentEvent) -> (Self, Vec<ComponentEffect>) {
        let mut next = self.clone();
        let mut fx = Vec::new();
        next.apply(event, &mut fx);
        (next, fx)
    }

    fn apply(&mut self, event: ComponentEvent, fx: &mut Vec<ComponentEffect>) {
        use ComponentPhase as P;
        match event {
            ComponentEvent::Check { user_asked, enabled } => self.check(user_asked, enabled, fx),
            ComponentEvent::BusyProbed(busy) if self.phase == P::Checking => match busy {
                Some(busy) => {
                    if self.check_user_asked {
                        self.status_text = format!("Waiting to check: {busy}");
                    }
                    fx.push(ComponentEffect::ProbeBusy { after: self.intervals.busy });
                }
                None => fx.push(ComponentEffect::RunChecks { user_asked: self.check_user_asked }),
            },
            ComponentEvent::Checked { updates, summary } if self.phase == P::Checking => {
                self.status_text = summary;
                if updates.is_empty() {
                    self.items.clear();
                    self.phase = P::Idle;
                } else {
                    self.items = updates;
                    self.snoozed = false;
                    self.download_all(fx);
                }
            }
            ComponentEvent::DownloadProgress { id, progress } => {
                if let Some(item) = self.item_mut(&id).filter(|i| i.state == ItemState::Downloading) {
                    item.progress = progress;
                }
            }
            ComponentEvent::Downloaded { id, result }
                if self.phase == P::Downloading && self.queue.first() == Some(&id) =>
            {
                self.queue.remove(0);
                if let Some(item) = self.item_mut(&id) {
                    match result {
                        Ok(path) => {
                            item.bundle_path = Some(path);
                            item.state = ItemState::Ready;
                        }
                        Err(why) => {
                            let title = item.title();
                            item.state = ItemState::Failed;
                            item.error = format!("Couldn't download {title}. {}.", capitalize(&why));
                            fx.push(ComponentEffect::Log(format!("Download of {title} failed: {why}")));
                            self.fail_title = format!("Couldn't download {title}");
                            self.fail_reason = format!("{}.", capitalize(&why));
                        }
                    }
                }
                self.next_download(fx);
            }
            ComponentEvent::Install { id } => self.install(id, fx),
            ComponentEvent::BlockerProbed { purpose: ProbePurpose::Install { only }, blocker } => {
                self.install_probed(only, blocker, fx);
            }
            ComponentEvent::BlockerProbed { purpose: ProbePurpose::Watch { round }, blocker } => {
                if round == self.watch_round {
                    self.watch_tick(blocker, fx);
                }
            }
            ComponentEvent::Installed { id, error }
                if self.phase == P::Installing && self.queue.first() == Some(&id) =>
            {
                self.queue.remove(0);
                if let Some(item) = self.item_mut(&id) {
                    match error {
                        None => item.state = ItemState::Installed,
                        Some(error) => {
                            item.state = ItemState::Failed;
                            item.error.clone_from(&error);
                            self.fail_title = format!("Couldn't update {}", item.name());
                            self.fail_reason = error;
                        }
                    }
                }
                self.next_install(fx);
            }
            ComponentEvent::Later => self.later(),
            ComponentEvent::Dismiss => {
                if self.phase == P::Installed {
                    self.later();
                }
            }
            // A result for a phase that has moved on.
            ComponentEvent::BusyProbed(_)
            | ComponentEvent::Checked { .. }
            | ComponentEvent::Downloaded { .. }
            | ComponentEvent::Installed { .. } => {}
        }
    }

    fn check(&mut self, user_asked: bool, enabled: bool, fx: &mut Vec<ComponentEffect>) {
        use ComponentPhase as P;
        if !user_asked && !enabled {
            return;
        }
        if self.phase == P::Installed {
            self.items.retain(|i| !i.is_installed());
            self.phase = if self.items.is_empty() { P::Idle } else { P::Ready };
        }
        if matches!(self.phase, P::Checking | P::Downloading | P::Installing | P::Waiting | P::Ready) {
            if user_asked {
                self.snoozed = false;
            }
            return;
        }
        self.phase = P::Checking;
        self.check_user_asked = user_asked;
        self.status_text = if user_asked { "Checking for component updates…".into() } else { String::new() };
        // Never while a build or link runs: the CLI would compete with it for the disk.
        fx.push(ComponentEffect::ProbeBusy { after: Duration::ZERO });
    }

    fn download_all(&mut self, fx: &mut Vec<ComponentEffect>) {
        self.phase = ComponentPhase::Downloading;
        self.queue = self.items.iter().filter(|i| i.bundle_path.is_none()).map(|i| i.id().to_string()).collect();
        self.next_download(fx);
    }

    fn next_download(&mut self, fx: &mut Vec<ComponentEffect>) {
        if let Some(id) = self.queue.first().cloned() {
            if let Some(item) = self.item_mut(&id) {
                item.error.clear();
                item.state = ItemState::Downloading;
                let item = item.clone();
                fx.push(ComponentEffect::Download(item));
            }
            return;
        }
        if self.items.iter().any(|i| i.state == ItemState::Failed) {
            self.phase = ComponentPhase::Failed;
        } else {
            self.phase = ComponentPhase::Ready;
            self.start_watch(fx);
        }
    }

    /// What's in the way of the install just asked for: it waits for that, or starts.
    fn install_probed(&mut self, only: Option<String>, blocker: Option<String>, fx: &mut Vec<ComponentEffect>) {
        if !matches!(self.phase, ComponentPhase::Ready | ComponentPhase::Failed) {
            return;
        }
        let Some(blocker) = blocker else {
            let targets = self.install_targets(only.as_deref());
            self.apply_installs(targets, fx);
            return;
        };
        self.blocker.clone_from(&blocker);
        self.status_text = blocker;
        self.pending_id = only;
        self.phase = ComponentPhase::Waiting;
        self.start_watch(fx);
    }

    fn install_targets(&self, only: Option<&str>) -> Vec<String> {
        self.items
            .iter()
            .filter(|i| i.bundle_path.is_some() && !i.is_installed() && only.is_none_or(|id| i.id() == id))
            .map(|i| i.id().to_string())
            .collect()
    }

    fn install(&mut self, id: Option<String>, fx: &mut Vec<ComponentEffect>) {
        if !matches!(self.phase, ComponentPhase::Ready | ComponentPhase::Failed) {
            return;
        }
        // A download that failed is tried again first; the install is the click after it.
        if self.items.iter().any(|i| i.bundle_path.is_none()) {
            self.download_all(fx);
            return;
        }
        let ids = self.install_targets(id.as_deref());
        if ids.is_empty() {
            return;
        }
        for item in self.items.iter_mut().filter(|i| i.state == ItemState::Failed && i.bundle_path.is_some()) {
            item.state = ItemState::Ready;
        }
        fx.push(ComponentEffect::ProbeBlocker {
            ids,
            after: Duration::ZERO,
            purpose: ProbePurpose::Install { only: id },
        });
    }

    /// Looks at what has to be free now, whatever the watcher was looking at before.
    fn start_watch(&mut self, fx: &mut Vec<ComponentEffect>) {
        self.watch_round = self.watch_round.wrapping_add(1);
        self.look(Duration::ZERO, fx);
    }

    /// While an install waits, only what it will replace counts; otherwise every update that is ready.
    fn look(&self, after: Duration, fx: &mut Vec<ComponentEffect>) {
        let only = if self.phase == ComponentPhase::Waiting { self.pending_id.as_deref() } else { None };
        let purpose = ProbePurpose::Watch { round: self.watch_round };
        fx.push(ComponentEffect::ProbeBlocker { ids: self.install_targets(only), after, purpose });
    }

    /// One turn of the C# `WatchAsync` loop.
    fn watch_tick(&mut self, blocker: Option<String>, fx: &mut Vec<ComponentEffect>) {
        use ComponentPhase as P;
        if !matches!(self.phase, P::Ready | P::Waiting) {
            return;
        }
        self.blocker = blocker.clone().unwrap_or_default();
        if self.phase == P::Waiting && blocker.is_none() {
            let targets = self.install_targets(self.pending_id.clone().as_deref());
            self.apply_installs(targets, fx);
            return;
        }
        let after =
            if blocker.is_none() && self.phase == P::Ready { self.intervals.poll * 3 } else { self.intervals.poll };
        self.look(after, fx);
    }

    fn apply_installs(&mut self, targets: Vec<String>, fx: &mut Vec<ComponentEffect>) {
        self.blocker.clear();
        self.pending_id = None;
        self.phase = ComponentPhase::Installing;
        self.round.clone_from(&targets);
        self.queue = targets;
        self.next_install(fx);
    }

    fn next_install(&mut self, fx: &mut Vec<ComponentEffect>) {
        use ComponentPhase as P;
        if let Some(id) = self.queue.first().cloned() {
            if let Some(item) = self.item_mut(&id) {
                item.state = ItemState::Installing;
                let item = item.clone();
                fx.push(ComponentEffect::Install(item));
            }
            return;
        }
        let round: Vec<&UpdateItem> = self.items.iter().filter(|i| self.round.contains(&i.id().to_string())).collect();
        let done: Vec<String> = round.iter().filter(|i| i.is_installed()).map(|i| i.title()).collect();
        let failures = round.iter().filter(|i| i.state == ItemState::Failed).count();
        if !done.is_empty() {
            self.status_text = format!("{} {} installed.", join_and(&done), if done.len() == 1 { "is" } else { "are" });
            fx.push(ComponentEffect::NotifyInstalled);
        }
        if failures > 0 {
            self.phase = P::Failed;
        } else if self.items.iter().any(|i| !i.is_installed()) {
            // One was installed from Tools > Components; the other still waits for the user.
            self.items.retain(|i| !i.is_installed());
            self.phase = P::Ready;
            self.start_watch(fx);
        } else {
            self.phase = P::Installed;
        }
    }

    /// Later: the chip goes away until the next check (a waiting install stops waiting). After an install it is
    /// Close, which clears what was installed.
    fn later(&mut self) {
        if self.phase == ComponentPhase::Installed {
            self.items.retain(|i| !i.is_installed());
            self.snoozed = false;
            self.phase = if self.items.is_empty() { ComponentPhase::Idle } else { ComponentPhase::Ready };
            return;
        }
        self.snoozed = true;
        self.blocker.clear();
        if self.phase == ComponentPhase::Waiting {
            self.phase = ComponentPhase::Ready;
        }
    }
}

#[path = "watch_texts.rs"]
mod texts;

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
