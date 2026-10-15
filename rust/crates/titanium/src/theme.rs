//! The four fixed themes and the colour roles components draw from.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use gpui_kit::{App, Global, Hsla};
use serde::Deserialize;

use crate::color::Oklch;

/// The fixed themes. There is no theme editor and no fifth theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeId {
    #[default]
    Graphite,
    Slate,
    Midnight,
    Light,
}

impl ThemeId {
    pub const ALL: [ThemeId; 4] = [ThemeId::Graphite, ThemeId::Slate, ThemeId::Midnight, ThemeId::Light];

    pub fn name(self) -> &'static str {
        match self {
            ThemeId::Graphite => "graphite",
            ThemeId::Slate => "slate",
            ThemeId::Midnight => "midnight",
            ThemeId::Light => "light",
        }
    }

    pub fn from_name(name: &str) -> Option<ThemeId> {
        ThemeId::ALL.into_iter().find(|t| t.name() == name)
    }

    pub fn is_dark(self) -> bool {
        self != ThemeId::Light
    }
}

/// One theme's palette as written in `tokens/themes.json`. Every field is required, so a theme that
/// misses a token fails to load (and fails `tests/tokens.rs`).
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Palette {
    pub base: Oklch,
    pub card: Oklch,
    pub sunken: Oklch,
    pub raised: Oklch,
    pub overlay: Oklch,
    pub hover: Oklch,
    pub border: Oklch,
    pub border_strong: Oklch,
    pub fg: Oklch,
    pub muted: Oklch,
    pub subtle: Oklch,
    pub accent: Oklch,
    pub on_accent: Oklch,
    pub caution: Oklch,
    pub danger: Oklch,
    pub positive: Oklch,
    pub on_intent: Oklch,
}

/// Surfaces, back to front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Base,
    Card,
    Sunken,
    Raised,
    Overlay,
    Hover,
}

/// Text colours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fg {
    #[default]
    Default,
    Muted,
    Subtle,
    /// Text on a filled intent.
    OnIntent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Border {
    Default,
    Strong,
}

/// The coloured meanings. One hue, one meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    /// Primary action, focus, selection.
    Accent,
    /// Warnings, changed this session.
    Caution,
    /// Errors, destructive actions.
    Danger,
    /// Succeeded.
    Positive,
}

impl Palette {
    pub fn surface(&self, s: Surface) -> Oklch {
        match s {
            Surface::Base => self.base,
            Surface::Card => self.card,
            Surface::Sunken => self.sunken,
            Surface::Raised => self.raised,
            Surface::Overlay => self.overlay,
            Surface::Hover => self.hover,
        }
    }

    pub fn fg(&self, f: Fg) -> Oklch {
        match f {
            Fg::Default => self.fg,
            Fg::Muted => self.muted,
            Fg::Subtle => self.subtle,
            Fg::OnIntent => self.on_intent,
        }
    }

    pub fn border(&self, b: Border) -> Oklch {
        match b {
            Border::Default => self.border,
            Border::Strong => self.border_strong,
        }
    }

    pub fn intent(&self, i: Intent) -> Oklch {
        match i {
            Intent::Accent => self.accent,
            Intent::Caution => self.caution,
            Intent::Danger => self.danger,
            Intent::Positive => self.positive,
        }
    }

    /// Text drawn on a filled intent.
    pub fn on(&self, i: Intent) -> Oklch {
        match i {
            Intent::Accent => self.on_accent,
            _ => self.on_intent,
        }
    }
}

const THEMES_JSON: &str = include_str!("../tokens/themes.json");

/// All four palettes, parsed once from the embedded token file.
pub fn palettes() -> &'static BTreeMap<ThemeId, Palette> {
    static PALETTES: OnceLock<BTreeMap<ThemeId, Palette>> = OnceLock::new();
    PALETTES.get_or_init(|| match serde_json::from_str(THEMES_JSON) {
        Ok(map) => map,
        // allow: the token file is embedded at compile time and `tests/tokens.rs` parses it, so a broken
        // file can't reach a release build. Fail loudly in development.
        #[allow(clippy::panic)]
        Err(error) => panic!("invalid tokens/themes.json: {error}"),
    })
}

/// The active theme, as a GPUI global.
#[derive(Clone, Debug)]
pub struct Theme {
    pub id: ThemeId,
    pub palette: Palette,
}

impl Global for Theme {}

impl Theme {
    pub fn get(cx: &App) -> &Theme {
        cx.global::<Theme>()
    }

    /// Switches theme and redraws every window.
    /// Every `ThemeId` is in the token file (checked by `tests/tokens.rs`), so the lookup can't miss
    /// in a tested build; if it somehow does, the current theme stays.
    pub fn set(id: ThemeId, cx: &mut App) {
        let Some(palette) = palettes().get(&id).copied() else { return };
        cx.set_global(Theme { id, palette });
        cx.refresh_windows();
    }

    pub(crate) fn hsla(c: Oklch) -> Hsla {
        c.hsla()
    }
}
