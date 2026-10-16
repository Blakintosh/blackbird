# GPUI and GPUI Kit: notes from building on them

What the API index (`cargo xtask kit-index`, then `rg -i <word> rust/target/kit-index/`) can't tell you: behaviour
that cost real time to find. Versions: gpui-pre 0.3.9, gpui-kit 0.7.3. Each note says what happens, then what to do.

## Focus and keyboard

- **Tab order comes from the focus handle, not the element.** With an explicit `track_focus(&handle)`, the element's
  own `.tab_index()`/`.tab_stop()` are ignored; GPUI reads them from the handle. Set them there:
  `cx.focus_handle().tab_index(0).tab_stop(enabled)`. Titanium's `focus::handle` does this.
- **Enter and Space only click Kit's own buttons.** A plain `div` with `on_click` gets no keyboard click when focused.
  Handle `on_key_down` for "enter"/"space" yourself (`focus::is_press`).
- **`.test_support()` before `.track_focus()`.** The observed wrapper only reports `focused` to Chase if it sees the
  `track_focus` call.
- **A focus "ring" made of a spread shadow fills transparent elements.** GPUI paints shadows as a filled shape behind
  the element. Use an always-present transparent 1 px border recoloured on `focus_visible` (`FocusRing`).
- **Kit's context menu has no keyboard trigger.** It opens on a right-click or long press only. Shift+F10 means
  remembering the row's bounds (`gpui_base::ElementExt::on_prepaint`) and dispatching a right-click there
  (`window.dispatch_event`, deferred).

## Menus

- **`AppMenuBar` only takes action-based `OwnedMenu`s.** Closure menus need their own bar (Titanium's `MenuBar`);
  copy its pattern: one state for which menu is open, `on_hover` switches while one is open.
- **An open `PopupMenu` passes Left/Right on** (`cx.propagate()`) when there's no submenu to enter or leave; catch
  `gpui_kit::base::actions::{SelectLeft, SelectRight}` on the bar.
- **Shortcut hints: give the item an action, not a custom element.** `PopupMenuItem::element` loses the accessible
  name. `.action(…)` keeps the name and Kit draws the action's real binding. On click the item's handler wins over
  the action, so nothing runs twice.
- **The binding a menu shows is the one registered last** for that action: register the preferred one last.
- **Set the popup's `action_context`** to the focus from before the menu opened. A popup opened by hovering from
  another menu otherwise resolves bindings against the dead popup and shows none.

## Inputs and dialogs

- **`InputState::set_value` emits no `Change`.** Subscribers won't hear it. `replace_all` keeps undo.
- **`clean_on_escape` always swallows Escape, even when empty,** so a dialog wouldn't close. Toggle it with the
  field's emptiness each render (`SearchField::clear_on_escape`).
- **Kit's dialog has no accessible name.** Name its body instead (Titanium's dialog body is `role:dialog "<title>"`).

## Layout, scrolling, splitters

- **`ResizablePanelGroup` reads its drag state when it paints.** A drag whose moves all land in one frame is
  dropped, and the stale state makes the next one work: drags alternate. Real mice give frames between moves;
  synthetic input must too (Chase's `drag` draws a frame per step).
- **A resize handle's grab band is a private 4 px either side** (`HANDLE_PADDING`). Widen it with your own bands
  driving `ResizableState::resize_panel` (`VerticalSplit`), anchored on the press, not the drag start.
- **GPUI starts a drag past a threshold**, and `on_drag`'s offset is from that first move, not the press.
- **`on_drag_move` fires in the capture phase for any move during the drag**, wherever the pointer is.
- **Lists get no scrollbar by default.** `gpui_base::Scrollbar::vertical(&handle).mode(ScrollbarMode::Always)`
  takes a `UniformListScrollHandle`; the handle's `viewport_bounds`/`content_size` say whether it overflows.

## Windows and processes

- **Display and window bounds are logical (per-monitor DPI)**, and `PlatformDisplay` doesn't expose its scale.
  `visible_bounds()` is the work area.
- **`std::process::Command` on Windows inherits every inheritable handle**, not just the three std ones. A long-lived
  child keeps a parent's capture pipe open (`out=$(launcher)` hangs). Clear inheritance on your own std handles
  first (`winx::processes::keep_std_handles_private`).
- **Process ids are reused quickly.** Don't trust a pid-named file that may predate the process.

## Builds

- **Dev builds: `debug = "line-tables-only"` and opt-level 0 for the app crates** took a one-line app edit from about
  7.5 s to 2.8 s (dependencies stay at opt-level 2). Linking isn't the bottleneck: `rust-lld` made no difference.
