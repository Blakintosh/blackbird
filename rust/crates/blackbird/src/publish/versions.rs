//! Workshop versions (BB-WS-05): New version…, Duplicate…, Rename… (one name prompt) and Delete… (asks once).
//! Words are the C# `PublishDialog`'s.

use bb_workshop::form;
use titanium::prelude::*;

use super::model::PublishModel;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Prompt {
    New,
    Duplicate,
    Rename,
}

impl Prompt {
    fn title(self) -> &'static str {
        match self {
            Prompt::New => "New Workshop version",
            Prompt::Duplicate => "Duplicate Workshop version",
            Prompt::Rename => "Rename Workshop version",
        }
    }

    fn verb(self) -> &'static str {
        match self {
            Prompt::New => "Create",
            Prompt::Duplicate => "Duplicate",
            Prompt::Rename => "Rename",
        }
    }

    fn subtitle(self) -> Option<&'static str> {
        match self {
            Prompt::New => Some("A separate Workshop item, starting from a blank page."),
            Prompt::Duplicate => Some("A separate Workshop item that starts with this version's details."),
            Prompt::Rename => None,
        }
    }
}

/// The menu item's handler: opens the name prompt over the Publish dialog.
pub fn prompt(m: &Entity<PublishModel>, kind: Prompt) -> impl Fn(&mut Window, &mut App) + 'static {
    let m = m.clone();
    move |window, cx| {
        let m = m.clone();
        window.defer(cx, move |window, cx| open_prompt(m, kind, window, cx));
    }
}

fn open_prompt(m: Entity<PublishModel>, kind: Prompt, window: &mut Window, cx: &mut App) {
    let model = m.read(cx);
    let initial = match kind {
        Prompt::New => form::default_new_version_name(&model.profiles.profiles),
        Prompt::Duplicate => form::default_duplicate_name(&model.active_profile().name, &model.profiles.profiles),
        Prompt::Rename => model.active_profile().name.clone(),
    };
    let input = cx.new(|cx| text_input("", window, cx));
    input.update(cx, |i, cx| {
        i.set_value(initial, window, cx);
        i.focus(window, cx);
        i.select_all(window, cx);
    });
    titanium::overlay::open_dialog(window, cx, move |_, cx| {
        let name = input.read(cx).value().to_string();
        let model = m.read(cx);
        let renaming = (kind == Prompt::Rename).then(|| model.active_profile().id.clone());
        let problem = form::validate_version_name(&name, &model.profiles.profiles, renaming.as_deref());
        let field = Field::input("Name", TextField::new(&input)).error(problem.clone());
        let m = m.clone();
        let spec = DialogSpec::new(kind.title(), field, Verb::new(kind.verb()), move |window, cx| {
            let name = name.clone();
            titanium::overlay::close_dialog(window, cx);
            m.update(cx, |model, cx| {
                model.edit(|model| match kind {
                    Prompt::New => model.create_version(&name, window, cx),
                    Prompt::Duplicate => model.duplicate_version(&name, window, cx),
                    Prompt::Rename => model.rename_version(&name, cx),
                })
            });
        })
        .blocked(problem.map(SharedString::from));
        match kind.subtitle() {
            Some(subtitle) => spec.subtitle(subtitle),
            None => spec,
        }
    });
}

/// Delete…: removes the version from this project only, after asking once.
pub fn confirm_delete(m: &Entity<PublishModel>) -> impl Fn(&mut Window, &mut App) + 'static {
    let m = m.clone();
    move |window, cx| {
        let name = m.read(cx).active_profile().name.clone();
        let m = m.clone();
        window.defer(cx, move |window, cx| {
            let message = format!(
                "\u{201C}{name}\u{201D} and its saved details are removed from this project. Nothing is deleted from Steam Workshop."
            );
            titanium::overlay::confirm(window, cx, "Delete Workshop version?", message, Verb::new("Delete"), true, move |window, cx| {
                m.update(cx, |model, cx| model.edit(|model| model.delete_version(window, cx)));
            });
        });
    }
}
