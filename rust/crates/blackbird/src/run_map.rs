//! The run-map picker (BB-RUNMAP-01..07): which map a mod runs into. bb-core's `Picker` decides the rows; this
//! adapts them to the Titanium palette and saves the choice as the mod's `QuickLaunchMap`.

use crate::guard::GuardedSpawn as _;
use bb_core::runmap::RunMapState;
use bb_core::runmap::picker::{self, Picker, Row, RowKind};
use bb_services::build_inputs::{DiskMapFiles, Install};
use bo3::project::{Project, ProjectKind};
use titanium::palette::{PaletteItem, PaletteSource};
use titanium::prelude::*;

use crate::settings_model::SettingsModel;
use crate::workbench::Workbench;

pub struct RunMapPicker {
    picker: Picker,
    rows: Vec<Row>,
    mod_key: String,
    settings: Entity<SettingsModel>,
    bench: WeakEntity<Workbench>,
}

fn item(row: &Row) -> PaletteItem {
    if row.kind == RowKind::Header {
        return PaletteItem::heading(row.title.clone());
    }
    let detail = match (row.code_line.is_empty(), row.note_text().is_empty()) {
        (false, false) => format!("{} {}", row.code_line, row.note_text()),
        (false, true) => row.code_line.clone(),
        _ => row.note_text(),
    };
    PaletteItem {
        title: row.title.clone().into(),
        detail: detail.into(),
        disabled: row.disabled_reason.clone().map(Into::into),
        current: row.is_current,
        mono: row.is_title_code,
        ..Default::default()
    }
}

impl PaletteSource for RunMapPicker {
    fn items(&mut self, query: &str, _: &mut App) -> Vec<PaletteItem> {
        self.rows = self.picker.rows(query, &DiskMapFiles);
        self.rows.iter().map(item).collect()
    }

    fn run(&mut self, index: usize, _: &mut Window, cx: &mut App) {
        let Some(map) = picker::commit(self.rows.get(index)) else { return };
        let key = self.mod_key.clone();
        self.settings.update(cx, |s, cx| s.update_project(&key, cx, |p| p.quick_launch_map = map));
        self.bench.update(cx, |b, cx| b.refresh_launch_env(cx)).ok();
    }

    fn placeholder(&self) -> SharedString {
        "Search maps".into()
    }

    fn label(&self) -> SharedString {
        "Map to run into".into()
    }

    fn footer(&self, query: &str, items: &[PaletteItem]) -> SharedString {
        if items.is_empty() { Picker::empty_text(query).into() } else { self.picker.footer_text().into() }
    }

    fn initial(&self, query: &str, _: &[PaletteItem]) -> Option<usize> {
        picker::initial_selection(&self.rows, query)
    }
}

impl Workbench {
    /// The selected mod's run map and whether it's there, when one mod is selected.
    pub(crate) fn mod_run_map(&self, cx: &App) -> Option<RunMapState> {
        let project = self.projects.read(cx).active()?.clone();
        (project.kind == ProjectKind::Mod).then(|| {
            let key = project.key().to_string();
            self.launch_env.as_ref().and_then(|e| e.run_maps.get(&key).cloned()).unwrap_or_else(|| RunMapState {
                map: self.settings.read(cx).snapshot.project_or_default(&key).quick_launch_map,
                found: true,
            })
        })
    }

    /// Run in map… (BB-RUNMAP-07) and the map half of a mod's Run: reads the mod's modes and the maps' build
    /// times off the UI thread, then opens the picker.
    pub(crate) fn open_run_map_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.projects.read(cx).active().cloned().filter(|p| p.kind == ProjectKind::Mod) else {
            return;
        };
        let Some(install) = self.install(cx) else { return };
        let settings = self.settings.read(cx).snapshot.clone();
        let maps: Vec<(String, String)> = self
            .projects
            .read(cx)
            .projects
            .iter()
            .filter(|p| p.kind == ProjectKind::Map)
            .map(|p| {
                let display = settings.project_or_default(&p.key().to_string()).display_name;
                (p.name.clone(), if display.is_empty() { p.name.clone() } else { display })
            })
            .collect();
        let key = project.key().to_string();
        let current = settings.project_or_default(&key).quick_launch_map;
        let load = cx.guarded_spawn(async move { load_picker(&install, &project, &maps, &current) });
        let (settings, bench) = (self.settings.clone(), cx.entity().downgrade());
        let handle = window.window_handle();
        self.run_map_task = Some(cx.spawn(async move |_, cx| {
            let picker = load.await;
            cx.update_window(handle, |_, window, cx| {
                let source = cx.new(|_| RunMapPicker { picker, rows: Vec::new(), mod_key: key, settings, bench });
                titanium::overlay::open_palette(source, window, cx);
            })
            .ok();
        }));
    }
}

fn load_picker(install: &Install, project: &Project, maps: &[(String, String)], current: &str) -> Picker {
    let modes = bb_services::build_inputs::mod_modes(&project.path);
    let user_maps = bb_services::build_inputs::user_maps(install, maps);
    Picker::load(&install.game, modes, &user_maps, current)
}
