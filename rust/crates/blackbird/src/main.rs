//! Blackbird (modlauncher.exe). Phase 0: an empty shell on Titanium, proving the app tier builds and
//! lints clean. The real screens arrive in Phase 2 (docs/rust/plan.md).

use titanium::prelude::*;

struct Shell;

impl Render for Shell {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        panel(Surface::Base)
            .fill()
            .pad(Space::S6)
            .gap(Space::S4)
            .child(text(Text::Title, "Blackbird"))
            .child(text(Text::Body, "The Rust port is in Phase 0.").fg(Fg::Muted))
            .child(hstack().gap(Space::S2).child(Button::new("build", "Build").kind(ButtonKind::Primary)))
    }
}

fn main() {
    titanium::app::application().run(|cx: &mut App| {
        titanium::init(ThemeId::default(), cx);
        titanium::app::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Shell)).ok();
    });
}
