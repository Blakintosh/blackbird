//! The Publish dialog's derived text and rules (C# `PublishDialogViewModel`): the banner, the counters, the tags
//! and visibility choices, and the Workshop version names. Pure.

use crate::model::{Profile, Visibility, WorkshopItem};
use crate::preflight::{Check, LocalTime, Section, Severity};
use crate::text::{n0, plural};

/// The Workshop's tags, in the order the form lists them.
pub const WORKSHOP_TAGS: [&str; 18] = [
    "Animation",
    "Audio",
    "Character",
    "Map",
    "Mod",
    "Mode",
    "Model",
    "Multiplayer",
    "Scorestreak",
    "Skin",
    "Specialist",
    "Texture",
    "UI",
    "Vehicle",
    "Visual Effect",
    "Weapon",
    "WIP",
    "Zombies",
];

/// The Visibility menu, in order.
pub const VISIBILITY_OPTIONS: [(&str, Visibility); 4] = [
    ("Private", Visibility::Private),
    ("Friends only", Visibility::FriendsOnly),
    ("Unlisted", Visibility::Unlisted),
    ("Public", Visibility::Public),
];

/// A Workshop version's name is at most this long.
pub const VERSION_NAME_MAX: usize = 40;

/// The footer line while the draft is untouched.
pub const DRAFT_HINT: &str = "Edits save as a draft automatically";
/// The footer line while an edit waits for the autosave.
pub const UNSAVED: &str = "Unsaved changes";
/// The footer's words while Steam has the files.
pub const SAVES_AFTER_UPLOAD: &str = "Changes save when Steam finishes with the upload";

/// The visibility's menu label.
#[must_use]
pub fn visibility_label(visibility: Visibility) -> &'static str {
    VISIBILITY_OPTIONS.iter().find(|(_, v)| *v == visibility).map_or("Private", |(label, _)| label)
}

/// The banner's colour and glyph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BannerLevel {
    Blocker,
    Warning,
    Info,
    Ok,
}

/// The preflight banner, derived from its rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Banner {
    pub level: BannerLevel,
    /// "Can't publish · 2 issues to fix · 1 warning".
    pub summary: String,
    pub blockers: usize,
}

/// The banner for `checks`.
#[must_use]
pub fn banner(checks: &[Check]) -> Banner {
    let count = |s: Severity| checks.iter().filter(|c| c.severity == s).count();
    let (blockers, warnings, info) = (count(Severity::Blocker), count(Severity::Warning), count(Severity::Info));
    let level = if blockers > 0 {
        BannerLevel::Blocker
    } else if info > 0 {
        BannerLevel::Info
    } else if warnings > 0 {
        BannerLevel::Warning
    } else {
        BannerLevel::Ok
    };
    let mut parts = vec![if blockers > 0 { "Can't publish".to_owned() } else { "Ready to publish".to_owned() }];
    if blockers > 0 {
        parts.push(format!("{} issue{} to fix", n0(blockers), plural(blockers)));
    }
    if warnings > 0 {
        parts.push(format!("{} warning{}", n0(warnings), plural(warnings)));
    }
    if info > 0 {
        parts.push(format!("{} item{} to review", n0(info), plural(info)));
    }
    Banner { level, summary: parts.join(" \u{00B7} "), blockers }
}

/// Whether the row shows without opening the banner's details: it blocks, needs a look, or is a missing Prepare for
/// publish. A field's problem shows by its field instead.
#[must_use]
pub fn stands_out(check: &Check) -> bool {
    match (check.section, check.severity) {
        (Some(section), _) if section.is_field() => false,
        (_, Severity::Blocker | Severity::Info) => true,
        (Some(Section::PublishPrep), Severity::Warning) => true,
        _ => false,
    }
}

/// The problem shown by a form field, if it has one.
#[must_use]
pub fn section_problem(checks: &[Check], section: Section) -> Option<&Check> {
    checks.iter().filter(|c| c.section == Some(section) && c.severity >= Severity::Warning).max_by_key(|c| c.severity)
}

/// The UTF-8 byte counter under the description and changelog: "1,234 of 8,000 bytes".
#[must_use]
pub fn byte_count(text: &str, max: usize) -> String {
    format!("{} of {} bytes", n0(text.len()), n0(max))
}

/// "3 selected".
#[must_use]
pub fn tags_selected(count: usize) -> String {
    format!("{} selected", n0(count))
}

/// "4 images".
#[must_use]
pub fn image_count(count: usize) -> String {
    format!("{} image{}", n0(count), plural(count))
}

/// Under the version picker: "New Workshop item" or "Workshop ID 123".
#[must_use]
pub fn workshop_id_label(item: &WorkshopItem) -> String {
    if item.publisher_id.trim().is_empty() {
        "New Workshop item".into()
    } else {
        format!("Workshop ID {}", item.publisher_id)
    }
}

/// The primary button while editing.
#[must_use]
pub fn publish_verb(item: &WorkshopItem) -> &'static str {
    if item.publisher_id.trim().is_empty() { "Create Workshop item" } else { "Publish update" }
}

/// "Castle · Map · 1.2 GB on disk", skipping blanks.
#[must_use]
pub fn header_subtitle(parts: &[&str]) -> String {
    parts.iter().filter(|p| !p.trim().is_empty()).copied().collect::<Vec<_>>().join(" \u{00B7} ")
}

fn name_taken(profiles: &[Profile], name: &str, except_id: Option<&str>) -> bool {
    profiles
        .iter()
        .any(|p| !except_id.is_some_and(|id| p.id.eq_ignore_ascii_case(id)) && p.name.eq_ignore_ascii_case(name))
}

/// Why `name` can't name a Workshop version, or `None` when it can. `renaming` is the version being renamed.
#[must_use]
pub fn validate_version_name(name: &str, profiles: &[Profile], renaming: Option<&str>) -> Option<String> {
    let name = name.trim();
    if name.is_empty() {
        return Some("Enter a name.".into());
    }
    if name.chars().count() > VERSION_NAME_MAX {
        return Some(format!("Use {VERSION_NAME_MAX} characters or fewer."));
    }
    name_taken(profiles, name, renaming).then(|| "Another Workshop version already has this name.".into())
}

/// `base`, else `base 2`, `base 3`… until no version has it.
#[must_use]
pub fn unique_version_name(base: &str, profiles: &[Profile]) -> String {
    let candidate = if base.trim().is_empty() { "Version" } else { base.trim() };
    if !name_taken(profiles, candidate, None) {
        return candidate.to_owned();
    }
    let mut suffix = 2;
    while name_taken(profiles, &format!("{candidate} {suffix}"), None) {
        suffix += 1;
    }
    format!("{candidate} {suffix}")
}

/// New version…'s suggested name: "Canary", else "Version".
#[must_use]
pub fn default_new_version_name(profiles: &[Profile]) -> String {
    let base = if name_taken(profiles, "Canary", None) { "Version" } else { "Canary" };
    unique_version_name(base, profiles)
}

/// Duplicate…'s suggested name: "<name> copy".
#[must_use]
pub fn default_duplicate_name(selected: &str, profiles: &[Profile]) -> String {
    unique_version_name(&format!("{selected} copy"), profiles)
}

/// The local date and time in a settings timestamp (`2026-06-02T22:46:18.99+01:00`, written from `DateTime.Now`).
#[must_use]
pub fn local_time_of(text: &str) -> Option<LocalTime> {
    let b = text.as_bytes();
    let num = |r: std::ops::Range<usize>| -> Option<u32> { std::str::from_utf8(b.get(r)?).ok()?.parse().ok() };
    if b.get(4) != Some(&b'-') || b.get(10) != Some(&b'T') {
        return None;
    }
    Some(LocalTime {
        year: i32::try_from(num(0..4)?).ok()?,
        month: u8::try_from(num(5..7)?).ok()?,
        day: u8::try_from(num(8..10)?).ok()?,
        hour: u8::try_from(num(11..13)?).ok()?,
        minute: u8::try_from(num(14..16)?).ok()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(severity: Severity, section: Option<Section>) -> Check {
        Check { severity, title: "T", detail: String::new(), tooltip: None, section, primary: None, secondary: None }
    }

    fn profile(id: &str, name: &str) -> Profile {
        Profile { id: id.into(), name: name.into(), workshop_json: None }
    }

    #[test]
    fn the_banner_counts_everything_and_shows_what_needs_you() {
        let b =
            banner(&[check(Severity::Blocker, None), check(Severity::Blocker, None), check(Severity::Warning, None)]);
        assert_eq!(b.summary, "Can't publish \u{00B7} 2 issues to fix \u{00B7} 1 warning");
        assert_eq!(b.level, BannerLevel::Blocker);
        let b = banner(&[check(Severity::Warning, Some(Section::Thumbnail))]);
        assert_eq!(b.summary, "Ready to publish \u{00B7} 1 warning");
        assert!(!stands_out(&check(Severity::Blocker, Some(Section::Title))), "shown by the field");
        assert!(stands_out(&check(Severity::Warning, Some(Section::PublishPrep))));
        assert!(!stands_out(&check(Severity::Warning, None)));
        assert_eq!(banner(&[check(Severity::Info, None)]).level, BannerLevel::Info);
        assert_eq!(banner(&[]).summary, "Ready to publish");
        let title = [check(Severity::Warning, Some(Section::Title)), check(Severity::Blocker, Some(Section::Title))];
        assert_eq!(section_problem(&title, Section::Title).map(|c| c.severity), Some(Severity::Blocker));
    }

    #[test]
    fn bb_ws_05_version_names() {
        let profiles = vec![profile("stable", "Stable"), profile("canary", "Canary")];
        assert_eq!(validate_version_name("  ", &profiles, None).as_deref(), Some("Enter a name."));
        assert_eq!(
            validate_version_name("stable", &profiles, None).as_deref(),
            Some("Another Workshop version already has this name.")
        );
        assert_eq!(validate_version_name("Stable", &profiles, Some("stable")), None);
        assert_eq!(
            validate_version_name(&"x".repeat(41), &profiles, None).as_deref(),
            Some("Use 40 characters or fewer.")
        );
        assert_eq!(default_new_version_name(&profiles), "Version");
        assert_eq!(default_new_version_name(&profiles[..1]), "Canary");
        assert_eq!(default_duplicate_name("Stable", &profiles), "Stable copy");
        assert_eq!(unique_version_name("Canary", &profiles), "Canary 2");
    }

    #[test]
    fn bb_ws_07_counters_and_labels() {
        assert_eq!(byte_count("é", 8000), "2 of 8,000 bytes");
        assert_eq!(image_count(1), "1 image");
        assert_eq!(header_subtitle(&["Castle", "Map", ""]), "Castle \u{00B7} Map");
        let mut item = WorkshopItem::default();
        assert_eq!(publish_verb(&item), "Create Workshop item");
        item.publisher_id = "42".into();
        assert_eq!(workshop_id_label(&item), "Workshop ID 42");
        assert_eq!(
            local_time_of("2026-06-02T22:46:18.9961828+01:00"),
            Some(LocalTime { year: 2026, month: 6, day: 2, hour: 22, minute: 46 })
        );
    }
}
