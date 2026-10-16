//! Text entry: `TextField` and `SearchField` over GPUI Kit's input (IME, selection, undo come with it).
//! Apps hold the state as `Entity<TextInput>` and subscribe to `TextInputEvent`.

use gpui_kit::component::input::{Input, Textarea};
pub use gpui_kit::component::input::{InputEvent as TextInputEvent, InputState as TextInput, TextareaState as TextAreaInput};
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

/// Creates a multi-line text state `rows` lines tall.
pub fn text_area(
    placeholder: impl Into<SharedString>,
    rows: usize,
    window: &mut Window,
    cx: &mut gpui_kit::Context<TextAreaInput>,
) -> TextAreaInput {
    TextAreaInput::new(window, cx).rows(rows).placeholder(placeholder)
}

/// A multi-line text field: Enter adds a line, so it never submits its dialog.
///
/// # Use when
/// Free prose in a form (notes, descriptions).
/// # Don't use when
/// A single value: use [`TextField`].
/// # Example
/// `TextArea::new(&notes)` over `cx.new(|cx| text_area("Notes", 4, window, cx))`.
#[derive(IntoElement)]
pub struct TextArea {
    state: Entity<TextAreaInput>,
    locked: bool,
}

impl TextArea {
    pub fn new(state: &Entity<TextAreaInput>) -> Self {
        TextArea { state: state.clone(), locked: false }
    }
    /// Locks while the dialog's work runs.
    pub fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }
}

impl RenderOnce for TextArea {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        Textarea::new(&self.state).disabled(self.locked)
    }
}

/// A search box: magnifier, clear button, and an optional shortcut hint ("Ctrl F").
#[derive(IntoElement)]
pub struct SearchField {
    state: Entity<TextInput>,
    shortcut: Option<SharedString>,
    width: Option<f32>,
}

impl SearchField {
    pub fn new(state: &Entity<TextInput>) -> Self {
        SearchField { state: state.clone(), shortcut: None, width: None }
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
        let p = &Theme::get(cx).palette;
        let empty = self.state.read(cx).value().is_empty();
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
