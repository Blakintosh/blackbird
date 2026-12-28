//! Batch builds (BB-BATCH-02/03/05/06/08): several selected projects built one after another, each with its
//! own saved steps. New in the Rust port; the run itself is [`super::run`], one [`super::run::ProjectPlan`] per
//! project.

use super::lang::label_of;
use super::mode::BuildMode;
use super::preset::BuildPreset;
use super::steps::ProjectSteps;

/// The tree's Last build cell for a project waiting its turn, and for one a cancel left unbuilt.
pub const QUEUED: &str = "Queued";
pub const NOT_BUILT: &str = "Not built";

/// The selection in tree order (projects build in the order the tree shows them), whatever order they were
/// selected in. Keys not in the tree are dropped.
pub fn in_tree_order<K: PartialEq + Clone>(selected: &[K], tree: &[K]) -> Vec<K> {
    tree.iter().filter(|k| selected.contains(k)).cloned().collect()
}

/// The Build button for a selection of `selected` projects, of which `runnable` have something to build: "Build 2 & run",
/// "Build 1 of 3". The count is what will build, never what is ticked.
pub fn build_button_text(selected: usize, runnable: usize, mode: BuildMode) -> String {
    let count = if runnable == selected { runnable.to_string() } else { format!("{runnable} of {selected}") };
    format!("Build {count}{}", if mode.runs_after() { " & run" } else { "" })
}

/// Why a batch leaves a project out, or `None` when it builds.
pub fn skipped(steps: &ProjectSteps) -> Option<&'static str> {
    match steps {
        _ if steps.has_steps() => None,
        ProjectSteps::Map { .. } => Some("Skipped: no steps are ticked"),
        ProjectSteps::Mod { link: false, .. } => Some("Skipped: Link is off"),
        ProjectSteps::Mod { .. } => Some("Skipped: no zone is ticked"),
    }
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
    fn bb_batch_03_the_button_counts_what_builds() {
        assert_eq!(build_button_text(3, 3, BuildMode::Build), "Build 3");
        assert_eq!(build_button_text(3, 1, BuildMode::BuildAndRun), "Build 1 of 3 & run");
    }

    #[test]
    fn bb_batch_02_step_summaries_and_skips() {
        let steps = MapSteps {
            compile: true,
            compile_mode: CompileMode::Full,
            light: true,
            light_quality: LightQuality::High,
            link: true,
        };
        let map = ProjectSteps::Map { name: "zm_a".into(), steps };
        assert_eq!(step_summary(&map, "english"), "Compile · Light (high) · Link · English");
        assert_eq!(skipped(&map), None);
        let zone = |name: &str, checked| Zone { mod_name: "m".into(), name: name.into(), checked };
        let mod_with = |link, zones| ProjectSteps::Mod { name: "m".into(), link, zones };
        assert_eq!(
            step_summary(&mod_with(true, vec![zone("core", true), zone("extra", false), zone("guns", true)]), "All"),
            "Link core, guns · All languages"
        );
        assert_eq!(skipped(&mod_with(false, vec![zone("core", true)])), Some("Skipped: Link is off"));
        assert_eq!(skipped(&mod_with(true, vec![zone("core", false)])), Some("Skipped: no zone is ticked"));
        assert_eq!(
            skipped(&ProjectSteps::Map { name: "zm_a".into(), steps: MapSteps::default() }),
            Some("Skipped: no steps are ticked")
        );
    }
}
