//! The strings and integers C# stores as state, as enums. Each serializes back to exactly what C# writes, and each
//! keeps a value it doesn't know in `Other`, so a file round-trips unchanged.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// An enum C# stores as an `int` (a combo box index). `null` reads as the default, as a missing key does.
macro_rules! index_enum {
    (
        $(#[$meta:meta])*
        $name:ident, default $default:ident {
            $( $(#[$vmeta:meta])* $variant:ident = $index:literal ),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name {
            $( $(#[$vmeta])* $variant, )+
            /// An index this version doesn't know, kept as written.
            Other(i32),
        }

        impl Default for $name {
            fn default() -> Self {
                Self::$default
            }
        }

        impl $name {
            /// The index C# stores.
            #[must_use]
            pub const fn index(self) -> i32 {
                match self {
                    $( Self::$variant => $index, )+
                    Self::Other(index) => index,
                }
            }

            #[must_use]
            pub const fn from_index(index: i32) -> Self {
                match index {
                    $( $index => Self::$variant, )+
                    other => Self::Other(other),
                }
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_i32(self.index())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                Ok(Option::<i32>::deserialize(deserializer)?.map_or_else(Self::default, Self::from_index))
            }
        }
    };
}

index_enum! {
    /// `LaunchConfigIndex`: the active environment.
    LaunchConfig, default Dev {
        Dev = 0,
        Ship = 1,
    }
}

impl LaunchConfig {
    /// The key its dvars and build language are saved under (`LaunchConfig.Dev`/`Ship` in C#). `None` for an index
    /// this version doesn't know.
    #[must_use]
    pub const fn key(self) -> Option<&'static str> {
        match self {
            Self::Dev => Some("Dev"),
            Self::Ship => Some("Ship"),
            Self::Other(_) => None,
        }
    }

    /// The saved build language meaning "the launcher's default" (`LaunchConfig.DefaultBuildLanguage`).
    pub const DEFAULT_BUILD_LANGUAGE: &'static str = "Default";
}

index_enum! {
    /// `CompileModeIndex`. The build bar calls index 0 "Compile (ents)".
    CompileMode, default Full {
        EntsOnly = 0,
        Full = 1,
    }
}

index_enum! {
    /// `LightQualityIndex`: "Light (low)", "Light", "Light (high)".
    LightQuality, default Medium {
        Low = 0,
        Medium = 1,
        High = 2,
    }
}

index_enum! {
    /// `BuildModeIndex`.
    BuildMode, default Build {
        BuildAndRun = 0,
        Build = 1,
        BuildAndRunIgnoreErrors = 2,
    }
}

/// A string-backed enum: known values map to variants, anything else is kept in `Other`.
macro_rules! string_enum {
    (
        $(#[$meta:meta])*
        $name:ident {
            $( $(#[$vmeta:meta])* $variant:ident = $text:literal ),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        pub enum $name {
            $( $(#[$vmeta])* $variant, )+
            /// A value this version doesn't know, kept as written.
            Other(String),
        }

        impl $name {
            /// The text C# stores.
            #[must_use]
            pub fn as_str(&self) -> &str {
                match self {
                    $( Self::$variant => $text, )+
                    Self::Other(text) => text,
                }
            }

            #[must_use]
            pub fn from_text(text: &str) -> Self {
                match text {
                    $( $text => Self::$variant, )+
                    other => Self::Other(other.to_owned()),
                }
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }
    };
}

string_enum! {
    /// `ProjectSettings.LastBuildStatus`. C# shows an unknown value as "Ready".
    BuildStatus {
        Succeeded = "succeeded",
        CompletedWithErrors = "completed with errors",
        Failed = "failed",
        Cancelled = "cancelled",
        PublishPrepSucceeded = "publish prep succeeded",
        /// New in the Rust port; C# shows it as "Ready".
        PublishPrepWithErrors = "publish prep completed with errors",
        PublishPrepFailed = "publish prep failed",
        PublishPrepCancelled = "publish prep cancelled",
    }
}

impl<'de> Deserialize<'de> for BuildStatus {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::from_text(&String::deserialize(deserializer)?))
    }
}

string_enum! {
    /// `Theme` (`ThemeChoice` in C#). Missing or `null` reads as `System`. `Midnight` is new in the Rust port; the C#
    /// app reads it as an unknown value and shows Match Windows (BB-THEME-01).
    #[derive(Default)]
    Theme {
        #[default]
        System = "System",
        Graphite = "Graphite",
        Slate = "Slate",
        Midnight = "Midnight",
        Treyarch = "Treyarch",
        TreyarchLight = "TreyarchLight",
        Light = "Light",
    }
}

impl Theme {
    /// The theme to show, as C#'s `AppTheme.Parse` decides it: case-insensitive, anything unknown is `System`.
    #[must_use]
    pub fn effective(&self) -> Self {
        match self {
            Self::Other(text) => [
                Self::System,
                Self::Graphite,
                Self::Slate,
                Self::Midnight,
                Self::Treyarch,
                Self::TreyarchLight,
                Self::Light,
            ]
            .into_iter()
            .find(|known| known.as_str().eq_ignore_ascii_case(text.trim()))
            .unwrap_or(Self::System),
            known => known.clone(),
        }
    }
}

impl<'de> Deserialize<'de> for Theme {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Option::<String>::deserialize(deserializer)?.map_or_else(Self::default, |text| Self::from_text(&text)))
    }
}

string_enum! {
    /// `LastActiveProjectType` and `CachedProjects[].Type`: `"map"`, `"mod"`, or `""` for none.
    #[derive(Default)]
    ProjectTypeTag {
        #[default]
        Unset = "",
        Map = "map",
        Mod = "mod",
    }
}

impl<'de> Deserialize<'de> for ProjectTypeTag {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Option::<String>::deserialize(deserializer)?.map_or_else(Self::default, |text| Self::from_text(&text)))
    }
}

#[cfg(test)]
mod theme_tests {
    use super::Theme;

    #[test]
    fn bb_theme_01_midnight_round_trips_and_unknown_is_system() {
        assert_eq!(Theme::from_text("Midnight"), Theme::Midnight);
        assert_eq!(Theme::Midnight.as_str(), "Midnight");
        assert_eq!(Theme::from_text("midnight").effective(), Theme::Midnight);
        assert_eq!(Theme::from_text("treyarchlight").effective(), Theme::TreyarchLight);
        assert_eq!(Theme::from_text("Treyarch"), Theme::Treyarch);
        assert_eq!(Theme::from_text("treyarch").effective(), Theme::Treyarch);
        assert_eq!(Theme::from_text("Graphite").effective(), Theme::Graphite);
        assert_eq!(Theme::from_text("Neon").effective(), Theme::System);
    }
}
