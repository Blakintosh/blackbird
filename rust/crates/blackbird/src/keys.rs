//! Keyboard shortcuts (BB-KEY-01). Standard shortcuts keep their meaning: Ctrl+F only focuses find,
//! Ctrl+K opens the palette.

use titanium::actions::{KeyBinding, actions, gpui};
use titanium::prelude::*;

actions!(
    blackbird,
    [
        Build,
        BuildByMode,
        Palette,
        ProjectPicker,
        FindInLog,
        NewItem,
        AssetEditor,
        Radiant,
        Publish,
        Dismiss,
        EnterProjects,
        SelectAll,
        OpenFileMenu,
        OpenEditMenu,
        OpenToolsMenu,
        OpenHelpMenu,
        Quit
    ]
);

pub fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-b", Build, Some("Workbench")),
        KeyBinding::new("f5", BuildByMode, Some("Workbench")),
        // The last binding is the one menus show: Ctrl+K, as in the C# menus.
        KeyBinding::new("ctrl-shift-p", Palette, Some("Workbench")),
        KeyBinding::new("ctrl-k", Palette, Some("Workbench")),
        KeyBinding::new("ctrl-p", ProjectPicker, Some("Workbench")),
        KeyBinding::new("ctrl-f", FindInLog, Some("Workbench")),
        KeyBinding::new("ctrl-n", NewItem, Some("Workbench")),
        KeyBinding::new("ctrl-shift-a", AssetEditor, Some("Workbench")),
        KeyBinding::new("ctrl-shift-r", Radiant, Some("Workbench")),
        KeyBinding::new("ctrl-shift-u", Publish, Some("Workbench")),
        KeyBinding::new("escape", Dismiss, Some("Workbench")),
        // The project tree, the log and text fields have their own keys. These two only bring the keyboard to the
        // projects from the filter box, or when nothing has it.
        KeyBinding::new("up", EnterProjects, Some("Workbench")),
        KeyBinding::new("down", EnterProjects, Some("Workbench")),
        KeyBinding::new("ctrl-a", SelectAll, Some("Workbench")),
        // The menu bar (BB-WIN-02): Alt plus the menu's letter, and F10 for the first menu.
        KeyBinding::new("alt-f", OpenFileMenu, Some("Workbench")),
        KeyBinding::new("alt-e", OpenEditMenu, Some("Workbench")),
        KeyBinding::new("alt-t", OpenToolsMenu, Some("Workbench")),
        KeyBinding::new("alt-h", OpenHelpMenu, Some("Workbench")),
        KeyBinding::new("f10", OpenFileMenu, Some("Workbench")),
        KeyBinding::new("alt-f4", Quit, Some("Workbench")),
    ]);
}

/// The action a command's shortcut is bound to, for menus to show the binding beside the item (BB-WIN-03).
pub fn action_for(command: crate::commands::Command) -> Option<Box<dyn titanium::actions::Action>> {
    use crate::commands::Command as C;
    Some(match command {
        C::Build => Box::new(Build),
        C::Palette => Box::new(Palette),
        C::ProjectPicker => Box::new(ProjectPicker),
        C::FindInLog => Box::new(FindInLog),
        C::NewMap => Box::new(NewItem),
        C::AssetEditor => Box::new(AssetEditor),
        C::Radiant => Box::new(Radiant),
        C::Publish => Box::new(Publish),
        _ => return None,
    })
}
