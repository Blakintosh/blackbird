//! Pull from Workshop and the sync check (BB-WS-04, C# `MainWindow.axaml.cs`).
//!
//! The diff is pure. Pulling downloads the item's images over HTTP into the media folder, never over an existing
//! file: an identical one is reused, anything else gets a numbered name.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::files::{self, is_workshop_image};
use crate::model::{RemoteItem, WorkshopItem};
use crate::preflight::{Action, ActionKind, Check, Section, Severity};
use crate::text::{join_with_and, n0, plural};

/// The footer line while the sync check runs.
pub const SYNC_STATUS: &str = "Checking Steam for changes made outside Blackbird…";
/// The sync row's title, also what Dismiss removes.
pub const SYNC_CHECK_TITLE: &str = "Workshop sync";
/// The footer line while pulling.
pub const PULLING_STATUS: &str = "Pulling from the Workshop…";
/// Pull's confirmation heading.
pub const PULL_CONFIRM_TITLE: &str = "Replace this Workshop version's draft with the copy on Steam?";
/// Pull's confirmation button.
pub const PULL_CONFIRM_BUTTON: &str = "Replace draft";
/// When Steam didn't answer a pull.
pub const PULL_READ_FAILED: &str = "Couldn't read the Workshop item. Check that Steam is running, then try again.";

/// Pull's confirmation text for a Workshop version.
#[must_use]
pub fn pull_confirm_message(version_name: &str) -> String {
    format!(
        "The title, description, tags, visibility, thumbnail, and gallery of \u{201C}{version_name}\u{201D} are replaced with what's on Steam now. The changelog stays, and image files already on disk aren't touched."
    )
}

fn describe_tags(tags: &[String]) -> String {
    let mut sorted: Vec<&String> = tags.iter().collect();
    sorted.sort_by_key(|t| t.to_lowercase());
    sorted.iter().map(|t| t.as_str()).collect::<Vec<_>>().join(", ")
}

fn base_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// What differs between the draft as the dialog opened it and Steam's copy, in display order.
/// `local_thumbnail_exists` is whether the draft's thumbnail file is on disk.
#[must_use]
pub fn sync_differences(local: &WorkshopItem, remote: &RemoteItem, local_thumbnail_exists: bool) -> Vec<&'static str> {
    let mut differences = Vec::new();
    if local.title != remote.metadata.title {
        differences.push("title");
    }
    if local.description != remote.metadata.description {
        differences.push("description");
    }
    if describe_tags(&local.tag_list()) != describe_tags(&remote.metadata.tag_list()) {
        differences.push("tags");
    }
    if local.visibility() != remote.metadata.visibility() {
        differences.push("visibility");
    }
    if !remote.thumbnail_url.trim().is_empty() && (local.thumbnail.trim().is_empty() || !local_thumbnail_exists) {
        differences.push("thumbnail");
    }
    let local_images = local.preview_image_list();
    let local_names: Vec<String> = local_images.iter().map(|p| base_name(p).to_lowercase()).collect();
    let remote_images: Vec<_> = remote.additional_previews.iter().filter(|p| p.is_image()).collect();
    if remote_images.len() != local_images.len()
        || remote_images.iter().any(|p| {
            !p.original_file_name.trim().is_empty()
                && !local_names.contains(&base_name(&p.original_file_name).to_lowercase())
        })
    {
        differences.push("gallery");
    }
    differences
}

/// The "Workshop sync" info row, or `None` when Steam's copy matches.
#[must_use]
pub fn sync_row(local: &WorkshopItem, remote: &RemoteItem, local_thumbnail_exists: bool) -> Option<Check> {
    let differences = sync_differences(local, remote, local_thumbnail_exists);
    if differences.is_empty() {
        return None;
    }
    Some(Check {
        section: Some(Section::WorkshopSync),
        primary: Some(Action { label: "Pull from Workshop", kind: ActionKind::PullWorkshop }),
        secondary: Some(Action { label: "Dismiss", kind: ActionKind::DismissInfo(SYNC_CHECK_TITLE.to_owned()) }),
        ..Check::new(
            Severity::Info,
            SYNC_CHECK_TITLE,
            format!(
                "Steam has a different {}. Pull from Workshop to replace this draft with Steam's copy.",
                join_with_and(&differences)
            ),
        )
    })
}

/// A downloaded body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    /// The bytes.
    pub body: Vec<u8>,
    /// The `Content-Type` media type, if any.
    pub media_type: Option<String>,
}

/// GET over HTTP. [`UreqHttp`] is the real one; tests pass canned responses.
pub trait Http {
    /// Fetches `url`; a non-success status is an error. The error is one plain line.
    fn get(&self, url: &str) -> Result<HttpResponse, String>;
}

/// [`Http`] over `ureq`.
#[derive(Debug)]
pub struct UreqHttp {
    agent: ureq::Agent,
}

impl Default for UreqHttp {
    fn default() -> Self {
        let config = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(100))).build();
        Self { agent: config.into() }
    }
}

impl Http for UreqHttp {
    fn get(&self, url: &str) -> Result<HttpResponse, String> {
        let describe =
            |e: ureq::Error| format!("Steam's servers didn't answer. Check your connection and try again. ({e})");
        let mut response = self.agent.get(url).call().map_err(describe)?;
        let media_type = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .map(|v| v.split(';').next().unwrap_or(v).trim().to_owned());
        let body = response.body_mut().with_config().limit(64 * 1024 * 1024).read_to_vec().map_err(describe)?;
        Ok(HttpResponse { body, media_type })
    }
}

/// The images Pull from Workshop leaves the draft with.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PulledMedia {
    /// The thumbnail path: downloaded, the local one when its download failed, or empty when Steam has none.
    pub thumbnail: String,
    /// The gallery: downloaded, or the whole local gallery when any image failed.
    pub gallery: Vec<String>,
    /// One line per failed download.
    pub errors: Vec<String>,
    /// The local thumbnail was kept because its download failed.
    pub thumbnail_kept: bool,
    /// The local gallery was kept because a download failed.
    pub gallery_kept: bool,
}

/// Downloads the item's thumbnail and image previews into `media_folder`, never over an existing file. Steam
/// having none clears the local one; a failed download keeps the local thumbnail or the whole local gallery.
pub fn download_workshop_media(
    remote: &RemoteItem,
    media_folder: &Path,
    local_thumbnail: &str,
    local_gallery: &[String],
    http: &dyn Http,
) -> PulledMedia {
    let mut errors = Vec::new();
    let mut thumbnail = String::new();
    let mut thumbnail_kept = false;
    if !remote.thumbnail_url.trim().is_empty() {
        let path = download_image(&remote.thumbnail_url, "", media_folder, "thumbnail", &mut errors, http);
        thumbnail_kept = path.is_none();
        thumbnail = path.map_or_else(|| local_thumbnail.to_owned(), |p| p.to_string_lossy().into_owned());
    }

    let previews: Vec<_> =
        remote.additional_previews.iter().filter(|p| p.is_image() && !p.url.trim().is_empty()).collect();
    let mut gallery = Vec::new();
    for (i, preview) in previews.iter().enumerate() {
        let fallback = format!("preview_{:02}", i + 1);
        if let Some(path) =
            download_image(&preview.url, &preview.original_file_name, media_folder, &fallback, &mut errors, http)
        {
            gallery.push(path.to_string_lossy().into_owned());
        }
    }
    let gallery_kept = gallery.len() < previews.len();
    PulledMedia {
        thumbnail,
        gallery: if gallery_kept { local_gallery.to_vec() } else { gallery },
        errors,
        thumbnail_kept,
        gallery_kept,
    }
}

fn download_image(
    url: &str,
    original_file_name: &str,
    media_folder: &Path,
    fallback_name: &str,
    errors: &mut Vec<String>,
    http: &dyn Http,
) -> Option<PathBuf> {
    let label = if original_file_name.trim().is_empty() { fallback_name } else { original_file_name };
    let result = http.get(url).and_then(|response| {
        let extension = resolve_image_extension(url, original_file_name, response.media_type.as_deref());
        let stem = if original_file_name.trim().is_empty() {
            fallback_name.to_owned()
        } else {
            let name = base_name(original_file_name);
            name.rfind('.').map_or(name, |dot| &name[..dot]).to_owned()
        };
        let file_name = make_safe_file_name(&format!("{stem}{extension}"));
        save_without_overwrite(media_folder, &file_name, &response.body).map_err(|e| crate::text::describe_io(&e))
    });
    match result {
        Ok(path) => Some(path),
        Err(why) => {
            errors.push(format!("{label}: {why}"));
            None
        }
    }
}

/// Writes `bytes` as `file_name` in `folder`: an identical existing file is reused, a different one is never
/// overwritten (the new file gets a number).
pub fn save_without_overwrite(folder: &Path, file_name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let existing = folder.join(file_name);
    if existing.is_file() && fs::read(&existing)? == bytes {
        return Ok(existing);
    }
    let destination = files::unique_file_path(folder, file_name);
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&destination)?;
    file.write_all(bytes)?;
    Ok(destination)
}

/// The extension a downloaded image is saved with: the original file's, else the URL path's, else from the media
/// type (`.png`, `.gif`, otherwise `.jpg`). Always lowercase.
#[must_use]
pub fn resolve_image_extension(url: &str, original_file_name: &str, media_type: Option<&str>) -> String {
    let extension_of = |name: &str| name.rfind('.').map(|dot| name[dot..].to_ascii_lowercase()).unwrap_or_default();
    if is_workshop_image(original_file_name) {
        return extension_of(base_name(original_file_name));
    }
    if let Some(path) = url_path(url)
        && is_workshop_image(path)
    {
        return extension_of(base_name(path));
    }
    match media_type.map(str::to_ascii_lowercase).as_deref() {
        Some("image/png") => ".png",
        Some("image/gif") => ".gif",
        _ => ".jpg",
    }
    .to_owned()
}

/// An absolute URL's path (no query or fragment), or `None` when it isn't absolute.
fn url_path(url: &str) -> Option<&str> {
    let (scheme, rest) = url.split_once("://")?;
    if scheme.is_empty() || !scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) {
        return None;
    }
    let path_start = rest.find('/')?;
    let path = &rest[path_start..];
    Some(path.split(['?', '#']).next().unwrap_or(path))
}

/// Replaces characters Windows doesn't allow in a file name with `_`.
#[must_use]
pub fn make_safe_file_name(name: &str) -> String {
    name.chars().map(|c| if c < ' ' || "\"<>|:*?\\/".contains(c) { '_' } else { c }).collect()
}

/// The footer after a pull: a status, or an error with one line per failed image as its detail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PullMessage {
    /// Everything came down.
    Status(&'static str),
    /// Some images didn't.
    Error {
        /// The line.
        message: String,
        /// The failures, one per line.
        detail: String,
    },
}

/// What the footer says after a pull.
#[must_use]
pub fn pull_message(media: &PulledMedia) -> PullMessage {
    if media.errors.is_empty() {
        return PullMessage::Status("Pulled from the Workshop");
    }
    let kept = match (media.thumbnail_kept, media.gallery_kept) {
        (true, true) => "the thumbnail and gallery weren't changed",
        (true, false) => "the thumbnail wasn't changed",
        _ => "the gallery wasn't changed",
    };
    let n = media.errors.len();
    PullMessage::Error {
        message: format!(
            "Pulled from the Workshop, but {} image{} couldn't be downloaded, so {kept}.",
            n0(n),
            plural(n)
        ),
        detail: media.errors.join("\n"),
    }
}

/// Replaces the draft's pulled fields with Steam's copy: title, description, tags, visibility, thumbnail and
/// gallery. The changelog stays (C# `ApplyPulled`).
pub fn apply_pulled(draft: &mut WorkshopItem, remote: &WorkshopItem, media: &PulledMedia) {
    draft.title.clone_from(&remote.title);
    draft.description.clone_from(&remote.description);
    draft.set_tag_list(&remote.tag_list());
    draft.set_visibility(remote.visibility());
    draft.thumbnail.clone_from(&media.thumbnail);
    draft.set_preview_image_list(&media.gallery);
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
