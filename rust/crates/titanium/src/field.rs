//! Text entry: `TextField` and `SearchField` over GPUI Kit's input (IME, selection, undo come with it).
//! Apps hold the state as `Entity<TextInput>` and subscribe to `TextInputEvent`.

use gpui_kit::component::input::Input;
pub use gpui_kit::component::input::{InputEvent as TextInputEvent, InputState as TextInput};
use gpui_kit::{App, Entity, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div, px};

use crate::controls::Kbd;
use crate::icon::Icon;
use crate::theme::Theme;

/// Creates a text input state with a placeholder.
pub fn text_input(placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut gpui_kit::Context<TextInput>) -> TextInput {
    TextInput::new(window, cx).placeholder(placeholder)
}

/// A single-line text field.
///
/// # Use when
/// Free text in forms and dialogs.
/// # Don't use when
/// Filtering a list or log: use [`SearchField`], which brings the debounce, clear and count conventions.
#[derive(IntoElement)]
pub struct TextField {
    state: Entity<TextInput>,
    mono: bool,
    locked: bool,
}

impl TextField {
    pub fn new(state: &Entity<TextInput>) -> Self {
        TextField { state: state.clone(), mono: false, locked: false }
    }
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }
    /// Inputs lock while their dialog's work runs (`DialogSpec::busy`); the dialog says why.
    pub fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }
}

impl RenderOnce for TextField {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let mut input = Input::new(&self.state).disabled(self.locked);
        if self.mono {
            input = input.font_family(crate::tokens::Text::Mono.family());
        }
        input
    }
}

/// A search box: magnifier, clear button, and an optional shortcut hint ("Ctrl F").
#[derive(IntoElement)]
pub struct SearchField {
    state: Entity<TextInput>,
    shortcut: Option<SharedString>,
    width: Option<f32>,
    clear_on_escape: bool,
}

impl SearchField {
    pub fn new(state: &Entity<TextInput>) -> Self {
        SearchField { state: state.clone(), shortcut: None, width: None, clear_on_escape: false }
    }
    /// Escape clears the text, as in any Windows search box (BB-WIN-14). Once it's empty, Escape goes on to close
    /// whatever is open. Off when the app gives Escape a wider meaning here (the log's find also resets filters).
    pub fn clear_on_escape(mut self) -> Self {
        self.clear_on_escape = true;
        self
    }
    pub fn shortcut(mut self, keys: impl Into<SharedString>) -> Self {
        self.shortcut = Some(keys.into());
        self
    }
    /// A fixed width in px from the `Width` scale (`FieldMedium` = 260).
    pub fn width(mut self, width: crate::tokens::Width) -> Self {
        self.width = Some(width.px());
        self
    }
}

impl RenderOnce for SearchField {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let empty = self.state.read(cx).value().is_empty();
        if self.clear_on_escape {
            self.state.update(cx, |s, _| s.set_clean_on_escape(!empty));
        }
        let p = &Theme::get(cx).palette;
        let mut input = Input::new(&self.state)
            .prefix(div().text_color(p.subtle.hsla()).child(Icon::Search.small()))
            .cleanable(true);
        if empty && let Some(keys) = self.shortcut {
            input = input.suffix(Kbd::new(keys));
        }
        let mut wrap = div().flex_none();
        if let Some(w) = self.width {
            wrap = wrap.w(px(w));
        }
        wrap.child(input)
    }
}
