//! The rows that follow the form as it's edited: thumbnail, title, description, changelog and gallery.

use std::io;
use std::path::Path;

use super::{
    Action, ActionKind, CHANGELOG_MAX_BYTES, Check, DESCRIPTION_MAX_BYTES, PREVIEW_MAX_BYTES, Section, Severity,
    TITLE_MAX_BYTES,
};
use crate::files::is_workshop_image;
use crate::text::n0;

/// What a check knows about an image file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileStat {
    /// Not there.
    Missing,
    /// There, this many bytes.
    Size(u64),
    /// There but unreadable: the plain sentence for why.
    Unreadable(String),
}

/// Looks at image files. [`FsProbe`] reads the disk; tests pass a map.
pub trait MediaProbe {
    /// The file's state.
    fn stat(&self, path: &str) -> FileStat;
}

/// The disk.
#[derive(Debug, Clone, Copy, Default)]
pub struct FsProbe;

impl MediaProbe for FsProbe {
    fn stat(&self, path: &str) -> FileStat {
        let path = Path::new(path);
        if !path.is_file() {
            return FileStat::Missing;
        }
        match std::fs::metadata(path) {
            Ok(meta) => FileStat::Size(meta.len()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => FileStat::Missing,
            Err(e) => FileStat::Unreadable(bb_fsops::text::describe_io(&e).to_owned()),
        }
    }
}

fn base_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn section_check(severity: Severity, title: &'static str, detail: String, section: Section) -> Check {
    Check { section: Some(section), ..Check::new(severity, title, detail) }
}

/// Steam rejects previews of 1 MB or more.
fn check_preview_size(path: &str, label: &str, probe: &dyn MediaProbe) -> Option<String> {
    match probe.stat(path) {
        FileStat::Size(len) if len >= PREVIEW_MAX_BYTES => Some(format!("{label} must be under 1 MB.")),
        FileStat::Size(_) => None,
        FileStat::Missing => Some(format!("{} isn't there any more.", base_name(path))),
        FileStat::Unreadable(why) => Some(format!("Couldn't read {}. {why}", base_name(path))),
    }
}

/// Why Steam would refuse this thumbnail, or `None`.
#[must_use]
pub fn validate_thumbnail(thumbnail: &str, probe: &dyn MediaProbe) -> Option<String> {
    if thumbnail.trim().is_empty() {
        return None;
    }
    if !is_workshop_image(thumbnail) {
        return Some("Use a PNG, JPG, or GIF for the thumbnail.".to_owned());
    }
    if probe.stat(thumbnail) == FileStat::Missing {
        return Some(format!("{} isn't there any more.", base_name(thumbnail)));
    }
    check_preview_size(thumbnail, "Thumbnail", probe)
}

/// Why Steam would refuse this gallery image, or `None`.
#[must_use]
pub fn validate_preview_image(image: &str, probe: &dyn MediaProbe) -> Option<String> {
    if image.trim().is_empty() {
        return None;
    }
    let name = base_name(image);
    if !is_workshop_image(image) {
        return Some(format!("{name} isn't a PNG, JPG, or GIF."));
    }
    if probe.stat(image) == FileStat::Missing {
        return Some(format!("{name} isn't there any more."));
    }
    check_preview_size(image, &format!("Gallery image {name}"), probe)
}

/// No thumbnail warns; one Steam can't take blocks (it fails the whole upload); a good one has no row.
#[must_use]
pub fn thumbnail_check(thumbnail: &str, probe: &dyn MediaProbe) -> Option<Check> {
    if thumbnail.trim().is_empty() {
        return Some(section_check(
            Severity::Warning,
            "Thumbnail",
            "No thumbnail set. The Workshop shows a placeholder.".to_owned(),
            Section::Thumbnail,
        ));
    }
    validate_thumbnail(thumbnail, probe).map(|e| section_check(Severity::Blocker, "Thumbnail", e, Section::Thumbnail))
}

fn over_limit(what: &str, bytes: usize, limit: usize) -> String {
    format!(
        "{what} is {} bytes. Steam allows {} (accented letters and symbols take more than one).",
        n0(bytes),
        n0(limit)
    )
}

/// A title is required and at most [`TITLE_MAX_BYTES`] UTF-8 bytes.
#[must_use]
pub fn title_check(title: &str) -> Option<Check> {
    if title.trim().is_empty() {
        return Some(section_check(
            Severity::Blocker,
            "Title",
            "Workshop title is required.".to_owned(),
            Section::Title,
        ));
    }
    (title.len() > TITLE_MAX_BYTES).then(|| {
        section_check(
            Severity::Blocker,
            "Title",
            over_limit("Workshop title", title.len(), TITLE_MAX_BYTES),
            Section::Title,
        )
    })
}

/// An empty description warns; one over [`DESCRIPTION_MAX_BYTES`] UTF-8 bytes blocks.
#[must_use]
pub fn description_check(description: &str) -> Option<Check> {
    if description.trim().is_empty() {
        return Some(section_check(
            Severity::Warning,
            "Description",
            "Workshop description is empty.".to_owned(),
            Section::Description,
        ));
    }
    (description.len() > DESCRIPTION_MAX_BYTES).then(|| {
        section_check(
            Severity::Blocker,
            "Description",
            over_limit("Workshop description", description.len(), DESCRIPTION_MAX_BYTES),
            Section::Description,
        )
    })
}

/// A changelog over [`CHANGELOG_MAX_BYTES`] UTF-8 bytes blocks.
#[must_use]
pub fn changelog_check(changelog: &str) -> Option<Check> {
    (changelog.len() > CHANGELOG_MAX_BYTES).then(|| {
        section_check(
            Severity::Blocker,
            "Changelog",
            over_limit("Upload changelog", changelog.len(), CHANGELOG_MAX_BYTES),
            Section::Changelog,
        )
    })
}

/// One blocker listing every gallery image Steam would reject, one per line.
#[must_use]
pub fn gallery_check<S: AsRef<str>>(images: &[S], probe: &dyn MediaProbe) -> Option<Check> {
    let errors: Vec<String> = images.iter().filter_map(|i| validate_preview_image(i.as_ref(), probe)).collect();
    (!errors.is_empty())
        .then(|| section_check(Severity::Blocker, "Gallery images", errors.join("\n"), Section::Gallery))
}

/// The form fields the section rows read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FormFields {
    /// Title.
    pub title: String,
    /// Description.
    pub description: String,
    /// Thumbnail path.
    pub thumbnail: String,
    /// Changelog.
    pub changelog: String,
    /// Gallery paths.
    pub gallery: Vec<String>,
}

/// Every section row for the form, in the order the dialog refreshes them (thumbnail, title, description,
/// changelog, gallery).
#[must_use]
pub fn section_checks(form: &FormFields, probe: &dyn MediaProbe) -> Vec<Check> {
    [
        thumbnail_check(&form.thumbnail, probe),
        title_check(&form.title),
        description_check(&form.description),
        changelog_check(&form.changelog),
        gallery_check(&form.gallery, probe),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The draft's files changed under it: publishing waits until the user has said whose to keep.
#[must_use]
pub fn changed_outside_check() -> Check {
    Check {
        primary: Some(Action { label: "Keep my changes", kind: ActionKind::KeepDraft }),
        secondary: Some(Action { label: "Load from disk", kind: ActionKind::LoadDraft }),
        ..section_check(
            Severity::Blocker,
            "Workshop draft",
            "The saved draft was changed outside Publish, so your changes aren't saved.".into(),
            Section::Draft,
        )
    }
}

/// Replaces the row for `section` in `checks`, keeping at most one per section and its position (C#
/// `ReplaceSectionCheck`). Returns whether anything changed.
pub fn replace_section_check(checks: &mut Vec<Check>, section: Section, new: Option<Check>) -> bool {
    let mut index = None;
    let mut changed = false;
    for i in (0..checks.len()).rev() {
        if checks[i].section != Some(section) {
            continue;
        }
        if let Some(later) = index {
            checks.remove(later);
            changed = true;
        }
        index = Some(i);
    }
    match (index, new) {
        (None, Some(new)) => checks.push(new),
        (None, None) => return changed,
        (Some(i), None) => {
            checks.remove(i);
        }
        (Some(i), Some(new)) => {
            if checks[i] == new {
                return changed;
            }
            checks[i] = new;
        }
    }
    true
}
