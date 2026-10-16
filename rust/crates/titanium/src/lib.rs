//! Titanium: the design system for Blackbird and Apex. See docs/rust/titanium.md.
//!
//! App code imports `titanium::prelude::*` and nothing from GPUI or GPUI Kit directly.

pub mod button;
pub mod color;
pub mod controls;
pub mod dialog;
pub mod field;
pub mod icon;
pub mod logview;
pub mod menu;
pub mod palette;
pub mod primitives;
pub mod shell;
pub mod stories_controls;
pub mod story;
pub mod table;
pub mod theme;
pub mod titlebar_parts;
pub mod tokens;
pub mod tree;

use gpui_kit::App;

/// Initialise GPUI Kit and Titanium. Call once, before opening a window.
pub fn init(theme: theme::ThemeId, cx: &mut App) {
    gpui_kit::init(cx);
    // IBM Plex Mono (OFL) is bundled so data text is identical on every machine. Segoe UI Variable is the system
    // UI face. Sora is pending a TTF build of the font (only woff2 is available locally).
    let fonts = vec![
        std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf").as_slice()),
        std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/IBMPlexMono-Medium.ttf").as_slice()),
    ];
    cx.text_system().add_fonts(fonts).ok();
    theme::Theme::set(theme, cx);
}

/// Actions and key bindings, for the app's command catalogue.
pub mod actions {
    pub use gpui_kit::{Action, FocusHandle, Focusable, KeyBinding, actions};
    /// The `Action` derive expands to `gpui::` paths; keys.rs imports this alias. The clippy tier still bans
    /// GPUI's styling and element constructors wherever it's used.
    pub use gpui_kit::gpui;
}

/// Opening dialogs and the palette over a window.
pub mod overlay {
    pub use crate::dialog::{close as close_dialog, open as open_dialog};
    pub use crate::palette::open as open_palette;
}

pub mod prelude {
    pub use crate::button::{Button, ButtonKind, IconButton};
    pub use crate::controls::{Badge, Checkbox, EmptyState, FilterChip, Kbd, ProgressLine, Segmented, StatusPill};
    pub use crate::dialog::{DialogSpec, Field, Verb};
    pub use crate::field::{SearchField, TextField, TextInput, TextInputEvent, text_input};
    pub use crate::icon::Icon;
    pub use crate::logview::{LogSource, LogTone, LogView};
    pub use crate::menu::{MenuButton, MenuEntry, SplitButton};
    pub use crate::palette::{PaletteItem, PaletteSource};
    pub use crate::primitives::{Align, Justify, KeyScope, divider, hstack, key_scope, panel, spacer, text, vstack};
    pub use crate::shell::{Card, StatusBar, TitleBar, Toolbar, VerticalSplit, window_options};
    pub use crate::titlebar_parts::{Banner, DropZone, Glyph, ToolButton, UpdateChip};
    pub use crate::theme::{Border, Fg, Intent, Surface, Theme, ThemeId};
    pub use crate::tokens::{ControlSize, Radius, Space, Text, Width};
    pub use crate::tree::{Cell, Columns, TreeEvent, TreeRow, TreeSource, TreeTable};
    pub use gpui_kit::{
        App, AppContext, ClipboardItem, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render, SharedString,
        ScrollStrategy, Subscription, Task,
        UniformListScrollHandle, WeakEntity, Window, WindowOptions,
    };
}

/// Re-exports the app shell needs to start GPUI. Kept separate from the prelude on purpose.
pub mod app {
    pub use gpui_kit::open_window;

    /// The GPUI application with Titanium's assets (icons now; Sora and IBM Plex Mono once bundled).
    pub fn application() -> gpui_kit::Application {
        gpui_kit::application().with_assets(gpui_kit::assets::AllAssets)
    }

    /// The native file picker for one file. Resolves to None when the user cancels or the picker fails.
    pub fn pick_file(
        prompt: gpui_kit::SharedString,
        cx: &gpui_kit::App,
    ) -> impl std::future::Future<Output = Option<std::path::PathBuf>> + use<> {
        let picked = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt),
        });
        async move { picked.await.ok()?.ok()??.into_iter().next() }
    }
}
