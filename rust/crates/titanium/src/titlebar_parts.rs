//! Title-bar pieces: `UpdateChip` (a chip that opens a flyout), `ToolButton` (a launcher with the program's own
//! icon and a right-click menu) and `PinDropZone` (an overlay that takes dropped files).

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::component::button::{Button as KitButton, ButtonVariants as _};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Sizable as _, Size};
use gpui_kit::{
    Anchor, AnyElement, App, ElementId, ExternalPaths, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window, div, img, px,
};

use crate::icon::Icon;
use crate::menu::{MenuEntry, fill_menu};
use crate::theme::{Intent, Theme};
use crate::tokens::Radius;

type Handler = Rc<dyn Fn(&mut Window, &mut App)>;
type OpenHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type ContentBuilder = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;
type DropHandler = Rc<dyn Fn(Vec<PathBuf>, &mut Window, &mut App)>;

/// A small title-bar chip ("↓ Update ready") that opens a flyout of details and actions. Its open state is the
/// app's, so a menu entry can open it and closing it can be reported back.
///
/// # Use when
/// A live state in the title bar the user can act on: an update, a component update.
/// # Don't use when
/// The control runs one action: use `Button`. It lists choices: use `MenuButton`.
/// # Example
/// ```ignore
/// UpdateChip::new("update", "Update ready").glyph(Icon::Download, Intent::Accent).open(open)
///     .on_open_change(|open, _, cx| …).content(|_, _| text(Text::Body, "…").into_any_element())
/// ```
#[derive(IntoElement)]
pub struct UpdateChip {
    id: ElementId,
    label: SharedString,
    tooltip: Option<SharedString>,
    glyph: Option<(Icon, Option<Intent>)>,
    open: bool,
    on_open_change: Option<OpenHandler>,
    on_click: Option<Handler>,
    content: Option<ContentBuilder>,
}

impl UpdateChip {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        UpdateChip {
            id: id.into(),
            label: label.into(),
            tooltip: None,
            glyph: None,
            open: false,
            on_open_change: None,
            on_click: None,
            content: None,
        }
    }
    /// The leading glyph, coloured by its intent (None = muted).
    pub fn glyph(mut self, icon: Icon, intent: Option<Intent>) -> Self {
        self.glyph = Some((icon, intent));
        self
    }
    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }
    pub fn on_open_change(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }
    /// A chip without a flyout runs this instead (the Setup Doctor chip).
    pub fn on_click(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
    /// The flyout, rebuilt on every render so it follows the app's state.
    pub fn content(mut self, content: impl Fn(&mut Window, &mut App) -> AnyElement + 'static) -> Self {
        self.content = Some(Rc::new(content));
        self
    }
}

impl RenderOnce for UpdateChip {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = Theme::get(cx).palette;
        let mut trigger = KitButton::new(self.id.clone()).ghost().with_size(Size::Small).label(self.label.clone());
        if let Some((icon, intent)) = self.glyph {
            let color = intent.map_or(p.muted, |i| p.intent(i));
            trigger = trigger.icon(icon.kit().text_color(color.hsla()));
        }
        if let Some(tip) = self.tooltip {
            trigger = trigger.tooltip(tip);
        }
        let Some(content) = self.content else {
            if let Some(click) = self.on_click {
                trigger = trigger.on_click(move |_, window, cx| click(window, cx));
            }
            return trigger.into_any_element();
        };
        let mut popover = Popover::new(SharedString::from(format!("{:?}-flyout", self.id)))
            .anchor(Anchor::TopRight)
            .open(self.open)
            .trigger(trigger)
            .content(move |_, window, cx| div().w(px(340.)).flex().flex_col().gap(px(12.)).child(content(window, cx)));
        if let Some(change) = self.on_open_change {
            popover = popover.on_open_change(move |open, window, cx| change(*open, window, cx));
        }
        popover.into_any_element()
    }
}

/// A launcher in the toolbar: the program's own icon (a cached PNG) or a fallback glyph, its name as the tooltip,
/// and an optional right-click menu.
///
/// # Use when
/// Starting an external program (Asset Editor, Radiant, a pinned tool).
/// # Don't use when
/// The action is the app's own: use `Button` or `IconButton`.
/// # Example
/// ```ignore
/// ToolButton::new("radiant", "Radiant").image(Some(png)).tooltip("Radiant (Ctrl+Shift+R)").on_click(|_, cx| …)
/// ```
#[derive(IntoElement)]
pub struct ToolButton {
    id: ElementId,
    label: SharedString,
    tooltip: Option<SharedString>,
    image: Option<PathBuf>,
    fallback: Icon,
    disabled: Option<SharedString>,
    on_click: Option<Handler>,
    menu: Vec<MenuEntry>,
}

impl ToolButton {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        ToolButton {
            id: id.into(),
            label: label.into(),
            tooltip: None,
            image: None,
            fallback: Icon::AppWindow,
            disabled: None,
            on_click: None,
            menu: Vec::new(),
        }
    }
    /// The icon PNG, when it has been extracted.
    pub fn image(mut self, image: Option<PathBuf>) -> Self {
        self.image = image;
        self
    }
    pub fn fallback(mut self, icon: Icon) -> Self {
        self.fallback = icon;
        self
    }
    /// The tooltip; the label is used when there is none.
    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }
    pub fn disabled(mut self, reason: impl Into<SharedString>) -> Self {
        self.disabled = Some(reason.into());
        self
    }
    pub fn on_click(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
    /// The right-click menu.
    pub fn menu(mut self, entries: Vec<MenuEntry>) -> Self {
        self.menu = entries;
        self
    }
}

impl RenderOnce for ToolButton {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = Theme::get(cx).palette;
        let glyph = match &self.image {
            Some(path) => img(path.clone()).size(px(18.)).into_any_element(),
            None => div().text_color(p.muted.hsla()).child(self.fallback.kit()).into_any_element(),
        };
        let tip = self.disabled.clone().or(self.tooltip.clone()).unwrap_or_else(|| self.label.clone());
        let mut el = div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.label)
            .test_support()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(Radius::Sm.px())
            .child(glyph)
            .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx));
        if self.disabled.is_some() {
            el = el.opacity(0.45);
        } else {
            let hover = p.hover.hsla();
            el = el.cursor_pointer().hover(move |s| s.bg(hover));
            if let Some(click) = self.on_click {
                el = el.on_click(move |_, window, cx| click(window, cx));
            }
        }
        if self.menu.is_empty() {
            return el.into_any_element();
        }
        let entries = Rc::new(self.menu);
        el.context_menu(move |menu, window, cx| fill_menu(menu, &entries, window, cx)).into_any_element()
    }
}

/// Wraps a region that takes dropped files. While a file it accepts is dragged over, an overlay with `message`
/// covers the region; dropping hands the accepted paths to the app.
///
/// # Use when
/// A region takes files from Explorer (pin an `.exe` on the title bar, the Export2Rust queue).
/// # Don't use when
/// Reordering items inside the app.
/// # Example
/// ```ignore
/// PinDropZone::new("pin-drop", "Drop to pin this program to the title bar", title_bar)
///     .accept(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))).on_drop(|paths, _, cx| …)
/// ```
#[derive(IntoElement)]
pub struct PinDropZone {
    id: ElementId,
    message: SharedString,
    child: AnyElement,
    accept: Rc<dyn Fn(&Path) -> bool>,
    on_drop: Option<DropHandler>,
}

impl PinDropZone {
    pub fn new(id: impl Into<ElementId>, message: impl Into<SharedString>, child: impl IntoElement) -> Self {
        PinDropZone { id: id.into(), message: message.into(), child: child.into_any_element(), accept: Rc::new(|_| true), on_drop: None }
    }
    /// Which files the zone takes.
    pub fn accept(mut self, accept: impl Fn(&Path) -> bool + 'static) -> Self {
        self.accept = Rc::new(accept);
        self
    }
    pub fn on_drop(mut self, handler: impl Fn(Vec<PathBuf>, &mut Window, &mut App) + 'static) -> Self {
        self.on_drop = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for PinDropZone {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = Theme::get(cx).palette;
        let accept = self.accept.clone();
        let accept_drop = self.accept;
        let on_drop = self.on_drop;
        // Invisible until an accepted file is over it. It doesn't occlude, so the controls under it keep working
        // and the title bar still drags the window.
        let overlay = div()
            .id(self.id)
            .test_support()
            .absolute()
            .top(px(2.))
            .bottom(px(2.))
            .left_0()
            .right_0()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .rounded(Radius::Md.px())
            .border_1()
            .border_color(p.accent.hsla())
            .bg(p.overlay.hsla())
            .text_size(px(12.))
            .text_color(p.fg.hsla())
            .opacity(0.)
            .child(div().text_color(p.accent.hsla()).child(Icon::Plus.small()))
            .child(self.message)
            .drag_over::<ExternalPaths>(move |style, paths, _, _| {
                if paths.paths().iter().any(|path| accept(path)) { style.opacity(1.) } else { style }
            })
            .on_drop(move |paths: &ExternalPaths, window, cx| {
                let taken: Vec<PathBuf> = paths.paths().iter().filter(|path| accept_drop(path)).cloned().collect();
                if !taken.is_empty()
                    && let Some(handler) = &on_drop
                {
                    handler(taken, window, cx);
                }
            });
        div().relative().flex_none().w_full().child(self.child).child(overlay)
    }
}

/// A small glyph in an intent's colour (a row's state: ready, needs attention, missing).
///
/// # Use when
/// A status mark beside a row's text.
/// # Don't use when
/// The glyph is clickable: use `IconButton`.
/// # Example
/// ```ignore
/// ChipGlyph::new(Icon::CircleCheck, Some(Intent::Positive))
/// ```
#[derive(IntoElement)]
pub struct ChipGlyph {
    icon: Icon,
    intent: Option<Intent>,
}

impl ChipGlyph {
    pub fn new(icon: Icon, intent: Option<Intent>) -> Self {
        ChipGlyph { icon, intent }
    }
}

impl RenderOnce for ChipGlyph {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = Theme::get(cx).palette;
        let color = self.intent.map_or(p.subtle, |i| p.intent(i));
        div().flex_none().pt(px(2.)).text_color(color.hsla()).child(self.icon.small())
    }
}

/// A tinted banner: one fact in a line, and the reason under it ("Use directly is on").
///
/// # Use when
/// A verdict at the top of a dialog that the rows below explain.
/// # Don't use when
/// An error after an action: use the dialog's inline error.
/// # Example
/// ```ignore
/// NoticeBanner::new("Use directly is off", "Dragon isn't installed…").intent(Intent::Caution)
/// ```
#[derive(IntoElement)]
pub struct NoticeBanner {
    title: SharedString,
    message: SharedString,
    intent: Intent,
}

impl NoticeBanner {
    pub fn new(title: impl Into<SharedString>, message: impl Into<SharedString>) -> Self {
        NoticeBanner { title: title.into(), message: message.into(), intent: Intent::Accent }
    }
    pub fn intent(mut self, intent: Intent) -> Self {
        self.intent = intent;
        self
    }
}

impl RenderOnce for NoticeBanner {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = Theme::get(cx).palette;
        let tone = p.intent(self.intent);
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(14.))
            .py(px(10.))
            .rounded(Radius::Lg.px())
            .border_1()
            .border_color(tone.with_alpha(0.45).hsla())
            .bg(tone.with_alpha(0.10).hsla())
            .child(crate::primitives::text(crate::tokens::Text::BodyStrong, self.title))
            .child(crate::primitives::text(crate::tokens::Text::Caption, self.message).fg(crate::theme::Fg::Muted))
    }
}

/// Stories for the chips, tool buttons and the drop overlay.
pub fn stories() -> crate::story::Stories {
    use crate::primitives::{hstack, text};
    use crate::story::Story;
    use crate::tokens::{Space, Text};

    vec![
        Story {
            name: "update-chip/states",
            render: |_, _| {
                hstack()
                    .gap(Space::S2)
                    .child(UpdateChip::new("ready", "Update ready").glyph(Icon::Download, Some(Intent::Accent)).content(|_, _| {
                        text(Text::Body, "Blackbird 1.3.0 is ready").into_any_element()
                    }))
                    .child(UpdateChip::new("downloading", "Downloading…").glyph(Icon::Download, None).content(|_, _| {
                        text(Text::Body, "Downloading Blackbird 1.3.0…").into_any_element()
                    }))
                    .child(UpdateChip::new("failed", "Update failed").glyph(Icon::Warning, Some(Intent::Caution)).content(|_, _| {
                        text(Text::Body, "Couldn't download the update").into_any_element()
                    }))
                    .child(UpdateChip::new("doctor", "Setup Doctor").glyph(Icon::Warning, Some(Intent::Caution)))
                    .into_any_element()
            },
        },
        Story {
            name: "tool-button/all",
            render: |_, _| {
                hstack()
                    .gap(Space::S1)
                    .child(ToolButton::new("ape", "Asset Editor").tooltip("Asset Editor (Ctrl+Shift+A)"))
                    .child(ToolButton::new("radiant", "Radiant").fallback(Icon::Sun))
                    .child(ToolButton::new("missing", "Radiant").disabled("Radiant wasn't found. Open Setup Doctor from the title bar."))
                    .child(ToolButton::new("pinned", "Notepad++").menu(vec![MenuEntry::item("Rename…", |_, _| {}), MenuEntry::Separator, MenuEntry::item("Remove", |_, _| {})]))
                    .into_any_element()
            },
        },
        Story {
            name: "banner/tones",
            render: |_, _| {
                crate::primitives::vstack()
                    .gap(Space::S2)
                    .child(NoticeBanner::new("Use directly is on", "Stock assets link by name.").intent(Intent::Positive))
                    .child(NoticeBanner::new("Use directly is off", "Dragon isn't installed, so only the stock linker is available.").intent(Intent::Caution))
                    .child(hstack().gap(Space::S2).child(ChipGlyph::new(Icon::CircleCheck, Some(Intent::Positive))).child(ChipGlyph::new(Icon::Warning, Some(Intent::Caution))).child(ChipGlyph::new(Icon::CircleDashed, None)))
                    .into_any_element()
            },
        },
        Story {
            name: "drop-zone/idle",
            render: |_, _| {
                PinDropZone::new("drop", "Drop to pin this program to the title bar", hstack().pad(Space::S2).child(text(Text::Body, "Title bar")))
                    .into_any_element()
            },
        },
    ]
}
