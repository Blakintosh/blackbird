//! The launch config menu in the steps column (BB-GAME-05/06, BB-BUILD-04): Dev or Ship, offline or online through
//! Steam, the build language, and "Edit launch config…". Everything is saved per project in `ProjectSettings`.

use crate::guard::GuardedSpawn as _;
use std::sync::Arc;

use bb_core::build::lang::{self, BuildLanguage};
use bb_core::dvars::{Catalogue, LaunchConfig};
use bb_settings::ProjectSettings;
use titanium::prelude::*;

use crate::workbench::Workbench;

/// What the launch config needs beyond settings: the game's language (read from Steam's appmanifest, English until
/// then) and the dvar catalogue, loaded on first use and shared.
pub struct LaunchState {
    pub game_language: String,
    language_for: String,
    pub catalogue: Option<Arc<Catalogue>>,
    language_task: Option<Task<()>>,
    catalogue_task: Option<Task<()>>,
}

impl Default for LaunchState {
    fn default() -> Self {
        LaunchState {
            game_language: "english".to_string(),
            language_for: String::new(),
            catalogue: None,
            language_task: None,
            catalogue_task: None,
        }
    }
}

/// The project's launch config, as the C# `LaunchConfigIndex` reads (anything but 1 is Dev).
pub fn config_of(ps: &ProjectSettings) -> LaunchConfig {
    LaunchConfig::from_index(ps.launch_config.index())
}

/// The saved build language for a config ("Default" when none is saved or it's unknown).
pub fn language_of(ps: &ProjectSettings, config: LaunchConfig) -> BuildLanguage {
    BuildLanguage::from_setting(ps.environment_build_languages.get(config.name()).map(String::as_str))
}

/// `ApplyEnvironmentDvars`: a config's dvars and build language are seeded from its preset on first use.
pub fn seed(ps: &mut ProjectSettings, config: LaunchConfig) {
    let name = config.name().to_string();
    if !ps.environment_dvars.contains_key(&name) {
        ps.environment_dvars.insert(name.clone(), config.preset().into_iter().collect());
    }
    if !ps.environment_build_languages.contains_key(&name) {
        ps.environment_build_languages.insert(name, lang::DEFAULT.to_string());
    }
}

/// The menu's language entries: Default (with what it means here), All languages, then each language.
pub fn language_entries(game_language: &str) -> Vec<(BuildLanguage, String)> {
    let mut entries = vec![(BuildLanguage::Default, lang::default_option_label(game_language))];
    entries.push((BuildLanguage::All, lang::LABELS[0].to_string()));
    entries.extend((0..lang::LANGUAGES.len()).map(|i| (BuildLanguage::One(i), lang::LABELS[i + 1].to_string())));
    entries
}

impl Workbench {
    fn active_key(&self, cx: &App) -> Option<String> {
        self.projects.read(cx).active().map(|p| p.key().to_string())
    }

    fn edit_launch(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut ProjectSettings)) {
        let Some(key) = self.active_key(cx) else { return };
        self.settings.update(cx, |s, cx| s.update_project(&key, cx, edit));
        cx.notify();
    }

    pub(crate) fn set_launch_config(&mut self, config: LaunchConfig, cx: &mut Context<Self>) {
        self.edit_launch(cx, |ps| {
            ps.launch_config = bb_settings::LaunchConfig::from_index(if config == LaunchConfig::Ship { 1 } else { 0 });
            seed(ps, config);
        });
    }

    pub(crate) fn set_launch_online(&mut self, online: bool, cx: &mut Context<Self>) {
        self.edit_launch(cx, |ps| ps.launch_online = online);
    }

    pub(crate) fn set_build_language(&mut self, language: BuildLanguage, cx: &mut Context<Self>) {
        self.edit_launch(cx, |ps| {
            let config = config_of(ps);
            ps.environment_build_languages.insert(config.name().to_string(), language.setting().to_string());
        });
    }

    /// Reads the game's language from Steam's appmanifest once per game folder, off the UI thread.
    pub(crate) fn detect_game_language(&mut self, game: &str, cx: &mut Context<Self>) {
        if game.is_empty() || self.launch.language_for == game {
            return;
        }
        self.launch.language_for = game.to_string();
        let game = game.to_string();
        let work = cx.guarded_spawn(async move { bo3::detect_game_language(&game, &bo3::FsProbe::new()).as_str() });
        self.launch.language_task = Some(cx.spawn(async move |this, cx| {
            let language = work.await;
            this.update(cx, |this, cx| {
                this.launch.game_language = language.to_string();
                cx.notify();
            })
            .ok();
        }));
    }

    /// The dvar catalogue, unzipped off the UI thread on first use; `then` runs once it's in hand.
    pub(crate) fn with_catalogue(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Arc<Catalogue>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if let Some(catalogue) = self.launch.catalogue.clone() {
            then(self, catalogue, window, cx);
            return;
        }
        // The full catalogue is tens of milliseconds of unzipping; the manual defaults stand in if it's damaged.
        let work = cx.guarded_spawn(async move { Catalogue::embedded().unwrap_or_else(|_| Catalogue::manual()) });
        self.launch.catalogue_task = Some(cx.spawn_in(window, async move |this, cx| {
            let catalogue = Arc::new(work.await);
            this.update_in(cx, |this, window, cx| {
                this.launch.catalogue = Some(catalogue.clone());
                then(this, catalogue, window, cx);
            })
            .ok();
        }));
    }

    /// "Edit launch config…": the run options and dvars for the active project's launch config.
    pub(crate) fn edit_launch_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.projects.read(cx).active().cloned() else { return };
        self.with_catalogue(window, cx, move |this, catalogue, window, cx| {
            let key = project.key().to_string();
            let ps = this.settings.read(cx).snapshot.project_or_default(&key);
            let display =
                if ps.display_name.trim().is_empty() { project.name.clone() } else { ps.display_name.clone() };
            let settings = this.settings.clone();
            // The dialog reads this entity's settings; open it after this update ends.
            window.defer(cx, move |window, cx| {
                crate::dvars_dialog::open(settings, key, display, catalogue, window, cx);
            });
        });
    }
}

impl Workbench {
    /// The steps column's preset and launch config menus for the active project.
    pub(crate) fn column_menus(&self, cx: &mut Context<Self>) -> crate::steps::ColumnMenus {
        let bench = cx.entity();
        let project = self.projects.read(cx).active().cloned();
        let ps = project
            .as_ref()
            .map(|p| self.settings.read(cx).snapshot.project_or_default(&p.key().to_string()))
            .unwrap_or_default();
        let preset = match &project {
            Some(p) => (crate::presets::label(p, &ps), crate::presets::menu(&bench, p, &ps)),
            None => (bb_core::build::preset::CUSTOM_NAME.to_string(), Vec::new()),
        };
        crate::steps::ColumnMenus { preset, launch: (summary(&ps), menu(&bench, &ps, &self.launch.game_language)) }
    }
}

type MenuAction = Box<dyn Fn(&mut Workbench, &mut Window, &mut Context<Workbench>)>;

/// The launch config button's menu.
pub fn menu(bench: &Entity<Workbench>, ps: &ProjectSettings, game_language: &str) -> Vec<MenuEntry> {
    let config = config_of(ps);
    let run = |label: String, f: MenuAction| {
        let bench = bench.clone();
        MenuEntry::item(label, move |window, cx| bench.update(cx, |b, cx| f(b, window, cx)))
    };
    let item = |label: String, chosen: bool, f: MenuAction| run(label, f).radio(chosen);
    let current = language_of(ps, config);
    let languages = language_entries(game_language)
        .into_iter()
        .map(|(language, label)| {
            item(label, language == current, Box::new(move |b, _, cx| b.set_build_language(language, cx)))
        })
        .collect();
    vec![
        item(
            "Dev".into(),
            config == LaunchConfig::Dev,
            Box::new(|b, _, cx| b.set_launch_config(LaunchConfig::Dev, cx)),
        ),
        item(
            "Ship".into(),
            config == LaunchConfig::Ship,
            Box::new(|b, _, cx| b.set_launch_config(LaunchConfig::Ship, cx)),
        ),
        MenuEntry::Separator,
        item("Offline".into(), !ps.launch_online, Box::new(|b, _, cx| b.set_launch_online(false, cx))),
        item("Online through Steam".into(), ps.launch_online, Box::new(|b, _, cx| b.set_launch_online(true, cx))),
        MenuEntry::Separator,
        MenuEntry::submenu("Build language", languages),
        MenuEntry::Separator,
        run("Edit launch config…".into(), Box::new(|b, window, cx| b.edit_launch_config(window, cx))),
    ]
}

/// The button's face: "Dev · Offline".
pub fn summary(ps: &ProjectSettings) -> String {
    config_of(ps).summary(ps.launch_online)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_game_06_launch_config_seeds_its_preset_once() {
        let mut ps = ProjectSettings::default();
        seed(&mut ps, LaunchConfig::Dev);
        assert_eq!(ps.environment_dvars["Dev"]["developer"], "2");
        assert_eq!(ps.environment_build_languages["Dev"], "Default");
        ps.environment_dvars.get_mut("Dev").unwrap().insert("developer".into(), "1".into());
        seed(&mut ps, LaunchConfig::Dev);
        assert_eq!(ps.environment_dvars["Dev"]["developer"], "1");
        assert_eq!(summary(&ps), "Dev · Offline");
        ps.launch_online = true;
        ps.launch_config = bb_settings::LaunchConfig::Ship;
        assert_eq!(summary(&ps), "Ship · Online");
    }

    #[test]
    fn bb_build_04_language_menu_lists_default_all_and_twelve() {
        let entries = language_entries("german");
        assert_eq!(entries.len(), 14);
        assert_eq!(entries[0].1, "Default (Dev: German, Ship: all)");
        assert_eq!(entries[1].1, "All languages");
        assert_eq!(entries[13].1, "English Arabic");
        let mut ps = ProjectSettings::default();
        ps.environment_build_languages.insert("Dev".into(), "french".into());
        assert_eq!(language_of(&ps, LaunchConfig::Dev), BuildLanguage::One(1));
        assert_eq!(language_of(&ps, LaunchConfig::Ship), BuildLanguage::Default);
    }
}
