//! The language Black Ops III runs in, and the names the linker takes for it.

use std::path::Path;

use crate::probe::{Probe, normalize_path};
use crate::steam::{GAME_APP_ID, manifest_file_name, user_config_language_from_acf};

/// A language the BO3 linker builds for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GameLanguage {
    /// `english`
    #[default]
    English,
    /// `french`
    French,
    /// `italian`
    Italian,
    /// `spanish`
    Spanish,
    /// `german`
    German,
    /// `portuguese`
    Portuguese,
    /// `russian`
    Russian,
    /// `polish`
    Polish,
    /// `japanese`
    Japanese,
    /// `traditionalchinese`
    TraditionalChinese,
    /// `simplifiedchinese`
    SimplifiedChinese,
    /// `englisharabic`
    EnglishArabic,
}

impl GameLanguage {
    /// The name the linker and the game's folders use.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::English => "english",
            Self::French => "french",
            Self::Italian => "italian",
            Self::Spanish => "spanish",
            Self::German => "german",
            Self::Portuguese => "portuguese",
            Self::Russian => "russian",
            Self::Polish => "polish",
            Self::Japanese => "japanese",
            Self::TraditionalChinese => "traditionalchinese",
            Self::SimplifiedChinese => "simplifiedchinese",
            Self::EnglishArabic => "englisharabic",
        }
    }

    /// Steam's name for a language, as an appmanifest stores it, to the game's. Case-insensitive.
    /// `None` for a language BO3 doesn't ship.
    #[must_use]
    pub fn from_steam(steam: &str) -> Option<Self> {
        Some(match steam.to_ascii_lowercase().as_str() {
            "english" => Self::English,
            "french" => Self::French,
            "italian" => Self::Italian,
            "spanish" | "latam" => Self::Spanish,
            "german" => Self::German,
            "portuguese" | "brazilian" => Self::Portuguese,
            "russian" => Self::Russian,
            "polish" => Self::Polish,
            "japanese" => Self::Japanese,
            "tchinese" => Self::TraditionalChinese,
            "schinese" => Self::SimplifiedChinese,
            "arabic" => Self::EnglishArabic,
            _ => return None,
        })
    }
}

impl std::fmt::Display for GameLanguage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The language Steam runs Black Ops III in, from `appmanifest_311210.acf` in the `steamapps`
/// folder two levels above the game folder (`<lib>\steamapps\common\<game>`). English when the
/// manifest is missing or unreadable, has no `UserConfig` language, or names one BO3 doesn't ship.
#[must_use]
pub fn detect_game_language(game_path: &str, probe: &dyn Probe) -> GameLanguage {
    let game = normalize_path(game_path, probe);
    let steamapps = Path::new(&game).parent().and_then(Path::parent).filter(|p| !p.as_os_str().is_empty());
    let Some(steamapps) = steamapps else {
        return GameLanguage::English;
    };
    // Whatever the grandparent is called: the C# doesn't check it's really `steamapps`.
    let manifest = steamapps.join(manifest_file_name(GAME_APP_ID));
    if !probe.is_file(&manifest) {
        return GameLanguage::English;
    }
    probe
        .read_to_string(&manifest)
        .as_deref()
        .and_then(user_config_language_from_acf)
        .and_then(|steam| GameLanguage::from_steam(&steam))
        .unwrap_or_default()
}
