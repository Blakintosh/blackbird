//! Build presets (BB-BUILD-16): named step sets, plus the "All steps" and "Custom" faces of the preset button.
//! Ported from `Models/ProjectSettings.cs` `BuildPreset` and the preset half of `MainWindowViewModel`.

use serde::{Deserialize, Serialize};

use super::steps::{CompileMode, LightQuality, ProjectSteps};
use super::text::{cmp_ignore_case, eq_ignore_case};

pub const ALL_STEPS_NAME: &str = "All steps";
pub const CUSTOM_NAME: &str = "Custom";
pub const MAX_NAME_LENGTH: usize = 40;

fn one() -> i32 {
    1
}

/// A saved step set, stored as the C# app stores it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct BuildPreset {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub is_compile_checked: bool,
    #[serde(default = "one")]
    pub compile_mode_index: i32,
    #[serde(default)]
    pub is_light_checked: bool,
    #[serde(default = "one")]
    pub light_quality_index: i32,
    #[serde(default)]
    pub is_link_checked: bool,
    #[serde(default)]
    pub checked_zones: Option<Vec<String>>,
}

impl BuildPreset {
    /// `CreateCurrentBuildPreset`: what's ticked now, under `name`.
    pub fn from_steps(name: &str, current: &ProjectSteps) -> Self {
        match current {
            ProjectSteps::Map { steps, .. } => BuildPreset {
                name: name.to_string(),
                is_compile_checked: steps.compile,
                compile_mode_index: steps.compile_mode.index(),
                is_light_checked: steps.light,
                light_quality_index: steps.light_quality.index(),
                is_link_checked: steps.link,
                checked_zones: None,
            },
            ProjectSteps::Mod { link, zones, .. } => BuildPreset {
                name: name.to_string(),
                is_compile_checked: false,
                compile_mode_index: 1,
                is_light_checked: false,
                light_quality_index: 1,
                is_link_checked: *link,
                checked_zones: Some(zones.iter().filter(|z| z.checked).map(|z| z.name.clone()).collect()),
            },
        }
    }

    /// What the preset runs, as its menu tooltip says: "Compile · Light (high) · Link 2 zones".
    pub fn summary(&self) -> String {
        let mut steps: Vec<String> = Vec::new();
        if self.is_compile_checked {
            steps.push(if self.compile_mode_index == 0 { "Compile (ents)" } else { "Compile" }.to_string());
        }
        if self.is_light_checked {
            steps.push(
                match self.light_quality_index {
                    0 => "Light (low)",
                    2 => "Light (high)",
                    _ => "Light",
                }
                .to_string(),
            );
        }
        if self.is_link_checked {
            steps.push(match &self.checked_zones {
                Some(zones) if !zones.is_empty() => {
                    format!("Link {} zone{}", zones.len(), if zones.len() == 1 { "" } else { "s" })
                }
                _ => "Link".to_string(),
            });
        }
        if steps.is_empty() {
            steps.push("No steps".to_string());
        }
        steps.join(" · ")
    }

    /// `PresetMatchesCurrentSteps`. The build mode isn't part of a preset.
    pub fn matches(&self, current: &ProjectSteps) -> bool {
        if self.is_link_checked != current.link_checked() {
            return false;
        }
        match current {
            ProjectSteps::Map { steps, .. } => {
                self.is_compile_checked == steps.compile
                    && self.is_light_checked == steps.light
                    && (!steps.compile || self.compile_mode_index == steps.compile_mode.index())
                    && (!steps.light || self.light_quality_index == steps.light_quality.index())
            }
            ProjectSteps::Mod { zones, .. } => {
                let saved = self.checked_zones.as_deref().unwrap_or_default();
                zones.iter().all(|z| z.checked == saved.iter().any(|s| eq_ignore_case(s, &z.name)))
            }
        }
    }

    /// `ApplyBuildPreset`: the steps with this preset's ticks. A mod's zones change only when the preset has a list.
    pub fn apply(&self, current: &ProjectSteps) -> ProjectSteps {
        let mut next = current.clone();
        match &mut next {
            ProjectSteps::Map { steps, .. } => {
                steps.compile = self.is_compile_checked;
                steps.compile_mode = CompileMode::from_index(self.compile_mode_index);
                steps.light = self.is_light_checked;
                steps.light_quality = LightQuality::from_index(self.light_quality_index);
                steps.link = self.is_link_checked;
            }
            ProjectSteps::Mod { link, zones, .. } => {
                *link = self.is_link_checked;
                if let Some(saved) = &self.checked_zones {
                    for zone in zones.iter_mut() {
                        zone.checked = saved.iter().any(|s| eq_ignore_case(s, &zone.name));
                    }
                }
            }
        }
        next
    }
}

/// The first saved preset matching what's ticked now.
pub fn matching<'a>(presets: &'a [BuildPreset], current: &ProjectSteps) -> Option<&'a BuildPreset> {
    presets.iter().find(|p| p.matches(current))
}

/// The preset button's face: a matching preset's name, "All steps" when everything is ticked, else "Custom".
pub fn label(presets: &[BuildPreset], current: &ProjectSteps) -> String {
    matching(presets, current).map_or_else(
        || if current.all_selected() { ALL_STEPS_NAME } else { CUSTOM_NAME }.to_string(),
        |p| p.name.clone(),
    )
}

/// The Save build preset prompt's check on the typed name, or None when it can be saved.
pub fn validate_name(text: &str) -> Option<&'static str> {
    if text.is_empty() {
        Some("Enter a name.")
    } else if text.chars().count() > MAX_NAME_LENGTH {
        Some("Use 40 characters or fewer.")
    } else if text == ALL_STEPS_NAME || text == CUSTOM_NAME {
        Some("That name is taken by Blackbird. Choose another.")
    } else {
        None
    }
}

/// `SaveCurrentBuildPreset`: replaces a preset of the same name (ignoring case) and keeps the list sorted by
/// name. A blank name changes nothing.
pub fn save(presets: &[BuildPreset], name: &str, current: &ProjectSteps) -> Vec<BuildPreset> {
    let name = name.trim();
    if name.is_empty() {
        return presets.to_vec();
    }
    let mut next: Vec<BuildPreset> = presets.iter().filter(|p| !eq_ignore_case(&p.name, name)).cloned().collect();
    next.push(BuildPreset::from_steps(name, current));
    next.sort_by(|a, b| cmp_ignore_case(&a.name, &b.name));
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::steps::{MapSteps, Zone};

    fn map(compile: bool, light: bool, link: bool) -> ProjectSteps {
        ProjectSteps::Map {
            name: "zm_x".into(),
            steps: MapSteps {
                compile,
                light,
                link,
                compile_mode: CompileMode::Full,
                light_quality: LightQuality::High,
            },
        }
    }

    fn mod_steps(link: bool, ticks: &[bool]) -> ProjectSteps {
        let zones = ["core", "weapons", "sounds"]
            .iter()
            .zip(ticks)
            .map(|(n, c)| Zone { mod_name: "m".into(), name: (*n).into(), checked: *c })
            .collect();
        ProjectSteps::Mod { name: "m".into(), link, zones }
    }

    #[test]
    fn bb_build_16_preset_label_all_steps_custom_and_named() {
        assert_eq!(label(&[], &map(true, true, true)), "All steps");
        assert_eq!(label(&[], &map(true, false, true)), "Custom");
        assert_eq!(label(&[], &mod_steps(true, &[true, true, true])), "All steps");
        assert_eq!(label(&[], &mod_steps(false, &[true, true, true])), "Custom");
        let presets = save(&[], "Quick", &map(false, false, true));
        assert_eq!(label(&presets, &map(false, false, true)), "Quick");
        assert_eq!(label(&presets, &map(true, false, true)), "Custom");
        // Compile mode only matters when Compile is ticked.
        let ents = BuildPreset { compile_mode_index: 0, ..BuildPreset::from_steps("Ents", &map(false, false, true)) };
        assert!(ents.matches(&map(false, false, true)));
        let full_compile = save(&[], "Full", &map(true, false, false));
        let mut ents_now = map(true, false, false);
        if let ProjectSteps::Map { steps, .. } = &mut ents_now {
            steps.compile_mode = CompileMode::Ents;
        }
        assert!(!full_compile[0].matches(&ents_now));
    }

    #[test]
    fn bb_build_16_presets_save_sorted_and_replace_ignoring_case() {
        let a = save(&[], "beta", &map(true, false, false));
        let b = save(&a, "Alpha", &map(false, true, false));
        let c = save(&b, "BETA", &map(false, false, true));
        assert_eq!(c.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), vec!["Alpha", "BETA"]);
        assert_eq!(save(&c, "  ", &map(true, true, true)), c);
        assert_eq!(validate_name(""), Some("Enter a name."));
        assert_eq!(validate_name(&"x".repeat(41)), Some("Use 40 characters or fewer."));
        assert_eq!(validate_name("All steps"), Some("That name is taken by Blackbird. Choose another."));
        assert_eq!(validate_name("Custom"), Some("That name is taken by Blackbird. Choose another."));
        assert_eq!(validate_name("custom"), None);
    }

    #[test]
    fn bb_build_16_preset_summary_and_zones() {
        let p = BuildPreset::from_steps("p", &map(true, true, true));
        assert_eq!(p.summary(), "Compile · Light (high) · Link");
        let ents = BuildPreset { compile_mode_index: 0, light_quality_index: 0, ..p.clone() };
        assert_eq!(ents.summary(), "Compile (ents) · Light (low) · Link");
        assert_eq!(BuildPreset::from_steps("n", &map(false, false, false)).summary(), "No steps");
        let m = BuildPreset::from_steps("m", &mod_steps(true, &[true, false, false]));
        assert_eq!(m.summary(), "Link 1 zone");
        assert_eq!(BuildPreset::from_steps("m", &mod_steps(true, &[true, true, false])).summary(), "Link 2 zones");
        assert!(m.matches(&mod_steps(true, &[true, false, false])));
        assert!(!m.matches(&mod_steps(true, &[true, true, false])));
        let applied = m.apply(&mod_steps(false, &[false, true, true]));
        assert_eq!(applied, mod_steps(true, &[true, false, false]));
        let json = serde_json::to_string(&m).unwrap();
        assert_eq!(
            json,
            r#"{"Name":"m","IsCompileChecked":false,"CompileModeIndex":1,"IsLightChecked":false,"LightQualityIndex":1,"IsLinkChecked":true,"CheckedZones":["core"]}"#
        );
        let mut all = mod_steps(false, &[false, true, false]);
        all.enable_all();
        assert_eq!(all, mod_steps(true, &[true, true, true]));
        assert_eq!(mod_steps(true, &[true, false, true]).zone_summary(), "2 of 3");
    }
}
