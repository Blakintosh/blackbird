//! Menus: `MenuButton` (a button that opens a menu) and `SplitButton` (an action plus a menu of modes).
//! Entries come from the app's command catalogue, so labels, checks and disabled reasons match the palette.

use std::rc::Rc;

use gpui_kit::component::button::{Button as KitButton, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Selectable as _, Sizable as _, Size};
use gpui_kit::{
    Anchor, App, ClickEvent, Context, DismissEvent, ElementId, Entity, FocusHandle, Focusable as _, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled, Subscription,
    Window, anchored, deferred, div,
};

use crate::button::{Button, ButtonKind};
use crate::icon::Icon;
use crate::tokens::ControlSize;

pub type MenuHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// One line in a menu.
#[derive(Clone)]
pub enum MenuEntry {
    Item {
        label: SharedString,
        checked: bool,
        /// Disabled entries say why (shown in the menu as a dimmed second line is not supported by Kit, so the
        /// reason becomes the item's label suffix: "Publish… — Fix 1 blocker").
        disabled: Option<SharedString>,
        handler: MenuHandler,
    },
    Separator,
    /// A non-clickable heading ("Build language").
    Header(SharedString),
    Submenu {
        label: SharedString,
        entries: Vec<MenuEntry>,
    },
}

impl MenuEntry {
    pub fn item(label: impl Into<SharedString>, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        MenuEntry::Item { label: label.into(), checked: false, disabled: None, handler: Rc::new(handler) }
    }

    pub fn checked(mut self, value: bool) -> Self {
        if let MenuEntry::Item { checked, .. } = &mut self {
            *checked = value;
        }
        self
    }

    pub fn disabled(mut self, reason: Option<impl Into<SharedString>>) -> Self {
        if let MenuEntry::Item { disabled, .. } = &mut self {
            *disabled = reason.map(Into::into);
        }
        self
    }

    pub fn submenu(label: impl Into<SharedString>, entries: Vec<MenuEntry>) -> Self {
        MenuEntry::Submenu { label: label.into(), entries }
    }
}

/// Builds a Kit popup menu from entries (recursively for submenus).
pub(crate) fn fill_menu(
    mut menu: PopupMenu,
    entries: &[MenuEntry],
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    for entry in entries {
        menu = match entry {
            MenuEntry::Item { label, checked, disabled, handler } => {
                let handler = handler.clone();
                let label = match disabled {
                    Some(reason) => SharedString::from(format!("{label} — {reason}")),
                    None => label.clone(),
                };
                menu.item(
                    PopupMenuItem::new(label)
                        .checked(*checked)
                        .disabled(disabled.is_some())
                        .on_click(move |_: &ClickEvent, window, cx| handler(window, cx)),
                )
            }
            MenuEntry::Separator => menu.separator(),
            MenuEntry::Header(label) => menu.label(label.clone()),
            MenuEntry::Submenu { label, entries } => {
                let entries = entries.clone();
                menu.submenu(label.clone(), window, cx, move |m, window, cx| fill_menu(m, &entries, window, cx))
            }
        };
    }
    menu
}

/// A button that opens a menu. Its label shows the current choice ("Dev · Offline").
///
/// # Use when
/// A setting with a few named choices, or a group of related actions ("⋯").
/// # Don't use when
/// The control runs an action directly: use `Button`, or `SplitButton` when it also has modes.
#[derive(IntoElement)]
pub struct MenuButton {
    id: ElementId,
    label: SharedString,
    icon: Option<Icon>,
    ghost: bool,
    caret: bool,
    size: ControlSize,
    entries: Rc<Vec<MenuEntry>>,
}

impl MenuButton {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, entries: Vec<MenuEntry>) -> Self {
        MenuButton {
            id: id.into(),
            label: label.into(),
            icon: None,
            ghost: true,
            caret: true,
            size: ControlSize::Default,
            entries: Rc::new(entries),
        }
    }

    /// An icon-only menu ("⋯"); the label becomes the tooltip.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// A menu-bar menu (File, Edit…): no caret.
    pub fn plain(mut self) -> Self {
        self.caret = false;
        self
    }

    pub fn outlined(mut self) -> Self {
        self.ghost = false;
        self
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }
}

impl RenderOnce for MenuButton {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let entries = self.entries.clone();
        let mut trigger = KitButton::new(self.id).with_size(kit_size(self.size));
        trigger = if self.ghost { trigger.ghost() } else { trigger.outline() };
        trigger = match self.icon {
            Some(icon) => trigger.icon(icon.kit()).tooltip(self.label),
            None => trigger.label(self.label).dropdown_caret(self.caret),
        };
        trigger.dropdown_menu(move |menu, window, cx| fill_menu(menu, &entries, window, cx))
    }
}

/// The title bar's menus (File, Edit…). One is open at a time, and while one is open, pointing at another opens that
/// one instead, as in any Windows menu bar. Clicking the open menu's name closes it.
///
/// # Use when
/// The window's top-level menus, and only there.
/// # Don't use when
/// A single menu anywhere else: use `MenuButton`.
#[derive(IntoElement)]
pub struct MenuBar {
    id: ElementId,
    menus: Vec<(SharedString, Rc<Vec<MenuEntry>>)>,
}

impl MenuBar {
    pub fn new(id: impl Into<ElementId>) -> Self {
        MenuBar { id: id.into(), menus: Vec::new() }
    }

    pub fn menu(mut self, label: impl Into<SharedString>, entries: Vec<MenuEntry>) -> Self {
        self.menus.push((label.into(), Rc::new(entries)));
        self
    }
}

/// Which menu is open, and its popup, kept across frames for the bar.
#[derive(Default)]
struct MenuBarState {
    open: Option<usize>,
    popup: Option<Entity<PopupMenu>>,
    /// What had focus before the first menu opened; it gets focus back when the bar closes.
    return_focus: Option<FocusHandle>,
    _dismissed: Option<Subscription>,
}

impl MenuBarState {
    fn show(&mut self, menu: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        if self.open == menu {
            return;
        }
        if self.open.is_none() {
            self.return_focus = window.focused(cx);
        }
        // Switching menus drops the old popup; its replacement is built (and focused) when the bar next draws.
        self.open = menu;
        self.popup = None;
        self._dismissed = None;
        if menu.is_none()
            && let Some(focus) = self.return_focus.take()
        {
            focus.focus(window, cx);
        }
        cx.notify();
    }
}

impl RenderOnce for MenuBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| MenuBarState::default());
        let open = state.read(cx).open;
        let mut bar = div().id(self.id).flex().items_center().gap(gpui_kit::px(1.));
        for (ix, (label, entries)) in self.menus.into_iter().enumerate() {
            let trigger = KitButton::new(SharedString::from(format!("menu-{}", label.to_lowercase())))
                .ghost()
                .with_size(Size::Small)
                .label(label)
                .selected(open == Some(ix))
                .on_mouse_down(MouseButton::Left, {
                    let state = state.clone();
                    move |_, window, cx| {
                        // The title bar would otherwise start dragging the window.
                        window.prevent_default();
                        cx.stop_propagation();
                        state.update(cx, |s, cx| {
                            let next = if s.open == Some(ix) { None } else { Some(ix) };
                            s.show(next, window, cx);
                        });
                    }
                })
                .on_click({
                    // The mouse is handled on press, above; this is Enter or Space on a focused menu name.
                    let state = state.clone();
                    move |event: &ClickEvent, window, cx| {
                        if matches!(event, ClickEvent::Keyboard(_)) {
                            state.update(cx, |s, cx| {
                                let next = if s.open == Some(ix) { None } else { Some(ix) };
                                s.show(next, window, cx);
                            });
                        }
                    }
                });
            let mut item = div()
                .id(("menu-bar-item", ix))
                .relative()
                .child(trigger)
                .on_hover({
                    let state = state.clone();
                    move |hovered, window, cx| {
                        if *hovered {
                            state.update(cx, |s, cx| {
                                if s.open.is_some() {
                                    s.show(Some(ix), window, cx);
                                }
                            });
                        }
                    }
                });
            if open == Some(ix) {
                let popup = popup_for(&state, ix, &entries, window, cx);
                item = item.child(deferred(
                    anchored()
                        .anchor(Anchor::TopLeft)
                        .snap_to_window_with_margin(gpui_kit::px(8.))
                        .child(div().occlude().top_1().child(popup)),
                ));
            }
            bar = bar.child(item);
        }
        bar
    }
}

/// The open menu's popup: built and focused the first time it draws, then kept until it closes.
fn popup_for(
    state: &Entity<MenuBarState>,
    ix: usize,
    entries: &Rc<Vec<MenuEntry>>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<PopupMenu> {
    if let Some(popup) = state.read(cx).popup.clone() {
        return popup;
    }
    let entries = entries.clone();
    let popup = PopupMenu::build(window, cx, move |menu, window, cx| fill_menu(menu, &entries, window, cx));
    popup.focus_handle(cx).focus(window, cx);
    // Escape, a click outside or a chosen item dismisses the popup. The bar settles after the event: a press on a
    // menu name dismisses the popup too, and that press has already switched or closed the bar itself.
    let dismissed = window.subscribe(&popup, cx, {
        let state = state.downgrade();
        move |_, _: &DismissEvent, window, cx| {
            let state = state.clone();
            window.defer(cx, move |window, cx| {
                _ = state.update(cx, |s, cx| {
                    if s.open != Some(ix) {
                        return;
                    }
                    s.open = None;
                    s.popup = None;
                    s._dismissed = None;
                    // The popup hands focus back itself unless an item moved it on (a dialog); this covers a popup
                    // that opened from another menu, whose earlier focus is gone.
                    let return_focus = s.return_focus.take();
                    if window.focused(cx).is_none()
                        && let Some(focus) = return_focus
                    {
                        focus.focus(window, cx);
                    }
                    cx.notify();
                });
            });
        }
    });
    state.update(cx, |s, _| {
        s.popup = Some(popup.clone());
        s._dismissed = Some(dismissed);
    });
    popup
}

/// An action with modes: the main half runs the current mode, the caret opens the mode menu.
/// While busy, the main half swaps to its cancel verb and the caret hides (BB-BUILD: "Cancel build").
#[derive(IntoElement)]
pub struct SplitButton {
    main: Button,
    menu_id: ElementId,
    menu_label: SharedString,
    entries: Rc<Vec<MenuEntry>>,
    show_menu: bool,
    kind: ButtonKind,
}

impl SplitButton {
    /// `main` is the action button (its kind decides the menu half's look).
    pub fn new(main: Button, menu_id: impl Into<ElementId>, menu_label: impl Into<SharedString>, entries: Vec<MenuEntry>) -> Self {
        let kind = main.current_kind();
        SplitButton {
            main,
            menu_id: menu_id.into(),
            menu_label: menu_label.into(),
            entries: Rc::new(entries),
            show_menu: true,
            kind,
        }
    }

    /// Hide the mode caret (while a build runs).
    pub fn hide_menu(mut self, hide: bool) -> Self {
        self.show_menu = !hide;
        self
    }
}

impl RenderOnce for SplitButton {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let entries = self.entries.clone();
        let mut caret = KitButton::new(self.menu_id).icon(Icon::ChevronDown.kit()).tooltip(self.menu_label);
        caret = match self.kind {
            ButtonKind::Primary => caret.primary(),
            ButtonKind::Danger => caret.danger(),
            ButtonKind::Secondary => caret.outline(),
            ButtonKind::Ghost => caret.ghost(),
        };
        let row = div().flex().flex_1().items_center().gap(gpui_kit::px(1.)).child(self.main);
        if self.show_menu {
            row.child(caret.dropdown_menu(move |menu, window, cx| fill_menu(menu, &entries, window, cx)))
        } else {
            row
        }
    }
}

fn kit_size(size: ControlSize) -> Size {
    match size {
        ControlSize::Compact => Size::Small,
        ControlSize::Default => Size::Medium,
        ControlSize::Large => Size::Large,
    }
}
