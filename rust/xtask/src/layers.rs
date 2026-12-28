//! Which crate may depend on which. Every member has a tier in `titanium-lint.toml`, and its tier says what it may
//! use: a rules crate only other rules crates, an effects crate anything but the UI.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use anyhow::{Context as _, bail};
use serde_json::Value;

/// What only the app (and the design system under it) may use.
const UI: &[&str] = &["gpui", "gpui-kit", "titanium", "chase"];
/// The harness, and the tier of its crate: nothing ships from it.
const BASE: &str = "base";

struct Member {
    name: String,
    /// Its folder from the workspace root, with `/`: "crates/bb-core".
    folder: String,
    dependencies: Vec<String>,
}

pub fn check(root: &Path) -> anyhow::Result<()> {
    let lint = std::fs::read_to_string(root.join("titanium-lint.toml")).context("reading titanium-lint.toml")?;
    let problems = problems(&members(root)?, &tiers(&lint)?);
    if !problems.is_empty() {
        bail!("\n  {}", problems.join("\n  "));
    }
    Ok(())
}

fn members(root: &Path) -> anyhow::Result<Vec<Member>> {
    let output = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .current_dir(root)
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .output()
        .context("running cargo metadata")?;
    let metadata: Value = serde_json::from_slice(&output.stdout).context("reading cargo metadata")?;
    let text = |value: &Value| value.as_str().unwrap_or_default().replace('\\', "/");
    let base = format!("{}/", text(&metadata["workspace_root"]));
    let packages = metadata["packages"].as_array().context("cargo metadata has no packages")?;
    Ok(packages
        .iter()
        .map(|package| Member {
            name: text(&package["name"]),
            folder: text(&package["manifest_path"])
                .trim_start_matches(&base)
                .trim_end_matches("/Cargo.toml")
                .to_string(),
            dependencies: package["dependencies"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|d| d["kind"].as_str() != Some("dev"))
                .map(|d| text(&d["name"]))
                .collect(),
        })
        .collect())
}

/// Each crate's tier by its folder. The app's file is the workspace's own, so that one names its crate.
fn tiers(lint: &str) -> anyhow::Result<BTreeMap<String, String>> {
    let lint: toml::Value = lint.parse().context("titanium-lint.toml")?;
    let files = lint.get("clippy").and_then(|c| c.get("file")).and_then(toml::Value::as_array);
    let files = files.context("titanium-lint.toml has no [[clippy.file]]")?;
    let text = |file: &toml::Value, key: &str| file.get(key).and_then(toml::Value::as_str).map(str::to_string);
    Ok(files
        .iter()
        .filter_map(|file| {
            let folder = match text(file, "crate") {
                Some(name) => format!("crates/{name}"),
                None => text(file, "path")?.trim_end_matches("/clippy.toml").to_string(),
            };
            Some((folder, text(file, "tier")?))
        })
        .collect())
}

fn problems(members: &[Member], tiers: &BTreeMap<String, String>) -> Vec<String> {
    let tier_of = |name: &str| {
        let member = members.iter().find(|m| m.name == name)?;
        tiers.get(&member.folder).map(String::as_str)
    };
    let mut problems = Vec::new();
    for member in members {
        let Some(tier) = tiers.get(&member.folder) else {
            problems.push(format!("{} has no tier in titanium-lint.toml", member.name));
            continue;
        };
        for dependency in &member.dependencies {
            let other = tier_of(dependency);
            let allowed = match tier.as_str() {
                "app" | BASE => other != Some(BASE),
                "core" => !UI.contains(&dependency.as_str()) && other.is_none_or(|t| t == "core"),
                _ => !UI.contains(&dependency.as_str()) && other.is_none_or(|t| t == "core" || t == tier),
            };
            if !allowed {
                problems.push(format!("{} ({tier}) may not depend on {dependency}", member.name));
            }
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINT: &str = r#"
        [[clippy.file]]
        path = "clippy.toml"
        tier = "app"
        crate = "ui"
        [[clippy.file]]
        path = "crates/rules/clippy.toml"
        tier = "core"
        [[clippy.file]]
        path = "crates/disk/clippy.toml"
        tier = "platform"
    "#;

    fn found(name: &str, dependencies: &[&str]) -> Vec<String> {
        let member = |name: &str, dependencies: &[&str]| Member {
            name: name.into(),
            folder: format!("crates/{name}"),
            dependencies: dependencies.iter().map(ToString::to_string).collect(),
        };
        let mut members: Vec<Member> = ["ui", "rules", "disk"].map(|n| member(n, &[])).into();
        members.retain(|m| m.name != name);
        members.push(member(name, dependencies));
        problems(&members, &tiers(LINT).unwrap())
    }

    #[test]
    fn a_crate_uses_only_what_its_tier_allows() {
        assert!(found("ui", &["titanium", "disk", "rules"]).is_empty());
        assert!(found("disk", &["rules", "serde"]).is_empty());
        assert_eq!(found("rules", &["serde", "disk"]), ["rules (core) may not depend on disk"]);
        assert_eq!(found("disk", &["titanium"]), ["disk (platform) may not depend on titanium"]);
        assert_eq!(found("disk", &["ui"]), ["disk (platform) may not depend on ui"]);
        assert_eq!(found("newcomer", &[]), ["newcomer has no tier in titanium-lint.toml"]);
    }
}
