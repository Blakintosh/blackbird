//! A pinned tool's right-click Rename… and Arguments… (BB-TOOL-02): one text field, the C# `TextPromptDialog`.

use std::path::PathBuf;
use std::rc::Rc;

use titanium::prelude::*;

use crate::tools::Tools;

/// What the prompt edits.
#[derive(Clone, Copy)]
enum Prompt {
    Rename,
    Arguments,
}

pub fn rename(tools: Entity<Tools>, exe: PathBuf, window: &mut Window, cx: &mut App) {
    open(Prompt::Rename, tools, exe, window, cx);
}

pub fn arguments(tools: Entity<Tools>, exe: PathBuf, window: &mut Window, cx: &mut App) {
    open(Prompt::Arguments, tools, exe, window, cx);
}

fn open(prompt: Prompt, tools: Entity<Tools>, exe: PathBuf, window: &mut Window, cx: &mut App) {
    let Some(tool) = tools.read(cx).pinned.iter().find(|p| p.exe == exe).cloned() else { return };
    let initial = match prompt {
        Prompt::Rename => tool.name.clone(),
        Prompt::Arguments => tool.arguments.clone(),
    };
    let input = cx.new(|cx| {
        let mut state = text_input("", window, cx);
        state.set_value(initial, window, cx);
        state
    });
    input.update(cx, |i, cx| i.focus(window, cx));
    // The name's error shows once Rename has been pressed with nothing in the field.
    let tried = Rc::new(std::cell::Cell::new(false));
    let (title, label, verb, subtitle) = match prompt {
        Prompt::Rename => ("Rename tool".to_string(), "Name", "Rename", tool.exe.to_string_lossy().into_owned()),
        Prompt::Arguments => (
            format!("Arguments for {}", tool.name),
            "Arguments",
            "Save",
            "Passed to the program every time it starts. Leave empty for none.".to_string(),
        ),
    };
    titanium::overlay::open_dialog(window, cx, move |_, cx| {
        let value = input.read(cx).value().trim().to_string();
        let error = (matches!(prompt, Prompt::Rename) && tried.get() && value.is_empty()).then_some("Enter a name.");
        let field = match prompt {
            Prompt::Rename => TextField::new(&input),
            Prompt::Arguments => TextField::new(&input).mono(),
        };
        let body = Field::new(label, field).error(error);
        let (tools, exe, input, tried) = (tools.clone(), exe.clone(), input.clone(), tried.clone());
        DialogSpec::new(title.clone(), body, Verb::new(verb), move |window, cx| {
            let value = input.read(cx).value().trim().to_string();
            match prompt {
                Prompt::Rename if value.is_empty() => {
                    tried.set(true);
                    window.refresh();
                    return;
                }
                Prompt::Rename => tools.update(cx, |t, cx| t.rename(&exe, value.chars().take(60).collect(), cx)),
                Prompt::Arguments => {
                    tools.update(cx, |t, cx| t.set_arguments(&exe, value.chars().take(1000).collect(), cx))
                }
            }
            titanium::overlay::close_dialog(window, cx);
        })
        .subtitle(subtitle.clone())
    });
}
