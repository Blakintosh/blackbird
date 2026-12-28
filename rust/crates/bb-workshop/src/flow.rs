//! The publish flow as a reducer (C# `RunPublishFromDialogAsync` and the upload half of `PublishDialogViewModel`).
//!
//! `Preflight` → `Ready` → `Checking` → `Connecting` → `CreatingItem` → `Preparing` → `Uploading(stage, %)` → `Published`. Any
//! step can end in `Failed(step, error, retryable)`. Publishing again from `Failed` resumes: the created item's ID
//! was saved to the draft before the upload, so the create is skipped, and a create that timed out is picked up by
//! the Steam actor under the same `projectKey|profileId` key (BB-WS-02). The reducer does no IO; the host runs the
//! [`Effect`]s and feeds the answers back as [`Event`]s.

use crate::files::WorkshopFileError;
use crate::model::Visibility;
use crate::steam::{CreateError, CreateResult, UpdateError, UpdateResult, UploadProgress, UploadStage};

/// The step a failure happened in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
    /// Looking at the project again, now nothing else can change it.
    Check,
    /// Starting Steam.
    Connect,
    /// Creating the Workshop item.
    CreateItem,
    /// Saving the draft and clearing Blackbird's files out of `zone`.
    Prepare,
    /// The upload.
    Upload,
}

/// Where the dialog is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublishState {
    /// Publishing is locked: why, for the button's tooltip.
    Preflight {
        /// The tooltip.
        reason: &'static str,
    },
    /// Publish is enabled.
    Ready,
    /// Looking at the project again before anything is sent.
    Checking,
    /// Starting Steam.
    Connecting,
    /// Waiting for Steam to create the item.
    CreatingItem,
    /// Saving the draft with the item's ID, then clearing `zone`.
    Preparing {
        /// The item.
        file_id: u64,
    },
    /// Steam is uploading.
    Uploading {
        /// The item.
        file_id: u64,
        /// The stage.
        stage: UploadStage,
        /// 0–100 when known.
        percent: Option<u8>,
    },
    /// Done.
    Published {
        /// The item.
        file_id: u64,
        /// Steam hides it until the Workshop agreement is accepted.
        needs_legal_agreement: bool,
    },
    /// Back to editing with the draft intact and the reason inline.
    Failed {
        /// Where it stopped.
        step: Step,
        /// The line the user reads.
        error: String,
        /// The tooltip (Steam's words, the raw error).
        detail: Option<String>,
        /// Publishing again may work as things stand; false when something must be fixed first.
        retryable: bool,
        /// The user stopped it.
        stopped: bool,
    },
}

/// What happened.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The preflight rows or the build changed.
    ChecksChanged {
        /// Blocker rows.
        blockers: usize,
        /// Other work has the project's files: what to wait for.
        busy: Option<&'static str>,
        /// Pull from Workshop is replacing the form.
        pulling: bool,
    },
    /// The user moved on from how the last upload went: an edit, or another draft in the form.
    Edited,
    /// Publish (or publish again after a failure).
    Publish {
        /// The draft's item, if it has one.
        file_id: Option<u64>,
        /// `projectKey|profileId`.
        pending_key: String,
        /// The trimmed title, else the project's display name, for the main window's line.
        name: String,
    },
    /// The project was looked at again: how many blockers it has now.
    Rechecked {
        /// Blocker rows.
        blockers: usize,
    },
    /// Cancel, or closing the dialog, during the upload.
    Cancel,
    /// Steam's start-up answered.
    SteamStarted {
        /// It's running.
        ok: bool,
        /// Its status detail.
        detail: String,
    },
    /// The create answered.
    Created(Result<CreateResult, CreateError>),
    /// The draft save and `zone` clean-up finished.
    Prepared(Result<(), PrepareFailure>),
    /// Upload progress.
    Progress(UploadProgress),
    /// The upload answered.
    Uploaded(Result<UpdateResult, UpdateError>),
}

/// A failed draft save or `zone` clean-up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrepareFailure {
    /// The plain sentence.
    pub message: String,
    /// The raw error.
    pub detail: String,
    /// False when a file must be fixed first (a corrupt Workshop file).
    pub retryable: bool,
    /// Somebody else changed the draft's files: the user chooses whose to keep.
    pub changed_outside: bool,
}

impl From<&WorkshopFileError> for PrepareFailure {
    fn from(error: &WorkshopFileError) -> Self {
        Self {
            message: error.to_string(),
            detail: error.detail(),
            retryable: !matches!(error, WorkshopFileError::Corrupt { .. } | WorkshopFileError::ChangedOutside),
            changed_outside: matches!(error, WorkshopFileError::ChangedOutside),
        }
    }
}

/// What the host does next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Read the project's rows again, with nothing else running.
    Recheck,
    /// `SteamApi::initialize`.
    StartSteam,
    /// `SteamApi::create_item` with this key.
    CreateItem {
        /// `projectKey|profileId`.
        pending_key: String,
    },
    /// Put the new item's ID into the version being uploaded, so a failed upload's retry updates it instead of
    /// creating another, then save the draft and run `prepare_zone_for_upload`.
    Prepare {
        /// The item.
        file_id: u64,
    },
    /// `SteamApi::update_item` with the fields as they were confirmed.
    Upload {
        /// The item.
        file_id: u64,
    },
    /// Cancel the running Steam call (it only stops waiting).
    CancelSteam,
    /// Empty the changelog (it went up with this upload) and save the draft; a failure is only logged.
    ClearChangelog,
    /// The main window's one line when the run is over.
    Finished(String),
}

/// The publish flow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishFlow {
    state: PublishState,
    blockers: usize,
    busy: Option<&'static str>,
    pulling: bool,
    began_new: bool,
    needs_legal_agreement: bool,
    cancel_requested: bool,
    resume_id: Option<u64>,
    pending_key: String,
    name: String,
}

impl Default for PublishFlow {
    fn default() -> Self {
        Self::new()
    }
}

const NOT_RUNNING: &str = "Steam isn't running, so nothing was uploaded. Start Steam and sign in, then try again.";
const CHANGED: &str =
    "The project changed while Publish was open, so nothing was uploaded. Fix the marked issues, then try again.";
const UPLOAD_TIMED_OUT: &str = "Steam hasn't confirmed the upload after 30 minutes, and may still finish it. Building and publishing unlock when it does. If it never does, check the Workshop page and restart Blackbird.";

impl PublishFlow {
    /// A flow whose checks haven't loaded: locked until [`Event::ChecksChanged`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: PublishState::Preflight { reason: "Fix the marked issues to publish." },
            blockers: 0,
            busy: None,
            pulling: false,
            began_new: false,
            needs_legal_agreement: false,
            cancel_requested: false,
            resume_id: None,
            pending_key: String::new(),
            name: String::new(),
        }
    }

    /// The current state.
    #[must_use]
    pub fn state(&self) -> &PublishState {
        &self.state
    }

    /// Steam work is running: the form is locked and closing asks first (BB-WS-09).
    #[must_use]
    pub fn is_uploading(&self) -> bool {
        matches!(
            self.state,
            PublishState::Checking
                | PublishState::Connecting
                | PublishState::CreatingItem
                | PublishState::Preparing { .. }
                | PublishState::Uploading { .. }
        )
    }

    /// Why publishing can't start now, however the last try ended.
    #[must_use]
    pub fn lock_reason(&self) -> Option<&'static str> {
        if self.pulling {
            Some("Publishing unlocks once the pull from Workshop finishes.")
        } else if self.busy.is_some() {
            self.busy
        } else if self.blockers > 0 {
            Some("Fix the marked issues to publish.")
        } else {
            None
        }
    }

    /// Whether Publish is enabled now.
    #[must_use]
    pub fn can_publish(&self) -> bool {
        matches!(self.state, PublishState::Ready | PublishState::Failed { .. }) && self.lock_reason().is_none()
    }

    fn editing_state(&self) -> PublishState {
        match self.lock_reason() {
            Some(reason) => PublishState::Preflight { reason },
            None => PublishState::Ready,
        }
    }

    fn fail(
        &mut self,
        step: Step,
        error: impl Into<String>,
        detail: Option<String>,
        retryable: bool,
        stopped: bool,
    ) -> Vec<Effect> {
        self.state = PublishState::Failed { step, error: error.into(), detail, retryable, stopped };
        let line = if stopped {
            format!("Stopped publishing {}.", self.name)
        } else {
            format!("Couldn't publish {} to the Workshop.", self.name)
        };
        vec![Effect::Finished(line)]
    }

    fn stopped(&mut self, step: Step) -> Vec<Effect> {
        self.fail(step, UpdateError::Cancelled.to_string(), None, true, true)
    }

    /// Applies an event; returns what to do next.
    pub fn update(&mut self, event: Event) -> Vec<Effect> {
        match (event, self.state.clone()) {
            (Event::ChecksChanged { blockers, busy, pulling }, state) => {
                (self.blockers, self.busy, self.pulling) = (blockers, busy, pulling);
                if matches!(state, PublishState::Preflight { .. } | PublishState::Ready) {
                    self.state = self.editing_state();
                }
                Vec::new()
            }
            (Event::Edited, PublishState::Published { .. } | PublishState::Failed { .. }) => {
                self.state = self.editing_state();
                Vec::new()
            }
            (Event::Publish { file_id, pending_key, name }, _) => {
                if !self.can_publish() {
                    return Vec::new();
                }
                self.pending_key = pending_key;
                self.name = name;
                self.cancel_requested = false;
                self.needs_legal_agreement = false;
                self.began_new = file_id.is_none();
                self.state = PublishState::Checking;
                // The item, if known, rides along until Steam is up.
                self.resume_id = file_id;
                vec![Effect::Recheck]
            }
            (Event::Rechecked { .. }, PublishState::Checking) if self.cancel_requested => self.stopped(Step::Check),
            (Event::Rechecked { blockers }, PublishState::Checking) => {
                self.blockers = blockers;
                if blockers > 0 {
                    return self.fail(Step::Check, CHANGED, None, false, false);
                }
                self.state = PublishState::Connecting;
                vec![Effect::StartSteam]
            }
            (Event::Cancel, state) if self.is_uploading() => {
                self.cancel_requested = true;
                match state {
                    PublishState::CreatingItem | PublishState::Uploading { .. } => vec![Effect::CancelSteam],
                    _ => Vec::new(),
                }
            }
            (Event::SteamStarted { ok, detail }, PublishState::Connecting) => self.connected(ok, detail),
            (Event::Created(result), PublishState::CreatingItem) => self.created(result),
            (Event::Prepared(result), PublishState::Preparing { file_id }) => match result {
                Err(failure) => self.fail(
                    Step::Prepare,
                    format!("Nothing was uploaded. {}", failure.message),
                    Some(failure.detail),
                    failure.retryable,
                    false,
                ),
                Ok(()) if self.cancel_requested => self.stopped(Step::Prepare),
                Ok(()) => {
                    self.state = PublishState::Uploading { file_id, stage: UploadStage::Preparing, percent: None };
                    vec![Effect::Upload { file_id }]
                }
            },
            (Event::Progress(p), PublishState::Uploading { file_id, .. }) => {
                self.state = PublishState::Uploading { file_id, stage: p.stage, percent: p.percent };
                Vec::new()
            }
            (Event::Uploaded(result), PublishState::Uploading { file_id, .. }) => self.uploaded(file_id, result),
            _ => Vec::new(),
        }
    }

    fn connected(&mut self, ok: bool, detail: String) -> Vec<Effect> {
        if !ok {
            return self.fail(Step::Connect, NOT_RUNNING, (!detail.trim().is_empty()).then_some(detail), true, false);
        }
        if self.cancel_requested {
            return self.stopped(Step::Connect);
        }
        match self.resume_id {
            Some(file_id) => {
                self.state = PublishState::Preparing { file_id };
                vec![Effect::Prepare { file_id }]
            }
            None => {
                self.state = PublishState::CreatingItem;
                vec![Effect::CreateItem { pending_key: self.pending_key.clone() }]
            }
        }
    }

    fn created(&mut self, result: Result<CreateResult, CreateError>) -> Vec<Effect> {
        match result {
            Ok(created) if created.file_id != 0 => {
                self.needs_legal_agreement = created.needs_legal_agreement;
                self.resume_id = Some(created.file_id);
                self.state = PublishState::Preparing { file_id: created.file_id };
                vec![Effect::Prepare { file_id: created.file_id }]
            }
            Ok(refused) => self.fail(
                Step::CreateItem,
                format!(
                    "Steam didn't create the Workshop item, so nothing was uploaded. {}",
                    refused.result.describe()
                ),
                None,
                true,
                false,
            ),
            Err(error) => {
                let stopped = error == CreateError::Cancelled;
                self.fail(Step::CreateItem, error.to_string(), None, true, stopped)
            }
        }
    }

    fn uploaded(&mut self, file_id: u64, result: Result<UpdateResult, UpdateError>) -> Vec<Effect> {
        match result {
            Err(error) => {
                let stopped = matches!(error, UpdateError::Cancelled | UpdateError::StillFinishing);
                self.fail(Step::Upload, error.to_string(), None, true, stopped)
            }
            Ok(update) if update.succeeded() => {
                let needs_legal_agreement = self.needs_legal_agreement || update.needs_legal_agreement;
                self.state = PublishState::Published { file_id, needs_legal_agreement };
                vec![Effect::ClearChangelog, Effect::Finished(format!("Published {} to the Workshop.", self.name))]
            }
            Ok(update) if update.timed_out => self.fail(Step::Upload, UPLOAD_TIMED_OUT, None, true, false),
            Ok(UpdateResult { rejected_field: Some(field), .. }) => self.fail(
                Step::Upload,
                format!("Steam refused the {field}, so nothing was uploaded. Check it, then try again."),
                None,
                false,
                false,
            ),
            Ok(update) => self.fail(
                Step::Upload,
                format!("The upload to Workshop item {file_id} didn't finish. {}", update.result.describe()),
                Some(format!("k_EResult{}", update.result.name())),
                true,
                false,
            ),
        }
    }

    /// The footer line while Steam works: "Creating Workshop item…", "Uploading · 42%"…
    #[must_use]
    pub fn status_text(&self) -> Option<String> {
        let preparing = if self.began_new { "Creating Workshop item…" } else { "Preparing upload…" };
        match self.state {
            PublishState::Checking => Some("Checking the project…".into()),
            PublishState::Connecting | PublishState::CreatingItem | PublishState::Preparing { .. } => {
                Some(preparing.into())
            }
            PublishState::Uploading { stage, percent, .. } => Some(match (stage, percent) {
                (UploadStage::Uploading, Some(p)) => format!("Uploading · {p}%"),
                (UploadStage::Uploading, None) => "Uploading…".into(),
                (UploadStage::Finishing, _) => "Finishing upload…".into(),
                (UploadStage::Preparing, _) => "Preparing upload…".into(),
            }),
            PublishState::Published { needs_legal_agreement: true, .. } => {
                Some("Published. Steam hides it until you accept the Workshop agreement.".into())
            }
            PublishState::Published { .. } => Some("Published to Steam Workshop".into()),
            _ => None,
        }
    }

    /// The progress bar: `Some(0–100)` when determinate, `None` while it runs indeterminate.
    #[must_use]
    pub fn progress_percent(&self) -> Option<u8> {
        match self.state {
            PublishState::Uploading { stage: UploadStage::Finishing, .. } => Some(100),
            PublishState::Uploading { stage: UploadStage::Uploading, percent, .. } => percent,
            _ => None,
        }
    }
}

/// Where the Published state's primary button goes.
pub const WORKSHOP_AGREEMENT_URL: &str = "https://steamcommunity.com/sharedfiles/workshoplegalagreement";
/// Closing or cancelling during an upload asks this once (BB-WS-09).
pub const STOP_UPLOAD_TITLE: &str = "Stop the upload?";
/// The question's text.
pub const STOP_UPLOAD_MESSAGE: &str = "Blackbird stops waiting for Steam. Steam can't cancel an upload it has started, so it may still finish, or leave the Workshop item half-updated. Building and publishing stay locked until Steam is done.";
/// The question's button.
pub const STOP_UPLOAD_BUTTON: &str = "Stop upload";

/// A confirmation before publishing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirmation {
    /// Heading.
    pub heading: &'static str,
    /// Text.
    pub message: String,
    /// The confirm button.
    pub button: &'static str,
}

/// Only going public is asked about: a private, friends-only or unlisted item can be changed or removed before
/// anyone finds it, a public one can't be taken back. `remote_visibility` is what Steam last showed for the item.
#[must_use]
pub fn publish_confirmation(
    visibility: Visibility,
    is_new_item: bool,
    remote_visibility: Option<Visibility>,
    title: &str,
) -> Option<Confirmation> {
    let makes_public =
        visibility == Visibility::Public && (is_new_item || remote_visibility != Some(Visibility::Public));
    if !makes_public {
        return None;
    }
    let title =
        if title.trim().is_empty() { "this project".to_owned() } else { format!("\u{201C}{}\u{201D}", title.trim()) };
    Some(if is_new_item {
        Confirmation {
            heading: "Create a public Workshop item?",
            message: format!(
                "Blackbird creates a new item on Steam Workshop under your account and uploads {title} to it. It's public straight away: anyone on Steam can find and subscribe to it."
            ),
            button: "Create Workshop item",
        }
    } else {
        Confirmation {
            heading: "Make this item public?",
            message: format!("After this update, anyone on Steam can find and subscribe to {title}."),
            button: "Publish update",
        }
    })
}

#[cfg(test)]
#[path = "flow_tests.rs"]
mod tests;
