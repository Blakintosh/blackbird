//! Small pure helpers both updaters share: version order, release-notes previews, list joins, sizes and the
//! `updates.log` line format.

use std::cmp::Ordering;

use chrono::{DateTime, Local, Utc};

/// Semantic Version order, as the C# `Updater.CompareVersions`: 0.9.1 > 0.9.0 > 0.9.0-beta.2 > 0.9.0-beta.1. A
/// leading `v` and build metadata are ignored, and a core part that isn't a number counts as 0.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let (core_a, pre_a) = parse_version(a);
    let (core_b, pre_b) = parse_version(b);
    for i in 0..3 {
        if core_a[i] != core_b[i] {
            return core_a[i].cmp(&core_b[i]);
        }
    }
    if pre_a.is_empty() || pre_b.is_empty() {
        // No pre-release ranks above any pre-release.
        return pre_a.is_empty().cmp(&pre_b.is_empty());
    }
    for (x, y) in pre_a.iter().zip(&pre_b) {
        let order = match (x.parse::<i32>(), y.parse::<i32>()) {
            (Ok(nx), Ok(ny)) => nx.cmp(&ny),
            (Ok(_), Err(_)) => Ordering::Less,
            (Err(_), Ok(_)) => Ordering::Greater,
            (Err(_), Err(_)) => x.as_bytes().cmp(y.as_bytes()),
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    pre_a.len().cmp(&pre_b.len())
}

fn parse_version(text: &str) -> ([i32; 3], Vec<&str>) {
    let mut clean = text.trim().trim_start_matches(['v', 'V']);
    if let Some(plus) = clean.find('+') {
        clean = &clean[..plus];
    }
    let (core, pre) = match clean.find('-') {
        Some(dash) => (&clean[..dash], clean[dash + 1..].split('.').collect()),
        None => (clean, Vec::new()),
    };
    let mut numbers = [0; 3];
    for (slot, part) in numbers.iter_mut().zip(core.split('.')) {
        *slot = part.parse().unwrap_or(0);
    }
    (numbers, pre)
}

/// Which updater's notes preview: they differ in how many lines they keep and whether `#` lines are dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotesStyle {
    /// Blackbird's own update: four lines; a heading loses its `#`s but stays.
    App,
    /// A component's update: three lines; headings are dropped (they repeat the version).
    Component,
}

/// The release notes' first few lines, with the Markdown taken out. None when nothing is left.
pub fn notes_preview(body: Option<&str>, style: NotesStyle) -> Option<String> {
    let body = body?;
    if body.trim().is_empty() {
        return None;
    }
    let take = match style {
        NotesStyle::App => 4,
        NotesStyle::Component => 3,
    };
    let lines: Vec<String> = body
        .replace("\r\n", "\n")
        .split('\n')
        .map(str::trim)
        .filter(|l| style == NotesStyle::App || !l.starts_with('#'))
        .map(|l| strip_links(l).replace("**", "").replace("__", "").replace('`', ""))
        .map(|l| strip_list_marker(&l))
        .filter(|l| !l.is_empty())
        .take(take)
        .collect();
    if lines.is_empty() { None } else { Some(lines.join("\n")) }
}

/// `\[([^\]]*)\]\([^)]*\)` → `$1`: a Markdown link becomes its text.
fn strip_links(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let matched = after.find(']').and_then(|close| {
            let tail = &after[close + 1..];
            let inner = tail.strip_prefix('(')?;
            let end = inner.find(')')?;
            Some((close, close + 1 + 1 + end + 1))
        });
        match matched {
            Some((close, consumed)) => {
                out.push_str(&rest[..open]);
                out.push_str(&after[..close]);
                rest = &after[consumed..];
            }
            None => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// `^(#+|[-*+]|\d+\.)\s+`: a heading's `#`s go, a list marker becomes `• `.
fn strip_list_marker(line: &str) -> String {
    let bytes = line.as_bytes();
    let marker_end = if line.starts_with('#') {
        Some(line.len() - line.trim_start_matches('#').len())
    } else if matches!(bytes.first(), Some(b'-' | b'*' | b'+')) {
        Some(1)
    } else {
        let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        (digits > 0 && bytes.get(digits) == Some(&b'.')).then_some(digits + 1)
    };
    let Some(end) = marker_end else { return line.to_string() };
    let rest = &line[end..];
    let body = rest.trim_start();
    if body.len() == rest.len() {
        return line.to_string();
    }
    if line.starts_with('#') { body.to_string() } else { format!("• {body}") }
}

/// "A", "A and B", "A, B and C".
pub fn join_and<S: AsRef<str>>(parts: &[S]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.as_ref().to_string(),
        [init @ .., last] => {
            let head: Vec<&str> = init.iter().map(AsRef::as_ref).collect();
            format!("{} and {}", head.join(", "), last.as_ref())
        }
    }
}

/// The first letter in upper case.
pub fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A bundle path as the zip and the specs compare it: `/` separators, no leading `/`.
pub fn normalize_bundle_path(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches('/').to_string()
}

/// Bytes as megabytes with one decimal (`0.0`, midpoints away from zero as .NET formats them).
pub fn megabytes(bytes: u64) -> String {
    const MB: u128 = 1_048_576;
    let tenths = (u128::from(bytes) * 20 + MB) / (2 * MB);
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// `DateTime.UtcNow.ToString("o")`: `2026-10-16T09:41:00.0000000Z`.
pub fn round_trip_utc(at: DateTime<Utc>) -> String {
    format!("{}.{:07}Z", at.format("%Y-%m-%dT%H:%M:%S"), at.timestamp_subsec_nanos() / 100)
}

/// One `updates.log` line (without the newline): `[yyyy-MM-dd HH:mm:ss] <who>: <message>`, in local time.
pub fn log_line(at: DateTime<Local>, who: &str, message: &str) -> String {
    format!("[{}] {who}: {message}", at.format("%Y-%m-%d %H:%M:%S"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn bb_comp_07_semver_order() {
        use Ordering::*;
        let cases = [
            ("0.9.1", "0.9.0", Greater),
            ("0.9.0", "0.9.0-beta.2", Greater),
            ("0.9.0-beta.2", "0.9.0-beta.1", Greater),
            ("v1.2.3", "1.2.3", Equal),
            ("1.2.3+abc", "1.2.3", Equal),
            ("1.0.0-alpha", "1.0.0-alpha.1", Less),
            ("1.0.0-1", "1.0.0-alpha", Less),
            ("1.0.0-beta", "1.0.0-alpha", Greater),
            ("1.10.0", "1.9.9", Greater),
            ("1.x", "1.0.0", Equal),
            ("2", "1.9", Greater),
        ];
        for (a, b, want) in cases {
            assert_eq!(compare_versions(a, b), want, "{a} vs {b}");
        }
    }

    #[test]
    fn bb_comp_07_notes_preview_component() {
        let body = "## Dragon 1.0.1\r\n\r\n- Fixes **stock** carry for [sounds](https://x/y).\n* Faster `link`\n1. Third\n+ Fourth";
        assert_eq!(
            notes_preview(Some(body), NotesStyle::Component).as_deref(),
            Some("• Fixes stock carry for sounds.\n• Faster link\n• Third")
        );
        assert_eq!(notes_preview(Some("  \n "), NotesStyle::Component), None);
        assert_eq!(notes_preview(Some("# only a heading"), NotesStyle::Component), None);
        assert_eq!(notes_preview(None, NotesStyle::Component), None);
    }

    #[test]
    fn bb_upd_01_notes_preview_app_keeps_headings_and_four_lines() {
        let body = "# Blackbird 1.2\nOne\n-Two\n- Three\n__Four__\nFive";
        assert_eq!(notes_preview(Some(body), NotesStyle::App).as_deref(), Some("Blackbird 1.2\nOne\n-Two\n• Three"));
    }

    #[test]
    fn links_that_dont_close_are_left_alone() {
        assert_eq!(strip_links("a [b] (c) [d](e) [f](g"), "a [b] (c) d [f](g");
        assert_eq!(strip_links("[[x](y)"), "[x");
    }

    #[test]
    fn joins_megabytes_and_stamps() {
        assert_eq!(join_and(&["A"]), "A");
        assert_eq!(join_and(&["A", "B", "C"]), "A, B and C");
        assert_eq!(megabytes(262_144), "0.3");
        assert_eq!(megabytes(0), "0.0");
        assert_eq!(megabytes(5 * 1_048_576 + 10), "5.0");
        let at = Utc.with_ymd_and_hms(2026, 10, 16, 9, 41, 0).single().unwrap();
        assert_eq!(round_trip_utc(at), "2026-10-16T09:41:00.0000000Z");
    }

    #[test]
    fn bb_comp_16_log_line_format() {
        let at = Local.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).single().unwrap();
        assert_eq!(log_line(at, "Components", "Dragon: hi"), "[2026-01-02 03:04:05] Components: Dragon: hi");
    }
}
