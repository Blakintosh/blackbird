//! The description's BBCode: toolbar edits and shortcuts (BB-WS-08), and the live preview as plain tokens a view
//! can draw (C# `PublishDialog.axaml.cs`). Offsets are UTF-8 byte offsets.

/// The link placeholder, selected after inserting a link so typing replaces it.
pub const LINK_URL_PLACEHOLDER: &str = "https://";
/// What the preview shows for an empty description.
pub const PREVIEW_PLACEHOLDER: &str = "Preview appears here";

/// A text edit: the new text and the selection to leave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// The whole new text.
    pub text: String,
    /// Selection start.
    pub selection_start: usize,
    /// Selection end.
    pub selection_end: usize,
}

/// A toolbar button or shortcut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// `[b]`
    Bold,
    /// `[i]`
    Italic,
    /// `[u]`
    Underline,
    /// `[h1]`
    Heading,
    /// `[quote]`
    Quote,
    /// `[code]`
    Code,
    /// `[url=https://]text[/url]`
    Link,
    /// `[list] [*] item [/list]`
    List,
}

/// The format for Ctrl+B, Ctrl+I or Ctrl+U (only Ctrl, no other modifier).
#[must_use]
pub fn shortcut(key: char) -> Option<Format> {
    match key.to_ascii_lowercase() {
        'b' => Some(Format::Bold),
        'i' => Some(Format::Italic),
        'u' => Some(Format::Underline),
        _ => None,
    }
}

fn floor_boundary(text: &str, mut i: usize) -> usize {
    i = i.min(text.len());
    while !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Applies a format to the selection (`anchor`..`caret`, either order).
#[must_use]
pub fn apply(format: Format, text: &str, anchor: usize, caret: usize) -> Edit {
    let start = floor_boundary(text, anchor.min(caret));
    let end = floor_boundary(text, anchor.max(caret));
    let selected = &text[start..end];
    let wrap = |tag: &str| {
        let open = format!("[{tag}]");
        (format!("{open}{selected}[/{tag}]"), open.len(), selected.len())
    };
    let (replacement, offset, length) = match format {
        Format::Bold => wrap("b"),
        Format::Italic => wrap("i"),
        Format::Underline => wrap("u"),
        Format::Heading => wrap("h1"),
        Format::Quote => wrap("quote"),
        Format::Code => wrap("code"),
        Format::Link => {
            let label = if selected.trim().is_empty() { "link text" } else { selected };
            (format!("[url={LINK_URL_PLACEHOLDER}]{label}[/url]"), "[url=".len(), LINK_URL_PLACEHOLDER.len())
        }
        Format::List => ("[list]\n[*] item\n[/list]".to_owned(), 0, 0),
    };
    let new_text = format!("{}{replacement}{}", &text[..start], &text[end..]);
    Edit { text: new_text, selection_start: start + offset, selection_end: start + offset + length }
}

/// A run of preview text with its styling.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Run {
    /// The text.
    pub text: String,
    /// `[b]`
    pub bold: bool,
    /// `[i]`
    pub italic: bool,
    /// `[u]`
    pub underline: bool,
    /// `[strike]`
    pub strike: bool,
    /// `[spoiler]`
    pub spoiler: bool,
    /// `[url]`: drawn underlined in the accent colour.
    pub link: bool,
}

/// One line of the preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewLine {
    /// `[hr]`
    Rule,
    /// Text.
    Text {
        /// 0 for body text, else 1–3.
        heading: u8,
        /// Inside `[code]`: monospace in a box.
        code: bool,
        /// Inside `[quote]`: dimmed with a bar.
        quote: bool,
        /// Open lists, for the indent.
        list_depth: usize,
        /// `• ` or `3. `, drawn dimmed, for a `[*]` line.
        bullet: Option<String>,
        /// The styled text. A blank line is one space.
        runs: Vec<Run>,
    },
}

/// The preview of a description: `None` for an empty one (show [`PREVIEW_PLACEHOLDER`]).
#[must_use]
pub fn preview(description: &str) -> Option<Vec<PreviewLine>> {
    if description.trim().is_empty() {
        return None;
    }
    let mut state = State::default();
    Some(description.replace("\r\n", "\n").split('\n').filter_map(|line| preview_line(line, &mut state)).collect())
}

#[derive(Default)]
struct State {
    /// One entry per open `[list]`/`[olist]`: numbered, and the next number.
    lists: Vec<(bool, usize)>,
    in_quote: bool,
    in_code: bool,
    in_noparse: bool,
}

const BLOCK_TAGS: [&str; 16] = [
    "[list]", "[/list]", "[olist]", "[/olist]", "[quote]", "[/quote]", "[code]", "[/code]", "[h1]", "[/h1]", "[h2]",
    "[/h2]", "[h3]", "[/h3]", "[hr]", "[/hr]",
];

/// ASCII case-insensitive find from `from`.
fn find_ci(haystack: &str, needle: &str, from: usize) -> Option<usize> {
    let hay = haystack.as_bytes();
    let n = needle.as_bytes();
    (from..=hay.len().checked_sub(n.len())?).find(|&i| hay[i..i + n.len()].eq_ignore_ascii_case(n))
}

fn contains_tag(text: &str, tag: &str) -> bool {
    find_ci(text, tag, 0).is_some()
}

fn remove_tag(text: &str, tag: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(i) = find_ci(text, tag, at) {
        out.push_str(&text[at..i]);
        at = i + tag.len();
    }
    out.push_str(&text[at..]);
    out
}

fn is_only(text: &str, tags: &[&str]) -> bool {
    tags.iter().fold(text.to_owned(), |t, tag| remove_tag(&t, tag)).trim().is_empty()
}

/// The line as (text, literal) pieces around `[noparse]…[/noparse]`, which may span lines.
fn split_noparse(line: &str, in_noparse: &mut bool) -> Vec<(String, bool)> {
    let mut segments = Vec::new();
    let mut position = 0;
    loop {
        let tag = if *in_noparse { "[/noparse]" } else { "[noparse]" };
        match find_ci(line, tag, position) {
            None => {
                segments.push((line[position..].to_owned(), *in_noparse));
                break;
            }
            Some(at) => {
                segments.push((line[position..at].to_owned(), *in_noparse));
                position = at + tag.len();
                *in_noparse = !*in_noparse;
            }
        }
    }
    segments
}

/// Lists open and close in the order their tags appear: (opens, ordered).
fn list_tags(markup: &str) -> Vec<(bool, bool)> {
    let starts = |rest: &str, tag: &str| {
        rest.len() >= tag.len() && rest.as_bytes()[..tag.len()].eq_ignore_ascii_case(tag.as_bytes())
    };
    markup
        .match_indices('[')
        .filter_map(|(i, _)| {
            let rest = &markup[i..];
            if starts(rest, "[list]") {
                Some((true, false))
            } else if starts(rest, "[olist]") {
                Some((true, true))
            } else if starts(rest, "[/list]") || starts(rest, "[/olist]") {
                Some((false, false))
            } else {
                None
            }
        })
        .collect()
}

fn preview_line(raw: &str, state: &mut State) -> Option<PreviewLine> {
    // Tags inside [noparse] are text; only what's outside it can open or close a block.
    let mut segments = split_noparse(raw, &mut state.in_noparse);
    let markup: String = segments.iter().filter(|(_, literal)| !literal).map(|(t, _)| t.as_str()).collect();
    let has_literal = segments.iter().any(|(t, literal)| *literal && !t.is_empty());

    let heading = if contains_tag(&markup, "[h1]") {
        1
    } else if contains_tag(&markup, "[h2]") {
        2
    } else {
        u8::from(contains_tag(&markup, "[h3]")) * 3
    };
    let opens_quote = contains_tag(&markup, "[quote]");
    let closes_quote = contains_tag(&markup, "[/quote]");
    let opens_code = contains_tag(&markup, "[code]");
    let closes_code = contains_tag(&markup, "[/code]");
    let quote = state.in_quote || opens_quote || closes_quote;
    let code = state.in_code || opens_code || closes_code;

    if !has_literal && is_only(&markup, &["[hr]", "[/hr]"]) && contains_tag(&markup, "[hr]") {
        return Some(PreviewLine::Rule);
    }

    for (opens, ordered) in list_tags(&markup) {
        if opens {
            state.lists.push((ordered, 1));
        } else {
            state.lists.pop();
        }
    }
    if opens_quote {
        state.in_quote = true;
    }
    if closes_quote {
        state.in_quote = false;
    }
    if opens_code {
        state.in_code = true;
    }
    if closes_code {
        state.in_code = false;
    }

    if !has_literal && !markup.trim().is_empty() && is_only(&markup, &BLOCK_TAGS) {
        return None;
    }

    for (text, literal) in &mut segments {
        if !*literal {
            *text = BLOCK_TAGS.iter().fold(std::mem::take(text), |t, tag| remove_tag(&t, tag));
        }
    }

    let mut bullet = None;
    if let Some(first) = segments.iter_mut().find(|(t, _)| !t.is_empty())
        && !first.1
        && first.0.trim_start().starts_with("[*]")
    {
        first.0 = first.0.trim_start()[3..].trim_start().to_owned();
        bullet = Some(match state.lists.last_mut() {
            Some((ordered, next)) => {
                let prefix = if *ordered { format!("{next}. ") } else { "• ".to_owned() };
                *next += 1;
                prefix
            }
            None => "• ".to_owned(),
        });
    }

    let runs = if segments.iter().all(|(t, _)| t.is_empty()) {
        vec![Run { text: " ".to_owned(), ..Run::default() }]
    } else {
        formatted_runs(&segments)
    };
    Some(PreviewLine::Text { heading, code, quote, list_depth: state.lists.len(), bullet, runs })
}

fn formatted_runs(segments: &[(String, bool)]) -> Vec<Run> {
    let mut style = Run::default();
    let mut runs = Vec::new();
    let flush = |style: &mut Run, runs: &mut Vec<Run>| {
        if !style.text.is_empty() {
            runs.push(style.clone());
            style.text.clear();
        }
    };
    for (text, literal) in segments {
        if *literal {
            style.text.push_str(text);
            continue;
        }
        let mut i = 0;
        while i < text.len() {
            if text.as_bytes()[i] == b'['
                && let Some(close) = text[i..].find(']').map(|c| i + c)
            {
                let tag = text[i..=close].to_ascii_lowercase();
                let on = match tag.as_str() {
                    "[b]" | "[i]" | "[u]" | "[strike]" | "[spoiler]" | "[url]" => Some(true),
                    "[/b]" | "[/i]" | "[/u]" | "[/strike]" | "[/spoiler]" | "[/url]" => Some(false),
                    t if t.starts_with("[url=") => Some(true),
                    _ => None,
                };
                if let Some(on) = on {
                    flush(&mut style, &mut runs);
                    let name = tag.trim_start_matches(['[', '/']).trim_end_matches(']');
                    match name.split('=').next().unwrap_or_default() {
                        "b" => style.bold = on,
                        "i" => style.italic = on,
                        "u" => style.underline = on,
                        "strike" => style.strike = on,
                        "spoiler" => style.spoiler = on,
                        _ => style.link = on,
                    }
                    i = close + 1;
                    continue;
                }
            }
            let ch = text[i..].chars().next().unwrap_or_default();
            style.text.push(ch);
            i += ch.len_utf8();
        }
    }
    flush(&mut style, &mut runs);
    runs
}

#[cfg(test)]
#[path = "bbcode_tests.rs"]
mod tests;
