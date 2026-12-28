//! Batch builds (BB-BATCH-02/03/05/06/08): several selected projects built one after another, each with its
//! own saved steps. New in the Rust port; the run itself is [`super::run`], one [`super::run::ProjectPlan`] per
//! project.

use super::lang::label_of;
use super::preset::BuildPreset;
use super::steps::{MapSteps, ProjectSteps, Zone};

/// The tree's Last build cell for a project waiting its turn, and for one a cancel left unbuilt.
pub const QUEUED: &str = "Queued";
pub const NOT_BUILT: &str = "Not built";

/// The selection in tree order (projects build in the order the tree shows them), whatever order they were
/// selected in. Keys not in the tree are dropped.
pub fn in_tree_order<K: PartialEq + Clone>(selected: &[K], tree: &[K]) -> Vec<K> {
    tree.iter().filter(|k| selected.contains(k)).cloned().collect()
}

/// Why a batch leaves a project out, or `None` when it builds.
pub fn skipped(steps: &ProjectSteps) -> Option<&'static str> {
    match steps {
        _ if steps.has_steps() => None,
        ProjectSteps::Map { .. } => Some("Skipped · No steps ticked"),
        ProjectSteps::Mod { link: false, .. } => Some("Skipped · Link is off"),
        ProjectSteps::Mod { .. } => Some("Skipped · No zone ticked"),
    }
}

/// The programs and modules a request names, for comparing it with a later one.
pub struct Tools<'a> {
    pub compiler: &'a str,
    pub linker: &'a str,
    /// The launch config a link by Dragon builds for ("Dev" or "Ship"). The stock linker has one profile.
    pub profile: Option<&'a str>,
    pub modules: &'a [String],
}

/// The request as a line per step, each with the program it asked for: "Link core_mod · Dragon · Dev · Weapon Tech · English".
/// A step that's off isn't there, and neither is its program.
pub fn request(steps: &ProjectSteps, tools: &Tools, effective_language: &str) -> Vec<String> {
    let (compile, light, link) = match steps {
        _ if !steps.has_steps() => return vec!["No steps".to_string()],
        ProjectSteps::Map { steps: s, .. } => {
            let only = |f: fn(&mut MapSteps)| {
                let mut one = MapSteps { compile: false, light: false, link: false, ..*s };
                f(&mut one);
                BuildPreset::from_steps("", &ProjectSteps::Map { name: String::new(), steps: one }).summary()
            };
            (
                s.compile.then(|| only(|m| m.compile = true)),
                s.light.then(|| only(|m| m.light = true)),
                s.link.then(|| "Link".to_string()),
            )
        }
        ProjectSteps::Mod { zones, .. } => (None, None, Some(format!("Link {}", ticked(zones)))),
    };
    let mut lines: Vec<String> =
        compile.map(|c| format!("{c} · {}", tools.compiler)).into_iter().chain(light).collect();
    lines.extend(link.map(|link| {
        let mut parts = vec![link, tools.linker.to_string()];
        parts.extend(tools.profile.map(str::to_string));
        parts.extend(tools.modules.iter().cloned());
        parts.push(label_of(effective_language).to_string());
        parts.join(" · ")
    }));
    lines
}

fn ticked(zones: &[Zone]) -> String {
    zones.iter().filter(|z| z.checked).map(|z| z.name.as_str()).collect::<Vec<_>>().join(", ")
}

/// The requested steps and language, independent of any later edits to a project's name or presets.
pub fn step_summary(steps: &ProjectSteps, effective_language: &str) -> String {
    let what = match steps {
        _ if !steps.has_steps() => "No steps".to_string(),
        ProjectSteps::Mod { zones, .. } => {
            format!("Link {}", ticked(zones))
        }
        ProjectSteps::Map { .. } => BuildPreset::from_steps("", steps).summary(),
    };
    format!("{what} · {}", label_of(effective_language))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::steps::{CompileMode, LightQuality};

    #[test]
    fn bb_batch_05_projects_build_in_tree_order() {
        let tree = ["map:zm_a", "map:zm_b", "mod:m1", "mod:m2"];
        assert_eq!(in_tree_order(&["mod:m1", "map:zm_b", "gone"], &tree), vec!["map:zm_b", "mod:m1"]);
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
        let modules = ["Weapon Tech".to_string()];
        let tools = Tools { compiler: "cod2map64", linker: "Dragon", profile: Some("Ship"), modules: &modules };
        assert_eq!(
            request(&map, &tools, "english"),
            ["Compile · cod2map64", "Light (high)", "Link · Dragon · Ship · Weapon Tech · English"]
        );
        let zone = |name: &str, checked| Zone { mod_name: "m".into(), name: name.into(), checked };
        let mod_with = |link, zones| ProjectSteps::Mod { name: "m".into(), link, zones };
        assert_eq!(
            step_summary(&mod_with(true, vec![zone("core", true), zone("extra", false), zone("guns", true)]), "All"),
            "Link core, guns · All languages"
        );
        assert_eq!(skipped(&mod_with(false, vec![zone("core", true)])), Some("Skipped · Link is off"));
        assert_eq!(skipped(&mod_with(true, vec![zone("core", false)])), Some("Skipped · No zone ticked"));
        assert_eq!(
            skipped(&ProjectSteps::Map { name: "zm_a".into(), steps: MapSteps::default() }),
            Some("Skipped · No steps ticked")
        );
    }
}
