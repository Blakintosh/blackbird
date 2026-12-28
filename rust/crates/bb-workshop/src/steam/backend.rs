//! The raw, synchronous Steam surface the actor drives, called only on the Steam thread.

use crate::model::{RemoteItem, Visibility};

use super::EResult;

/// A pending Steam call (`SteamAPICall_t`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CallId(pub u64);

/// An item update in progress (`UGCUpdateHandle_t`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UpdateHandle(pub u64);

/// A details query (`UGCQueryHandle_t`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct QueryHandle(pub u64);

/// `EItemUpdateStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemUpdateStatus {
    /// Nothing known.
    Invalid,
    /// Processing configuration data.
    PreparingConfig,
    /// Reading and processing content files.
    PreparingContent,
    /// Uploading content changes.
    UploadingContent,
    /// Uploading new preview files.
    UploadingPreviewFile,
    /// Committing all changes.
    CommittingChanges,
}

/// A finished call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Completion {
    /// Which call.
    pub call: CallId,
    /// Steam lost the call (`bIOFailure`).
    pub io_failure: bool,
    /// The result struct.
    pub payload: Payload,
}

/// A call result's contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Payload {
    /// `CreateItemResult_t`.
    Created {
        /// Result.
        result: EResult,
        /// The new item.
        file_id: u64,
        /// Agreement still to accept.
        needs_legal_agreement: bool,
    },
    /// `SubmitItemUpdateResult_t`.
    Submitted {
        /// Result.
        result: EResult,
        /// Agreement still to accept.
        needs_legal_agreement: bool,
    },
    /// `SteamUGCQueryCompleted_t`.
    Queried {
        /// Result.
        result: EResult,
        /// Results returned.
        returned: u32,
    },
}

/// What the actor needs from Steam. Every method runs on the Steam thread. Setters return false when Steam refused
/// the value (too long, file not there).
pub trait SteamBackend {
    /// What the actor's deadlines go by. A scripted Steam can move it.
    fn now(&self) -> std::time::Instant {
        std::time::Instant::now()
    }

    /// Loads and starts Steam. `Ok` and `Err` both carry the detail for the status tooltip.
    fn init(&mut self) -> Result<String, String>;
    /// `SteamAPI_Shutdown`.
    fn shutdown(&mut self);
    /// Pumps callbacks and returns the calls that finished.
    fn run_callbacks(&mut self) -> Vec<Completion>;

    /// `CreateItem(consumer_app, Community)`.
    fn create_item(&mut self, consumer_app: u32) -> CallId;
    /// `StartItemUpdate`.
    fn start_item_update(&mut self, consumer_app: u32, file_id: u64) -> UpdateHandle;
    /// `SetItemTitle`.
    fn set_title(&mut self, handle: UpdateHandle, title: &str) -> bool;
    /// `SetItemDescription`.
    fn set_description(&mut self, handle: UpdateHandle, description: &str) -> bool;
    /// `SetItemPreview` (the thumbnail).
    fn set_preview(&mut self, handle: UpdateHandle, path: &str) -> bool;
    /// `SetItemContent`.
    fn set_content(&mut self, handle: UpdateHandle, folder: &str) -> bool;
    /// `SetItemTags`.
    fn set_tags(&mut self, handle: UpdateHandle, tags: &[String]) -> bool;
    /// `SetItemVisibility`.
    fn set_visibility(&mut self, handle: UpdateHandle, visibility: Visibility) -> bool;
    /// `UpdateItemPreviewFile`.
    fn update_preview_file(&mut self, handle: UpdateHandle, index: u32, path: &str) -> bool;
    /// `RemoveItemPreview`.
    fn remove_preview(&mut self, handle: UpdateHandle, index: u32) -> bool;
    /// `AddItemPreviewFile(path, Image)`.
    fn add_preview_image(&mut self, handle: UpdateHandle, path: &str) -> bool;
    /// `SubmitItemUpdate`.
    fn submit_item_update(&mut self, handle: UpdateHandle, change_note: &str) -> CallId;
    /// `GetItemUpdateProgress`: status, bytes processed, bytes total.
    fn update_progress(&mut self, handle: UpdateHandle) -> (ItemUpdateStatus, u64, u64);

    /// `CreateQueryUGCDetailsRequest` for one item, with additional previews (and the long description when
    /// asked), then `SendQueryUGCRequest`.
    fn send_details_query(&mut self, file_id: u64, long_description: bool) -> (QueryHandle, CallId);
    /// The first result's details, tags, thumbnail URL and previews; `None` when Steam won't give them.
    fn read_details(&mut self, query: QueryHandle, file_id: u64) -> Option<RemoteItem>;
    /// The first result's additional previews.
    fn read_previews(&mut self, query: QueryHandle) -> Vec<crate::model::RemotePreview>;
    /// `ReleaseQueryUGCRequest`.
    fn release_query(&mut self, query: QueryHandle);
}

/// One gallery change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewOp {
    /// Replace the image at this index.
    Update(u32, String),
    /// Remove the image at this index.
    Remove(u32),
    /// Add an image at the end.
    Add(String),
}

/// Replaces the item's image previews with `images`, in order. Only image indices are updated or removed (highest
/// first, so lower ones keep their place): videos and Sketchfab models stay. Blank and case-insensitively duplicate
/// paths are dropped first.
#[must_use]
pub fn preview_plan(image_indices: &[u32], images: &[String]) -> Vec<PreviewOp> {
    let mut seen: Vec<String> = Vec::new();
    let images: Vec<&str> = images
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .filter(|p| {
            let key = p.to_lowercase();
            let new = !seen.contains(&key);
            seen.push(key);
            new
        })
        .collect();
    let mut indices = image_indices.to_vec();
    indices.sort_unstable();

    let replacements = indices.len().min(images.len());
    let mut ops: Vec<PreviewOp> =
        (0..replacements).map(|i| PreviewOp::Update(indices[i], images[i].to_owned())).collect();
    ops.extend(indices[images.len().min(indices.len())..].iter().rev().map(|&i| PreviewOp::Remove(i)));
    ops.extend(images.iter().skip(indices.len()).map(|p| PreviewOp::Add((*p).to_owned())));
    ops
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| (*x).to_owned()).collect()
    }

    #[test]
    fn bb_ws_03_replaces_only_image_previews() {
        // Videos sit at 1 and 3; images at 0, 2, 4.
        assert_eq!(
            preview_plan(&[4, 0, 2], &s(&["a.png", " ", "A.PNG", "b.png"])),
            [PreviewOp::Update(0, "a.png".into()), PreviewOp::Update(2, "b.png".into()), PreviewOp::Remove(4)]
        );
        assert_eq!(preview_plan(&[0, 2, 5], &[]), [PreviewOp::Remove(5), PreviewOp::Remove(2), PreviewOp::Remove(0)]);
        assert_eq!(
            preview_plan(&[3], &s(&["a.png", "b.png", "c.png"])),
            [PreviewOp::Update(3, "a.png".into()), PreviewOp::Add("b.png".into()), PreviewOp::Add("c.png".into())]
        );
    }
}
