//! Steam, only through its actor (BB-WS-01…03, C# `SteamWorkshopService`).
//!
//! The SDK isn't thread-safe and needs its callbacks pumped, so one owned thread does everything: [`SteamActor`]
//! takes commands over a channel, pumps callbacks while anything waits, and answers on [`Reply`] channels. What it
//! drives is a [`SteamBackend`]: [`DllBackend`] over `steam_api64.dll`, or [`FakeSteam`] in tests.

mod actor;
mod backend;
#[cfg(windows)]
mod dll;
mod fake;
#[cfg(windows)]
mod ffi;

pub use actor::{ActorConfig, SteamActor};
pub use backend::{
    CallId, Completion, ItemUpdateStatus, Payload, PreviewOp, QueryHandle, SteamBackend, UpdateHandle, preview_plan,
};
#[cfg(windows)]
pub use dll::DllBackend;
pub use fake::{FakeControl, FakeSteam};

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::model::{RemoteItem, Visibility};

/// Steam must see Blackbird as the Mod Tools, never as the game: `SteamAppId` and `SteamGameId`.
pub const MOD_TOOLS_APP_ID: u32 = 455_130;
/// The app Workshop items belong to (Black Ops III's Workshop); only ever passed as the item's consumer app.
pub const WORKSHOP_APP_ID: u32 = 311_210;

/// A Steam result code (`EResult`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EResult(pub i32);

const RESULT_NAMES: [&str; 56] = [
    "None",
    "OK",
    "Fail",
    "NoConnection",
    "4",
    "InvalidPassword",
    "LoggedInElsewhere",
    "InvalidProtocolVer",
    "InvalidParam",
    "FileNotFound",
    "Busy",
    "InvalidState",
    "InvalidName",
    "InvalidEmail",
    "DuplicateName",
    "AccessDenied",
    "Timeout",
    "Banned",
    "AccountNotFound",
    "InvalidSteamID",
    "ServiceUnavailable",
    "NotLoggedOn",
    "Pending",
    "EncryptionFailure",
    "InsufficientPrivilege",
    "LimitExceeded",
    "Revoked",
    "Expired",
    "AlreadyRedeemed",
    "DuplicateRequest",
    "AlreadyOwned",
    "IPNotFound",
    "PersistFailed",
    "LockingFailed",
    "LogonSessionReplaced",
    "ConnectFailed",
    "HandshakeFailed",
    "IOFailure",
    "RemoteDisconnect",
    "ShoppingCartNotFound",
    "Blocked",
    "Ignored",
    "NoMatch",
    "AccountDisabled",
    "ServiceReadOnly",
    "AccountNotFeatured",
    "AdministratorOK",
    "ContentVersion",
    "TryAnotherCM",
    "PasswordRequiredToKickSession",
    "AlreadyLoggedInElsewhere",
    "Suspended",
    "Cancelled",
    "DataCorruption",
    "DiskFull",
    "RemoteCallFailed",
];

impl EResult {
    /// `k_EResultOK`
    pub const OK: Self = Self(1);
    /// `k_EResultFail`
    pub const FAIL: Self = Self(2);
    /// `k_EResultInvalidParam`
    pub const INVALID_PARAM: Self = Self(8);
    /// `k_EResultFileNotFound`
    pub const FILE_NOT_FOUND: Self = Self(9);
    /// `k_EResultBusy`
    pub const BUSY: Self = Self(10);
    /// `k_EResultAccessDenied`
    pub const ACCESS_DENIED: Self = Self(15);
    /// `k_EResultTimeout`
    pub const TIMEOUT: Self = Self(16);
    /// `k_EResultServiceUnavailable`
    pub const SERVICE_UNAVAILABLE: Self = Self(20);
    /// `k_EResultNotLoggedOn`
    pub const NOT_LOGGED_ON: Self = Self(21);
    /// `k_EResultInsufficientPrivilege`
    pub const INSUFFICIENT_PRIVILEGE: Self = Self(24);
    /// `k_EResultLimitExceeded`
    pub const LIMIT_EXCEEDED: Self = Self(25);
    /// `k_EResultIOFailure`
    pub const IO_FAILURE: Self = Self(37);

    /// The name without `k_EResult` ("Fail"), or the number for codes this table doesn't name.
    #[must_use]
    pub fn name(self) -> String {
        usize::try_from(self.0)
            .ok()
            .and_then(|i| RESULT_NAMES.get(i))
            .map_or_else(|| self.0.to_string(), |n| (*n).to_owned())
    }

    /// One plain line for the result (C# `WorkshopResultText.Describe`).
    #[must_use]
    pub fn describe(self) -> String {
        match self {
            Self::ACCESS_DENIED => {
                "Steam denied access. Check you're signed in to the account that owns this Workshop item."
            }
            Self::LIMIT_EXCEEDED => "A file is over Steam's size limit, or your Steam Cloud storage is full.",
            Self::FILE_NOT_FOUND => "Steam couldn't find the Workshop item or one of its files.",
            Self::TIMEOUT => "Steam timed out. Try again.",
            Self::INSUFFICIENT_PRIVILEGE => "Your Steam account isn't allowed to publish to the Workshop right now.",
            Self::BUSY => "Steam is still busy with an earlier upload of this item. Wait a minute, then try again.",
            Self::SERVICE_UNAVAILABLE => "Steam Workshop is unavailable right now. Try again later.",
            Self::NOT_LOGGED_ON => "Steam isn't signed in. Sign in to Steam, then try again.",
            Self::IO_FAILURE => "Steam lost the connection. Check your connection, then try again.",
            other => return format!("Steam returned an error ({}).", other.name()),
        }
        .to_owned()
    }
}

/// Whether Steam started, and why not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SteamStatus {
    /// `SteamAPI_Init` succeeded.
    pub initialized: bool,
    /// Why Steam isn't available, in Steam's terms (for a tooltip); empty before the first attempt.
    pub detail: String,
}

/// Stops waiting. Steam has no API to abort a submitted call, so a create or upload may still finish on Steam's side.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    /// A token nobody has cancelled.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Cancels every holder.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Whether [`Self::cancel`] was called.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// The Steam thread has gone (it panicked, or the app is shutting down).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("Steam stopped responding. Restart Blackbird, then try again.")]
pub struct SteamGone;

/// An answer from the Steam thread: await it, or block on it off the UI thread.
#[derive(Debug)]
#[must_use = "a reply does nothing unless received"]
pub struct Reply<T>(pub(crate) async_channel::Receiver<T>);

impl<T> Reply<T> {
    /// Waits for the answer.
    pub async fn recv(self) -> Result<T, SteamGone> {
        self.0.recv().await.map_err(|_| SteamGone)
    }

    /// Blocks for the answer. Never on the UI thread.
    pub fn recv_blocking(self) -> Result<T, SteamGone> {
        self.0.recv_blocking().map_err(|_| SteamGone)
    }

    /// The answer if it's already in.
    pub fn try_recv(&self) -> Option<T> {
        self.0.try_recv().ok()
    }
}

/// What `CreateItem` gave back. `file_id` is 0 when Steam refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreateResult {
    /// The new item, or 0.
    pub file_id: u64,
    /// The user hasn't accepted the Workshop legal agreement, so the item stays hidden until they do.
    pub needs_legal_agreement: bool,
    /// Steam's result.
    pub result: EResult,
}

/// Why a create stopped waiting. Steam may still create the item: the next create with the same key returns it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CreateError {
    /// The caller cancelled.
    #[error(
        "Stopped while Steam was creating the Workshop item. It may still have been created; publishing this version again uses it instead of creating another."
    )]
    Cancelled,
    /// Steam didn't answer within the create timeout (2 minutes).
    #[error(
        "Steam didn't confirm the new Workshop item in time. It may still have been created; publishing this version again uses it instead of creating another."
    )]
    TimedOut,
}

/// Everything an upload sets. Every field is always set, so clearing one on the form clears it on Steam.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateRequest {
    /// The item.
    pub file_id: u64,
    /// Title.
    pub title: String,
    /// Description.
    pub description: String,
    /// Thumbnail path; empty leaves Steam's as it is.
    pub thumbnail: String,
    /// The `zone` folder Steam uploads.
    pub content_folder: std::path::PathBuf,
    /// Tags; an empty list clears them.
    pub tags: Vec<String>,
    /// Visibility.
    pub visibility: Visibility,
    /// The change note.
    pub change_note: String,
    /// The gallery images, in order. They replace the item's image previews only; videos stay.
    pub preview_images: Vec<String>,
    /// The item's image preview indices if already known (from the sync check); otherwise Steam is asked.
    pub existing_image_indices: Option<Vec<u32>>,
}

/// How an upload ended, when Steam answered (or didn't, in time).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpdateResult {
    /// Steam's result.
    pub result: EResult,
    /// Steam hides the item until the user accepts the Workshop agreement.
    pub needs_legal_agreement: bool,
    /// What Steam refused before anything was sent ("title", "thumbnail"…).
    pub rejected_field: Option<&'static str>,
    /// Steam never answered within 30 minutes. The upload may still finish.
    pub timed_out: bool,
}

impl UpdateResult {
    pub(crate) fn of(result: EResult) -> Self {
        Self { result, needs_legal_agreement: false, rejected_field: None, timed_out: false }
    }

    /// Steam took it all and confirmed the upload.
    #[must_use]
    pub fn succeeded(&self) -> bool {
        self.result == EResult::OK && self.rejected_field.is_none() && !self.timed_out
    }
}

/// Why an upload stopped before Steam answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum UpdateError {
    /// The caller cancelled before Steam had the upload.
    #[error("Stopped before anything was uploaded.")]
    Cancelled,
    /// The caller cancelled after Steam had the upload: it can't be called back, and Steam still reads the files.
    #[error(
        "Blackbird stopped waiting, but Steam can't cancel an upload it has started and is still finishing it. Building and publishing unlock when it's done."
    )]
    StillFinishing,
    /// The Steam thread went away.
    #[error(transparent)]
    Gone(#[from] SteamGone),
    /// Steam didn't say which gallery previews the item has; uploading anyway could duplicate or overwrite them.
    #[error("Steam didn't say which gallery images the Workshop item already has, so nothing was uploaded. Try again.")]
    PreviewQuery,
}

/// Where an upload is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UploadStage {
    /// Steam is reading the files.
    Preparing,
    /// Bytes are moving.
    Uploading,
    /// Steam is committing the change.
    Finishing,
}

/// Upload progress, reported when the stage or whole percent changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UploadProgress {
    /// The stage.
    pub stage: UploadStage,
    /// 0–100 while uploading and Steam knows the total; otherwise `None`.
    pub percent: Option<u8>,
}

/// Where progress goes. It stays open until Steam is finished with the item's files, which can be long after a cancelled
/// or timed-out upload was answered: once it closes, they may change again.
pub type ProgressSink = async_channel::Sender<UploadProgress>;

/// The Workshop's Steam surface. [`SteamActor`] implements it over any [`SteamBackend`].
pub trait SteamApi: Send + Sync {
    /// Whether Steam started, and why not.
    fn status(&self) -> SteamStatus;

    /// Starts Steam if it isn't running: true when it is. Callers share one attempt; after a failure a later call
    /// retries.
    fn initialize(&self) -> Reply<bool>;

    /// Creates a Workshop item for `pending_key` (`projectKey|profileId`). Cancelling or timing out stops waiting
    /// but keeps listening: the next call with the same key returns that item instead of creating a second one.
    /// Other keys never see it.
    fn create_item(&self, pending_key: &str, cancel: Cancel) -> Reply<Result<CreateResult, CreateError>>;

    /// Sets every field, replaces the item's image previews (keeping videos), submits, and waits up to 30 minutes,
    /// reporting progress by stage. While Steam still has an earlier upload of the item the answer is `BUSY`.
    fn update_item(
        &self,
        request: UpdateRequest,
        progress: Option<ProgressSink>,
        cancel: Cancel,
    ) -> Reply<Result<UpdateResult, UpdateError>>;

    /// The item as Steam has it, for the sync check and Pull from Workshop. `None` when Steam didn't answer.
    fn current_item(&self, file_id: u64, cancel: Cancel) -> Reply<Option<RemoteItem>>;

    /// The item's page.
    fn page_url(&self, file_id: u64) -> String {
        crate::files::page_url(file_id)
    }

    /// Exit: shuts Steam down and waits for it (BB-BOOT-09). Nothing for an API with nothing running.
    fn shutdown(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_ws_03_result_text() {
        assert_eq!(
            EResult::BUSY.describe(),
            "Steam is still busy with an earlier upload of this item. Wait a minute, then try again."
        );
        assert_eq!(EResult::FAIL.describe(), "Steam returned an error (Fail).");
        assert_eq!(EResult(999).describe(), "Steam returned an error (999).");
    }
}
