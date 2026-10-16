//! The Steamworks flat API, loaded at run time from `<exe dir>\steam\steam_api64.dll` (BB-WS-01).
//!
//! Why not the `steamworks` crate: it links `steam_api64.lib`, so the import would resolve at process start to the
//! older `steam_api64.dll` that ships beside `modlauncher.exe` in `BO3\bin`, which lacks the entry points; and its
//! safe API has no `AddItemPreviewFile`/`UpdateItemPreviewFile`/`RemoveItemPreview` or additional-preview getters,
//! and asserts (panics) when a setter refuses a value. So this module declares the handful of flat functions and
//! callback structs the Workshop needs, against SDK 1.61 (`SteamAPI_SteamUGC_v021`, which Blackbird ships).
//!
//! Struct layouts are Windows x64 with Valve's 8-byte callback packing, which is `repr(C)` here.

// allow: the only unsafe in this crate: calls through function pointers taken from steam_api64.dll.
#![allow(unsafe_code)]

use std::ffi::{c_char, c_void};

use libloading::Library;

pub type Pipe = i32;
pub type ApiCall = u64;
pub type Ugc = *mut c_void;

/// `k_iSteamUtilsCallbacks + 3`
pub const API_CALL_COMPLETED: i32 = 703;
/// `k_iSteamUGCCallbacks + 1`
pub const UGC_QUERY_COMPLETED: i32 = 3401;
/// `k_iSteamUGCCallbacks + 3`
pub const CREATE_ITEM_RESULT: i32 = 3403;
/// `k_iSteamUGCCallbacks + 4`
pub const SUBMIT_ITEM_UPDATE_RESULT: i32 = 3404;

/// `CallbackMsg_t`
#[repr(C)]
pub struct CallbackMsg {
    pub user: i32,
    pub callback: i32,
    pub param: *mut u8,
    pub size: i32,
}

/// `SteamAPICallCompleted_t`
#[repr(C)]
pub struct ApiCallCompleted {
    pub call: ApiCall,
    pub callback: i32,
    pub size: u32,
}

/// `CreateItemResult_t`
#[repr(C)]
#[derive(Default)]
pub struct CreateItemResult {
    pub result: i32,
    pub file_id: u64,
    pub needs_legal_agreement: bool,
}

/// `SubmitItemUpdateResult_t`
#[repr(C)]
#[derive(Default)]
pub struct SubmitItemUpdateResult {
    pub result: i32,
    pub needs_legal_agreement: bool,
    pub file_id: u64,
}

/// `SteamUGCQueryCompleted_t`
#[repr(C)]
pub struct UgcQueryCompleted {
    pub handle: u64,
    pub result: i32,
    pub returned: u32,
    pub total: u32,
    pub cached: bool,
    pub next_cursor: [c_char; 256],
}

/// The start of `SteamUGCDetails_t`, unchanged across SDKs for years. Later SDKs append fields, so the struct is
/// read out of a larger buffer ([`DetailsBuffer`]).
#[repr(C)]
pub struct UgcDetailsPrefix {
    pub file_id: u64,
    pub result: i32,
    pub file_type: i32,
    pub creator_app: u32,
    pub consumer_app: u32,
    pub title: [u8; 129],
    pub description: [u8; 8000],
    pub owner: u64,
    pub created: u32,
    pub updated: u32,
    pub added: u32,
    pub visibility: i32,
}

/// Room for any SDK's `SteamUGCDetails_t` (about 10 KB in 1.61).
#[repr(C, align(8))]
pub struct DetailsBuffer(pub [u8; 16 * 1024]);

/// `SteamParamStringArray_t`
#[repr(C)]
pub struct StringArray {
    pub strings: *const *const c_char,
    pub count: i32,
}

/// Every entry point the Workshop uses.
#[allow(clippy::struct_field_names)]
pub struct Api {
    pub init_flat: Option<unsafe extern "C" fn(*mut [c_char; 1024]) -> i32>,
    pub init: Option<unsafe extern "C" fn() -> bool>,
    pub shutdown: unsafe extern "C" fn(),
    pub get_pipe: unsafe extern "C" fn() -> Pipe,
    pub dispatch_init: unsafe extern "C" fn(),
    pub run_frame: unsafe extern "C" fn(Pipe),
    pub next_callback: unsafe extern "C" fn(Pipe, *mut CallbackMsg) -> bool,
    pub free_last_callback: unsafe extern "C" fn(Pipe),
    pub call_result: unsafe extern "C" fn(Pipe, ApiCall, *mut c_void, i32, i32, *mut bool) -> bool,
    pub ugc: unsafe extern "C" fn() -> Ugc,
    pub create_item: unsafe extern "C" fn(Ugc, u32, i32) -> ApiCall,
    pub start_item_update: unsafe extern "C" fn(Ugc, u32, u64) -> u64,
    pub set_item_title: unsafe extern "C" fn(Ugc, u64, *const c_char) -> bool,
    pub set_item_description: unsafe extern "C" fn(Ugc, u64, *const c_char) -> bool,
    pub set_item_preview: unsafe extern "C" fn(Ugc, u64, *const c_char) -> bool,
    pub set_item_content: unsafe extern "C" fn(Ugc, u64, *const c_char) -> bool,
    pub set_item_tags: unsafe extern "C" fn(Ugc, u64, *const StringArray, bool) -> bool,
    pub set_item_visibility: unsafe extern "C" fn(Ugc, u64, i32) -> bool,
    pub update_item_preview_file: unsafe extern "C" fn(Ugc, u64, u32, *const c_char) -> bool,
    pub remove_item_preview: unsafe extern "C" fn(Ugc, u64, u32) -> bool,
    pub add_item_preview_file: unsafe extern "C" fn(Ugc, u64, *const c_char, i32) -> bool,
    pub submit_item_update: unsafe extern "C" fn(Ugc, u64, *const c_char) -> ApiCall,
    pub get_item_update_progress: unsafe extern "C" fn(Ugc, u64, *mut u64, *mut u64) -> i32,
    pub create_details_query: unsafe extern "C" fn(Ugc, *const u64, u32) -> u64,
    pub set_return_long_description: unsafe extern "C" fn(Ugc, u64, bool) -> bool,
    pub set_return_additional_previews: unsafe extern "C" fn(Ugc, u64, bool) -> bool,
    pub send_query: unsafe extern "C" fn(Ugc, u64) -> ApiCall,
    pub release_query: unsafe extern "C" fn(Ugc, u64) -> bool,
    pub query_result: unsafe extern "C" fn(Ugc, u64, u32, *mut c_void) -> bool,
    pub query_preview_url: unsafe extern "C" fn(Ugc, u64, u32, *mut c_char, u32) -> bool,
    pub query_num_tags: unsafe extern "C" fn(Ugc, u64, u32) -> u32,
    pub query_tag: unsafe extern "C" fn(Ugc, u64, u32, u32, *mut c_char, u32) -> bool,
    pub query_num_previews: unsafe extern "C" fn(Ugc, u64, u32) -> u32,
    pub query_preview: unsafe extern "C" fn(Ugc, u64, u32, u32, *mut c_char, u32, *mut c_char, u32, *mut i32) -> bool,
}

/// The `SteamUGC` accessors to try, newest first.
const UGC_ACCESSORS: [&str; 6] = [
    "SteamAPI_SteamUGC_v021",
    "SteamAPI_SteamUGC_v020",
    "SteamAPI_SteamUGC_v018",
    "SteamAPI_SteamUGC_v017",
    "SteamAPI_SteamUGC_v016",
    "SteamAPI_SteamUGC_v015",
];

fn symbol<T: Copy>(lib: &'static Library, name: &str) -> Result<T, String> {
    // SAFETY: every `T` here is the `extern "C"` signature the Steamworks SDK headers declare for `name`, and the
    // library is leaked, so the pointer never dangles.
    unsafe {
        lib.get::<T>(name.as_bytes()).map(|s| *s).map_err(|e| format!("{name} is missing from steam_api64.dll ({e})"))
    }
}

impl Api {
    /// Loads the DLL by full path and resolves every entry point. The library is never unloaded: Steam keeps
    /// threads running inside it.
    pub fn load(path: &std::path::Path) -> Result<Self, String> {
        // SAFETY: loading runs the DLL's initialisers. It is Valve's steam_api64.dll from Blackbird's own install.
        let lib = unsafe { Library::new(path) }.map_err(|e| format!("steam_api64.dll couldn't be loaded ({e})."))?;
        let lib: &'static Library = Box::leak(Box::new(lib));
        let ugc = UGC_ACCESSORS
            .iter()
            .find_map(|name| symbol::<unsafe extern "C" fn() -> Ugc>(lib, name).ok())
            .ok_or_else(|| "steam_api64.dll has no SteamUGC interface this build knows.".to_owned())?;
        Ok(Self {
            init_flat: symbol(lib, "SteamAPI_InitFlat").ok(),
            init: symbol(lib, "SteamAPI_Init").ok(),
            shutdown: symbol(lib, "SteamAPI_Shutdown")?,
            get_pipe: symbol(lib, "SteamAPI_GetHSteamPipe")?,
            dispatch_init: symbol(lib, "SteamAPI_ManualDispatch_Init")?,
            run_frame: symbol(lib, "SteamAPI_ManualDispatch_RunFrame")?,
            next_callback: symbol(lib, "SteamAPI_ManualDispatch_GetNextCallback")?,
            free_last_callback: symbol(lib, "SteamAPI_ManualDispatch_FreeLastCallback")?,
            call_result: symbol(lib, "SteamAPI_ManualDispatch_GetAPICallResult")?,
            ugc,
            create_item: symbol(lib, "SteamAPI_ISteamUGC_CreateItem")?,
            start_item_update: symbol(lib, "SteamAPI_ISteamUGC_StartItemUpdate")?,
            set_item_title: symbol(lib, "SteamAPI_ISteamUGC_SetItemTitle")?,
            set_item_description: symbol(lib, "SteamAPI_ISteamUGC_SetItemDescription")?,
            set_item_preview: symbol(lib, "SteamAPI_ISteamUGC_SetItemPreview")?,
            set_item_content: symbol(lib, "SteamAPI_ISteamUGC_SetItemContent")?,
            set_item_tags: symbol(lib, "SteamAPI_ISteamUGC_SetItemTags")?,
            set_item_visibility: symbol(lib, "SteamAPI_ISteamUGC_SetItemVisibility")?,
            update_item_preview_file: symbol(lib, "SteamAPI_ISteamUGC_UpdateItemPreviewFile")?,
            remove_item_preview: symbol(lib, "SteamAPI_ISteamUGC_RemoveItemPreview")?,
            add_item_preview_file: symbol(lib, "SteamAPI_ISteamUGC_AddItemPreviewFile")?,
            submit_item_update: symbol(lib, "SteamAPI_ISteamUGC_SubmitItemUpdate")?,
            get_item_update_progress: symbol(lib, "SteamAPI_ISteamUGC_GetItemUpdateProgress")?,
            create_details_query: symbol(lib, "SteamAPI_ISteamUGC_CreateQueryUGCDetailsRequest")?,
            set_return_long_description: symbol(lib, "SteamAPI_ISteamUGC_SetReturnLongDescription")?,
            set_return_additional_previews: symbol(lib, "SteamAPI_ISteamUGC_SetReturnAdditionalPreviews")?,
            send_query: symbol(lib, "SteamAPI_ISteamUGC_SendQueryUGCRequest")?,
            release_query: symbol(lib, "SteamAPI_ISteamUGC_ReleaseQueryUGCRequest")?,
            query_result: symbol(lib, "SteamAPI_ISteamUGC_GetQueryUGCResult")?,
            query_preview_url: symbol(lib, "SteamAPI_ISteamUGC_GetQueryUGCPreviewURL")?,
            query_num_tags: symbol(lib, "SteamAPI_ISteamUGC_GetQueryUGCNumTags")?,
            query_tag: symbol(lib, "SteamAPI_ISteamUGC_GetQueryUGCTag")?,
            query_num_previews: symbol(lib, "SteamAPI_ISteamUGC_GetQueryUGCNumAdditionalPreviews")?,
            query_preview: symbol(lib, "SteamAPI_ISteamUGC_GetQueryUGCAdditionalPreview")?,
        })
    }
}

/// A NUL-terminated buffer as text (lossy).
pub fn c_text(buffer: &[u8]) -> String {
    let end = buffer.iter().position(|&b| b == 0).unwrap_or(buffer.len());
    String::from_utf8_lossy(&buffer[..end]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_ws_01_callback_layouts_match_the_sdk() {
        // Windows x64, 8-byte packing, as steam_api_common.h declares.
        assert_eq!(std::mem::size_of::<CallbackMsg>(), 24);
        assert_eq!(std::mem::size_of::<ApiCallCompleted>(), 16);
        assert_eq!(std::mem::size_of::<CreateItemResult>(), 24);
        assert_eq!(std::mem::size_of::<SubmitItemUpdateResult>(), 16);
        assert_eq!(std::mem::size_of::<UgcQueryCompleted>(), 280);
        assert_eq!(std::mem::offset_of!(UgcDetailsPrefix, title), 24);
        assert_eq!(std::mem::offset_of!(UgcDetailsPrefix, owner), 8160);
        assert_eq!(std::mem::offset_of!(UgcDetailsPrefix, visibility), 8180);
        assert!(std::mem::size_of::<UgcDetailsPrefix>() < std::mem::size_of::<DetailsBuffer>());
        assert_eq!(c_text(b"abc\0def"), "abc");
    }
}
