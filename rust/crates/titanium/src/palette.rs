//! L3 `CommandPalette`: a search field over a ranked list. ↑↓ move, Enter or a click runs, Esc closes (BB-PAL-01/02).
//! The app supplies ranking and running through `PaletteSource`. The same frame serves pickers (the run-map picker,
//! BB-RUNMAP-02/04): group headings, rows that can't be picked and say why, the current choice, and the source's own
//! placeholder, footer and empty text.

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::dialog::Dialog as KitDialog;
use gpui_kit::{
    AnyElement, App, AppContext as _, Entity, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window, div, px, uniform_list,
};

use crate::controls::{Badge, Kbd};
use crate::field::{TextInput, TextInputEvent};
use crate::icon::Icon;
use crate::theme::Theme;

/// One row in the palette.
#[derive(Clone, Debug, Default)]
pub struct PaletteItem {
    pub title: SharedString,
    pub detail: SharedString,
    /// "MAP", "MOD", "Tool".
    pub badge: Option<SharedString>,
    pub shortcut: Option<SharedString>,
    /// A group heading ("Your maps"): never selected or run.
    pub header: bool,
    /// Listed but can't be run; the reason replaces the detail.
    pub disabled: Option<SharedString>,
    /// The current choice, marked with a check.
    pub current: bool,
    /// The title is a code name, set in the mono face.
    pub mono: bool,
}

impl PaletteItem {
    pub fn heading(title: impl Into<SharedString>) -> Self {
        PaletteItem { title: title.into(), header: true, ..Default::default() }
    }

    /// Whether ↑↓, Enter and a click can land on it.
    pub fn selectable(&self) -> bool {
        !self.header && self.disabled.is_none()
    }
}

/// What the palette searches and runs.
pub trait PaletteSource: 'static {
    /// Items for `query` (empty = the browse list), best first.
    fn items(&mut self, query: &str, cx: &mut App) -> Vec<PaletteItem>;
    /// Runs the item at `index` of the last `items` result.
    fn run(&mut self, index: usize, window: &mut Window, cx: &mut App);
    /// The search field's placeholder.
    fn placeholder(&self) -> SharedString {
        "Run a command or switch project".into()
    }
    /// The dialog's accessible name.
    fn label(&self) -> SharedString {
        "Command palette".into()
    }
    /// The line under the list.
    fn footer(&self, query: &str, items: &[PaletteItem]) -> SharedString {
        let _ = query;
        if items.is_empty() { "No commands or projects match".into() } else { "Enter or click to run · ↑/↓ to move · Esc to close".into() }
    }
    /// The row highlighted after the list is rebuilt.
    fn initial(&self, query: &str, items: &[PaletteItem]) -> Option<usize> {
        let _ = query;
        items.iter().position(PaletteItem::selectable)
    }
}

struct PaletteState {
    input: Entity<TextInput>,
    query: String,
    items: Vec<PaletteItem>,
    selected: Option<usize>,
    _sub: Subscription,
}

impl PaletteState {
    /// The next selectable row from the current one, `down` or up; stays put at either end.
    fn step(&mut self, down: bool) {
        let len = self.items.len();
        let mut i = self.selected.unwrap_or(if down { usize::MAX } else { len });
        loop {
            let next = if down { i.wrapping_add(1) } else { i.wrapping_sub(1) };
            if next >= len {
                return;
            }
            i = next;
            if self.items[i].selectable() {
                self.selected = Some(i);
                return;
            }
        }
    }
}

/// Opens the palette over the window.
pub fn open<S: PaletteSource>(source: Entity<S>, window: &mut Window, cx: &mut App) {
    let placeholder = source.read(cx).placeholder();
    let label = source.read(cx).label();
    let input = cx.new(|cx| crate::field::text_input(placeholder, window, cx));
    let state = cx.new(|cx: &mut gpui_kit::Context<PaletteState>| {
        let source_for_sub = source.clone();
        let sub = cx.subscribe(&input, move |state: &mut PaletteState, input, event: &TextInputEvent, cx| {
            if matches!(event, TextInputEvent::Change) {
                let query = input.read(cx).value().to_string();
                state.items = source_for_sub.update(cx, |s, cx| s.items(&query, cx));
                state.selected = source_for_sub.read(cx).initial(&query, &state.items);
                state.query = query;
                cx.notify();
            }
        });
        let items = source.update(cx, |s, cx| s.items("", cx));
        let selected = source.read(cx).initial("", &items);
        PaletteState { input: input.clone(), query: String::new(), items, selected, _sub: sub }
    });
    // The dialog takes focus as it opens; hand it to the search field once it has.
    let focus_input = input.clone();
    window.defer(cx, move |window, cx| focus_input.update(cx, |i, cx| i.focus(window, cx)));
    window.open_dialog(cx, move |dialog: KitDialog, _window, cx| {
        let p = Theme::get(cx).palette;
        let st = state.read(cx);
        let count = st.items.len();
        let footer = source.read(cx).footer(&st.query, &st.items);
        let list_state = state.clone();
        let click_source = source.clone();
        let state_keys = state.clone();
        let list = uniform_list("palette-items", count, move |range, _, cx| {
            let p = Theme::get(cx).palette;
            let st = list_state.read(cx);
            range
                .map(|i| {
                    let source = click_source.clone();
                    render_item(i, &st.items[i], st.selected == Some(i), &p, move |window, cx| {
                        let source = source.clone();
                        window.close_dialog(cx);
                        window.defer(cx, move |window, cx| source.update(cx, |s, cx| s.run(i, window, cx)));
                    })
                })
                .collect::<Vec<AnyElement>>()
        })
        .h(px(46. * (count.min(7) as f32).max(1.)));
        let content = div()
            .id("palette")
            .role(Role::Dialog)
            .aria_label(label.clone())
            .test_support()
            .flex()
            .flex_col()
            .capture_key_down(move |event: &KeyDownEvent, _, cx| {
                let key = event.keystroke.key.as_str();
                if key == "down" || key == "up" {
                    state_keys.update(cx, |s, cx| {
                        s.step(key == "down");
                        cx.notify();
                    });
                    cx.stop_propagation();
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
                    .child(footer),
            );
        // Enter is the dialog's own confirm key, so the selected item runs from on_ok.
        let ok_state = state.clone();
        let ok_source = source.clone();
        dialog
            .w(px(600.))
            .close_button(false)
            .on_ok(move |_, window, cx| {
                let Some(index) = ok_state.read(cx).selected else { return false };
                if !ok_state.read(cx).items.get(index).is_some_and(PaletteItem::selectable) {
                    return false;
                }
                let source = ok_source.clone();
                window.defer(cx, move |window, cx| source.update(cx, |s, cx| s.run(index, window, cx)));
                true
            })
            .child(content)
    });
}

fn render_item(
    index: usize,
    item: &PaletteItem,
    selected: bool,
    p: &crate::theme::Palette,
    run: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    if item.header {
        return div()
            .id(("palette-item", index))
            .role(Role::Heading)
            .aria_label(item.title.clone())
            .test_support()
            .w_full()
            .h(px(46.))
            .px(px(12.))
            .pb(px(6.))
            .flex()
            .items_end()
            .text_size(px(12.))
            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
            .text_color(p.subtle.hsla())
            .child(item.title.clone())
            .into_any_element();
    }
    let disabled = item.disabled.is_some();
    let detail = item.disabled.clone().unwrap_or_else(|| item.detail.clone());
    let mono = crate::tokens::Text::Mono.metrics().3.family();
    let mut title = div().font_weight(gpui_kit::FontWeight::MEDIUM).text_color(p.fg.hsla()).child(item.title.clone());
    if item.mono {
        title = title.font_family(mono);
    }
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
        .child(div().w(px(14.)).flex_none().children(item.current.then(|| Icon::Check.small())))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(title)
                .child(div().truncate().text_size(px(12.)).line_height(px(16.)).text_color(p.subtle.hsla()).child(detail)),
        )
        .children(item.badge.clone().map(Badge::new))
        .children(item.shortcut.clone().map(Kbd::new));
    if disabled {
        row = row.opacity(0.5);
    } else {
        let hover = p.hover.hsla();
        row = row.cursor_pointer().hover(move |s| s.bg(hover)).on_click(move |_, window, cx| run(window, cx));
    }
    if selected {
        row = row.bg(p.accent.with_alpha(0.15).hsla()).border_l_2().border_color(p.accent.hsla());
    }
    row.into_any_element()
}
