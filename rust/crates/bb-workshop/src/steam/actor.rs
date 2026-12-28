//! The Steam thread: one owned thread per process, a command channel in, reply channels out.

use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use async_channel::Sender;

use super::backend::{
    CallId, Completion, ItemUpdateStatus, Payload, PreviewOp, QueryHandle, SteamBackend, UpdateHandle,
};
use super::{
    Cancel, CreateError, CreateResult, EResult, ProgressSink, Reply, SteamApi, SteamStatus, UpdateError, UpdateRequest,
    UpdateResult, UploadProgress, UploadStage, WORKSHOP_APP_ID, preview_plan,
};
use crate::model::RemoteItem;

/// How long the actor waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActorConfig {
    /// How often callbacks are pumped while anything waits.
    pub tick: Duration,
    /// Creating an item (2 minutes).
    pub create_timeout: Duration,
    /// A details query (2 minutes).
    pub query_timeout: Duration,
    /// How long an upload is waited for (30 minutes). Steam keeps the item's files until it answers.
    pub update_timeout: Duration,
}

impl Default for ActorConfig {
    fn default() -> Self {
        Self {
            tick: Duration::from_millis(50),
            create_timeout: Duration::from_secs(2 * 60),
            query_timeout: Duration::from_secs(2 * 60),
            update_timeout: Duration::from_secs(30 * 60),
        }
    }
}

enum Command {
    Init(Sender<bool>),
    Create {
        key: String,
        cancel: Cancel,
        reply: CreateReply,
    },
    Update {
        request: UpdateRequest,
        progress: Option<ProgressSink>,
        cancel: Cancel,
        reply: Sender<Result<UpdateResult, UpdateError>>,
    },
    Current {
        file_id: u64,
        cancel: Cancel,
        reply: Sender<Option<RemoteItem>>,
    },
    Shutdown,
}

/// The handle to the Steam thread. Cheap to share behind an `Arc<dyn SteamApi>`; dropping the last handle shuts
/// Steam down.
pub struct SteamActor {
    commands: Mutex<mpsc::Sender<Command>>,
    status: Arc<Mutex<SteamStatus>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl std::fmt::Debug for SteamActor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SteamActor").field("status", &self.status()).finish_non_exhaustive()
    }
}

impl SteamActor {
    /// Starts the Steam thread. `backend` is built on that thread, so it may hold thread-bound state. Steam itself
    /// starts on the first [`SteamApi::initialize`].
    pub fn spawn<B, F>(backend: F, config: ActorConfig) -> std::io::Result<Self>
    where
        B: SteamBackend + 'static,
        F: FnOnce() -> B + Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(SteamStatus::default()));
        let shared = Arc::clone(&status);
        let thread = std::thread::Builder::new()
            .name("steam".into())
            .spawn(move || Worker::new(backend(), config, shared).run(&rx))?;
        Ok(Self { commands: Mutex::new(tx), status, thread: Mutex::new(Some(thread)) })
    }

    fn send(&self, command: Command) {
        // A send only fails once the thread is gone; the reply channel then closes and the caller gets SteamGone.
        let _ = self.commands.lock().unwrap_or_else(PoisonError::into_inner).send(command);
    }

    /// Shuts Steam down and waits for the thread to finish.
    pub fn shutdown(&self) {
        self.send(Command::Shutdown);
        if let Some(thread) = self.thread.lock().unwrap_or_else(PoisonError::into_inner).take() {
            let _ = thread.join();
        }
    }
}

impl Drop for SteamActor {
    fn drop(&mut self) {
        self.send(Command::Shutdown);
    }
}

impl SteamApi for SteamActor {
    fn shutdown(&self) {
        SteamActor::shutdown(self);
    }

    fn status(&self) -> SteamStatus {
        self.status.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn initialize(&self) -> Reply<bool> {
        let (tx, rx) = async_channel::bounded(1);
        self.send(Command::Init(tx));
        Reply(rx)
    }

    fn create_item(&self, pending_key: &str, cancel: Cancel) -> Reply<Result<CreateResult, CreateError>> {
        let (reply, rx) = async_channel::bounded(1);
        self.send(Command::Create { key: pending_key.to_owned(), cancel, reply });
        Reply(rx)
    }

    fn update_item(
        &self,
        request: UpdateRequest,
        progress: Option<ProgressSink>,
        cancel: Cancel,
    ) -> Reply<Result<UpdateResult, UpdateError>> {
        let (reply, rx) = async_channel::bounded(1);
        self.send(Command::Update { request, progress, cancel, reply });
        Reply(rx)
    }

    fn current_item(&self, file_id: u64, cancel: Cancel) -> Reply<Option<RemoteItem>> {
        let (reply, rx) = async_channel::bounded(1);
        self.send(Command::Current { file_id, cancel, reply });
        Reply(rx)
    }
}

/// A create nobody may be waiting on any more: Steam may still answer, and the next create with the same key gets
/// the answer instead of a second item.
type CreateReply = Sender<Result<CreateResult, CreateError>>;

struct PendingCreate {
    call: CallId,
    result: Option<CreateResult>,
    /// Who waits: their reply, their cancel token, and when they stop waiting.
    waiters: Vec<(CreateReply, Cancel, Instant)>,
}

enum UpdatePhase {
    Querying { query: QueryHandle, call: CallId, deadline: Instant },
    Uploading { handle: UpdateHandle, call: CallId, deadline: Instant, last: Option<UploadProgress> },
}

type UpdateReply = Sender<Result<UpdateResult, UpdateError>>;

struct UpdateOp {
    request: UpdateRequest,
    progress: Option<ProgressSink>,
    cancel: Cancel,
    /// `None` once the caller stopped waiting for an upload Steam already has. Steam can't be told to stop, so the
    /// upload stays here, its progress channel open, until Steam answers.
    reply: Option<UpdateReply>,
    phase: UpdatePhase,
}

struct QueryOp {
    file_id: u64,
    query: QueryHandle,
    call: CallId,
    deadline: Instant,
    cancel: Cancel,
    reply: Sender<Option<RemoteItem>>,
}

struct Worker<B> {
    backend: B,
    config: ActorConfig,
    status: Arc<Mutex<SteamStatus>>,
    initialized: bool,
    creates: HashMap<String, PendingCreate>,
    updates: Vec<UpdateOp>,
    queries: Vec<QueryOp>,
}

impl<B: SteamBackend> Worker<B> {
    fn new(backend: B, config: ActorConfig, status: Arc<Mutex<SteamStatus>>) -> Self {
        Self {
            backend,
            config,
            status,
            initialized: false,
            creates: HashMap::new(),
            updates: Vec::new(),
            queries: Vec::new(),
        }
    }

    fn busy(&self) -> bool {
        // A create that finished after everyone gave up only waits for its retry.
        self.creates.values().any(|c| c.result.is_none()) || !self.updates.is_empty() || !self.queries.is_empty()
    }

    fn run(mut self, commands: &mpsc::Receiver<Command>) {
        loop {
            // Idle: block until a command. Busy: wake every tick to pump callbacks. Either way a wait, not a sleep.
            let next = if self.busy() {
                commands.recv_timeout(self.config.tick)
            } else {
                commands.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            match next {
                Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(command) => self.handle(command),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if self.initialized && self.busy() {
                for completion in self.backend.run_callbacks() {
                    self.complete(completion);
                }
                let now = self.backend.now();
                self.tick(now);
            }
        }
        if self.initialized {
            self.backend.shutdown();
        }
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Init(reply) => {
                let ok = self.initialize();
                let _ = reply.try_send(ok);
            }
            Command::Create { key, cancel, reply } => self.create(key, cancel, reply),
            Command::Update { request, progress, cancel, reply } => self.update(request, progress, cancel, reply),
            Command::Current { file_id, cancel, reply } => {
                if !self.initialized || file_id == 0 {
                    let _ = reply.try_send(None);
                    return;
                }
                let deadline = self.backend.now() + self.config.query_timeout;
                let (query, call) = self.backend.send_details_query(file_id, true);
                self.queries.push(QueryOp { file_id, query, call, deadline, cancel, reply });
            }
            Command::Shutdown => {}
        }
    }

    fn initialize(&mut self) -> bool {
        if self.initialized {
            return true;
        }
        let (ok, detail) = match self.backend.init() {
            Ok(detail) => (true, detail),
            Err(detail) => (false, detail),
        };
        self.initialized = ok;
        *self.status.lock().unwrap_or_else(PoisonError::into_inner) = SteamStatus { initialized: ok, detail };
        ok
    }

    fn create(&mut self, key: String, cancel: Cancel, reply: CreateReply) {
        if !self.initialized {
            let _ = reply.try_send(Ok(CreateResult {
                file_id: 0,
                needs_legal_agreement: false,
                result: EResult::NOT_LOGGED_ON,
            }));
            return;
        }
        let key = key.to_lowercase();
        let deadline = self.backend.now() + self.config.create_timeout;
        if let Some(pending) = self.creates.get_mut(&key) {
            if let Some(result) = pending.result {
                self.creates.remove(&key);
                let _ = reply.try_send(Ok(result));
            } else {
                pending.waiters.push((reply, cancel, deadline));
            }
            return;
        }
        let call = self.backend.create_item(WORKSHOP_APP_ID);
        self.creates.insert(key, PendingCreate { call, result: None, waiters: vec![(reply, cancel, deadline)] });
    }

    fn update(
        &mut self,
        request: UpdateRequest,
        progress: Option<ProgressSink>,
        cancel: Cancel,
        reply: Sender<Result<UpdateResult, UpdateError>>,
    ) {
        if !self.initialized {
            let _ = reply.try_send(Ok(UpdateResult::of(EResult::NOT_LOGGED_ON)));
            return;
        }
        // An upload nobody waits for any more is still Steam's: a second one of the same item would run into it.
        if self.updates.iter().any(|u| u.request.file_id == request.file_id) {
            let _ = reply.try_send(Ok(UpdateResult::of(EResult::BUSY)));
            return;
        }
        let known = match (&request.existing_image_indices, request.file_id) {
            (Some(indices), _) => Some(indices.clone()),
            (None, 0) => Some(Vec::new()),
            (None, _) => None,
        };
        if let Some(indices) = known {
            self.start_upload(request, progress, cancel, reply, &indices);
            return;
        }
        let deadline = self.backend.now() + self.config.query_timeout;
        let (query, call) = self.backend.send_details_query(request.file_id, false);
        self.updates.push(UpdateOp {
            request,
            progress,
            cancel,
            reply: Some(reply),
            phase: UpdatePhase::Querying { query, call, deadline },
        });
    }

    /// Sets every field in the C# order; the first refused names the field and nothing is sent.
    fn start_upload(
        &mut self,
        request: UpdateRequest,
        progress: Option<ProgressSink>,
        cancel: Cancel,
        reply: Sender<Result<UpdateResult, UpdateError>>,
        image_indices: &[u32],
    ) {
        if cancel.is_cancelled() {
            let _ = reply.try_send(Err(UpdateError::Cancelled));
            return;
        }
        let b = &mut self.backend;
        let r = &request;
        let handle = b.start_item_update(WORKSHOP_APP_ID, r.file_id);
        let content = r.content_folder.to_string_lossy();
        let rejected = if !b.set_title(handle, &r.title) {
            Some("title")
        } else if !b.set_description(handle, &r.description) {
            Some("description")
        } else if !r.thumbnail.is_empty() && !b.set_preview(handle, &r.thumbnail) {
            Some("thumbnail")
        } else if !b.set_content(handle, &content) {
            Some("zone folder")
        } else if !b.set_tags(handle, &r.tags) {
            Some("tags")
        } else if !b.set_visibility(handle, r.visibility) {
            Some("visibility")
        } else if !apply_previews(b, handle, image_indices, &r.preview_images) {
            Some("gallery images")
        } else {
            None
        };
        if let Some(field) = rejected {
            let _ = reply
                .try_send(Ok(UpdateResult { rejected_field: Some(field), ..UpdateResult::of(EResult::INVALID_PARAM) }));
            return;
        }
        let deadline = b.now() + self.config.update_timeout;
        let call = b.submit_item_update(handle, &r.change_note);
        self.updates.push(UpdateOp {
            request,
            progress,
            cancel,
            reply: Some(reply),
            phase: UpdatePhase::Uploading { handle, call, deadline, last: None },
        });
    }

    fn complete(&mut self, c: Completion) {
        if let Some(key) =
            self.creates.iter().find(|(_, p)| p.call == c.call && p.result.is_none()).map(|(k, _)| k.clone())
        {
            let result = match c.payload {
                Payload::Created { result, file_id, needs_legal_agreement }
                    if !c.io_failure && result == EResult::OK =>
                {
                    CreateResult { file_id, needs_legal_agreement, result }
                }
                Payload::Created { result, .. } if !c.io_failure => {
                    CreateResult { file_id: 0, needs_legal_agreement: false, result }
                }
                _ => CreateResult { file_id: 0, needs_legal_agreement: false, result: EResult::IO_FAILURE },
            };
            let pending = self.creates.get_mut(&key);
            if let Some(pending) = pending {
                if pending.waiters.is_empty() {
                    pending.result = Some(result);
                } else {
                    for (reply, _, _) in pending.waiters.drain(..) {
                        let _ = reply.try_send(Ok(result));
                    }
                    self.creates.remove(&key);
                }
            }
            return;
        }

        if let Some(i) = self.queries.iter().position(|q| q.call == c.call) {
            let op = self.queries.swap_remove(i);
            let item = match c.payload {
                Payload::Queried { result, returned } if !c.io_failure && result == EResult::OK && returned > 0 => {
                    self.backend.read_details(op.query, op.file_id)
                }
                _ => None,
            };
            self.backend.release_query(op.query);
            let _ = op.reply.try_send(item);
            return;
        }

        let Some(i) = self.updates.iter().position(|u| match u.phase {
            UpdatePhase::Querying { call, .. } | UpdatePhase::Uploading { call, .. } => call == c.call,
        }) else {
            return;
        };
        let UpdateOp { request, progress, cancel, reply, phase } = self.updates.swap_remove(i);
        match phase {
            UpdatePhase::Querying { query, .. } => {
                let indices = match c.payload {
                    Payload::Queried { result, returned } if !c.io_failure && result == EResult::OK && returned > 0 => {
                        Some(
                            self.backend
                                .read_previews(query)
                                .into_iter()
                                .filter(|p| p.is_image())
                                .map(|p| p.index)
                                .collect::<Vec<_>>(),
                        )
                    }
                    _ => None,
                };
                self.backend.release_query(query);
                let Some(reply) = reply else { return };
                match indices {
                    Some(indices) => self.start_upload(request, progress, cancel, reply, &indices),
                    None => {
                        let _ = reply.try_send(Err(UpdateError::PreviewQuery));
                    }
                }
            }
            UpdatePhase::Uploading { .. } => {
                let result = match c.payload {
                    Payload::Submitted { result, needs_legal_agreement } if !c.io_failure => {
                        UpdateResult { needs_legal_agreement, ..UpdateResult::of(result) }
                    }
                    _ => UpdateResult::of(EResult::IO_FAILURE),
                };
                // Closed before the answer, so the files are free by the time it's read.
                drop(progress);
                if let Some(reply) = reply {
                    let _ = reply.try_send(Ok(result));
                }
            }
        }
    }

    /// Cancellations, deadlines and progress, after each pump.
    fn tick(&mut self, now: Instant) {
        for pending in self.creates.values_mut() {
            pending.waiters.retain(|(reply, cancel, deadline)| {
                let error = if cancel.is_cancelled() {
                    CreateError::Cancelled
                } else if now >= *deadline {
                    CreateError::TimedOut
                } else {
                    return true;
                };
                let _ = reply.try_send(Err(error));
                false
            });
        }

        let mut i = 0;
        while i < self.queries.len() {
            let q = &self.queries[i];
            if q.cancel.is_cancelled() || now >= q.deadline {
                let op = self.queries.swap_remove(i);
                self.backend.release_query(op.query);
                let _ = op.reply.try_send(None);
            } else {
                i += 1;
            }
        }

        self.updates.retain_mut(|op| tick_update(&mut self.backend, op, now));
    }
}

/// Cancellation, deadline and progress of one update; false when it's over.
fn tick_update<B: SteamBackend>(backend: &mut B, op: &mut UpdateOp, now: Instant) -> bool {
    let cancelled = op.cancel.is_cancelled();
    match &mut op.phase {
        UpdatePhase::Querying { query, deadline, .. } => {
            if !cancelled && now < *deadline {
                return true;
            }
            backend.release_query(*query);
            if let Some(reply) = op.reply.take() {
                let error = if cancelled { UpdateError::Cancelled } else { UpdateError::PreviewQuery };
                let _ = reply.try_send(Err(error));
            }
            false
        }
        UpdatePhase::Uploading { handle, deadline, last, .. } => {
            if (cancelled || now >= *deadline)
                && let Some(reply) = op.reply.take()
            {
                let answer = if cancelled {
                    Err(UpdateError::StillFinishing)
                } else {
                    Ok(UpdateResult { timed_out: true, ..UpdateResult::of(EResult::TIMEOUT) })
                };
                let _ = reply.try_send(answer);
            }
            let current = read_progress(backend.update_progress(*handle));
            if let (Some(current), Some(sink), Some(_)) = (current, op.progress.as_ref(), op.reply.as_ref())
                && *last != Some(current)
            {
                *last = Some(current);
                let _ = sink.try_send(current);
            }
            true
        }
    }
}

fn apply_previews<B: SteamBackend>(b: &mut B, handle: UpdateHandle, indices: &[u32], images: &[String]) -> bool {
    // Every change is attempted even after one fails, as in C#.
    preview_plan(indices, images).into_iter().fold(true, |ok, op| {
        ok & match op {
            PreviewOp::Update(index, path) => b.update_preview_file(handle, index, &path),
            PreviewOp::Remove(index) => b.remove_preview(handle, index),
            PreviewOp::Add(path) => b.add_preview_image(handle, &path),
        }
    })
}

/// The upload's stage, with the percent floored so polling only reports real change.
pub(crate) fn read_progress((status, processed, total): (ItemUpdateStatus, u64, u64)) -> Option<UploadProgress> {
    match status {
        ItemUpdateStatus::PreparingConfig | ItemUpdateStatus::PreparingContent => {
            Some(UploadProgress { stage: UploadStage::Preparing, percent: None })
        }
        ItemUpdateStatus::UploadingContent | ItemUpdateStatus::UploadingPreviewFile => Some(UploadProgress {
            stage: UploadStage::Uploading,
            percent: (total != 0).then(|| u8::try_from(processed.min(total) * 100 / total).unwrap_or(100)),
        }),
        ItemUpdateStatus::CommittingChanges => Some(UploadProgress { stage: UploadStage::Finishing, percent: None }),
        ItemUpdateStatus::Invalid => None,
    }
}
