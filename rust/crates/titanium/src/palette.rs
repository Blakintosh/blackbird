//! L3 `CommandPalette`: a search field over a ranked list of commands and items. ↑↓ move, Enter runs, Esc closes
//! (BB-PAL-01/02). The app supplies ranking and running through `PaletteSource`.

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::dialog::Dialog as KitDialog;
use gpui_kit::{
    AnyElement, App, AppContext as _, Entity, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window, div, px, uniform_list, Role,
};

use crate::controls::{Badge, Kbd};
use crate::field::{TextInput, TextInputEvent};
use crate::theme::Theme;
use crate::tokens::Text;

/// One row in the palette.
#[derive(Clone, Debug)]
pub struct PaletteItem {
    pub title: SharedString,
    pub detail: SharedString,
    /// "MAP", "MOD", "Tool".
    pub badge: Option<SharedString>,
    pub shortcut: Option<SharedString>,
}

/// What the palette searches and runs.
pub trait PaletteSource: 'static {
    /// Items for `query` (empty = the browse list), best first.
    fn items(&mut self, query: &str, cx: &mut App) -> Vec<PaletteItem>;
    /// Runs the item at `index` of the last `items` result.
    fn run(&mut self, index: usize, window: &mut Window, cx: &mut App);
}

struct PaletteState {
    input: Entity<TextInput>,
    items: Vec<PaletteItem>,
    selected: usize,
    _sub: Subscription,
}

/// Opens the palette over the window.
pub fn open<S: PaletteSource>(source: Entity<S>, window: &mut Window, cx: &mut App) {
    let input = cx.new(|cx| crate::field::text_input("Run a command or switch project", window, cx));
    let state = cx.new(|cx: &mut gpui_kit::Context<PaletteState>| {
        let source_for_sub = source.clone();
        let sub = cx.subscribe(&input, move |state: &mut PaletteState, input, event: &TextInputEvent, cx| {
            if matches!(event, TextInputEvent::Change) {
                let query = input.read(cx).value().to_string();
                state.items = source_for_sub.update(cx, |s, cx| s.items(&query, cx));
                state.selected = 0;
                cx.notify();
            }
        });
        let items = source.update(cx, |s, cx| s.items("", cx));
        PaletteState { input: input.clone(), items, selected: 0, _sub: sub }
    });
    // The dialog takes focus as it opens; hand it to the search field once it has.
    let focus_input = input.clone();
    window.defer(cx, move |window, cx| focus_input.update(cx, |i, cx| i.focus(window, cx)));
    window.open_dialog(cx, move |dialog: KitDialog, _window, cx| {
        let p = Theme::get(cx).palette;
        let st = state.read(cx);
        let count = st.items.len();
        let selected = st.selected;
        let list_state = state.clone();
        let state_keys = state.clone();
        let list = uniform_list("palette-items", count, move |range, _, cx| {
            let p = Theme::get(cx).palette;
            let st = list_state.read(cx);
            range
                .map(|i| render_item(i, &st.items[i], i == st.selected, &p))
                .collect::<Vec<AnyElement>>()
        })
        .h(px(46. * (count.min(7) as f32).max(1.)));
        let content = div()
            .id("palette")
            .role(Role::Dialog)
            .aria_label("Command palette")
            .test_support()
            .flex()
            .flex_col()
            .capture_key_down(move |event: &KeyDownEvent, _, cx| {
                let key = event.keystroke.key.as_str();
                match key {
                    "down" | "up" => {
                        state_keys.update(cx, |s, cx| {
                            if s.items.is_empty() {
                                return;
                            }
                            s.selected = if key == "down" { (s.selected + 1).min(s.items.len() - 1) } else { s.selected.saturating_sub(1) };
                            cx.notify();
                        });
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            })
            .child(crate::field::SearchField::new(&st.input))
            .child(div().mt(px(6.)).child(list))
            .child(
                div()
                    .mt(px(6.))
                    .pt(px(6.))
                    .border_t_1()
                    .border_color(p.border.hsla())
                    .text_size(px(12.))
                    .text_color(p.subtle.hsla())
                    .child(if count == 0 { "No commands or projects match" } else { "Enter or click to run · ↑/↓ to move · Esc to close" }),
            );
        let _ = selected;
        // Enter is the dialog's own confirm key, so the selected item runs from on_ok.
        let ok_state = state.clone();
        let ok_source = source.clone();
        dialog
            .w(px(600.))
            .close_button(false)
            .on_ok(move |_, window, cx| {
                let index = ok_state.read(cx).selected;
                if ok_state.read(cx).items.get(index).is_none() {
                    return false;
                }
                let source = ok_source.clone();
                window.defer(cx, move |window, cx| source.update(cx, |s, cx| s.run(index, window, cx)));
                true
            })
            .child(content)
    });
}

fn render_item(index: usize, item: &PaletteItem, selected: bool, p: &crate::theme::Palette) -> AnyElement {
    let mut row = div()
        .id(("palette-item", index))
        .role(Role::ListItem)
        .aria_label(item.title.clone())
        .aria_selected(selected)
        .test_support()
        .w_full()
        .h(px(46.))
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(12.))
        .rounded(px(4.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().font_weight(gpui_kit::FontWeight::MEDIUM).text_color(p.fg.hsla()).child(item.title.clone()))
                .child(div().truncate().text_size(px(12.)).line_height(px(16.)).text_color(p.subtle.hsla()).child(item.detail.clone())),
        )
        .children(item.badge.clone().map(Badge::new))
        .children(item.shortcut.clone().map(Kbd::new));
    if selected {
        row = row.bg(p.accent.with_alpha(0.15).hsla()).border_l_2().border_color(p.accent.hsla());
    }
    let _ = Text::Body;
    row.into_any_element()
}
