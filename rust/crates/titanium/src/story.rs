//! Stories: every component in every state, rendered by `titanium-story` and snapshotted per theme.

use gpui_kit::{AnyElement, App, Window};

/// A named render of one component state.
pub struct Story {
    pub name: &'static str,
    pub render: fn(&mut Window, &mut App) -> AnyElement,
}

pub type Stories = Vec<Story>;

/// All of Titanium's own stories.
pub fn all() -> Stories {
    let mut all = crate::button::stories();
    all.extend(crate::table::stories());
    all.extend(crate::stories_controls::stories());
    all.extend(crate::titlebar_parts::stories());
    all.extend(crate::list::stories());
    all.extend(crate::checklist::stories());
    all.extend(crate::stories_lists::stories());
    all
}
