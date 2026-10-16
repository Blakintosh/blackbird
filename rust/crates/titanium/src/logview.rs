//! L3 `LogView`: a virtualised, colour-run log over any `LogSource`. Only the visible rows are built, so
//! scrolling and appending cost the same at 10 lines or a million.

use std::ops::Range;

use gpui_kit::{
    AnyElement, App, Entity, HighlightStyle, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role,
    SharedString, StatefulInteractiveElement, Styled, StyledText, TestSupportExt, UniformListScrollHandle, Window,
    div, px, uniform_list,
};

use crate::theme::{Palette, Theme};
use crate::tokens::Text;

/// The log colours BO3 output uses (`^1`–`^7`), mapped onto the theme's roles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogTone {
    /// `^1` red.
    Danger,
    /// `^2` green.
    Positive,
    /// `^3` yellow.
    Caution,
    /// `^4` blue.
    Blue,
    /// `^5` cyan: commands echoed.
    Accent,
    /// `^6` magenta.
    Magenta,
    /// `^7` white.
    Bright,
}

impl LogTone {
    fn hsla(self, p: &Palette) -> gpui_kit::Hsla {
        match self {
            LogTone::Danger => p.danger.hsla(),
            LogTone::Positive => p.positive.hsla(),
            LogTone::Caution => p.caution.hsla(),
            LogTone::Blue => crate::color::Oklch { l: p.accent.l, c: 0.10, h: 250.0, alpha: 1.0 }.hsla(),
            LogTone::Accent => p.accent.hsla(),
            LogTone::Magenta => crate::color::Oklch { l: p.accent.l, c: 0.11, h: 340.0, alpha: 1.0 }.hsla(),
            LogTone::Bright => p.fg.hsla(),
        }
    }
}

/// What the log view reads. Implemented by the app over its log store.
pub trait LogSource: 'static {
    /// Rows to show (after filtering), including a provisional partial line.
    fn row_count(&self) -> usize;
    /// The text of a shown row, its 1-based line number, and its coloured runs (byte ranges).
    fn row(&self, row: usize) -> Option<(usize, SharedString, Vec<(Range<usize>, LogTone)>)>;
    /// One line shown when there are no rows ("No build output yet…").
    fn placeholder(&self) -> Option<SharedString>;
}

/// A virtualised log.
///
/// # Use when
/// Streaming tool output with BO3 colour codes.
/// # Don't use when
/// Short, static text: use `text`.
#[derive(IntoElement)]
pub struct LogView<S: LogSource> {
    id: SharedString,
    source: Entity<S>,
    scroll: UniformListScrollHandle,
}

impl<S: LogSource> LogView<S> {
    pub fn new(id: impl Into<SharedString>, source: &Entity<S>, scroll: &UniformListScrollHandle) -> Self {
        LogView { id: id.into(), source: source.clone(), scroll: scroll.clone() }
    }
}

impl<S: LogSource> RenderOnce for LogView<S> {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = Theme::get(cx).palette;
        let (size, line, _, face) = Text::Mono.metrics();
        let source = self.source.read(cx);
        let count = source.row_count();
        let container = div()
            .id(self.id.clone())
            .role(Role::Log)
            .aria_label("Build output")
            .test_support()
            .size_full()
            .bg(palette.sunken.hsla())
            .text_size(size)
            .line_height(line)
            .font_family(face.family())
            .text_color(palette.fg.hsla());
        if count == 0 {
            let placeholder = source.placeholder().unwrap_or_default();
            return container
                .px(px(14.))
                .py(px(8.))
                .text_color(palette.subtle.hsla())
                .font_family(Text::Body.family())
                .child(placeholder)
                .into_any_element();
        }
        let entity = self.source.clone();
        let gutter = digits(count).max(3) as f32 * 8.0 + 22.0;
        container
            .py(px(6.))
            .child(crate::list::with_scrollbar(
                uniform_list(SharedString::from(format!("{}-rows", self.id)), count, move |range, _, cx| {
                    let palette = Theme::get(cx).palette;
                    let source = entity.read(cx);
                    range
                        .filter_map(|row| source.row(row))
                        .map(|(number, text, runs)| render_row(number, text, runs, gutter, &palette))
                        .collect::<Vec<AnyElement>>()
                })
                .size_full()
                .track_scroll(&self.scroll),
                &self.scroll,
            ))
            .into_any_element()
    }
}

fn render_row(number: usize, text: SharedString, runs: Vec<(Range<usize>, LogTone)>, gutter: f32, p: &Palette) -> AnyElement {
    let highlights: Vec<(Range<usize>, HighlightStyle)> = runs
        .into_iter()
        .map(|(range, tone)| (range, HighlightStyle { color: Some(tone.hsla(p)), ..Default::default() }))
        .collect();
    let line_color = highlights.first().filter(|(r, _)| r.start == 0 && r.end == text.len()).and_then(|(_, h)| h.color);
    div()
        .flex()
        .w_full()
        .whitespace_nowrap()
        .child(
            div()
                .flex_none()
                .w(px(gutter))
                .pr(px(14.))
                .flex()
                .justify_end()
                .text_color(line_color.map(|c| c.opacity(0.7)).unwrap_or_else(|| p.subtle.hsla()))
                .child(number.to_string()),
        )
        .child(StyledText::new(text).with_highlights(highlights))
        .into_any_element()
}

fn digits(n: usize) -> usize {
    n.to_string().len()
}
