//! Removing identical later duplicates of legacy GDT asset blocks (C# `CleanDuplicateGdtAssetsAsync`). Each cleaned
//! GDT is swapped in whole, and its original goes to the Recycle Bin, so the cleanup asks no confirmation.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use super::gdt::{GdtBlock, apply_removals, legacy_gdt_blocks, plan_duplicate_removals};
use super::parse::{plural, thousands};
use super::{AnalysisInput, AnalysisIssue, AnalysisResult, IssueStatus, analyze_project};
use crate::recycle::{RecycleOutcome, Recycler};
use crate::text::{self, TextEncoding};

const CHECK: &str = "GDT duplicate cleanup";

/// Removes every identical later duplicate, then analyzes again. The result leads with what the cleanup did.
pub fn clean_duplicate_gdt_assets(input: AnalysisInput<'_>, bin: &dyn Recycler) -> AnalysisResult {
    let folder = &input.project.path;
    let removals = find_removals(folder);
    let never = AtomicBool::new(false);
    let analyze = || analyze_project(input, &never).unwrap_or_default();
    if removals.is_empty() {
        let mut result = analyze();
        let detail = "No safely removable duplicate GDT asset blocks were found.".to_owned();
        result.issues.insert(0, AnalysisIssue::new(IssueStatus::Info, CHECK, detail, folder, 0));
        return result;
    }

    let outcome = apply(&removals, bin);
    let mut result = analyze();
    for (file, message) in &outcome.failures {
        result.issues.insert(0, AnalysisIssue::new(IssueStatus::Warning, CHECK, message.clone(), file, 0));
    }
    if outcome.skipped > 0 {
        let detail = format!(
            "Skipped {} block{} that changed since the analysis. Analyze again, then clean.",
            thousands(outcome.skipped),
            plural(outcome.skipped)
        );
        result.issues.insert(0, AnalysisIssue::new(IssueStatus::Warning, CHECK, detail, folder, 0));
    }
    let touched = outcome.touched.len();
    if touched == 0 {
        return result;
    }
    let detail = format!(
        "Removed {} duplicate GDT asset block{} from {} file{}. The original{} in the Recycle Bin.",
        thousands(outcome.removed),
        plural(outcome.removed),
        thousands(touched),
        plural(touched),
        if touched == 1 { " is" } else { "s are" }
    );
    let first = outcome.touched.first().map_or(folder.as_path(), PathBuf::as_path);
    result.issues.insert(0, AnalysisIssue::new(IssueStatus::Info, CHECK, detail, first, 0));
    result
}

fn find_removals(folder: &Path) -> Vec<GdtBlock> {
    let (files, _) = crate::walk::files_skipping_inaccessible(folder);
    let blocks = files
        .iter()
        .filter(|f| {
            let name = f.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            text::extension_of(&name) == ".gdt"
        })
        // Read exactly as the cleanup reads it, so block texts compare like for like. An unreadable GDT is
        // reported by the analysis; there's nothing to clean in one.
        .filter_map(|file| Some(legacy_gdt_blocks(file, &text::read_text(file).ok()?.text)))
        .flatten()
        .collect();
    plan_duplicate_removals(blocks)
}

#[derive(Default)]
struct Outcome {
    touched: Vec<PathBuf>,
    failures: Vec<(PathBuf, String)>,
    removed: usize,
    skipped: usize,
}

fn apply(removals: &[GdtBlock], bin: &dyn Recycler) -> Outcome {
    let mut outcome = Outcome::default();
    let mut files: Vec<(String, Vec<&GdtBlock>)> = Vec::new();
    for removal in removals {
        let key = removal.file.to_string_lossy().to_lowercase();
        match files.iter_mut().find(|(k, _)| *k == key) {
            Some((_, group)) => group.push(removal),
            None => files.push((key, vec![removal])),
        }
    }
    for (_, group) in files {
        let file = group[0].file.clone();
        let content = match text::read_text(&file) {
            Ok(content) => content,
            Err(error) => {
                let message = text::describe("Couldn't clean this file, so it was left as it was.", &error);
                outcome.failures.push((file, message));
                continue;
            }
        };
        let (cleaned, removed, skipped) = apply_removals(&content.text, &group);
        outcome.removed += removed;
        outcome.skipped += skipped;
        let Some(cleaned) = cleaned else { continue };
        match replace_via_recycle_bin(&file, &cleaned, content.encoding, bin) {
            Ok(()) => outcome.touched.push(file),
            Err(message) => outcome.failures.push((file, message)),
        }
    }
    outcome
}

/// Writes the cleaned GDT beside the original, flushed to disk, swaps it into place, then sends the original to the
/// Recycle Bin so the cleanup can be undone from there. The error is the sentence to show.
///
/// The C# swaps with `File.Replace` in one step; this crate can't call Win32 directly, so the swap is two renames,
/// and a failed second rename puts the original back.
fn replace_via_recycle_bin(file: &Path, text: &str, encoding: TextEncoding, bin: &dyn Recycler) -> Result<(), String> {
    let left_alone =
        |error: &io::Error| crate::text::describe("Couldn't clean this file, so it was left as it was.", error);
    let temp = PathBuf::from(format!("{}.blackbird-tmp", file.display()));
    let backup = PathBuf::from(format!("{}.{}.blackbird-original", file.display(), uuid::Uuid::new_v4().simple()));
    let swapped = (|| {
        let mut out = fs::File::create(&temp)?;
        out.write_all(&text::encode(text, encoding))?;
        out.sync_all()?;
        drop(out);
        fs::rename(file, &backup)?;
        if let Err(error) = fs::rename(&temp, file) {
            let _ = fs::rename(&backup, file);
            return Err(error);
        }
        Ok(())
    })();
    if let Err(error) = swapped {
        let _ = fs::remove_file(&temp);
        return Err(left_alone(&error));
    }

    let recycled = matches!(bin.recycle(std::slice::from_ref(&backup)), Ok(RecycleOutcome::Recycled));
    if !recycled && backup.exists() {
        let name = backup.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        return Err(format!("Cleaned, but the original couldn't go to the Recycle Bin, so it's beside it as {name}."));
    }
    Ok(())
}
