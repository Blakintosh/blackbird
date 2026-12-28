//! What every project dialog shares: the submission state, focusing the first field and the category picker.

use titanium::prelude::*;

/// Where a dialog's work is (architecture.md "Dialogs"). `Done` isn't a state: the dialog closes.
#[derive(Clone, Debug, Default)]
pub(crate) enum Submission {
    #[default]
    Editing,
    Submitting,
    /// Shown inline in the footer; the dialog stays open with the input intact.
    Failed(SharedString),
}

impl Submission {
    pub fn busy(&self) -> bool {
        matches!(self, Submission::Submitting)
    }

    pub fn error(&self) -> Option<SharedString> {
        match self {
            Submission::Failed(error) => Some(error.clone()),
            Submission::Editing | Submission::Submitting => None,
        }
    }
}

/// The trimmed text of an input.
pub(crate) fn value(input: &Entity<TextInput>, cx: &App) -> String {
    input.read(cx).value().trim().to_string()
}

/// A text input that starts with `value`.
pub(crate) fn input_with(
    placeholder: impl Into<SharedString>,
    value: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<TextInput> {
    let placeholder = placeholder.into();
    let value = SharedString::from(value.to_string());
    cx.new(|cx| text_input(placeholder, window, cx).default_value(value))
}

/// Puts focus in the dialog's first field once it's open; `select` selects its text (rename-style fields).
pub(crate) fn focus_first(input: &Entity<TextInput>, select: bool, window: &mut Window, cx: &mut App) {
    let input = input.clone();
    window.defer(cx, move |window, cx| {
        input.update(cx, |i, cx| {
            i.focus(window, cx);
            if select {
                i.select_all(window, cx);
            }
        })
    });
}

/// The category field: free text, with the categories already in use one click away.
pub(crate) fn category_field(
    id: &'static str,
    input: &Entity<TextInput>,
    suggestions: &[String],
    locked: bool,
) -> impl IntoElement {
    let entries = suggestions
        .iter()
        .map(|category| {
            let (input, category) = (input.clone(), SharedString::from(category.clone()));
            MenuEntry::item(category.clone(), move |window, cx| {
                input.update(cx, |i, cx| i.set_value(category.clone(), window, cx))
            })
        })
        .collect();
    hstack()
        .gap(Space::S1)
        .align(Align::Center)
        .child(vstack().grow().child(TextField::new(input).accessible_name("Category").locked(locked)))
        .child(MenuButton::new(id, "Choose a category", entries).icon(Icon::ChevronDown).size(ControlSize::Compact))
}
