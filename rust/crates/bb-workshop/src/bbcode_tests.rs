use super::*;

/// heading, code, quote, list depth, bullet, runs.
type Line<'a> = (u8, bool, bool, usize, Option<&'a str>, String);

fn text_line(line: &PreviewLine) -> Line<'_> {
    match line {
        PreviewLine::Rule => (0, false, false, 0, Some("<hr>"), String::new()),
        PreviewLine::Text { heading, code, quote, list_depth, bullet, runs } => {
            let text = runs
                .iter()
                .map(|r| {
                    let mut marks = String::new();
                    for (on, m) in [
                        (r.bold, 'B'),
                        (r.italic, 'I'),
                        (r.underline, 'U'),
                        (r.strike, 'S'),
                        (r.spoiler, 'P'),
                        (r.link, 'L'),
                    ] {
                        if on {
                            marks.push(m);
                        }
                    }
                    if marks.is_empty() { r.text.clone() } else { format!("<{marks}>{}", r.text) }
                })
                .collect::<Vec<_>>()
                .join("|");
            (*heading, *code, *quote, *list_depth, bullet.as_deref(), text)
        }
    }
}

#[test]
fn bb_ws_08_toolbar_wraps_the_selection() {
    let edit = apply(Format::Bold, "say hello now", 4, 9);
    assert_eq!(edit, Edit { text: "say [b]hello[/b] now".into(), selection_start: 7, selection_end: 12 });
    // Reversed selection, nothing selected.
    let edit = apply(Format::Heading, "ab", 1, 1);
    assert_eq!(edit, Edit { text: "a[h1][/h1]b".into(), selection_start: 5, selection_end: 5 });
    let edit = apply(Format::Quote, "xy", 2, 0);
    assert_eq!(edit.text, "[quote]xy[/quote]");
    assert_eq!(apply(Format::Code, "", 0, 0).text, "[code][/code]");
}

#[test]
fn bb_ws_08_link_selects_the_url_placeholder() {
    let edit = apply(Format::Link, "see docs", 4, 8);
    assert_eq!(edit.text, "see [url=https://]docs[/url]");
    assert_eq!(&edit.text[edit.selection_start..edit.selection_end], "https://");
    assert_eq!(apply(Format::Link, "", 0, 0).text, "[url=https://]link text[/url]");
}

#[test]
fn bb_ws_08_list_replaces_the_selection() {
    let edit = apply(Format::List, "a b", 1, 2);
    assert_eq!(edit.text, "a[list]\n[*] item\n[/list]b");
    assert_eq!((edit.selection_start, edit.selection_end), (1, 1));
}

#[test]
fn bb_ws_08_shortcuts() {
    assert_eq!(shortcut('B'), Some(Format::Bold));
    assert_eq!(shortcut('i'), Some(Format::Italic));
    assert_eq!(shortcut('u'), Some(Format::Underline));
    assert_eq!(shortcut('k'), None);
}

#[test]
fn bb_ws_08_preview_empty_is_placeholder() {
    assert_eq!(preview("  \n "), None);
}

#[test]
fn bb_ws_08_preview_tokens() {
    let description = "[h1]Title[/h1]\r\nPlain [b]bold [i]both[/i][/b] [url=https://x]link[/url] [strike]s[/strike] [spoiler]p[/spoiler]\n[hr][/hr]\n[olist]\n[*] one\n[*] two\n[list]\n[*]inner\n[/list]\n[/olist]\n[quote]\nquoted\n[/quote]\n[code]x = [b]1[/b][/code]\n[noparse][b]raw[/b][/noparse]\n\n[*] loose";
    let lines = preview(description).unwrap();
    let got: Vec<_> = lines.iter().map(text_line).collect();
    let expected: Vec<Line<'_>> = vec![
        (1, false, false, 0, None, "Title".into()),
        (0, false, false, 0, None, "Plain |<B>bold |<BI>both| |<L>link| |<S>s| |<P>p".into()),
        (0, false, false, 0, Some("<hr>"), String::new()),
        (0, false, false, 1, Some("1. "), "one".into()),
        (0, false, false, 1, Some("2. "), "two".into()),
        (0, false, false, 2, Some("• "), "inner".into()),
        (0, false, true, 0, None, "quoted".into()),
        (0, true, false, 0, None, "x = |<B>1".into()),
        (0, false, false, 0, None, "[b]raw[/b]".into()),
        (0, false, false, 0, None, " ".into()),
        (0, false, false, 0, Some("• "), "loose".into()),
    ];
    assert_eq!(got, expected);
}

#[test]
fn bb_ws_08_noparse_spans_lines_and_tags_ignore_case() {
    let lines = preview("[NOPARSE][h1]\nstill raw[/noparse] [B]b[/B]").unwrap();
    let got: Vec<_> = lines.iter().map(text_line).collect();
    assert_eq!(got[0], (0, false, false, 0, None, "[h1]".to_owned()));
    assert_eq!(got[1], (0, false, false, 0, None, "still raw |<B>b".to_owned()));
}
