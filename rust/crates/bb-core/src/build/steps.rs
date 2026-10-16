//! The build steps a project has ticked: what the steps column edits, presets save, and the plan reads.

/// Compile's mode (`CompileModeIndex`: 0 = Ents, anything else = Full).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CompileMode {
    Ents,
    #[default]
    Full,
}

impl CompileMode {
    pub fn from_index(index: i32) -> Self {
        if index == 0 { CompileMode::Ents } else { CompileMode::Full }
    }

    pub fn index(self) -> i32 {
        match self {
            CompileMode::Ents => 0,
            CompileMode::Full => 1,
        }
    }

    /// The menu's label: "Ents" or "Full".
    pub fn label(self) -> &'static str {
        match self {
            CompileMode::Ents => "Ents",
            CompileMode::Full => "Full",
        }
    }
}

/// Light's quality (`LightQualityIndex`: 0 = Low, 2 = High, anything else = Medium).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LightQuality {
    Low,
    #[default]
    Medium,
    High,
}

impl LightQuality {
    pub fn from_index(index: i32) -> Self {
        match index {
            0 => LightQuality::Low,
            2 => LightQuality::High,
            _ => LightQuality::Medium,
        }
    }

    pub fn index(self) -> i32 {
        match self {
            LightQuality::Low => 0,
            LightQuality::Medium => 1,
            LightQuality::High => 2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LightQuality::Low => "Low",
            LightQuality::Medium => "Medium",
            LightQuality::High => "High",
        }
    }

    /// radiant_modtools' switch: `+low`, `+medium` or `+high`.
    pub fn switch(self) -> &'static str {
        match self {
            LightQuality::Low => "+low",
            LightQuality::Medium => "+medium",
            LightQuality::High => "+high",
        }
    }
}

/// A map's steps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MapSteps {
    pub compile: bool,
    pub compile_mode: CompileMode,
    pub light: bool,
    pub light_quality: LightQuality,
    pub link: bool,
}

/// One of a mod's zones (`zone_source\<zone>.zone`) and whether it's ticked.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Zone {
    pub mod_name: String,
    pub name: String,
    pub checked: bool,
}

/// What a project will build.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ProjectSteps {
    Map { name: String, steps: MapSteps },
    Mod { name: String, link: bool, zones: Vec<Zone> },
}

impl ProjectSteps {
    pub fn name(&self) -> &str {
        match self {
            ProjectSteps::Map { name, .. } | ProjectSteps::Mod { name, .. } => name,
        }
    }

    pub fn is_map(&self) -> bool {
        matches!(self, ProjectSteps::Map { .. })
    }

    pub fn link_checked(&self) -> bool {
        match self {
            ProjectSteps::Map { steps, .. } => steps.link,
            ProjectSteps::Mod { link, .. } => *link,
        }
    }

    /// `HasBuildStepsSelected`: a map with Compile, Light or Link; a mod with Link and at least one zone.
    pub fn has_steps(&self) -> bool {
        match self {
            ProjectSteps::Map { steps, .. } => steps.compile || steps.light || steps.link,
            ProjectSteps::Mod { link, zones, .. } => *link && zones.iter().any(|z| z.checked),
        }
    }

    /// `AreAllBuildStepsSelected`.
    pub fn all_selected(&self) -> bool {
        match self {
            ProjectSteps::Map { steps, .. } => steps.link && steps.compile && steps.light,
            ProjectSteps::Mod { link, zones, .. } => *link && zones.iter().all(|z| z.checked),
        }
    }

    /// The preset menu's "All steps" (`EnableAll`): every step and zone ticked; modes and quality unchanged.
    pub fn enable_all(&mut self) {
        match self {
            ProjectSteps::Map { steps, .. } => {
                steps.compile = true;
                steps.light = true;
                steps.link = true;
            }
            ProjectSteps::Mod { link, zones, .. } => {
                *link = true;
                zones.iter_mut().for_each(|z| z.checked = true);
            }
        }
    }

    /// The mod's zones summary on the steps row: "2 of 4". Empty for a map.
    pub fn zone_summary(&self) -> String {
        match self {
            ProjectSteps::Map { .. } => String::new(),
            ProjectSteps::Mod { zones, .. } => {
                format!("{} of {}", zones.iter().filter(|z| z.checked).count(), zones.len())
            }
        }
    }
}
