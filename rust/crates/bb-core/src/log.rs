//! Build output: BO3 `^N` colour codes, line severity, and the append-only store the log view reads.
//!
//! Ported from `Models/BuildLogCodes.cs`, `ViewModels/BuildLog.cs` and `Views/ColoredLogView.axaml.cs`.
//! Appending costs the same per line however long the log is (BB-LOG-03): lines are parsed once, colour runs are
//! recorded once, and the active filter's index grows incrementally.

use std::ops::Range;

/// A `^1`–`^7` colour. `^0`, `^8` and `^9` reset to the default text colour and have no variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LogColor {
    C1,
    C2,
    C3,
    C4,
    C5,
    C6,
    C7,
}

impl LogColor {
    fn from_code(code: u8) -> Option<LogColor> {
        match code {
            b'1' => Some(LogColor::C1),
            b'2' => Some(LogColor::C2),
            b'3' => Some(LogColor::C3),
            b'4' => Some(LogColor::C4),
            b'5' => Some(LogColor::C5),
            b'6' => Some(LogColor::C6),
            b'7' => Some(LogColor::C7),
            _ => None,
        }
    }
}

/// True for the digit after a `^` that makes a colour code.
pub fn is_color_code(c: u8) -> bool {
    c.is_ascii_digit()
}

/// BB-LOG-02: a line with `^1` is an error.
pub fn is_error(line: &str) -> bool {
    line.contains("^1")
}

/// BB-LOG-02: a `^3` line that isn't also an error. A line counts once, as its worst.
pub fn is_warning(line: &str) -> bool {
    !is_error(line) && line.contains("^3")
}

/// BB-LOG-01: `raw` without its colour codes.
pub fn strip(raw: &str) -> String {
    if !raw.contains('^') {
        return raw.to_string();
    }
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    let mut start = 0;
    while i < bytes.len() {
        if bytes[i] == b'^' && i + 1 < bytes.len() && is_color_code(bytes[i + 1]) {
            out.push_str(&raw[start..i]);
            i += 2;
            start = i;
        } else {
            i += 1;
        }
    }
    out.push_str(&raw[start..]);
    out
}

/// A coloured span within one line's stripped text (byte offsets).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub start: u32,
    pub end: u32,
    pub color: LogColor,
}

/// One complete line, stripped of codes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    text: Range<u32>,
    runs: Range<u32>,
    pub is_error: bool,
    pub is_warning: bool,
    /// Names the project the lines after it are about ("2 of 3 · zm_b").
    is_section: bool,
}

/// The line that opens a project's part of a batch's log.
pub fn section_line(index: usize, count: usize, name: &str) -> String {
    format!("{index} of {count} · {name}")
}

fn is_section(raw: &str) -> bool {
    let number = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    raw.strip_prefix("^5")
        .and_then(|r| r.split_once(" · "))
        .and_then(|(position, _)| position.split_once(" of "))
        .is_some_and(|(index, count)| number(index) && number(count))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Severity {
    #[default]
    All,
    Errors,
    Warnings,
}

/// What the view shows: a severity filter and a case-insensitive find query.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub severity: Severity,
    pub query: String,
}

impl Filter {
    pub fn is_active(&self) -> bool {
        self.severity != Severity::All || !self.query.is_empty()
    }
}

/// The append-only log. Lines are parsed once on append; the visible index follows the filter incrementally.
#[derive(Clone, Debug, Default)]
pub struct LogStore {
    text: String,
    lines: Vec<Line>,
    runs: Vec<Run>,
    errors: usize,
    warnings: usize,
    /// The incomplete last line, held back until its newline arrives (shown provisionally).
    pending: String,
    filter: Filter,
    query_lower: String,
    visible: Vec<u32>,
    /// The section the lines are in, until a line in it is shown: a filtered log names the project of its matches.
    section: Option<u32>,
    /// How many of the visible lines are there only to name a section.
    headings: usize,
    /// The most characters a complete line has.
    longest: usize,
}

impl LogStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Loads a whole saved log (BB-LOG-08 does this off the UI thread, then swaps the store in).
    pub fn from_text(text: &str) -> Self {
        let mut store = Self::new();
        store.append(text);
        store
    }

    /// Appends a chunk of raw output. A chunk may end mid-line, or between the CR and LF of a CRLF.
    pub fn append(&mut self, chunk: &str) {
        if chunk.is_empty() {
            return;
        }
        let mut buffer = std::mem::take(&mut self.pending);
        buffer.push_str(chunk);
        let bytes = buffer.as_bytes();
        let mut line_start = 0;
        let mut i = 0;
        while i < bytes.len() {
            let c = bytes[i];
            if c != b'\n' && c != b'\r' {
                i += 1;
                continue;
            }
            // A CR at the very end may be the first half of a CRLF split across chunks.
            if c == b'\r' && i == bytes.len() - 1 {
                break;
            }
            self.push_line(&buffer[line_start..i]);
            if c == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
                i += 1;
            }
            i += 1;
            line_start = i;
        }
        self.pending = buffer[line_start..].to_string();
    }

    fn push_line(&mut self, raw: &str) {
        let is_error = is_error(raw);
        let is_warning = !is_error && raw.contains("^3");
        let text_start = self.text.len() as u32;
        let runs_start = self.runs.len() as u32;
        let bytes = raw.as_bytes();
        let mut color: Option<LogColor> = None;
        let mut span_start = self.text.len();
        let mut i = 0;
        let mut seg_start = 0;
        while i < bytes.len() {
            if bytes[i] == b'^' && i + 1 < bytes.len() && is_color_code(bytes[i + 1]) {
                self.text.push_str(&raw[seg_start..i]);
                if let Some(c) = color
                    && self.text.len() > span_start
                {
                    self.runs.push(Run {
                        start: span_start as u32 - text_start,
                        end: self.text.len() as u32 - text_start,
                        color: c,
                    });
                }
                color = LogColor::from_code(bytes[i + 1]);
                span_start = self.text.len();
                i += 2;
                seg_start = i;
            } else {
                i += 1;
            }
        }
        self.text.push_str(&raw[seg_start..]);
        if let Some(c) = color
            && self.text.len() > span_start
        {
            self.runs.push(Run {
                start: span_start as u32 - text_start,
                end: self.text.len() as u32 - text_start,
                color: c,
            });
        }
        self.longest = self.longest.max(self.text[text_start as usize..].chars().count());
        let index = self.lines.len() as u32;
        self.lines.push(Line {
            text: text_start..self.text.len() as u32,
            runs: runs_start..self.runs.len() as u32,
            is_error,
            is_warning,
            is_section: is_section(raw),
        });
        self.errors += usize::from(is_error);
        self.warnings += usize::from(is_warning);
        self.show(index);
    }

    /// Adds a line to the shown ones when it passes the filter, after the heading of the section it is in.
    fn show(&mut self, index: u32) {
        let passes = self.passes(index as usize);
        if self.lines[index as usize].is_section {
            self.section = (!passes).then_some(index);
        }
        if passes {
            if let Some(heading) = self.section.take() {
                self.visible.push(heading);
                self.headings += 1;
            }
            self.visible.push(index);
        }
    }

    /// Whether the filter lets a line through. The line named by a shown row may be there only as a heading.
    pub fn passes(&self, index: usize) -> bool {
        let line = &self.lines[index];
        let severity_ok = match self.filter.severity {
            Severity::All => true,
            Severity::Errors => line.is_error,
            Severity::Warnings => line.is_warning,
        };
        severity_ok && (self.query_lower.is_empty() || contains_ignore_case(self.line_text(index), &self.query_lower))
    }

    /// Re-filters every line, about 0.1 ms for each thousand: typing debounces it (BB-LOG-05).
    pub fn set_filter(&mut self, filter: Filter) {
        if filter == self.filter {
            return;
        }
        self.query_lower = filter.query.to_lowercase();
        self.filter = filter;
        self.visible.clear();
        (self.section, self.headings) = (None, 0);
        for index in 0..self.lines.len() {
            self.show(index as u32);
        }
    }

    pub fn filter(&self) -> &Filter {
        &self.filter
    }

    /// Complete lines in the log.
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Lines the view shows under the current filter, in order.
    pub fn visible(&self) -> &[u32] {
        &self.visible
    }

    pub fn line(&self, index: usize) -> Option<&Line> {
        self.lines.get(index)
    }

    /// Stripped text of a complete line.
    pub fn line_text(&self, index: usize) -> &str {
        self.lines.get(index).map(|l| &self.text[l.text.start as usize..l.text.end as usize]).unwrap_or("")
    }

    pub fn line_runs(&self, index: usize) -> &[Run] {
        self.lines.get(index).map(|l| &self.runs[l.runs.start as usize..l.runs.end as usize]).unwrap_or(&[])
    }

    /// The most characters a line has, whether or not the filter shows it.
    pub fn longest(&self) -> usize {
        self.longest.max(self.pending_raw().chars().count())
    }

    /// The incomplete last line without its codes, if any.
    pub fn pending_text(&self) -> String {
        strip(self.pending.trim_end_matches('\r'))
    }

    pub fn pending_raw(&self) -> &str {
        self.pending.trim_end_matches('\r')
    }

    fn pending_info(&self) -> (bool, bool, bool) {
        let raw = self.pending_raw();
        if raw.is_empty() {
            return (false, false, false);
        }
        let err = is_error(raw);
        let warn = is_warning(raw);
        let severity_ok = match self.filter.severity {
            Severity::All => true,
            Severity::Errors => err,
            Severity::Warnings => warn,
        };
        let visible =
            severity_ok && (self.query_lower.is_empty() || contains_ignore_case(&strip(raw), &self.query_lower));
        (err, warn, visible)
    }

    /// Error lines, counting the pending line (the chips show this).
    pub fn errors(&self) -> usize {
        self.errors + usize::from(self.pending_info().0)
    }

    pub fn warnings(&self) -> usize {
        self.warnings + usize::from(self.pending_info().1)
    }

    /// Total lines, counting a non-empty pending line.
    pub fn total(&self) -> usize {
        self.lines.len() + usize::from(!self.pending_raw().is_empty())
    }

    pub fn visible_total(&self) -> usize {
        self.visible.len() + usize::from(self.pending_info().2)
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.pending_raw().is_empty()
    }

    /// The whole log with codes removed, for copy and export.
    pub fn plain_text(&self) -> String {
        let mut out = String::with_capacity(self.text.len() + self.lines.len());
        for i in 0..self.lines.len() {
            if i > 0 {
                out.push('\n');
            }
            out.push_str(self.line_text(i));
        }
        let pending = self.pending_text();
        if !pending.is_empty() {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&pending);
        }
        out
    }

    /// Only the error or warning lines, for "Copy errors" / "Copy warnings".
    pub fn lines_where(&self, severity: Severity) -> String {
        (0..self.lines.len())
            .filter(|&i| match severity {
                Severity::All => true,
                Severity::Errors => self.lines[i].is_error,
                Severity::Warnings => self.lines[i].is_warning,
            })
            .map(|i| self.line_text(i))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The chips and the summary line, exactly as the C# view words them.
    pub fn summary(&self) -> LogSummary {
        let total = self.total();
        LogSummary {
            errors: format_count(self.errors(), "error"),
            warnings: format_count(self.warnings(), "warning"),
            matches: (self.filter.is_active() && total > 0)
                .then(|| format!("{} of {} lines", group(self.visible_total() - self.headings), group(total))),
            placeholder: self.placeholder(),
        }
    }

    fn placeholder(&self) -> Option<&'static str> {
        if self.is_empty() {
            Some(EMPTY_LOG_TEXT)
        } else if self.filter.is_active() && self.visible_total() == 0 {
            Some(NO_MATCHES_TEXT)
        } else {
            None
        }
    }
}

pub const EMPTY_LOG_TEXT: &str = "Build output appears here.";
pub const NO_MATCHES_TEXT: &str = "No lines match. Press Esc to show the whole log.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogSummary {
    pub errors: String,
    pub warnings: String,
    /// "12 of 3,400 lines", only while a filter or find is active.
    pub matches: Option<String>,
    pub placeholder: Option<&'static str>,
}

fn contains_ignore_case(haystack: &str, needle_lower: &str) -> bool {
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let h = haystack.as_bytes();
        let n = needle_lower.as_bytes();
        if n.len() > h.len() {
            return false;
        }
        return h.windows(n.len()).any(|w| w.iter().zip(n).all(|(a, b)| a.to_ascii_lowercase() == *b));
    }
    haystack.to_lowercase().contains(needle_lower)
}

/// "1 error", "2 errors", "1,234 warnings" (C# `N0` formatting).
pub fn format_count(count: usize, label: &str) -> String {
    format!("{} {label}{}", group(count), if count == 1 { "" } else { "s" })
}

/// Thousands separators, as C#'s `N0` in the en-GB/en-US cultures.
pub fn group(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_log_05_a_filtered_batch_names_the_project_of_each_match() {
        let mut store = LogStore::new();
        store.set_filter(Filter { severity: Severity::Errors, query: String::new() });
        for (i, name) in ["zm_a", "zm_b", "zm_c"].iter().enumerate() {
            let error = if i == 1 { "fine" } else { "^1ERROR: same" };
            store.append(&format!("^5{}\ncommand 1 of 2\n{error}\n{error}\n", section_line(i + 1, 3, name)));
        }
        let shown = |s: &LogStore| s.visible().iter().map(|&l| s.line_text(l as usize).to_string()).collect::<Vec<_>>();
        let expected = ["1 of 3 · zm_a", "ERROR: same", "ERROR: same", "3 of 3 · zm_c", "ERROR: same", "ERROR: same"];
        assert_eq!(shown(&store), expected, "as it streams in");
        assert_eq!(store.summary().matches.as_deref(), Some("4 of 12 lines"), "a heading isn't a match");
        store.set_filter(Filter::default());
        assert_eq!(shown(&store).len(), 12);
        store.set_filter(Filter { severity: Severity::Errors, query: String::new() });
        assert_eq!(shown(&store), expected, "and when the filter is set after");
    }

    #[test]
    fn bb_log_01_strips_codes_and_records_runs() {
        assert_eq!(strip("^1ERROR: ^7bad ^0thing"), "ERROR: bad thing");
        assert_eq!(strip("a^"), "a^");
        assert_eq!(strip("^x"), "^x");
        let store = LogStore::from_text("plain ^1red^0 back ^7white\n");
        assert_eq!(store.line_text(0), "plain red back white");
        assert_eq!(
            store.line_runs(0),
            &[Run { start: 6, end: 9, color: LogColor::C1 }, Run { start: 15, end: 20, color: LogColor::C7 }]
        );
    }

    #[test]
    fn bb_log_02_classifies_lines_once_as_their_worst() {
        assert!(is_error("^1ERROR"));
        assert!(is_warning("^3WARNING"));
        assert!(!is_warning("^3WARN ^1ERR"));
        let store = LogStore::from_text("^1e\n^3w\n^3w ^1e\nok\n");
        assert_eq!((store.errors(), store.warnings()), (2, 1));
    }

    #[test]
    fn bb_log_03_holds_back_partial_lines_and_split_crlf() {
        let mut store = LogStore::new();
        store.append("first\r");
        assert_eq!(store.line_count(), 0);
        store.append("\nsec");
        assert_eq!(store.line_count(), 1);
        assert_eq!(store.line_text(0), "first");
        assert_eq!(store.pending_text(), "sec");
        assert_eq!(store.total(), 2);
        store.append("ond\n");
        assert_eq!(store.line_text(1), "second");
        assert_eq!(store.pending_text(), "");
    }

    #[test]
    fn bb_log_04_and_05_filter_find_and_summary_words() {
        let mut store = LogStore::from_text("^1ERROR: missing banner\n^3WARNING: no subtitle\nLinking zone\n");
        assert_eq!(store.summary().errors, "1 error");
        assert_eq!(store.summary().warnings, "1 warning");
        assert_eq!(store.summary().matches, None);
        store.set_filter(Filter { severity: Severity::Errors, query: String::new() });
        assert_eq!(store.visible(), &[0]);
        assert_eq!(store.summary().matches.as_deref(), Some("1 of 3 lines"));
        store.set_filter(Filter { severity: Severity::All, query: "ZONE".into() });
        assert_eq!(store.visible(), &[2]);
        store.set_filter(Filter { severity: Severity::All, query: "nothing".into() });
        assert_eq!(store.summary().placeholder, Some(NO_MATCHES_TEXT));
        // New lines join the active filter incrementally.
        store.set_filter(Filter { severity: Severity::Errors, query: String::new() });
        store.append("^1ERROR: another\n");
        assert_eq!(store.visible(), &[0, 3]);
    }

    #[test]
    fn counts_use_thousands_separators() {
        assert_eq!(format_count(1, "error"), "1 error");
        assert_eq!(format_count(0, "warning"), "0 warnings");
        assert_eq!(format_count(1234567, "error"), "1,234,567 errors");
        assert_eq!(LogStore::new().summary().placeholder, Some(EMPTY_LOG_TEXT));
    }
}
