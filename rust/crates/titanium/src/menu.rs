//! Menus: `MenuButton` (a button that opens a menu) and `SplitButton` (an action plus a menu of modes).
//! Entries come from the app's command catalogue, so labels, checks and disabled reasons match the palette.

use std::rc::Rc;

use gpui_kit::component::button::{Button as KitButton, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Sizable as _, Size};
use gpui_kit::{App, ClickEvent, ElementId, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div};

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
