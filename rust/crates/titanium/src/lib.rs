//! Titanium: the design system for Blackbird and Apex. See docs/rust/titanium.md.
//!
//! App code imports `titanium::prelude::*` and nothing from GPUI or GPUI Kit directly.

pub mod button;
pub mod color;
pub mod icon;
pub mod primitives;
pub mod story;
pub mod theme;
pub mod tokens;

use gpui_kit::App;

/// Initialise GPUI Kit and Titanium. Call once, before opening a window.
pub fn init(theme: theme::ThemeId, cx: &mut App) {
    gpui_kit::init(cx);
    theme::Theme::set(theme, cx);
}

pub mod prelude {
    pub use crate::button::{Button, ButtonKind, IconButton};
    pub use crate::icon::Icon;
    pub use crate::primitives::{Align, Justify, divider, hstack, panel, spacer, text, vstack};
    pub use crate::theme::{Border, Fg, Intent, Surface, Theme, ThemeId};
    pub use crate::tokens::{ControlSize, Radius, Space, Text};
    pub use gpui_kit::{
        App, AppContext, Context, Entity, IntoElement, ParentElement as _, Render, SharedString, Window, WindowOptions,
    };
}

/// Re-exports the app shell needs to start GPUI. Kept separate from the prelude on purpose.
pub mod app {
    pub use gpui_kit::open_window;

    /// The GPUI application with Titanium's assets (icons now; Sora and IBM Plex Mono once bundled).
    pub fn application() -> gpui_kit::Application {
        gpui_kit::application().with_assets(gpui_kit::assets::AllAssets)
    }
}
