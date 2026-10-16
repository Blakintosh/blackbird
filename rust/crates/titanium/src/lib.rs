//! Titanium: the design system for Blackbird and Apex. See docs/rust/titanium.md.
//!
//! App code imports `titanium::prelude::*` and nothing from GPUI or GPUI Kit directly.

pub mod button;
pub mod color;
pub mod controls;
pub mod dialog;
pub mod field;
pub(crate) mod focus;
pub mod icon;
pub mod list;
pub mod mark;
pub mod lists;
pub mod logview;
pub mod media;
pub mod menu;
pub mod message;
pub mod palette;
pub mod primitives;
pub mod shell;
pub mod stories_controls;
pub mod stories_lists;
pub mod story;
pub mod table;
pub mod theme;
pub mod tool_window;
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
    theme::watch_tokens(cx);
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
    pub use crate::dialog::{close as close_dialog, confirm, is_open as is_dialog_open, message, open as open_dialog};
    pub use crate::palette::open as open_palette;
    pub use crate::tool_window::open_tool_window;
}

pub mod prelude {
    pub use crate::button::{Button, ButtonKind, IconButton};
    pub use crate::controls::{Badge, Checkbox, EmptyState, FilterChip, Kbd, ProgressLine, Segmented, StatusPill};
    pub use crate::dialog::{DialogSpec, Field, Verb};
    pub use crate::lists::{Banner, CheckRow, CheckStatus, Glyph, ListRow};
    pub use crate::media::{AreaHeight, DropZone, TextArea, TextAreaState, ThumbSize, Thumbnail, pick_files, pick_save_path, text_area};
    pub use crate::tool_window::ToolShell;
    pub use crate::field::{SearchField, TextField, TextInput, TextInputEvent, text_input};
    pub use crate::icon::Icon;
    pub use crate::list::{ListHeight, RowHeight, VirtualList, rows_per_page};
    pub use crate::logview::{LogSource, LogTone, LogView};
    pub use crate::menu::{MenuBar, MenuBarState, MenuButton, MenuEntry, SplitButton};
    pub use crate::palette::{PaletteItem, PaletteSource};
    pub use crate::primitives::{Align, Justify, KeyScope, Stack, divider, hstack, key_scope, panel, spacer, text, vstack};
    pub use crate::shell::{Card, StatusBar, TitleBar, Toolbar, VerticalSplit, WindowPlacement, placement, window_options};
    pub use crate::titlebar_parts::{DropOverlay, ToolButton, UpdateChip};
    pub use crate::theme::{Border, Fg, Intent, Surface, Theme, ThemeId};
    pub use crate::tokens::{ControlSize, Radius, Space, Text, Width};
    pub use crate::tree::{Cell, Columns, TreeEvent, TreeRow, TreeSource, TreeTable};
    pub use gpui_kit::{
        AnyElement, App, AppContext, ClipboardItem, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render, SharedString,
        ScrollStrategy, Subscription, Task,
        UniformListScrollHandle, WeakEntity, Window, WindowOptions,
    };
}

/// Re-exports the app shell needs to start GPUI. Kept separate from the prelude on purpose.
pub mod app {
    pub use crate::mark::set_app_mark;
    pub use gpui_kit::open_window;

    /// Asks Windows for one folder (the native picker). Resolves to `None` when the user cancels; an error when
    /// the picker couldn't open, with the reason.
    pub fn pick_folder(
        prompt: gpui_kit::SharedString,
        cx: &gpui_kit::App,
    ) -> impl std::future::Future<Output = Result<Option<std::path::PathBuf>, String>> + use<> {
        let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt),
        });
        async move {
            match rx.await {
                Ok(Ok(paths)) => Ok(paths.and_then(|p| p.into_iter().next())),
                Ok(Err(error)) => Err(error.to_string()),
                Err(_) => Ok(None),
            }
        }
    }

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
