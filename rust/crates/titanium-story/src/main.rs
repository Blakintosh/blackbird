//! The Titanium gallery: renders one story at a time, in any theme, with the Chase probe attached.
//!
//! `titanium-story [--story button/kinds] [--theme slate]`, or drive it with `chase launch story:<name>`.

use gpui_kit::{
    App, AppContext as _, Bounds, Context, IntoElement, Render, Window, WindowBounds, WindowOptions, px, size,
};
use titanium::prelude::*;
use titanium::story::{self, Story};

struct Gallery {
    stories: Vec<Story>,
    current: usize,
}

impl Gallery {
    fn select(&mut self, name: &str) -> Result<String, String> {
        let index = self.stories.iter().position(|s| s.name == name).ok_or_else(|| {
            let names: Vec<_> = self.stories.iter().map(|s| s.name).collect();
            format!("no story {name}; stories: {}", names.join(", "))
        })?;
        self.current = index;
        Ok(format!("story {name}"))
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let story = &self.stories[self.current.min(self.stories.len().saturating_sub(1))];
        panel(Surface::Base)
            .fill()
            .pad(Space::S6)
            .gap(Space::S4)
            .child(text(Text::Caption, format!("{} · {}", story.name, Theme::get(cx).id.name())).fg(Fg::Subtle))
            .child(
                panel(Surface::Card)
                    .id("story")
                    .grow()
                    .border(Border::Default)
                    .radius(Radius::Xl)
                    .pad(Space::S6)
                    .child((story.render)(window, cx)),
            )
    }
}

fn arg(name: &str) -> Option<String> {
    let mut args = std::env::args().skip_while(|a| a != name);
    args.next();
    args.next()
}

fn main() {
    let story_name = arg("--story");
    let theme = arg("--theme").and_then(|t| ThemeId::from_name(&t)).unwrap_or_default();

    titanium::app::application().run(move |cx: &mut App| {
        titanium::init(theme, cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(900.), px(560.)), cx))),
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, |_, cx| {
            cx.new(|_| {
                let mut gallery = Gallery { stories: story::all(), current: 0 };
                if let Some(name) = &story_name {
                    gallery.select(name).ok();
                }
                gallery
            })
        });
        let Ok((window, gallery)) = opened else {
            tracing_fallback("could not open the gallery window");
            return;
        };

        let host = chase::probe::Host {
            set: Box::new(move |key, value, _window, cx| match key {
                "theme" => {
                    let id = ThemeId::from_name(value).ok_or_else(|| format!("no theme {value}"))?;
                    Theme::set(id, cx);
                    Ok(format!("theme {value}"))
                }
                "story" => gallery.update(cx, |g, cx| {
                    let result = g.select(value);
                    cx.notify();
                    result
                }),
                _ => Err(format!("unknown setting {key}; try theme or story")),
            }),
        };
        if let Err(error) = chase::probe::start(window, "story", host, cx) {
            tracing_fallback(&format!("chase probe failed to start: {error}"));
        }
    });
}

/// The gallery has no log sink yet; failures go to the debugger output.
fn tracing_fallback(message: &str) {
    #[allow(clippy::print_stderr)]
    {
        eprintln!("titanium-story: {message}");
    }
}
