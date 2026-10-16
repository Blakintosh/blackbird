//! Keyboard shortcuts (BB-KEY-01). Standard shortcuts keep their meaning: Ctrl+F only focuses find,
//! Ctrl+K opens the palette.

use titanium::actions::{KeyBinding, actions, gpui};
use titanium::prelude::*;

actions!(
    blackbird,
    [Build, BuildByMode, Palette, ProjectPicker, FindInLog, NewItem, AssetEditor, Radiant, Publish, Dismiss]
);

pub fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-b", Build, Some("Workbench")),
        KeyBinding::new("f5", BuildByMode, Some("Workbench")),
        KeyBinding::new("ctrl-k", Palette, Some("Workbench")),
        KeyBinding::new("ctrl-shift-p", Palette, Some("Workbench")),
        KeyBinding::new("ctrl-p", ProjectPicker, Some("Workbench")),
        KeyBinding::new("ctrl-f", FindInLog, Some("Workbench")),
        KeyBinding::new("ctrl-n", NewItem, Some("Workbench")),
        KeyBinding::new("ctrl-shift-a", AssetEditor, Some("Workbench")),
        KeyBinding::new("ctrl-shift-r", Radiant, Some("Workbench")),
        KeyBinding::new("ctrl-shift-u", Publish, Some("Workbench")),
        KeyBinding::new("escape", Dismiss, Some("Workbench")),
    ]);
}
