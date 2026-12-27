//! Batch builds (BB-BATCH-02/03/05/06/08): several selected projects built one after another, each with its
//! own saved steps. New in the Rust port; the run itself is [`super::run`], one [`super::run::ProjectPlan`] per
//! project.

use super::lang::label_of;
use super::mode::BuildMode;
use super::preset::BuildPreset;
use super::steps::ProjectSteps;

/// The steps column's note with more than one project selected.
pub const MULTI_SELECT_NOTE: &str = "Each project builds with its own saved steps. Select one project to change them.";
/// The tree's Last build cell for a project waiting its turn, and for one a cancel left unbuilt.
pub const QUEUED: &str = "Queued";
pub const NOT_BUILT: &str = "Not built";

/// The selection in tree order (projects build in the order the tree shows them), whatever order they were
/// selected in. Keys not in the tree are dropped.
pub fn in_tree_order<K: PartialEq + Clone>(selected: &[K], tree: &[K]) -> Vec<K> {
    tree.iter().filter(|k| selected.contains(k)).cloned().collect()
}

/// The Build button: "Build 3 projects" for a batch, else the mode's label.
pub fn build_button_text(selected: usize, mode: BuildMode) -> String {
    if selected > 1 { format!("Build {selected} projects") } else { mode.label().to_string() }
}

/// One line of the read-only summary (BB-BATCH-02): "zm_castle_redux · Compile · Light (high) · Link ·
/// English". `effective_language` is the project's own saved language, resolved for its launch config.
pub fn summary_line(name: &str, steps: &ProjectSteps, effective_language: &str) -> String {
    format!("{name} · {}", step_summary(steps, effective_language))
}

/// The requested steps and language, independent of any later edits to a project's name or presets.
pub fn step_summary(steps: &ProjectSteps, effective_language: &str) -> String {
    let what = match steps {
        _ if !steps.has_steps() => "No steps".to_string(),
        ProjectSteps::Mod { zones, .. } => {
            let ticked: Vec<&str> = zones.iter().filter(|z| z.checked).map(|z| z.name.as_str()).collect();
            format!("Link {}", ticked.join(", "))
        }
        ProjectSteps::Map { .. } => BuildPreset::from_steps("", steps).summary(),
    };
    format!("{what} · {}", label_of(effective_language))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::steps::{CompileMode, LightQuality, MapSteps, Zone};

    #[test]
    fn bb_batch_05_projects_build_in_tree_order() {
        let tree = ["map:zm_a", "map:zm_b", "mod:m1", "mod:m2"];
        assert_eq!(in_tree_order(&["mod:m1", "map:zm_b", "gone"], &tree), vec!["map:zm_b", "mod:m1"]);
    }

    #[test]
    fn bb_batch_03_button_text() {
        assert_eq!(build_button_text(3, BuildMode::BuildAndRun), "Build 3 projects");
        assert_eq!(build_button_text(1, BuildMode::BuildAndRun), "Build & run");
    }

    #[test]
    fn bb_batch_02_summary_lines() {
        let map = ProjectSteps::Map {
            name: "zm_a".into(),
            steps: MapSteps { compile: true, compile_mode: CompileMode::Full, light: true, light_quality: LightQuality::High, link: true },
        };
        assert_eq!(summary_line("zm_a", &map, "english"), "zm_a · Compile · Light (high) · Link · English");
        let zones = vec![
            Zone { mod_name: "m".into(), name: "core".into(), checked: true },
            Zone { mod_name: "m".into(), name: "extra".into(), checked: false },
            Zone { mod_name: "m".into(), name: "guns".into(), checked: true },
        ];
        let m = ProjectSteps::Mod { name: "m".into(), link: true, zones: zones.clone() };
        assert_eq!(summary_line("m", &m, "All"), "m · Link core, guns · All languages");
        let off = ProjectSteps::Mod { name: "m".into(), link: false, zones };
        assert_eq!(summary_line("m", &off, "All"), "m · No steps · All languages");
        assert_eq!(MULTI_SELECT_NOTE, "Each project builds with its own saved steps. Select one project to change them.");
    }
}
