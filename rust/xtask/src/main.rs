//! Workspace tasks. `cargo xtask <task>`; see docs/rust/rules.md.
//!
//! - `lint-selftest`: proves the app-tier clippy rules fire on `lint-fixtures/app-tier`.
//! - `kit-index`: a grep-able index of GPUI Kit's public API in `target/kit-index/` (see `kit_index.rs`).

mod kit_index;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, bail};

/// Every rule the app-tier fixture breaks, as clippy names it.
const APP_TIER_EXPECTED: &[&str] = &[
    "disallowed method `gpui::div`",
    "disallowed method `gpui::rgb`",
    "disallowed method `gpui::Styled::bg`",
    "disallowed method `gpui::Styled::p_4`",
    "disallowed type `gpui::Div`",
    "disallowed method `std::thread::sleep`",
    "disallowed method `std::fs::read`",
];

fn main() -> ExitCode {
    let task = std::env::args().nth(1).unwrap_or_default();
    let result = match task.as_str() {
        "lint-selftest" => lint_selftest(),
        "kit-index" => kit_index::run(&workspace_root()),
        _ => Err(anyhow::anyhow!("usage: cargo xtask lint-selftest|kit-index")),
    };
    match result {
        Ok(report) => {
            report_line(&report);
            ExitCode::SUCCESS
        }
        Err(error) => {
            report_line(&format!("xtask: {error:#}"));
            ExitCode::FAILURE
        }
    }
}

fn report_line(text: &str) {
    use std::io::Write;
    writeln!(std::io::stdout(), "{text}").ok();
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().map(Path::to_path_buf).unwrap_or_default()
}

/// Runs clippy on the broken fixture and checks every expected rule fired.
fn lint_selftest() -> anyhow::Result<String> {
    let root = workspace_root();
    let fixture = root.join("lint-fixtures/app-tier");
    // Reuse the workspace's lockfile and target dir so GPUI isn't resolved or compiled a second time.
    std::fs::copy(root.join("Cargo.lock"), fixture.join("Cargo.lock")).context("copying Cargo.lock")?;
    let output = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(["clippy", "--quiet", "--manifest-path"])
        .arg(fixture.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", root.join("target"))
        .output()
        .context("running clippy on the fixture")?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    if output.status.success() {
        bail!("clippy passed on the broken fixture: the app-tier rules are not being enforced");
    }
    let missing: Vec<&str> = APP_TIER_EXPECTED.iter().copied().filter(|rule| !stderr.contains(rule)).collect();
    if !missing.is_empty() {
        bail!("these rules didn't fire on the fixture:\n  {}\n\nclippy said:\n{stderr}", missing.join("\n  "));
    }
    Ok(format!("lint-selftest: all {} app-tier rules fired on lint-fixtures/app-tier", APP_TIER_EXPECTED.len()))
}
