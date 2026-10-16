//! Keyboard focus for Titanium's own controls (BB-WIN-04). Tab and Shift+Tab reach a control in reading order,
//! Enter and Space click it, and a ring shows while it has keyboard focus. A disabled control is skipped, as
//! Windows skips it.

use gpui_kit::{App, ElementId, FocusHandle, InteractiveElement, KeyDownEvent, Styled, Window};

use crate::theme::Theme;

/// The focus handle for the control `id`, kept across frames. It's a tab stop only while `enabled`. (GPUI reads
/// tab order from the tracked handle itself, not from the element's `tab_stop`.)
pub(crate) fn handle(id: &ElementId, enabled: bool, window: &mut Window, cx: &mut App) -> FocusHandle {
    window.use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle()).read(cx).clone().tab_index(0).tab_stop(enabled)
}

/// Whether a key press is `keys` (e.g. `["enter", "space"]`) with no modifiers: the keyboard's click for a
/// focused control. GPUI only turns keys into clicks for its own buttons, so Titanium's controls ask.
pub(crate) fn is_press(event: &KeyDownEvent, keys: &[&str]) -> bool {
    let k = &event.keystroke;
    !k.modifiers.modified() && !event.is_held && keys.contains(&k.key.as_str())
}

/// The focus ring: a 1 px border, transparent until the control has keyboard focus, then the accent. The border
/// is always there, so focusing never moves anything; a control with its own border just gets it recoloured.
pub(crate) trait FocusRing: Styled + InteractiveElement + Sized {
    fn focus_ring(self, cx: &App) -> Self {
        let accent = Theme::get(cx).palette.accent.hsla();
        self.border_1().border_color(gpui_kit::transparent_black()).focus_visible(move |s| s.border_color(accent))
    }
}

impl<E: Styled + InteractiveElement> FocusRing for E {}
