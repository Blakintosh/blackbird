//! GDT assets, legacy text and JSON, and the plan for removing identical later duplicates. Pure: every function
//! takes the file's text.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::parse::{parse_legacy_gdt_header, remove_line_comment};
use crate::text::dotnet_lines;

/// One asset in a GDT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GdtAsset {
    /// The `.gdf` (legacy) or `type` (JSON).
    pub kind: String,
    pub name: String,
    pub file: PathBuf,
    /// 1-based.
    pub line: usize,
}

/// Almost every GDT is the legacy text format: only something that looks like JSON with an asset list is parsed as
/// JSON.
#[must_use]
pub fn looks_like_json_gdt(text: &str) -> bool {
    text.trim_start().starts_with('{') && text.contains("\"assets\"")
}

/// The assets in a GDT: JSON when it looks like JSON and has any, otherwise the legacy headers.
#[must_use]
pub fn gdt_assets(file: &Path, text: &str) -> Vec<GdtAsset> {
    if looks_like_json_gdt(text) {
        let assets = json_gdt_assets(file, text);
        if !assets.is_empty() {
            return assets;
        }
    }
    legacy_gdt_assets(file, text)
}

/// `"name" ( "type.gdf" )` headers.
#[must_use]
pub fn legacy_gdt_assets(file: &Path, text: &str) -> Vec<GdtAsset> {
    dotnet_lines(text)
        .into_iter()
        .enumerate()
        .filter_map(|(i, line)| {
            let (name, kind) = parse_legacy_gdt_header(remove_line_comment(line).trim())?;
            Some(GdtAsset { kind, name, file: file.to_path_buf(), line: i + 1 })
        })
        .collect()
}

/// The `assets` array of a JSON GDT (comments and trailing commas allowed): `name` with `type`, `_type` or
/// `assetType`. Empty when it doesn't parse.
#[must_use]
pub fn json_gdt_assets(file: &Path, text: &str) -> Vec<GdtAsset> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(&strip_json_extras(text)) else { return Vec::new() };
    let Some(assets) = root.get("assets").and_then(serde_json::Value::as_array) else { return Vec::new() };
    assets
        .iter()
        .filter_map(|asset| {
            let string = |key: &str| asset.get(key).and_then(serde_json::Value::as_str);
            let name = string("name")?;
            let kind = string("type").or_else(|| string("_type")).or_else(|| string("assetType"))?;
            if name.trim().is_empty() || kind.trim().is_empty() {
                return None;
            }
            Some(GdtAsset {
                kind: kind.trim().to_owned(),
                name: name.trim().to_owned(),
                file: file.to_path_buf(),
                line: json_name_line(text, name),
            })
        })
        .collect()
}

/// The first line holding `"name"` (any case) and `"<asset>"`, or 1.
fn json_name_line(text: &str, asset_name: &str) -> usize {
    let quoted = format!("\"{asset_name}\"");
    dotnet_lines(text)
        .into_iter()
        .position(|line| line.to_lowercase().contains("\"name\"") && line.contains(&quoted))
        .map_or(1, |i| i + 1)
}

/// JSON with `//` and `/* */` comments and trailing commas removed (outside strings), for a strict parser.
#[must_use]
pub fn strip_json_extras(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut in_string = false;
    while i < chars.len() {
        let c = chars[i];
        if in_string {
            out.push(c);
            if c == '\\' && i + 1 < chars.len() {
                out.push(chars[i + 1]);
                i += 1;
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
            out.push(c);
        } else if c == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        } else if c == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            i += 2;
            continue;
        } else if c == ',' {
            let next = chars[i + 1..].iter().find(|c| !c.is_whitespace());
            if !matches!(next, Some('}' | ']')) {
                out.push(c);
            }
        } else {
            out.push(c);
        }
        i += 1;
    }
    out
}

fn group_key(kind: &str, name: &str) -> String {
    format!("{}\0{}", kind.to_uppercase(), name.to_uppercase())
}

/// A finding about one asset defined more than once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateAsset {
    pub detail: String,
    pub file: PathBuf,
    pub line: usize,
}

/// Every asset (type and name, ignoring case) defined more than once, ordered by type then name.
#[must_use]
pub fn duplicate_assets(assets: &[GdtAsset]) -> Vec<DuplicateAsset> {
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<&GdtAsset>> = HashMap::new();
    for asset in assets {
        let key = group_key(&asset.kind, &asset.name);
        groups.entry(key.clone()).or_insert_with(|| {
            order.push(key);
            Vec::new()
        });
    }
    for asset in assets {
        if let Some(group) = groups.get_mut(&group_key(&asset.kind, &asset.name)) {
            group.push(asset);
        }
    }
    let mut duplicates: Vec<&Vec<&GdtAsset>> =
        order.iter().filter_map(|key| groups.get(key)).filter(|group| group.len() > 1).collect();
    duplicates.sort_by_cached_key(|group| (group[0].kind.to_uppercase(), group[0].name.to_uppercase()));
    duplicates
        .into_iter()
        .map(|group| {
            let mut locations: Vec<String> = Vec::new();
            for asset in group {
                let name = asset.file.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
                let location = format!("{name}:{}", asset.line);
                if !locations.iter().any(|l| l.to_lowercase() == location.to_lowercase()) {
                    locations.push(location);
                }
            }
            let first = group[0];
            DuplicateAsset {
                detail: format!(
                    "{} “{}” appears {} times: {}",
                    first.kind,
                    first.name,
                    group.len(),
                    locations.join(", ")
                ),
                file: first.file.clone(),
                line: first.line,
            }
        })
        .collect()
}

/// Lines that keep their own ending, so removing whole lines and joining the rest gives back every kept byte.
#[must_use]
pub fn split_lines_keeping_endings(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// A block's lines without indentation or endings, for telling identical copies apart.
fn block_text(lines: &[&str], start: usize, count: usize) -> String {
    lines[start..start + count].iter().map(|l| l.trim()).collect::<Vec<_>>().join("\n")
}

/// The 1-based line closing the block whose header is at `start` (0-based), or 0 when it never closes.
fn block_end_line(lines: &[&str], start: usize) -> usize {
    let mut depth = 0usize;
    let mut saw_open = false;
    for (i, line) in lines.iter().enumerate().skip(start) {
        let mut in_quotes = false;
        for ch in remove_line_comment(line).chars() {
            match ch {
                '"' => in_quotes = !in_quotes,
                '{' if !in_quotes => {
                    depth += 1;
                    saw_open = true;
                }
                '}' if !in_quotes && saw_open => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return i + 1;
                    }
                }
                _ => {}
            }
        }
    }
    0
}

/// A legacy asset block, located for removal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GdtBlock {
    pub kind: String,
    pub name: String,
    pub file: PathBuf,
    /// 1-based, inclusive.
    pub start_line: usize,
    pub end_line: usize,
    pub text: String,
}

/// Every closed legacy asset block in a GDT's text.
#[must_use]
pub fn legacy_gdt_blocks(file: &Path, text: &str) -> Vec<GdtBlock> {
    let lines = split_lines_keeping_endings(text);
    let mut blocks = Vec::new();
    for i in 0..lines.len() {
        let Some((name, kind)) = parse_legacy_gdt_header(remove_line_comment(lines[i]).trim()) else { continue };
        let end = block_end_line(&lines, i);
        if end == 0 {
            continue;
        }
        let text = block_text(&lines, i, end - i);
        blocks.push(GdtBlock { kind, name, file: file.to_path_buf(), start_line: i + 1, end_line: end, text });
    }
    blocks
}

/// Later copies of a legacy block identical to the first one (files ordered by path ignoring case, then line). A
/// duplicate whose settings differ is reported but never removed: which copy to keep is the modder's call.
#[must_use]
pub fn plan_duplicate_removals(blocks: Vec<GdtBlock>) -> Vec<GdtBlock> {
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<GdtBlock>> = HashMap::new();
    for block in blocks.into_iter().filter(|b| b.end_line >= b.start_line) {
        let key = group_key(&block.kind, &block.name);
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push(block);
    }
    let mut removals = Vec::new();
    for key in order {
        let Some(mut group) = groups.remove(&key) else { continue };
        group.sort_by_cached_key(|b| (b.file.to_string_lossy().to_uppercase(), b.start_line));
        let mut iter = group.into_iter();
        let Some(kept) = iter.next() else { continue };
        removals.extend(iter.filter(|b| b.text == kept.text));
    }
    removals
}

/// One file's text with `removals` (all in that file) taken out, a following blank line with each. Blocks that no
/// longer match exactly are skipped. Returns the new text (when anything was removed), removed and skipped counts.
#[must_use]
pub fn apply_removals(text: &str, removals: &[&GdtBlock]) -> (Option<String>, usize, usize) {
    let mut lines = split_lines_keeping_endings(text);
    let mut ordered: Vec<&&GdtBlock> = removals.iter().collect();
    ordered.sort_by_key(|r| std::cmp::Reverse(r.start_line));
    let (mut removed, mut skipped) = (0, 0);
    for removal in ordered {
        let Some(start) = removal.start_line.checked_sub(1) else {
            skipped += 1;
            continue;
        };
        let mut count = (removal.end_line + 1).saturating_sub(removal.start_line);
        if count == 0 || start + count > lines.len() || !still_matches(&lines, start, count, removal) {
            // The file changed since the analysis: never delete lines we can't positively re-identify.
            skipped += 1;
            continue;
        }
        if lines.get(start + count).is_some_and(|l| l.trim().is_empty()) {
            count += 1;
        }
        lines.drain(start..start + count);
        removed += 1;
    }
    ((removed > 0).then(|| lines.concat()), removed, skipped)
}

fn still_matches(lines: &[&str], start: usize, count: usize, removal: &GdtBlock) -> bool {
    parse_legacy_gdt_header(remove_line_comment(lines[start]).trim()).is_some_and(|(name, kind)| {
        name.to_lowercase() == removal.name.to_lowercase()
            && kind.to_lowercase() == removal.kind.to_lowercase()
            && block_text(lines, start, count) == removal.text
    })
}

#[cfg(test)]
#[path = "gdt_tests.rs"]
mod tests;
