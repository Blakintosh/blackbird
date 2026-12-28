//! A scripted Steam for tests: canned IDs, upload stages, and failures on demand. It plugs into the real
//! [`SteamActor`], so tests exercise the actor's own retry, timeout and progress logic.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::backend::{CallId, Completion, ItemUpdateStatus, Payload, QueryHandle, SteamBackend, UpdateHandle};
use super::{ActorConfig, EResult, SteamActor};
use crate::model::{RemoteItem, RemotePreview, Visibility};

/// How the fake answers a create or an upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeOutcome {
    /// Answer with this result on the next pump.
    Answer(EResult),
    /// Steam lost the call.
    IoFailure,
    /// Never answer until [`FakeControl::release_held`].
    Hold,
}

type Stage = (ItemUpdateStatus, u64, u64);

/// A submitted upload: its call, the stages still to report, and how it ends.
type Upload = (CallId, VecDeque<Stage>, FakeOutcome);

#[derive(Debug)]
struct State {
    init: Result<String, String>,
    next_id: u64,
    next_call: u64,
    create_outcome: FakeOutcome,
    needs_legal_agreement: bool,
    submit_outcome: FakeOutcome,
    stages: Vec<Stage>,
    reject: Option<&'static str>,
    items: HashMap<u64, RemoteItem>,
    held_queries: bool,
    log: Vec<String>,
    ready: Vec<Completion>,
    held: Vec<Completion>,
    uploads: HashMap<u64, Upload>,
    queries: HashMap<u64, u64>,
    shut_down: bool,
    /// How far its clock is ahead of the real one.
    ahead: Duration,
}

impl Default for State {
    fn default() -> Self {
        Self {
            init: Ok("Steam API initialized. Using the fake Steam.".into()),
            next_id: 1000,
            next_call: 1,
            create_outcome: FakeOutcome::Answer(EResult::OK),
            needs_legal_agreement: false,
            submit_outcome: FakeOutcome::Answer(EResult::OK),
            stages: Vec::new(),
            reject: None,
            items: HashMap::new(),
            held_queries: false,
            log: Vec::new(),
            ready: Vec::new(),
            held: Vec::new(),
            uploads: HashMap::new(),
            queries: HashMap::new(),
            shut_down: false,
            ahead: Duration::ZERO,
        }
    }
}

/// The test's side of a [`FakeSteam`]: script it before or while the actor runs, and read what Steam was asked.
#[derive(Debug, Clone, Default)]
pub struct FakeControl(Arc<Mutex<State>>);

impl FakeControl {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next `init` fails with this detail.
    pub fn fail_init(&self, detail: &str) {
        self.state().init = Err(detail.to_owned());
    }

    /// The next `init` succeeds.
    pub fn allow_init(&self) {
        self.state().init = Ok("Steam API initialized. Using the fake Steam.".into());
    }

    /// The ID the next created item gets (default 1000, then counting up).
    pub fn set_next_file_id(&self, id: u64) {
        self.state().next_id = id;
    }

    /// How creates are answered.
    pub fn set_create_outcome(&self, outcome: FakeOutcome) {
        self.state().create_outcome = outcome;
    }

    /// Steam says the Workshop agreement is still to accept.
    pub fn set_needs_legal_agreement(&self, needs: bool) {
        self.state().needs_legal_agreement = needs;
    }

    /// How uploads are answered, after their stages.
    pub fn set_submit_outcome(&self, outcome: FakeOutcome) {
        self.state().submit_outcome = outcome;
    }

    /// What `GetItemUpdateProgress` reports, one per poll, before the upload's answer.
    pub fn set_stages(&self, stages: &[(ItemUpdateStatus, u64, u64)]) {
        self.state().stages = stages.to_vec();
    }

    /// The setter for this field refuses ("title", "description", "thumbnail", "zone folder", "tags",
    /// "visibility", "gallery images").
    pub fn reject_field(&self, field: Option<&'static str>) {
        self.state().reject = field;
    }

    /// The item a details query returns.
    pub fn put_item(&self, item: RemoteItem) {
        let id = item.metadata.publisher_id.parse().unwrap_or_default();
        self.state().items.insert(id, item);
    }

    /// Details queries never answer.
    pub fn hold_queries(&self, hold: bool) {
        self.state().held_queries = hold;
    }

    /// Lets `time` pass for the actor's deadlines.
    pub fn skip(&self, time: Duration) {
        self.state().ahead += time;
    }

    /// Answers every held create and upload with an OK result on the next pump, an upload it has only just been sent
    /// included.
    pub fn release_held(&self) {
        let mut state = self.state();
        for (_, _, outcome) in state.uploads.values_mut().filter(|(_, _, outcome)| *outcome == FakeOutcome::Hold) {
            *outcome = FakeOutcome::Answer(EResult::OK);
        }
        let held = std::mem::take(&mut state.held);
        state.ready.extend(held);
    }

    /// Every call Steam received, in order.
    #[must_use]
    pub fn log(&self) -> Vec<String> {
        self.state().log.clone()
    }

    /// How many items were created.
    #[must_use]
    pub fn creates(&self) -> usize {
        self.state().log.iter().filter(|l| l.starts_with("CreateItem")).count()
    }

    /// Whether `SteamAPI_Shutdown` ran.
    #[must_use]
    pub fn was_shut_down(&self) -> bool {
        self.state().shut_down
    }
}

/// The fake backend. Build one with [`FakeSteam::spawn`].
#[derive(Debug)]
pub struct FakeSteam(FakeControl);

impl FakeSteam {
    /// A [`SteamActor`] over a fake Steam, and the control for it.
    pub fn spawn(config: ActorConfig) -> std::io::Result<(SteamActor, FakeControl)> {
        let control = FakeControl::default();
        let backend = Self(control.clone());
        Ok((SteamActor::spawn(move || backend, config)?, control))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state()
    }

    fn setter(&self, field: &'static str, line: String) -> bool {
        let mut state = self.state();
        state.log.push(line);
        state.reject != Some(field)
    }
}

fn next_call(state: &mut State) -> CallId {
    let call = CallId(state.next_call);
    state.next_call += 1;
    call
}

impl SteamBackend for FakeSteam {
    fn now(&self) -> Instant {
        Instant::now() + self.state().ahead
    }

    fn init(&mut self) -> Result<String, String> {
        let mut state = self.state();
        state.log.push("Init".into());
        state.init.clone()
    }

    fn shutdown(&mut self) {
        self.state().shut_down = true;
    }

    fn run_callbacks(&mut self) -> Vec<Completion> {
        let mut state = self.state();
        let mut done = std::mem::take(&mut state.ready);
        let finished: Vec<u64> =
            state.uploads.iter().filter(|(_, (_, stages, _))| stages.is_empty()).map(|(h, _)| *h).collect();
        for handle in finished {
            if let Some((call, _, outcome)) = state.uploads.remove(&handle) {
                let needs = state.needs_legal_agreement;
                let completion = |result, io| Completion {
                    call,
                    io_failure: io,
                    payload: Payload::Submitted { result, needs_legal_agreement: needs },
                };
                match outcome {
                    FakeOutcome::Answer(result) => done.push(completion(result, false)),
                    FakeOutcome::IoFailure => done.push(completion(EResult::OK, true)),
                    FakeOutcome::Hold => state.held.push(completion(EResult::OK, false)),
                }
            }
        }
        // An item it has created can be asked about, and updated.
        for completion in &done {
            if let Payload::Created { result: EResult::OK, file_id, .. } = completion.payload
                && !completion.io_failure
            {
                state.items.entry(file_id).or_default().metadata.publisher_id = file_id.to_string();
            }
        }
        done
    }

    fn create_item(&mut self, consumer_app: u32) -> CallId {
        let mut state = self.state();
        state.log.push(format!("CreateItem {consumer_app}"));
        let call = next_call(&mut state);
        let file_id = state.next_id;
        state.next_id += 1;
        let needs_legal_agreement = state.needs_legal_agreement;
        let created = |result| Payload::Created { result, file_id, needs_legal_agreement };
        match state.create_outcome {
            FakeOutcome::Answer(result) => {
                state.ready.push(Completion { call, io_failure: false, payload: created(result) })
            }
            FakeOutcome::IoFailure => {
                state.ready.push(Completion { call, io_failure: true, payload: created(EResult::OK) })
            }
            FakeOutcome::Hold => state.held.push(Completion { call, io_failure: false, payload: created(EResult::OK) }),
        }
        call
    }

    fn start_item_update(&mut self, consumer_app: u32, file_id: u64) -> UpdateHandle {
        let mut state = self.state();
        state.log.push(format!("StartItemUpdate {consumer_app} {file_id}"));
        UpdateHandle(file_id)
    }

    fn set_title(&mut self, _: UpdateHandle, title: &str) -> bool {
        self.setter("title", format!("SetItemTitle {title}"))
    }

    fn set_description(&mut self, _: UpdateHandle, description: &str) -> bool {
        self.setter("description", format!("SetItemDescription {description}"))
    }

    fn set_preview(&mut self, _: UpdateHandle, path: &str) -> bool {
        self.setter("thumbnail", format!("SetItemPreview {path}"))
    }

    fn set_content(&mut self, _: UpdateHandle, folder: &str) -> bool {
        self.setter("zone folder", format!("SetItemContent {folder}"))
    }

    fn set_tags(&mut self, _: UpdateHandle, tags: &[String]) -> bool {
        self.setter("tags", format!("SetItemTags {}", tags.join(",")))
    }

    fn set_visibility(&mut self, _: UpdateHandle, visibility: Visibility) -> bool {
        self.setter("visibility", format!("SetItemVisibility {}", visibility.as_str()))
    }

    fn update_preview_file(&mut self, _: UpdateHandle, index: u32, path: &str) -> bool {
        self.setter("gallery images", format!("UpdateItemPreviewFile {index} {path}"))
    }

    fn remove_preview(&mut self, _: UpdateHandle, index: u32) -> bool {
        self.setter("gallery images", format!("RemoveItemPreview {index}"))
    }

    fn add_preview_image(&mut self, _: UpdateHandle, path: &str) -> bool {
        self.setter("gallery images", format!("AddItemPreviewFile {path}"))
    }

    fn submit_item_update(&mut self, handle: UpdateHandle, change_note: &str) -> CallId {
        let mut state = self.state();
        state.log.push(format!("SubmitItemUpdate {change_note}"));
        let call = next_call(&mut state);
        let stages = state.stages.iter().copied().collect();
        let outcome = state.submit_outcome;
        state.uploads.insert(handle.0, (call, stages, outcome));
        call
    }

    fn update_progress(&mut self, handle: UpdateHandle) -> (ItemUpdateStatus, u64, u64) {
        let mut state = self.state();
        state.uploads.get_mut(&handle.0).and_then(|(_, stages, _)| stages.pop_front()).unwrap_or((
            ItemUpdateStatus::Invalid,
            0,
            0,
        ))
    }

    fn send_details_query(&mut self, file_id: u64, long_description: bool) -> (QueryHandle, CallId) {
        let mut state = self.state();
        state.log.push(format!("Query {file_id} long={long_description}"));
        let call = next_call(&mut state);
        let query = QueryHandle(call.0);
        state.queries.insert(query.0, file_id);
        let known = state.items.contains_key(&file_id);
        let completion = Completion {
            call,
            io_failure: false,
            payload: Payload::Queried {
                result: if known { EResult::OK } else { EResult::FILE_NOT_FOUND },
                returned: u32::from(known),
            },
        };
        if state.held_queries {
            state.held.push(completion)
        } else {
            state.ready.push(completion)
        }
        (query, call)
    }

    fn read_details(&mut self, query: QueryHandle, file_id: u64) -> Option<RemoteItem> {
        let state = self.state();
        let id = state.queries.get(&query.0).copied()?;
        let mut item = state.items.get(&id)?.clone();
        item.metadata.publisher_id = file_id.to_string();
        Some(item)
    }

    fn read_previews(&mut self, query: QueryHandle) -> Vec<RemotePreview> {
        let state = self.state();
        state
            .queries
            .get(&query.0)
            .and_then(|id| state.items.get(id))
            .map(|i| i.additional_previews.clone())
            .unwrap_or_default()
    }

    fn release_query(&mut self, query: QueryHandle) {
        let mut state = self.state();
        state.log.push(format!("ReleaseQuery {}", query.0));
        state.queries.remove(&query.0);
    }
}

#[cfg(test)]
#[path = "fake_tests.rs"]
mod tests;
