//! Build languages (BB-BUILD-04): one `-language` per language linked, or all twelve. A launch config saves
//! "Default", "All" or one language; Default means the game's language for Dev and all of them for Ship.

use crate::dvars::LaunchConfig;

use super::text::eq_ignore_case;

/// The languages the linker takes, in the official launcher's order.
pub const LANGUAGES: [&str; 12] = [
    "english",
    "french",
    "italian",
    "spanish",
    "german",
    "portuguese",
    "russian",
    "polish",
    "japanese",
    "traditionalchinese",
    "simplifiedchinese",
    "englisharabic",
];

pub const ALL: &str = "All";
pub const DEFAULT: &str = "Default";

/// `BuildLanguageValues`: "All", then each language.
pub const VALUES: [&str; 13] = [
    ALL,
    "english",
    "french",
    "italian",
    "spanish",
    "german",
    "portuguese",
    "russian",
    "polish",
    "japanese",
    "traditionalchinese",
    "simplifiedchinese",
    "englisharabic",
];

/// The menu's labels, matching [`VALUES`].
pub const LABELS: [&str; 13] = [
    "All languages",
    "English",
    "French",
    "Italian",
    "Spanish",
    "German",
    "Portuguese",
    "Russian",
    "Polish",
    "Japanese",
    "Traditional Chinese",
    "Simplified Chinese",
    "English Arabic",
];

/// A launch config's saved build language.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BuildLanguage {
    #[default]
    Default,
    All,
    /// An index into [`LANGUAGES`].
    One(usize),
}

impl BuildLanguage {
    /// The saved value, matched exactly as the C# app does; anything unknown is Default.
    pub fn from_setting(value: Option<&str>) -> Self {
        match value {
            Some(DEFAULT) | None => BuildLanguage::Default,
            Some(ALL) => BuildLanguage::All,
            Some(v) => LANGUAGES.iter().position(|l| *l == v).map_or(BuildLanguage::Default, BuildLanguage::One),
        }
    }

    pub fn setting(self) -> &'static str {
        match self {
            BuildLanguage::Default => DEFAULT,
            BuildLanguage::All => ALL,
            BuildLanguage::One(i) => LANGUAGES.get(i).copied().unwrap_or(DEFAULT),
        }
    }

    /// The language a build uses: "All" or a language name. Default is the game's language for Dev and "All"
    /// for Ship. `game_language` is what the Steam appmanifest says ("english" until it's read).
    pub fn effective(self, config: LaunchConfig, game_language: &str) -> String {
        match self {
            BuildLanguage::Default if config == LaunchConfig::Ship => ALL.to_string(),
            BuildLanguage::Default => game_language.to_string(),
            other => other.setting().to_string(),
        }
    }
}

/// The linker's language arguments for an effective language.
pub fn language_args(effective: &str) -> Vec<String> {
    if effective == ALL {
        LANGUAGES.iter().flat_map(|l| ["-language".to_string(), (*l).to_string()]).collect()
    } else {
        vec!["-language".to_string(), effective.to_string()]
    }
}

/// "English", "All languages": the label of a value (ignoring case), or "All languages" for an unknown one.
pub fn label_of(value: &str) -> &'static str {
    VALUES.iter().position(|v| eq_ignore_case(v, value)).map_or(LABELS[0], |i| LABELS[i])
}

/// The language button's tooltip: "Build language: English (default)".
pub fn tooltip(setting: BuildLanguage, effective: &str) -> String {
    let label = label_of(effective);
    if setting == BuildLanguage::Default {
        format!("Build language: {label} (default)")
    } else {
        format!("Build language: {label}")
    }
}

/// The Default entry in the language menu: "Default (Dev: English, Ship: all)".
pub fn default_option_label(game_language: &str) -> String {
    format!("Default (Dev: {}, Ship: all)", label_of(game_language))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_build_04_languages_default_dev_uses_game_language() {
        let lang = BuildLanguage::from_setting(Some("Default"));
        assert_eq!(lang.effective(LaunchConfig::Dev, "german"), "german");
        assert_eq!(language_args(&lang.effective(LaunchConfig::Dev, "german")), vec!["-language", "german"]);
        assert_eq!(tooltip(lang, "german"), "Build language: German (default)");
        assert_eq!(default_option_label("traditionalchinese"), "Default (Dev: Traditional Chinese, Ship: all)");
    }

    #[test]
    fn bb_build_04_languages_default_ship_links_all_twelve() {
        let effective = BuildLanguage::Default.effective(LaunchConfig::Ship, "german");
        assert_eq!(effective, "All");
        let args = language_args(&effective);
        assert_eq!(args.len(), 24);
        assert_eq!(
            args.join(" "),
            "-language english -language french -language italian -language spanish -language german -language portuguese \
             -language russian -language polish -language japanese -language traditionalchinese -language simplifiedchinese \
             -language englisharabic"
        );
        assert_eq!(tooltip(BuildLanguage::All, "All"), "Build language: All languages");
    }

    #[test]
    fn bb_build_04_saved_values_match_exactly() {
        assert_eq!(BuildLanguage::from_setting(Some("french")), BuildLanguage::One(1));
        assert_eq!(BuildLanguage::from_setting(Some("French")), BuildLanguage::Default);
        assert_eq!(BuildLanguage::from_setting(Some("all")), BuildLanguage::Default);
        assert_eq!(BuildLanguage::from_setting(None), BuildLanguage::Default);
        assert_eq!(BuildLanguage::One(1).effective(LaunchConfig::Ship, "german"), "french");
        assert_eq!(BuildLanguage::One(1).setting(), "french");
        assert_eq!(label_of("FRENCH"), "French");
        assert_eq!(label_of("klingon"), "All languages");
    }
}
