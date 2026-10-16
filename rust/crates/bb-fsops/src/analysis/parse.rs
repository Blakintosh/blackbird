//! Pure line parsing for the analysis: zone lines, `#using`, references and the paths a reference may resolve to.

use std::path::PathBuf;

/// The line up to a `//` comment. A `//` inside quotes (URLs, material paths) isn't a comment.
#[must_use]
pub fn remove_line_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_quotes = false;
    for i in 0..bytes.len() {
        match bytes[i] {
            b'"' => in_quotes = !in_quotes,
            b'/' if !in_quotes && bytes.get(i + 1) == Some(&b'/') => return &line[..i],
            _ => {}
        }
    }
    line
}

/// A reference without its surrounding whitespace, `;`s and quotes or angle brackets.
#[must_use]
pub fn clean_reference_value(value: &str) -> &str {
    value.trim().trim_matches(';').trim().trim_matches(['"', '\'', '<', '>']).trim()
}

/// Comma-separated fields, quotes toggling (and dropped), at most `max_fields`: the last takes the rest of the line.
#[must_use]
pub fn parse_csv_fields(line: &str, max_fields: usize) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::with_capacity(line.len());
    let mut in_quotes = false;
    for ch in line.chars() {
        if ch == '"' {
            in_quotes = !in_quotes;
            continue;
        }
        if ch == ',' && !in_quotes && fields.len() + 1 < max_fields {
            fields.push(current.trim().to_owned());
            current.clear();
            continue;
        }
        current.push(ch);
    }
    fields.push(current.trim().to_owned());
    fields
}

fn strip_prefix_ignore_case<'a>(value: &'a str, prefix: &str) -> Option<&'a str> {
    let head = value.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &value[prefix.len()..])
}

/// What follows `#keyword` and at least one whitespace char at the start of a line (leading whitespace allowed).
fn directive<'a>(line: &'a str, keyword: &str) -> Option<&'a str> {
    let rest = strip_prefix_ignore_case(line.trim_start(), keyword)?;
    let after = rest.trim_start();
    (after.len() < rest.len()).then_some(after)
}

/// The target of a zone include: `#include <path>` or `include,<path>`. `line` is already comment-free and trimmed.
#[must_use]
pub fn parse_zone_include(line: &str) -> Option<String> {
    if let Some(path) = directive(line, "#include")
        && !path.is_empty()
    {
        let value = clean_reference_value(path);
        return (!value.is_empty()).then(|| value.to_owned());
    }
    let fields = parse_csv_fields(line, 2);
    if fields.len() >= 2 && fields[0].trim().eq_ignore_ascii_case("include") {
        let value = clean_reference_value(&fields[1]);
        return (!value.is_empty()).then(|| value.to_owned());
    }
    None
}

/// One meaningful zone line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZoneLine {
    Include(String),
    /// `type,value` with the type lower-cased and the value trimmed and non-empty.
    Asset {
        kind: String,
        value: String,
    },
}

/// A zone line, or `None` for blanks, comments and anything else.
#[must_use]
pub fn parse_zone_line(line: &str) -> Option<ZoneLine> {
    let clean = remove_line_comment(line).trim();
    if clean.is_empty() {
        return None;
    }
    if let Some(include) = parse_zone_include(clean) {
        return Some(ZoneLine::Include(include));
    }
    let fields = parse_csv_fields(clean, 2);
    if fields.len() < 2 || fields[1].trim().is_empty() {
        return None;
    }
    Some(ZoneLine::Asset { kind: fields[0].trim().to_lowercase(), value: fields[1].trim().to_owned() })
}

/// The path of a `#using path;` line, cleaned; `None` when the line isn't one or the path is blank.
#[must_use]
pub fn parse_script_using(line: &str) -> Option<String> {
    let rest = directive(line, "#using")?;
    let path = rest.split(';').next().unwrap_or("");
    let value = clean_reference_value(path);
    (!value.is_empty()).then(|| value.to_owned())
}

/// `"name" ( "type.gdf" )` at the start of a legacy GDT line: `(name, type)`, both trimmed and non-empty.
#[must_use]
pub fn parse_legacy_gdt_header(line: &str) -> Option<(String, String)> {
    let rest = line.strip_prefix('"')?;
    let (name, rest) = rest.split_once('"')?;
    let rest = rest.trim_start().strip_prefix('(')?.trim_start().strip_prefix('"')?;
    let (kind, rest) = rest.split_once('"')?;
    rest.trim_start().strip_prefix(')')?;
    let (name, kind) = (name.trim(), kind.trim());
    (!name.is_empty() && !kind.is_empty() && !line[1..].starts_with('"')).then(|| (name.to_owned(), kind.to_owned()))
}

/// .NET's `Path.HasExtension`: a dot in the last segment with something after it.
#[must_use]
pub fn has_extension(path: &str) -> bool {
    let last = path.rsplit(['\\', '/']).next().unwrap_or(path);
    last.rfind('.').is_some_and(|dot| dot + 1 < last.len())
}

/// Whether a zone value names a file: it has a folder separator or an extension.
#[must_use]
pub fn looks_like_file_reference(value: &str) -> bool {
    value.contains('/') || value.contains('\\') || has_extension(value)
}

/// .NET's `Path.IsPathRooted`.
fn is_rooted(path: &str) -> bool {
    let bytes = path.as_bytes();
    matches!(bytes.first(), Some(b'\\' | b'/'))
        || (bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic())
}

/// .NET's `Path.Combine` for two parts: a rooted second part wins.
#[must_use]
pub fn combine(root: &str, part: &str) -> String {
    if is_rooted(part) || root.is_empty() {
        return part.to_owned();
    }
    if root.ends_with(['\\', '/']) { format!("{root}{part}") } else { format!("{root}\\{part}") }
}

/// Every path `reference` may mean, in the order the C# tries them: as written and with each default extension
/// (unless it has one), rooted as is, then under each root and each root's `zone_source`.
#[must_use]
pub fn candidate_paths(reference: &str, default_extensions: &[&str], roots: &[String]) -> Vec<PathBuf> {
    let clean = clean_reference_value(reference);
    if clean.is_empty() {
        return Vec::new();
    }
    let normalized = clean.replace('/', "\\");
    let mut variants = vec![normalized.clone()];
    if !has_extension(&normalized) {
        variants.extend(default_extensions.iter().map(|ext| format!("{normalized}{ext}")));
    }
    let mut out = Vec::new();
    for variant in &variants {
        if is_rooted(variant) {
            out.push(PathBuf::from(variant));
        }
        let under_zone_source = strip_prefix_ignore_case(variant, "zone_source\\").is_some();
        for root in roots.iter().filter(|r| !r.trim().is_empty()) {
            out.push(PathBuf::from(combine(root, variant)));
            if !under_zone_source {
                out.push(PathBuf::from(combine(&combine(root, "zone_source"), variant)));
            }
        }
    }
    out
}

/// `1234` as `1,234` (C# `{n:N0}` in an English culture).
#[must_use]
pub fn thousands(n: usize) -> String {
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

/// `""` for one, `"s"` otherwise.
#[must_use]
pub fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_ops_07_zone_lines() {
        assert_eq!(parse_zone_line("#include \"common.zone\" // x"), Some(ZoneLine::Include("common.zone".into())));
        assert_eq!(parse_zone_line("  include,  zm_patch ;"), Some(ZoneLine::Include("zm_patch".into())));
        assert_eq!(
            parse_zone_line("scriptparsetree,scripts/zm/zm_test.gsc"),
            Some(ZoneLine::Asset { kind: "scriptparsetree".into(), value: "scripts/zm/zm_test.gsc".into() })
        );
        assert_eq!(
            parse_zone_line("RawFile,\"a,b.txt\""),
            Some(ZoneLine::Asset { kind: "rawfile".into(), value: "a,b.txt".into() })
        );
        assert_eq!(parse_zone_line(">mode,zm"), Some(ZoneLine::Asset { kind: ">mode".into(), value: "zm".into() }));
        assert_eq!(parse_zone_line("// only a comment"), None);
        assert_eq!(parse_zone_line("#include \"\""), None);
        assert_eq!(parse_zone_line("xmodel,"), None);
        assert_eq!(
            parse_zone_line("material,\"http://x//y\""),
            Some(ZoneLine::Asset { kind: "material".into(), value: "http://x//y".into() })
        );
    }

    #[test]
    fn bb_ops_07_using_lines() {
        assert_eq!(
            parse_script_using("#using scripts\\shared\\util_shared;").as_deref(),
            Some("scripts\\shared\\util_shared")
        );
        assert_eq!(parse_script_using("  #USING scripts/zm/_zm; // x").as_deref(), Some("scripts/zm/_zm"));
        assert_eq!(parse_script_using("#using \"a\"").as_deref(), Some("a"));
        assert_eq!(parse_script_using("#usingx a;"), None);
        assert_eq!(parse_script_using("#using  ;"), None);
        assert_eq!(parse_script_using("// #using a;"), None);
    }

    #[test]
    fn bb_ops_07_legacy_gdt_headers() {
        assert_eq!(
            parse_legacy_gdt_header("\"zm_door\" ( \"xmodel.gdf\" )"),
            Some(("zm_door".into(), "xmodel.gdf".into()))
        );
        assert_eq!(
            parse_legacy_gdt_header("\"zm_door\"(\"xmodel.gdf\") {"),
            Some(("zm_door".into(), "xmodel.gdf".into()))
        );
        assert_eq!(parse_legacy_gdt_header("\"key\" \"value\""), None);
        assert_eq!(parse_legacy_gdt_header("\"\" ( \"x.gdf\" )"), None);
        assert_eq!(parse_legacy_gdt_header("\" \" ( \"x.gdf\" )"), None);
    }

    #[test]
    fn bb_ops_07_candidates_and_formatting() {
        let roots = vec![r"C:\p".to_owned(), String::new()];
        let got: Vec<String> =
            candidate_paths("scripts/a", &[".gsc"], &roots).iter().map(|p| p.display().to_string()).collect();
        assert_eq!(
            got,
            [
                r"C:\p\scripts\a",
                r"C:\p\zone_source\scripts\a",
                r"C:\p\scripts\a.gsc",
                r"C:\p\zone_source\scripts\a.gsc"
            ]
        );
        let got: Vec<String> =
            candidate_paths("zone_source/x.zone", &[], &roots).iter().map(|p| p.display().to_string()).collect();
        assert_eq!(got, [r"C:\p\zone_source\x.zone"]);
        assert_eq!(candidate_paths(r"D:\abs.gsc", &[], &roots).len(), 3);
        assert_eq!(thousands(1234567), "1,234,567");
        assert_eq!(thousands(12), "12");
        assert!(
            looks_like_file_reference("a.txt")
                && looks_like_file_reference("a/b")
                && !looks_like_file_reference("name")
        );
    }
}
