//! The app mark: the logo in the title bar, tool windows and empty states. Each app sets its own PNGs once at start
//! (`set_app_mark`); until then, and in stories, the bird glyph stands in.

use std::sync::Arc;

use gpui_kit::{AnyElement, App, Global, Image, ImageFormat, IntoElement, ParentElement, Styled, div, img, px};

use crate::icon::Icon;

/// Where a mark is drawn, which picks the PNG drawn there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MarkSize {
    /// 16 px: title bars.
    Small,
    /// 52 px: empty states.
    Large,
}

struct AppMark {
    small: Arc<Image>,
    large: Arc<Image>,
}

impl Global for AppMark {}

/// The app's logo: `small` is drawn at 16 px (a 32 px PNG keeps it sharp at 200% scale), `large` at 52 px.
pub fn set_app_mark(small: &'static [u8], large: &'static [u8], cx: &mut App) {
    let png = |bytes: &'static [u8]| Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()));
    cx.set_global(AppMark { small: png(small), large: png(large) });
}

pub(crate) fn mark(size: MarkSize, cx: &App) -> AnyElement {
    let side = match size {
        MarkSize::Small => px(16.),
        MarkSize::Large => px(52.),
    };
    match cx.try_global::<AppMark>() {
        Some(m) => {
            let image = if size == MarkSize::Small { m.small.clone() } else { m.large.clone() };
            img(image).flex_none().size(side).into_any_element()
        }
        None => {
            let glyph = if size == MarkSize::Small { Icon::Logo.small() } else { Icon::Logo.large() };
            div().flex_none().child(glyph).into_any_element()
        }
    }
}
