//! The Launch config dialog (BB-GAME-05/06, C# `DvarsDialog` + `DvarsDialogViewModel`): the active launch config's
//! run options and dvars. With no search the list shows only the dvars the config sets; searching reaches the whole
//! catalogue, and anything given a value there joins the set list when the search clears.
//!
//! Value cells draw a resting display and swap in the one shared editor when clicked (the CellDisplay model), so a
//! search over thousands of dvars holds one text input, not one per row.

use std::ops::Range;
use std::sync::Arc;

use bb_core::dvars::{Catalogue, DvarSheet, DvarType, DvarValue, LaunchConfig};
use titanium::actions::{FocusHandle, InputEnter};
use titanium::prelude::*;

use crate::launch_config::config_of;
use crate::settings_model::SettingsModel;

pub struct DvarsDialog {
    settings: Entity<SettingsModel>,
    key: String,
    config: LaunchConfig,
    catalogue: Arc<Catalogue>,
    pub sheet: DvarSheet,
    /// Catalogue indexes of the rows shown.
    pub visible: Vec<usize>,
    pub query: String,
    pub search: Entity<TextInput>,
    search_scope: FocusHandle,
    pub run_options: Entity<TextInput>,
    editor: Entity<TextInput>,
    /// The row whose value is in the editor.
    pub editing: Option<usize>,
    scroll: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

/// The dialog is done: saved or not, it closes.
pub struct Close;

impl EventEmitter<Close> for DvarsDialog {}

impl DvarsDialog {
    fn new(
        settings: Entity<SettingsModel>,
        key: String,
        catalogue: Arc<Catalogue>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let ps = settings.read(cx).snapshot.project_or_default(&key);
        let config = config_of(&ps);
        let saved = ps
            .environment_dvars
            .get(config.name())
            .map_or_else(|| config.preset(), |values| values.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
        let sheet = DvarSheet::load(&catalogue, &saved, config.preset(), Some(config.reset_label()));
        let search = cx.new(|cx| text_input(catalogue.search_watermark(), window, cx));
        let run_options = cx.new(|cx| {
            text_input("+set r_fullscreen 0 +set name \"value with spaces\"", window, cx)
                .default_value(ps.run_options.clone())
        });
        let editor = cx.new(|cx| text_input("", window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&search, window, |this, input, event: &TextInputEvent, _, cx| {
                if matches!(event, TextInputEvent::Change) {
                    let query = input.read(cx).value().to_string();
                    // Esc clears a search before it cancels the dialog.
                    input.update(cx, |i, _| i.set_clean_on_escape(!query.is_empty()));
                    this.apply_query(query, cx);
                }
            }),
            cx.subscribe_in(&editor, window, |this, _, event: &TextInputEvent, _, cx| {
                if matches!(event, TextInputEvent::Blur | TextInputEvent::PressEnter { .. }) {
                    this.commit(cx);
                }
            }),
        ];
        let visible = sheet.visible(&catalogue, "");
        DvarsDialog {
            settings,
            key,
            config,
            catalogue,
            sheet,
            visible,
            query: String::new(),
            search,
            search_scope: cx.focus_handle(),
            run_options,
            editor,
            editing: None,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    /// At once, not after a pause: filtering the whole catalogue costs less than a frame, and what Tab reaches next
    /// has to be the results of what was typed.
    fn apply_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.commit(cx);
        self.visible = self.sheet.visible(&self.catalogue, &query);
        self.query = query;
        cx.notify();
    }

    fn is_searching(&self) -> bool {
        !self.query.trim().is_empty()
    }

    pub fn empty_message(&self) -> String {
        DvarSheet::empty_message(&self.query)
    }

    fn open_only_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let [index] = self.visible[..] else { return };
        if self.catalogue.dvars.get(index).is_some_and(|d| d.ty != DvarType::Bool) {
            self.start_edit(index, window, cx);
        }
    }

    fn start_edit(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.commit(cx);
        let text = self.sheet.value(index).map(DvarValue::text).unwrap_or_default();
        let hint = self.catalogue.dvars.get(index).map(|d| d.value_hint()).unwrap_or_default();
        self.editing = Some(index);
        self.editor.update(cx, |e, cx| {
            e.set_placeholder(hint, window, cx);
            e.set_value(text, window, cx);
            e.focus(window, cx);
        });
        cx.notify();
    }

    /// Values commit when the editor loses focus or on Enter.
    fn commit(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.editing.take() else { return };
        let text = self.editor.read(cx).value().to_string();
        self.sheet.set_text(&self.catalogue, index, &text);
        cx.notify();
    }

    fn set_bool(&mut self, index: usize, value: bool, cx: &mut Context<Self>) {
        self.sheet.set_text(&self.catalogue, index, if value { "true" } else { "false" });
        cx.notify();
    }

    /// Unsets a dvar. In the set list its row goes; in search results it stays, cleared.
    fn remove(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.editing == Some(index) {
            self.editing = None;
        }
        self.sheet.remove(&self.catalogue, index);
        if !self.is_searching() {
            self.visible = self.sheet.visible(&self.catalogue, "");
        }
        cx.notify();
    }

    /// Back to the config's preset; Cancel undoes it, so it doesn't ask.
    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = None;
        self.sheet.reset(&self.catalogue);
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.query.clear();
        self.visible = self.sheet.visible(&self.catalogue, "");
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        self.commit(cx);
        let values = self.sheet.values(&self.catalogue);
        let run_options = self.run_options.read(cx).value().to_string();
        let config = self.config.name().to_string();
        self.settings.update(cx, |s, cx| {
            s.update_project(&self.key, cx, |ps| {
                ps.environment_dvars.insert(config, values.into_iter().collect());
                ps.run_options = run_options;
            })
        });
        cx.emit(Close);
    }
}

pub fn open(
    settings: Entity<SettingsModel>,
    key: String,
    display: String,
    catalogue: Arc<Catalogue>,
    window: &mut Window,
    cx: &mut App,
) {
    let model = cx.new(|cx| DvarsDialog::new(settings, key, catalogue, window, cx));
    let handle = window.window_handle();
    // detach: lives as long as the model, which the dialog owns; it only closes the dialog.
    cx.subscribe(&model, move |_, _: &Close, cx| {
        handle.update(cx, |_, window, cx| titanium::overlay::close_dialog(window, cx)).ok();
    })
    .detach();
    let focus = model.read(cx).run_options.clone();
    window.defer(cx, move |window, cx| focus.update(cx, |i, cx| i.focus(window, cx)));
    let subtitle: SharedString = format!("{display} · {}", model.read(cx).config.name()).into();
    titanium::overlay::open_dialog(window, cx, move |_, cx| {
        let m = model.read(cx);
        let save = model.clone();
        let reset = {
            let model = model.clone();
            Button::new("reset-dvars", m.sheet.reset_label.clone())
                .kind(ButtonKind::Ghost)
                .size(ControlSize::Compact)
                .on_click(move |_, window, cx| model.update(cx, |m, cx| m.reset(window, cx)))
        };
        DialogSpec::new("Launch config", body(&model, m), Verb::new("Save"), move |_, cx| {
            save.update(cx, |m, cx| m.save(cx))
        })
        .subtitle(subtitle.clone())
        .width(Width::Dialog560)
        .status(hstack().child(reset))
    });
}

fn body(model: &Entity<DvarsDialog>, m: &DvarsDialog) -> impl IntoElement {
    let rows = {
        let model = model.clone();
        move |range: Range<usize>, _: &mut Window, cx: &mut App| rows(&model, range, cx)
    };
    let search = {
        let model = model.clone();
        key_scope("DvarSearch", &m.search_scope).capture_action(move |_: &InputEnter, window, cx| {
            // Enter saves the dialog from anywhere else. Here it is about what was typed.
            if model.read(cx).is_searching() {
                cx.stop_propagation();
                model.update(cx, |m, cx| m.open_only_match(window, cx));
            }
        })
    };
    let search = search.child(SearchField::new(&m.search));
    vstack()
        .gap(Space::S4)
        .child(Field::input("Run options · Dev and Ship", TextField::new(&m.run_options).mono()))
        .child(
            vstack()
                .gap(Space::S2)
                .child(text(Text::BodyStrong, format!("{} dvars", m.config.name())))
                .child(search)
                .child(
                    panel(Surface::Sunken).border(Border::Default).radius(Radius::Md).child(
                        VirtualList::new("dvars", m.visible.len(), &m.scroll, rows)
                            .height(ListHeight::Medium)
                            .empty(m.empty_message()),
                    ),
                ),
        )
}

fn rows(model: &Entity<DvarsDialog>, range: Range<usize>, cx: &App) -> Vec<AnyElement> {
    let m = model.read(cx);
    range
        .filter_map(|row| m.visible.get(row).copied())
        .filter_map(|index| Some((index, m.catalogue.dvars.get(index)?, m.sheet.value(index)?)))
        .map(|(index, def, value)| {
            let name = SharedString::from(def.name.clone());
            let cell = if def.ty == DvarType::Bool {
                let model = model.clone();
                Checkbox::new(("dvar-value", index), name.clone(), matches!(value, DvarValue::Bool(true)))
                    .label_hidden()
                    .on_toggle(move |v, _, cx| model.update(cx, |m, cx| m.set_bool(index, v, cx)))
                    .into_any_element()
            } else if m.editing == Some(index) {
                TextField::new(&m.editor).accessible_name(name.clone()).mono().into_any_element()
            } else {
                let model = model.clone();
                let shown = value.text();
                let label = if shown.is_empty() { def.value_hint() } else { shown };
                Button::new(("dvar-value", index), label)
                    .size(ControlSize::Compact)
                    .full_width()
                    .on_click(move |_, window, cx| model.update(cx, |m, cx| m.start_edit(index, window, cx)))
                    .into_any_element()
            };
            let remove = def.is_set(value).then(|| {
                let model = model.clone();
                IconButton::new(("dvar-remove", index), Icon::Minus, format!("Unset {name}"))
                    .kind(ButtonKind::Ghost)
                    .size(ControlSize::Compact)
                    .on_click(move |_, _, cx| model.update(cx, |m, cx| m.remove(index, cx)))
            });
            let mut words = vstack().grow().child(text(Text::Mono, name).truncate());
            if !def.description.is_empty() {
                words = words.child(text(Text::Caption, def.description.clone()).fg(Fg::Subtle).truncate());
            }
            hstack()
                .gap(Space::S3)
                .pad_x(Space::S3)
                .pad_y(Space::S1_5)
                .align(Align::Center)
                .child(words)
                .child(match def.ty {
                    // A box sits at the right of the value column, where a typed value ends.
                    DvarType::Bool => hstack().width(Width::FieldShort).justify(Justify::End).child(cell),
                    _ => vstack().width(Width::FieldShort).child(cell),
                })
                .child(vstack().width(Width::IconSlot).children(remove))
                .into_any_element()
        })
        .collect()
}
