//! What Steam says about an item. The files a project keeps are `bb_fsops::workshop`'s.

pub use bb_fsops::workshop::{Profile, Profiles, Visibility, WorkshopItem, parse_file_id};

/// What Steam reports for an item (C# `WorkshopRemoteItemData`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RemoteItem {
    /// Title, description, tags and visibility as a `workshop.json`; `publisher_id` is the item ID.
    pub metadata: WorkshopItem,
    /// The thumbnail's URL; empty when there is none.
    pub thumbnail_url: String,
    /// Gallery entries by Steam index: images, videos and Sketchfab models.
    pub additional_previews: Vec<RemotePreview>,
}

/// One gallery entry on Steam.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RemotePreview {
    /// The index updates and removals address it by.
    pub index: u32,
    /// The image URL, or a video ID.
    pub url: String,
    /// The file name it was uploaded from.
    pub original_file_name: String,
    /// `Image`, `YouTubeVideo`, `Sketchfab`…; empty when Steam wouldn't describe it.
    pub preview_type: String,
}

impl RemotePreview {
    /// Only images are replaced on upload; anything Steam wouldn't describe never counts as one.
    #[must_use]
    pub fn is_image(&self) -> bool {
        self.preview_type.eq_ignore_ascii_case("Image")
            || self.preview_type.eq_ignore_ascii_case("k_EItemPreviewType_Image")
    }
}
