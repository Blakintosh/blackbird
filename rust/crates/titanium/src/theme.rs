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

/// Theme tokens re-read from disk while `TITANIUM_THEMES` is set (see [`watch_tokens`]); they win over the
/// embedded ones.
struct LiveTokens(BTreeMap<ThemeId, Palette>);

impl Global for LiveTokens {}

/// Development: with `TITANIUM_THEMES=<path to tokens/themes.json>`, the theme tokens are re-read whenever that
/// file changes and every window repaints with them, no rebuild needed. A file that doesn't parse keeps the last
/// good tokens and says why on stderr. Without the variable this does nothing.
pub fn watch_tokens(cx: &mut App) {
    let Some(path) = std::env::var_os("TITANIUM_THEMES").map(std::path::PathBuf::from) else { return };
    cx.spawn(async move |cx| {
        let mut seen = None;
        loop {
            cx.background_executor().timer(std::time::Duration::from_millis(250)).await;
            // allow: a development-only file watch on the token file named by TITANIUM_THEMES.
            #[allow(clippy::disallowed_methods)]
            let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            if modified.is_none() || modified == seen {
                continue;
            }
            seen = modified;
            #[allow(clippy::disallowed_methods)]
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            match serde_json::from_str::<BTreeMap<ThemeId, Palette>>(&text) {
                Ok(tokens) => cx.update(|cx| {
                    cx.set_global(LiveTokens(tokens));
                    let id = Theme::get(cx).id;
                    Theme::set(id, cx);
                }),
                #[allow(clippy::print_stderr)]
                Err(error) => eprintln!("titanium: {} isn't valid theme tokens, keeping the last good ones: {error}", path.display()),
            }
        }
    })
    .detach();
}

/// The active theme, as a GPUI global.
#[derive(Clone, Debug)]
pub struct Theme {
    pub id: ThemeId,
    pub palette: Palette,
    /// The window draws over Mica: the base surface is painted at 90% so Mica grains it without changing its
    /// colour (BB-BOOT-06).
    pub backdrop: bool,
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
        let live = cx.try_global::<LiveTokens>().and_then(|l| l.0.get(&id).copied());
        let Some(palette) = live.or_else(|| palettes().get(&id).copied()) else { return };
        let backdrop = cx.try_global::<Theme>().is_some_and(|t| t.backdrop);
        cx.set_global(Theme { id, palette, backdrop });
        sync_kit(id, &palette, cx);
        cx.refresh_windows();
    }

    /// Whether windows draw over Mica (set once at start, before the first window opens).
    pub fn set_backdrop(backdrop: bool, cx: &mut App) {
        if let Some(theme) = cx.try_global::<Theme>().copied_theme() {
            cx.set_global(Theme { backdrop, ..theme });
            sync_kit(theme.id, &theme.palette, cx);
            cx.refresh_windows();
        }
    }

    /// A surface's colour: the base is see-through over Mica.
    pub fn surface_color(&self, surface: Surface) -> Oklch {
        let c = self.palette.surface(surface);
        if self.backdrop && surface == Surface::Base { c.with_alpha(0.9) } else { c }
    }

    pub(crate) fn hsla(c: Oklch) -> Hsla {
        c.hsla()
    }
}

/// Whether Windows is set to dark mode (for "Match Windows" before a window exists).
pub fn system_is_dark(cx: &App) -> bool {
    matches!(cx.window_appearance(), gpui_kit::WindowAppearance::Dark | gpui_kit::WindowAppearance::VibrantDark)
}

/// Whether this window is drawn in dark mode; follows the Windows setting live (observe it with
/// `Window::observe_window_appearance`).
pub fn window_is_dark(window: &gpui_kit::Window) -> bool {
    matches!(window.appearance(), gpui_kit::WindowAppearance::Dark | gpui_kit::WindowAppearance::VibrantDark)
}

/// GPUI Kit components (DataTable, menus, inputs) draw from their own theme. Point it at Titanium's palette so
/// wrapped Kit components follow the active theme.
fn sync_kit(id: ThemeId, p: &Palette, cx: &mut App) {
    use gpui_kit::component::{Theme as KitTheme, ThemeMode};
    KitTheme::change(if id.is_dark() { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
    let h = |c: Oklch| c.hsla();
    let theme = KitTheme::global_mut(cx);
    theme.font_family = crate::tokens::Text::Body.family().into();
    theme.mono_font_family = crate::tokens::Text::Mono.family().into();
    let c = &mut theme.colors;
    c.background = h(p.card);
    c.foreground = h(p.fg);
    c.border = h(p.border);
    c.muted_foreground = h(p.muted);
    c.primary = h(p.accent);
    c.primary_hover = h(p.accent.with_alpha(0.88));
    c.primary_active = h(p.accent.with_alpha(0.80));
    c.primary_foreground = h(p.on_accent);
    c.button_primary = h(p.accent);
    c.button_primary_hover = h(p.accent.with_alpha(0.88));
    c.button_primary_active = h(p.accent.with_alpha(0.80));
    c.button_primary_foreground = h(p.on_accent);
    c.button = h(p.raised);
    c.button_hover = h(p.hover);
    c.button_active = h(p.hover);
    c.button_foreground = h(p.fg);
    c.secondary = h(p.raised);
    c.secondary_hover = h(p.hover);
    c.secondary_active = h(p.hover);
    c.secondary_foreground = h(p.fg);
    c.accent = h(p.hover);
    c.accent_foreground = h(p.fg);
    c.muted = h(p.sunken);
    c.input = h(p.border_strong);
    c.popover = h(p.overlay);
    c.popover_foreground = h(p.fg);
    c.ring = h(p.accent);
    c.selection = h(p.accent.with_alpha(0.30));
    c.list = h(p.card);
    c.list_hover = h(p.hover);
    c.list_active = h(p.accent.with_alpha(0.15));
    c.table = h(p.card);
    c.table_even = h(p.card);
    c.table_head = h(p.sunken);
    c.table_head_foreground = h(p.muted);
    c.table_hover = h(p.hover);
    c.table_active = h(p.accent.with_alpha(0.15));
    c.table_active_border = h(p.accent);
    c.table_row_border = h(p.border);
    c.scrollbar_thumb = h(p.border_strong);
    // Kit draws buttons from a token layer derived from the colours; rebuild it so both agree.
    theme.tokens = gpui_kit::component::ThemeTokens::from(&theme.colors);
}

trait CopiedTheme {
    fn copied_theme(self) -> Option<Theme>;
}

impl CopiedTheme for Option<&Theme> {
    fn copied_theme(self) -> Option<Theme> {
        self.map(|t| Theme { id: t.id, palette: t.palette, backdrop: t.backdrop })
    }
}
