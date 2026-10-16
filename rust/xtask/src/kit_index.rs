//! `cargo xtask kit-index`: a grep-able index of GPUI Kit's public API, for the exact versions in Cargo.lock.
//!
//! GPUI Kit has no docs site to search, so finding "is there a way to…" meant reading its sources in the cargo
//! registry. This writes one line per public item to `target/kit-index/<crate>-<version>.txt`:
//!
//! ```text
//! input/base/state.rs:1236  impl InputState  pub fn clean_on_escape(mut self) -> Self  // Set true to clear the input by pressing Escape key.
//! ```
//!
//! Then `rg -i 'escape' target/kit-index/` answers in one call. It's a line scanner, not a parser: good enough to
//! find things, and every line points at the source to read.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};

/// The crates worth indexing: the components, their base layer, and GPUI itself.
const CRATES: &[&str] = &["gpui-component", "gpui-base", "gpui-pre"];

pub fn run(root: &Path) -> anyhow::Result<String> {
    let out_dir = root.join("target/kit-index");
    std::fs::create_dir_all(&out_dir).context("creating target/kit-index")?;
    let mut report = Vec::new();
    for (name, version, src) in packages(root)? {
        let mut lines = Vec::new();
        for file in rust_files(&src)? {
            let text = std::fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
            let rel = file.strip_prefix(&src).unwrap_or(&file).to_string_lossy().replace('\\', "/");
            index_file(&rel, &text, &mut lines);
        }
        let path = out_dir.join(format!("{name}-{version}.txt"));
        let mut body = format!("# {name} {version}, public items ({} lines). Sources: {}\n", lines.len(), src.display());
        for line in &lines {
            let _ = writeln!(body, "{line}");
        }
        std::fs::write(&path, body).with_context(|| format!("writing {}", path.display()))?;
        report.push(format!("{name} {version}: {} items → {}", lines.len(), path.display()));
    }
    report.push("search with: rg -i '<word>' target/kit-index/".into());
    Ok(report.join("\n"))
}

/// (name, version, src dir) of each indexed crate, from `cargo metadata` so the versions are the locked ones.
fn packages(root: &Path) -> anyhow::Result<Vec<(String, String, PathBuf)>> {
    let output = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(["metadata", "--format-version", "1", "--offline"])
        .current_dir(root)
        .output()
        .context("running cargo metadata")?;
    if !output.status.success() {
        bail!("cargo metadata failed: {}", String::from_utf8_lossy(&output.stderr));
    }
    let meta: serde_json::Value = serde_json::from_slice(&output.stdout).context("reading cargo metadata")?;
    let mut found = Vec::new();
    for package in meta["packages"].as_array().into_iter().flatten() {
        let name = package["name"].as_str().unwrap_or_default();
        if !CRATES.contains(&name) {
            continue;
        }
        let manifest = PathBuf::from(package["manifest_path"].as_str().unwrap_or_default());
        let Some(dir) = manifest.parent() else { continue };
        found.push((name.to_string(), package["version"].as_str().unwrap_or_default().to_string(), dir.join("src")));
    }
    if found.is_empty() {
        bail!("none of {CRATES:?} are in this workspace's dependencies");
    }
    found.sort();
    Ok(found)
}

fn rust_files(dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for entry in std::fs::read_dir(&d).with_context(|| format!("listing {}", d.display()))? {
            let path = entry?.path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Appends one line per public item in `text`. Tracks the top-level `impl` or `pub trait` a line is in, and the
/// doc comment above it.
fn index_file(rel: &str, text: &str, out: &mut Vec<String>) {
    let lines: Vec<&str> = text.lines().collect();
    let mut context: Option<String> = None;
    let mut in_pub_trait = false;
    let mut doc: Option<String> = None;
    let mut in_tests = false;
    for (i, raw) in lines.iter().enumerate() {
        let line = raw.trim_end();
        let indent = line.len() - line.trim_start().len();
        let trimmed = line.trim_start();
        if trimmed.starts_with("#[cfg(test)]") {
            in_tests = indent == 0;
        }
        if in_tests {
            if indent == 0 && trimmed == "}" {
                in_tests = false;
            }
            continue;
        }
        if let Some(d) = trimmed.strip_prefix("///") {
            if doc.is_none() {
                doc = Some(d.trim().to_string());
            }
            continue;
        }
        if trimmed.starts_with("#[") || trimmed.is_empty() {
            continue;
        }
        if indent == 0 {
            if trimmed == "}" {
                context = None;
                in_pub_trait = false;
            } else if let Some(rest) = trimmed.strip_prefix("impl") {
                context = Some(impl_name(rest));
            } else if trimmed.starts_with("pub trait ") {
                in_pub_trait = true;
                context = Some(signature(&lines, i).trim_start_matches("pub ").to_string());
            }
        }
        let item = public_item(trimmed, indent, context.is_some(), in_pub_trait);
        if item {
            let mut entry = format!("{rel}:{}  ", i + 1);
            if indent > 0
                && let Some(ctx) = &context
            {
                let _ = write!(entry, "{ctx}  ");
            }
            entry.push_str(&signature(&lines, i));
            if let Some(d) = doc.as_deref().filter(|d| !d.is_empty()) {
                let _ = write!(entry, "  // {d}");
            }
            out.push(entry);
        }
        doc = None;
    }
}

/// `impl<T> Foo<T> for Bar {` → `impl Foo<T> for Bar`.
fn impl_name(rest: &str) -> String {
    let rest = rest.trim_start();
    let rest = if rest.starts_with('<') {
        let mut depth = 0;
        let mut end = 0;
        for (i, c) in rest.char_indices() {
            match c {
                '<' => depth += 1,
                '>' => {
                    depth -= 1;
                    if depth == 0 {
                        end = i + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        rest[end..].trim_start()
    } else {
        rest
    };
    format!("impl {}", rest.trim_end_matches('{').trim())
}

/// Public at the top level or inside an inherent impl; every method of a public trait.
fn public_item(trimmed: &str, indent: usize, in_impl: bool, in_pub_trait: bool) -> bool {
    const KINDS: &[&str] = &["fn ", "struct ", "enum ", "trait ", "type ", "const ", "static ", "mod ", "use "];
    let after_pub = trimmed.strip_prefix("pub ").map(|r| r.trim_start_matches("const ").trim_start_matches("async "));
    let public = match after_pub {
        Some(rest) => (indent == 0 || (in_impl && indent == 4)) && KINDS.iter().any(|k| rest.starts_with(k)),
        None => false,
    };
    public || (in_pub_trait && indent == 4 && trimmed.starts_with("fn "))
}

/// The item's signature: its lines up to the body or the semicolon, joined, shortened to 220 characters.
fn signature(lines: &[&str], start: usize) -> String {
    let mut sig = String::new();
    for line in lines.iter().skip(start).take(8) {
        let t = line.trim();
        let (part, done) = match t.find(" {") {
            Some(at) if !t.starts_with('{') => (&t[..at], true),
            _ if t.ends_with('{') => (t.trim_end_matches('{'), true),
            _ if t.ends_with(';') => (t, true),
            _ => (t, false),
        };
        if !sig.is_empty() && !sig.ends_with('(') && !part.starts_with(')') {
            sig.push(' ');
        }
        sig.push_str(part.trim());
        if done {
            break;
        }
    }
    let sig = sig.replace("( ", "(").replace(", )", ")").replace(",)", ")");
    if sig.chars().count() > 220 { format!("{}…", sig.chars().take(220).collect::<String>()) } else { sig }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexes_inherent_methods_trait_methods_and_top_level_items() {
        let src = "\
/// The input.
pub struct InputState {
    x: u8,
}

impl InputState {
    /// Set true to clear on Escape.
    pub fn clean_on_escape(mut self) -> Self {
        self
    }
    fn private(&self) {}
}

pub trait Sizable {
    fn small(self) -> Self;
}

impl Foo for InputState {
    fn not_listed(&self) {}
}

#[cfg(test)]
mod tests {
    pub fn hidden() {}
}
";
        let mut out = Vec::new();
        index_file("input/state.rs", src, &mut out);
        assert_eq!(
            out,
            vec![
                "input/state.rs:2  pub struct InputState  // The input.",
                "input/state.rs:8  impl InputState  pub fn clean_on_escape(mut self) -> Self  // Set true to clear on Escape.",
                "input/state.rs:14  pub trait Sizable",
                "input/state.rs:15  trait Sizable  fn small(self) -> Self;",
            ]
        );
    }

    #[test]
    fn multi_line_signatures_are_joined() {
        let src = "impl W {\n    pub fn set_value(\n        &mut self,\n        value: u8,\n    ) {\n    }\n}\n";
        let mut out = Vec::new();
        index_file("w.rs", src, &mut out);
        assert_eq!(out, vec!["w.rs:2  impl W  pub fn set_value(&mut self, value: u8)"]);
    }
}
