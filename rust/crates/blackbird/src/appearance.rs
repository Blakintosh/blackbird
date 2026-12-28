//! File > Theme (BB-THEME-01). Match Windows follows the OS. An explicit choice also updates Apex.

use bb_settings::Theme as Choice;
use titanium::prelude::*;

use crate::workbench::Workbench;

/// The menu's order, with each choice's label and its palette entry (title, detail, extra keywords).
pub const CHOICES: [(Choice, &str, &str, &str, &str); 7] = [
    (
        Choice::System,
        "Match Windows",
        "Match Windows theme",
        "Graphite when Windows is dark, Light when it's light",
        "system windows auto",
    ),
    (Choice::Graphite, "Graphite", "Graphite theme", "Neutral dark greys", "grey gray neutral"),
    (Choice::Slate, "Slate", "Slate theme", "Blue-black dark", "blue navy"),
    (Choice::Midnight, "Midnight", "Midnight theme", "High-contrast dark", "black contrast oled"),
    (Choice::Treyarch, "Treyarch", "Treyarch theme", "Neutral dark with orange accent", "orange classic bo3"),
    (
        Choice::TreyarchLight,
        "Treyarch Light",
        "Treyarch Light theme",
        "Light neutrals with an orange accent",
        "orange classic bo3 day",
    ),
    (Choice::Light, "Light", "Light theme", "White cards on a pale window", "white day"),
];

/// The theme to draw for a saved choice. Unknown values follow Windows, as C#'s `AppTheme.Parse` does.
pub fn theme_id(choice: &Choice, windows_dark: bool) -> ThemeId {
    match choice.effective() {
        Choice::Graphite => ThemeId::Graphite,
        Choice::Slate => ThemeId::Slate,
        Choice::Midnight => ThemeId::Midnight,
        Choice::Treyarch => ThemeId::Treyarch,
        Choice::TreyarchLight => ThemeId::TreyarchLight,
        Choice::Light => ThemeId::Light,
        Choice::System | Choice::Other(_) if windows_dark => ThemeId::Graphite,
        Choice::System | Choice::Other(_) => ThemeId::Light,
    }
}

/// Subscribe before the first paint. External changes update the local preference without writing back.
pub fn share(settings: Entity<crate::settings_model::SettingsModel>, cx: &mut App) {
    let isolated = std::env::var_os("BLACKBIRD_DATA_DIR").is_some_and(|dir| !dir.is_empty());
    titanium::theme::share_choice(isolated, cx, move |name, cx| {
        let choice = Choice::from_text(name);
        if matches!(choice, Choice::Other(_)) || settings.read(cx).snapshot.theme == choice {
            return;
        }
        let id = theme_id(&choice, titanium::theme::system_is_dark(cx));
        settings.update(cx, |s, cx| s.update(cx, |s| s.theme = choice));
        Theme::set(id, cx);
    });
}

/// Follows the Windows light/dark setting while the choice is Match Windows. Keep the subscription.
pub fn follow_windows(window: &mut Window, cx: &mut Context<Workbench>) -> Subscription {
    cx.observe_window_appearance(window, |this, window, cx| {
        let choice = this.settings.read(cx).snapshot.theme.clone();
        let id = theme_id(&choice, titanium::theme::window_is_dark(window));
        if Theme::get(cx).id != id {
            Theme::set(id, cx);
        }
    })
}

impl Workbench {
    pub(crate) fn set_theme(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        let id = theme_id(&choice, titanium::theme::window_is_dark(window));
        if let Err(error) = titanium::theme::publish_choice(choice.as_str(), cx) {
            self.set_status(&format!("Theme changed locally. Couldn’t sync with Apex. {error}"), cx);
        }
        self.settings.update(cx, |s, cx| s.update(cx, |s| s.theme = choice));
        Theme::set(id, cx);
        cx.notify();
    }
}

/// The Theme submenu: Match Windows, a separator, then the named themes. The saved choice is checked.
/// `bench` is the window's workbench; it's only used by the handlers, so this can be built while it renders.
pub fn theme_menu(bench: &Entity<Workbench>, saved: &Choice) -> MenuEntry {
    let current = saved.effective();
    {
        let mut entries = Vec::with_capacity(CHOICES.len() + 1);
        for (i, (choice, label, ..)) in CHOICES.iter().enumerate() {
            if i == 1 {
                entries.push(MenuEntry::Separator);
            }
            let bench = bench.clone();
            let picked = choice.clone();
            entries.push(
                MenuEntry::item(*label, move |window, cx| {
                    let picked = picked.clone();
                    bench.update(cx, |b, cx| b.set_theme(picked, window, cx));
                })
                .checked(*choice == current),
            );
        }
        MenuEntry::submenu("Theme", entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_theme_01_match_windows_is_graphite_dark_and_light_light() {
        assert_eq!(theme_id(&Choice::System, true), ThemeId::Graphite);
        assert_eq!(theme_id(&Choice::System, false), ThemeId::Light);
        assert_eq!(theme_id(&Choice::Graphite, false), ThemeId::Graphite);
        assert_eq!(theme_id(&Choice::Slate, false), ThemeId::Slate);
        assert_eq!(theme_id(&Choice::Midnight, false), ThemeId::Midnight);
        assert_eq!(theme_id(&Choice::Treyarch, false), ThemeId::Treyarch);
        assert_eq!(theme_id(&Choice::TreyarchLight, true), ThemeId::TreyarchLight);
        assert_eq!(theme_id(&Choice::Light, true), ThemeId::Light);
        // The C# value "Graphite" stays the softer Graphite; an unknown value follows Windows.
        assert_eq!(theme_id(&Choice::from_text("graphite"), false), ThemeId::Graphite);
        assert_eq!(theme_id(&Choice::from_text("Neon"), true), ThemeId::Graphite);
    }
}
