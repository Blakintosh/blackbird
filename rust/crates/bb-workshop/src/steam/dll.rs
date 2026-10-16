//! [`SteamBackend`] over `steam_api64.dll`, with manual callback dispatch. Lives on the Steam thread only.

// allow: calls into steam_api64.dll through the table in `ffi`; each block says why it holds.
#![allow(unsafe_code)]

use std::ffi::{CString, c_char, c_void};
use std::path::PathBuf;

use super::backend::{CallId, Completion, ItemUpdateStatus, Payload, QueryHandle, SteamBackend, UpdateHandle};
use super::ffi::{self, Api, CallbackMsg, Pipe, Ugc};
use super::{ActorConfig, EResult, MOD_TOOLS_APP_ID, SteamActor};
use crate::model::{RemoteItem, RemotePreview, Visibility, WorkshopItem};

/// Steam through Blackbird's own `steam_api64.dll`. The copy in `BO3\bin` predates the entry points used here.
pub struct DllBackend {
    api: Option<Api>,
    pipe: Pipe,
    ugc: Ugc,
}

impl std::fmt::Debug for DllBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DllBackend").field("loaded", &self.api.is_some()).finish_non_exhaustive()
    }
}

impl DllBackend {
    /// Nothing loads until `init`.
    #[must_use]
    pub fn new() -> Self {
        Self { api: None, pipe: 0, ugc: std::ptr::null_mut() }
    }

    /// The app's Steam actor: one thread, real Steam, started lazily.
    pub fn spawn_actor() -> std::io::Result<SteamActor> {
        SteamActor::spawn(Self::new, ActorConfig::default())
    }

    /// `<exe dir>\steam\steam_api64.dll`.
    #[must_use]
    pub fn dll_path() -> Option<PathBuf> {
        Some(std::env::current_exe().ok()?.parent()?.join("steam").join("steam_api64.dll"))
    }

    fn api(&self) -> Option<&Api> {
        self.api.as_ref().filter(|_| !self.ugc.is_null())
    }
}

impl Default for DllBackend {
    fn default() -> Self {
        Self::new()
    }
}

fn c(text: &str) -> Option<CString> {
    CString::new(text).ok()
}

fn to_steam_visibility(v: Visibility) -> i32 {
    match v {
        Visibility::Public => 0,
        Visibility::FriendsOnly => 1,
        Visibility::Private => 2,
        Visibility::Unlisted => 3,
    }
}

fn from_steam_visibility(v: i32) -> Visibility {
    match v {
        0 => Visibility::Public,
        1 => Visibility::FriendsOnly,
        3 => Visibility::Unlisted,
        _ => Visibility::Private,
    }
}

fn preview_type_name(kind: i32) -> String {
    match kind {
        0 => "Image".into(),
        1 => "YouTubeVideo".into(),
        2 => "Sketchfab".into(),
        3 => "EnvironmentMap_HorizontalCross".into(),
        4 => "EnvironmentMap_LatLong".into(),
        5 => "Clip".into(),
        other => other.to_string(),
    }
}

macro_rules! call {
    ($self:ident, $default:expr, |$api:ident, $ugc:ident| $body:expr) => {{
        match $self.api() {
            Some($api) => {
                let $ugc = $self.ugc;
                // SAFETY: Steam is initialised (api() checks the interface), this is the Steam thread, and every
                // pointer passed lives for the call.
                unsafe { $body }
            }
            None => $default,
        }
    }};
}

impl DllBackend {
    fn set_text(
        &mut self,
        handle: UpdateHandle,
        text: &str,
        f: fn(&Api) -> unsafe extern "C" fn(Ugc, u64, *const c_char) -> bool,
    ) -> bool {
        let Some(text) = c(text) else { return false };
        call!(self, false, |api, ugc| f(api)(ugc, handle.0, text.as_ptr()))
    }

    fn call_result<T>(&self, call: u64, kind: i32, out: &mut T) -> Option<bool> {
        let api = self.api()?;
        let mut failed = false;
        let size = i32::try_from(std::mem::size_of::<T>()).ok()?;
        // SAFETY: `out` is the struct Steam declares for callback `kind`, and its size is passed alongside.
        let ok = unsafe {
            (api.call_result)(self.pipe, call, std::ptr::from_mut(out).cast::<c_void>(), size, kind, &raw mut failed)
        };
        Some(!ok || failed)
    }

    fn fetch(&self, call: u64, kind: i32) -> Option<Completion> {
        let payload_io = match kind {
            ffi::CREATE_ITEM_RESULT => {
                let mut r = ffi::CreateItemResult::default();
                let io = self.call_result(call, kind, &mut r)?;
                (
                    Payload::Created {
                        result: EResult(r.result),
                        file_id: r.file_id,
                        needs_legal_agreement: r.needs_legal_agreement,
                    },
                    io,
                )
            }
            ffi::SUBMIT_ITEM_UPDATE_RESULT => {
                let mut r = ffi::SubmitItemUpdateResult::default();
                let io = self.call_result(call, kind, &mut r)?;
                (Payload::Submitted { result: EResult(r.result), needs_legal_agreement: r.needs_legal_agreement }, io)
            }
            ffi::UGC_QUERY_COMPLETED => {
                let mut r = ffi::UgcQueryCompleted {
                    handle: 0,
                    result: 0,
                    returned: 0,
                    total: 0,
                    cached: false,
                    next_cursor: [0; 256],
                };
                let io = self.call_result(call, kind, &mut r)?;
                (Payload::Queried { result: EResult(r.result), returned: r.returned }, io)
            }
            _ => return None,
        };
        Some(Completion { call: CallId(call), io_failure: payload_io.1, payload: payload_io.0 })
    }

    fn read_tags(&self, query: QueryHandle) -> Vec<String> {
        let count = call!(self, 0, |api, ugc| (api.query_num_tags)(ugc, query.0, 0));
        (0..count)
            .filter_map(|i| {
                let mut buffer = [0u8; 256];
                let ok =
                    call!(self, false, |api, ugc| (api.query_tag)(ugc, query.0, 0, i, buffer.as_mut_ptr().cast(), 255));
                let tag = ffi::c_text(&buffer);
                (ok && !tag.trim().is_empty()).then_some(tag)
            })
            .collect()
    }
}

impl SteamBackend for DllBackend {
    fn init(&mut self) -> Result<String, String> {
        let Some(path) = Self::dll_path() else {
            return Err("Steam initialization failed: Blackbird couldn't find its own folder.".into());
        };
        let folder = path.parent().map(|p| p.display().to_string()).unwrap_or_default();
        if !path.is_file() {
            return Err(format!(
                "Steam initialization failed: steam_api64.dll couldn't be loaded. steam_api64.dll is missing from {folder}. Reinstall Blackbird."
            ));
        }
        let runtime = format!("Using {}.", path.display());

        // Steam must see Blackbird as the Mod Tools, never as the game.
        let app = MOD_TOOLS_APP_ID.to_string();
        // SAFETY: Windows' environment block is guarded by the OS; nothing else in Blackbird writes these two.
        unsafe {
            std::env::set_var("SteamAppId", &app);
            std::env::set_var("SteamGameId", &app);
        }

        if self.api.is_none() {
            self.api = Some(Api::load(&path).map_err(|e| format!("Steam initialization failed: {e} {runtime}"))?);
        }
        let Some(api) = self.api.as_ref() else { return Err(format!("SteamAPI.Init() returned false. {runtime}")) };
        // SAFETY: the entry points come from the loaded DLL; the message buffer is the 1024 bytes Steam expects.
        let started = unsafe {
            match (api.init_flat, api.init) {
                (Some(init_flat), _) => {
                    let mut message = [0 as c_char; 1024];
                    init_flat(&raw mut message) == 0
                }
                (None, Some(init)) => init(),
                (None, None) => false,
            }
        };
        if !started {
            return Err(format!("SteamAPI.Init() returned false. {runtime}"));
        }
        // SAFETY: Steam started; manual dispatch is enabled once, before any other dispatch call.
        unsafe {
            (api.dispatch_init)();
            self.pipe = (api.get_pipe)();
            self.ugc = (api.ugc)();
        }
        if self.ugc.is_null() {
            // SAFETY: Steam started above.
            unsafe { (api.shutdown)() };
            return Err(format!("Steam initialization failed: Steam didn't provide the Workshop interface. {runtime}"));
        }
        Ok(format!("Steam API initialized. {runtime}"))
    }

    fn shutdown(&mut self) {
        call!(self, (), |api, _ugc| (api.shutdown)());
        self.ugc = std::ptr::null_mut();
    }

    fn run_callbacks(&mut self) -> Vec<Completion> {
        let Some(api) = self.api() else { return Vec::new() };
        let mut done = Vec::new();
        let mut msg = CallbackMsg { user: 0, callback: 0, param: std::ptr::null_mut(), size: 0 };
        // SAFETY: the Steam thread owns the pipe; `msg.param` is valid until FreeLastCallback, and is only read as
        // SteamAPICallCompleted_t when Steam says that is what it holds.
        unsafe {
            (api.run_frame)(self.pipe);
            while (api.next_callback)(self.pipe, &raw mut msg) {
                if msg.callback == ffi::API_CALL_COMPLETED && !msg.param.is_null() {
                    let completed = &*msg.param.cast::<ffi::ApiCallCompleted>();
                    let (call, kind) = (completed.call, completed.callback);
                    done.extend(self.fetch(call, kind));
                }
                (api.free_last_callback)(self.pipe);
            }
        }
        done
    }

    fn create_item(&mut self, consumer_app: u32) -> CallId {
        // k_EWorkshopFileTypeCommunity
        CallId(call!(self, 0, |api, ugc| (api.create_item)(ugc, consumer_app, 0)))
    }

    fn start_item_update(&mut self, consumer_app: u32, file_id: u64) -> UpdateHandle {
        UpdateHandle(call!(self, u64::MAX, |api, ugc| (api.start_item_update)(ugc, consumer_app, file_id)))
    }

    fn set_title(&mut self, handle: UpdateHandle, title: &str) -> bool {
        self.set_text(handle, title, |a| a.set_item_title)
    }

    fn set_description(&mut self, handle: UpdateHandle, description: &str) -> bool {
        self.set_text(handle, description, |a| a.set_item_description)
    }

    fn set_preview(&mut self, handle: UpdateHandle, path: &str) -> bool {
        self.set_text(handle, path, |a| a.set_item_preview)
    }

    fn set_content(&mut self, handle: UpdateHandle, folder: &str) -> bool {
        self.set_text(handle, folder, |a| a.set_item_content)
    }

    fn set_tags(&mut self, handle: UpdateHandle, tags: &[String]) -> bool {
        let Some(owned) = tags.iter().map(|t| c(t)).collect::<Option<Vec<_>>>() else { return false };
        let pointers: Vec<*const c_char> = owned.iter().map(|t| t.as_ptr()).collect();
        let Ok(count) = i32::try_from(pointers.len()) else { return false };
        let array = ffi::StringArray { strings: pointers.as_ptr(), count };
        call!(self, false, |api, ugc| (api.set_item_tags)(ugc, handle.0, &raw const array, false))
    }

    fn set_visibility(&mut self, handle: UpdateHandle, visibility: Visibility) -> bool {
        call!(self, false, |api, ugc| (api.set_item_visibility)(ugc, handle.0, to_steam_visibility(visibility)))
    }

    fn update_preview_file(&mut self, handle: UpdateHandle, index: u32, path: &str) -> bool {
        let Some(path) = c(path) else { return false };
        call!(self, false, |api, ugc| (api.update_item_preview_file)(ugc, handle.0, index, path.as_ptr()))
    }

    fn remove_preview(&mut self, handle: UpdateHandle, index: u32) -> bool {
        call!(self, false, |api, ugc| (api.remove_item_preview)(ugc, handle.0, index))
    }

    fn add_preview_image(&mut self, handle: UpdateHandle, path: &str) -> bool {
        let Some(path) = c(path) else { return false };
        // k_EItemPreviewType_Image
        call!(self, false, |api, ugc| (api.add_item_preview_file)(ugc, handle.0, path.as_ptr(), 0))
    }

    fn submit_item_update(&mut self, handle: UpdateHandle, change_note: &str) -> CallId {
        let note = c(change_note).unwrap_or_default();
        CallId(call!(self, 0, |api, ugc| (api.submit_item_update)(ugc, handle.0, note.as_ptr())))
    }

    fn update_progress(&mut self, handle: UpdateHandle) -> (ItemUpdateStatus, u64, u64) {
        let (mut processed, mut total) = (0u64, 0u64);
        let status = call!(self, 0, |api, ugc| (api.get_item_update_progress)(
            ugc,
            handle.0,
            &raw mut processed,
            &raw mut total
        ));
        let status = match status {
            1 => ItemUpdateStatus::PreparingConfig,
            2 => ItemUpdateStatus::PreparingContent,
            3 => ItemUpdateStatus::UploadingContent,
            4 => ItemUpdateStatus::UploadingPreviewFile,
            5 => ItemUpdateStatus::CommittingChanges,
            _ => ItemUpdateStatus::Invalid,
        };
        (status, processed, total)
    }

    fn send_details_query(&mut self, file_id: u64, long_description: bool) -> (QueryHandle, CallId) {
        let ids = [file_id];
        call!(self, (QueryHandle(u64::MAX), CallId(0)), |api, ugc| {
            let query = (api.create_details_query)(ugc, ids.as_ptr(), 1);
            if long_description {
                (api.set_return_long_description)(ugc, query, true);
            }
            (api.set_return_additional_previews)(ugc, query, true);
            (QueryHandle(query), CallId((api.send_query)(ugc, query)))
        })
    }

    fn read_details(&mut self, query: QueryHandle, file_id: u64) -> Option<RemoteItem> {
        let mut buffer = Box::new(ffi::DetailsBuffer([0; 16 * 1024]));
        let ok = call!(self, false, |api, ugc| (api.query_result)(ugc, query.0, 0, buffer.0.as_mut_ptr().cast()));
        if !ok {
            return None;
        }
        // SAFETY: the buffer is 8-aligned, larger than any SDK's SteamUGCDetails_t, and every field of the prefix
        // is valid for any bit pattern.
        let details = unsafe { &*buffer.0.as_ptr().cast::<ffi::UgcDetailsPrefix>() };
        if EResult(details.result) != EResult::OK {
            return None;
        }
        let mut metadata = WorkshopItem {
            publisher_id: file_id.to_string(),
            title: ffi::c_text(&details.title),
            description: ffi::c_text(&details.description),
            ..WorkshopItem::default()
        };
        metadata.set_visibility(from_steam_visibility(details.visibility));
        metadata.set_tag_list(&self.read_tags(query));

        let mut url = vec![0u8; 4096];
        let has_url =
            call!(self, false, |api, ugc| (api.query_preview_url)(ugc, query.0, 0, url.as_mut_ptr().cast(), 4096));
        Some(RemoteItem {
            metadata,
            thumbnail_url: if has_url { ffi::c_text(&url) } else { String::new() },
            additional_previews: self.read_previews(query),
        })
    }

    fn read_previews(&mut self, query: QueryHandle) -> Vec<RemotePreview> {
        let count = call!(self, 0, |api, ugc| (api.query_num_previews)(ugc, query.0, 0));
        (0..count)
            .map(|index| {
                let mut url = vec![0u8; 4096];
                let mut name = vec![0u8; 260];
                let mut kind = 0i32;
                let ok = call!(self, false, |api, ugc| (api.query_preview)(
                    ugc,
                    query.0,
                    0,
                    index,
                    url.as_mut_ptr().cast(),
                    4096,
                    name.as_mut_ptr().cast(),
                    260,
                    &raw mut kind
                ));
                // One Steam won't describe is kept with no type, so nothing treats it as an image.
                if ok {
                    RemotePreview {
                        index,
                        url: ffi::c_text(&url),
                        original_file_name: ffi::c_text(&name),
                        preview_type: preview_type_name(kind),
                    }
                } else {
                    RemotePreview { index, ..RemotePreview::default() }
                }
            })
            .collect()
    }

    fn release_query(&mut self, query: QueryHandle) {
        call!(self, (), |api, ugc| {
            (api.release_query)(ugc, query.0);
        });
    }
}
