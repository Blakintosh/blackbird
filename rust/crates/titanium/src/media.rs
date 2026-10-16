//! Multi-line text, images and file drops: `TextArea`, `Thumbnail` and `DropZone`.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::input::Textarea;
pub use gpui_kit::component::input::TextareaState as TextAreaState;
use gpui_kit::{
    App, ElementId, Entity, ExternalPaths, InteractiveElement, IntoElement, ObjectFit, ParentElement, RenderOnce, Role,
    SharedString, StatefulInteractiveElement, Styled, StyledImage, TestSupportExt, Window, div, img, px,
};

use crate::button::Button;
use crate::icon::Icon;
use crate::theme::{Fg, Theme};
use crate::tokens::{Radius, Space, Text};

/// Creates multi-line text state with a placeholder.
pub fn text_area(placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut gpui_kit::Context<TextAreaState>) -> TextAreaState {
    TextAreaState::new(window, cx).placeholder(placeholder)
}

/// How tall a `TextArea` is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AreaHeight {
    /// 76 px: a few lines (a changelog).
    Short,
    /// 220 px: a page (a description).
    Tall,
}

/// Multi-line text: wraps, scrolls, Enter adds a line.
///
/// # Use when
/// Free text longer than a line (Workshop description, changelog, notes).
/// # Don't use when
/// One line: use `TextField`.
/// # Example
/// ```ignore
/// TextArea::new(&self.description, AreaHeight::Tall).mono()
/// ```
#[derive(IntoElement)]
pub struct TextArea {
    state: Entity<TextAreaState>,
    height: AreaHeight,
    mono: bool,
    disabled: bool,
}

impl TextArea {
    pub fn new(state: &Entity<TextAreaState>, height: AreaHeight) -> Self {
        TextArea { state: state.clone(), height, mono: false, disabled: false }
    }
    /// The data face (BBCode source).
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }
    /// Locked while work runs.
    pub fn locked(mut self, locked: bool) -> Self {
        self.disabled = locked;
        self
    }
}

impl RenderOnce for TextArea {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let height = match self.height {
            AreaHeight::Short => px(76.),
            AreaHeight::Tall => px(220.),
        };
        let mut area = div().flex_none().h(height).child(Textarea::new(&self.state).h(height).disabled(self.disabled));
        if self.mono {
            area = area.font_family(Text::Mono.family()).text_size(Text::MonoSmall.metrics().0);
        }
        area
    }
}

/// How big a `Thumbnail` is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbSize {
    /// Fills its column, 180 px tall (the Workshop thumbnail).
    Large,
    /// 48 × 36 (a gallery row).
    Small,
}

/// An image file at a fixed size, decoded off the UI thread by GPUI's image cache, with a placeholder sentence when
/// there's no image or it won't decode.
///
/// # Use when
/// Previewing an image the user picked (Workshop thumbnail and gallery).
/// # Don't use when
/// Icons: use `Icon`.
/// # Example
/// ```ignore
/// Thumbnail::new("thumb", Some(path), ThumbSize::Large, "No thumbnail")
/// ```
#[derive(IntoElement)]
pub struct Thumbnail {
    id: ElementId,
    path: Option<PathBuf>,
    size: ThumbSize,
    placeholder: SharedString,
}

impl Thumbnail {
    pub fn new(id: impl Into<ElementId>, path: Option<PathBuf>, size: ThumbSize, placeholder: impl Into<SharedString>) -> Self {
        Thumbnail { id: id.into(), path, size, placeholder: placeholder.into() }
    }
}

impl RenderOnce for Thumbnail {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = &Theme::get(cx).palette;
        let mut frame = div()
            .id(self.id)
            .role(Role::Image)
            .aria_label(self.placeholder.clone())
            .test_support()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .bg(p.sunken.hsla())
            .border_1()
            .border_color(p.border.hsla());
        frame = match self.size {
            ThumbSize::Large => frame.w_full().h(px(180.)).p(Space::S2.px()).rounded(Radius::Md.px()),
            ThumbSize::Small => frame.flex_none().w(px(48.)).h(px(36.)).rounded(Radius::Sm.px()),
        };
        let placeholder = self.placeholder.clone();
        let large = self.size == ThumbSize::Large;
        let note = move || {
            if large {
                div().px(Space::S4.px()).child(crate::primitives::text(Text::Caption, placeholder.clone()).fg(Fg::Muted)).into_any_element()
            } else {
                div().into_any_element()
            }
        };
        match self.path {
            Some(path) => {
                let fit = if large { ObjectFit::Contain } else { ObjectFit::Cover };
                frame.child(img(path).size_full().object_fit(fit).with_fallback(note))
            }
            None => frame.child(note()),
        }
    }
}

/// The system's open-file picker. Resolves to `None` when cancelled.
pub fn pick_files(multiple: bool, prompt: SharedString, cx: &App) -> impl std::future::Future<Output = Option<Vec<PathBuf>>> + use<> {
    let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions { files: true, directories: false, multiple, prompt: Some(prompt) });
    async move { rx.await.ok()?.ok()?.filter(|paths| !paths.is_empty()) }
}

/// The system's save picker, opening in `directory` with `suggested` as the name. Resolves to `None` when cancelled.
pub fn pick_save_path(directory: &std::path::Path, suggested: &str, cx: &App) -> impl std::future::Future<Output = Option<PathBuf>> + use<> {
    let rx = cx.prompt_for_new_path(directory, Some(suggested));
    async move { rx.await.ok()?.ok()? }
}

type DropHandler = Rc<dyn Fn(Vec<PathBuf>, &mut Window, &mut App)>;

/// A card that takes files dropped from Explorer, with a button for the same thing through a picker.
///
/// # Use when
/// A queue that files are added to (Export2Rust).
/// # Don't use when
/// One file is picked: use a `TextField` with Browse….
/// # Example
/// ```ignore
/// DropZone::new("drop", "Drop files here to queue them").action(Button::new("add", "Add files…")).on_drop(…)
/// ```
#[derive(IntoElement)]
pub struct DropZone {
    id: ElementId,
    title: SharedString,
    action: Option<Button>,
    disabled: bool,
    on_drop: Option<DropHandler>,
}

impl DropZone {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        DropZone { id: id.into(), title: title.into(), action: None, disabled: false, on_drop: None }
    }
    pub fn action(mut self, button: Button) -> Self {
        self.action = Some(button);
        self
    }
    /// Drops are refused (a run is in progress).
    pub fn refuse(mut self, refuse: bool) -> Self {
        self.disabled = refuse;
        self
    }
    pub fn on_drop(mut self, handler: impl Fn(Vec<PathBuf>, &mut Window, &mut App) + 'static) -> Self {
        self.on_drop = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for DropZone {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = &Theme::get(cx).palette;
        let over = p.accent.with_alpha(0.12).hsla();
        let over_border = p.accent.hsla();
        let mut zone = div()
            .id(self.id)
            .role(Role::Group)
            .aria_label(self.title.clone())
            .test_support()
            .flex()
            .items_center()
            .gap(Space::S4.px())
            .p(Space::S4.px())
            .rounded(Radius::Xl.px())
            .border_1()
            .border_color(p.border.hsla())
            .bg(p.card.hsla())
            .child(div().text_color(p.accent.hsla()).child(Icon::Upload.large()))
            .child(div().flex_1().child(crate::primitives::text(Text::Subhead, self.title)))
            .children(self.action);
        if !self.disabled
            && let Some(handler) = self.on_drop
        {
            zone = zone
                .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(over).border_color(over_border))
                .on_drop(move |paths: &ExternalPaths, window, cx| handler(paths.paths().to_vec(), window, cx));
        }
        zone
    }
}
