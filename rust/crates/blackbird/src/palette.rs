//! The palette's model: commands that can run now, plus every project, ranked like the C# palette (BB-PAL-01/02).

use titanium::prelude::*;

use crate::commands::Command;
use crate::palette_score::{best, name_score, text_score};
use crate::workbench::Workbench;

enum Entry {
    Command(Command),
    Project(String),
    /// A theme or build preset (`menus::Extra`), by id.
    Extra(String),
    /// A program pinned to the title bar (`tool:<exe>`), BB-TOOL-02.
    Tool(std::path::PathBuf),
}

/// Pinned tools for the palette: (exe, name, detail, keywords), as the C# lists them at priority 35.
fn pinned_tools(bench: &crate::workbench::Workbench, cx: &App) -> Vec<(std::path::PathBuf, String, String, String)> {
    bench
        .tools
        .read(cx)
        .pinned
        .iter()
        .map(|t| {
            let exe = t.exe.to_string_lossy();
            let detail = if t.arguments.trim().is_empty() { exe.to_string() } else { format!("{exe} {}", t.arguments) };
            let keywords =
                format!("custom tool launch run open exe shortcut external {} {exe} {}", t.name, t.arguments);
            (t.exe.clone(), t.name.clone(), detail, keywords)
        })
        .collect()
}

pub struct PaletteModel {
    bench: WeakEntity<Workbench>,
    shown: Vec<Entry>,
}

impl PaletteModel {
    pub fn new(bench: WeakEntity<Workbench>) -> Self {
        PaletteModel { bench, shown: Vec::new() }
    }
}

impl PaletteSource for PaletteModel {
    fn items(&mut self, query: &str, cx: &mut App) -> Vec<PaletteItem> {
        let Some(bench) = self.bench.upgrade() else { return Vec::new() };
        let bench = bench.read(cx);
        let commands: Vec<Command> =
            Command::ALL.into_iter().filter(|c| c.spec().in_palette && bench.blocked(*c, cx).is_none()).collect();
        let projects: Vec<(String, String, &'static str)> = bench.palette_projects(cx);
        let extras = bench.palette_extras(cx);
        let tools = pinned_tools(bench, cx);
        let query = query.trim();
        let mut ranked: Vec<(usize, u8, String, Entry)> = Vec::new();
        if query.is_empty() {
            // Nothing typed: recently run actions first, then by priority; then recent projects, then the rest
            // (C# `CommandPaletteDialogViewModel`, BB-PAL-02).
            let settings = &bench.settings.read(cx).snapshot;
            let recent = |id: &str| settings.recent_command_actions.iter().position(|r| r.eq_ignore_ascii_case(id));
            let order = |id: &str, priority: u16| recent(id).map_or(priority + 100, |i| u16::try_from(i).unwrap_or(0));
            let mut browse: Vec<(u16, String, Entry)> = commands
                .into_iter()
                .map(|c| (order(c.spec().id, c.spec().priority), c.spec().label.to_lowercase(), Entry::Command(c)))
                .collect();
            browse.extend(
                extras.iter().map(|e| (order(&e.id, e.priority), e.title.to_lowercase(), Entry::Extra(e.id.clone()))),
            );
            browse.extend(tools.iter().map(|(exe, name, _, _)| (135, name.to_lowercase(), Entry::Tool(exe.clone()))));
            browse.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
            for (_, _, entry) in browse {
                ranked.push((0, 0, String::new(), entry));
            }
            let recent_project = |key: &str| {
                settings.recent_projects.iter().position(|r| r.eq_ignore_ascii_case(key)).unwrap_or(usize::MAX)
            };
            let mut listed: Vec<&(String, String, &'static str)> = projects.iter().collect();
            listed.sort_by_key(|(key, name, _)| (recent_project(key), name.to_lowercase()));
            for (key, name, _) in listed {
                ranked.push((1, 0, name.to_lowercase(), Entry::Project(key.clone())));
            }
        } else {
            for c in commands {
                let s = c.spec();
                if let Some(score) =
                    best([name_score(s.label, query), text_score(s.detail, query), text_score(s.keywords, query)])
                {
                    ranked.push((score, 1, s.label.to_lowercase(), Entry::Command(c)));
                }
            }
            for e in &extras {
                if let Some(score) =
                    best([name_score(&e.title, query), text_score(&e.detail, query), text_score(&e.keywords, query)])
                {
                    ranked.push((score, 1, e.title.to_lowercase(), Entry::Extra(e.id.clone())));
                }
            }
            for (exe, name, detail, keywords) in &tools {
                if let Some(score) =
                    best([name_score(name, query), text_score(detail, query), text_score(keywords, query)])
                {
                    ranked.push((score, 1, name.to_lowercase(), Entry::Tool(exe.clone())));
                }
            }
            for (key, name, _) in &projects {
                if let Some(score) = name_score(name, query) {
                    ranked.push((score, 0, name.to_lowercase(), Entry::Project(key.clone())));
                }
            }
            ranked.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
        }
        let mut items = Vec::new();
        self.shown.clear();
        for (_, _, _, entry) in ranked {
            let item = match &entry {
                Entry::Command(c) => {
                    let s = c.spec();
                    PaletteItem {
                        title: s.label.into(),
                        detail: s.detail.into(),
                        badge: None,
                        shortcut: (!s.shortcut.is_empty()).then(|| s.shortcut.replace('+', " ").into()),
                        ..Default::default()
                    }
                }
                Entry::Extra(id) => {
                    let e = extras.iter().find(|e| &e.id == id);
                    PaletteItem {
                        title: e.map(|e| e.title.clone()).unwrap_or_default().into(),
                        detail: e.map(|e| e.detail.clone()).unwrap_or_default().into(),
                        badge: None,
                        shortcut: None,
                        ..Default::default()
                    }
                }
                Entry::Project(key) => {
                    let (_, name, kind) = projects.iter().find(|(k, _, _)| k == key).cloned().unwrap_or_default();
                    PaletteItem {
                        title: name.into(),
                        detail: key.clone().into(),
                        badge: Some(kind.into()),
                        shortcut: None,
                        ..Default::default()
                    }
                }
                Entry::Tool(exe) => {
                    let (_, name, detail, _) = tools.iter().find(|(e, _, _, _)| e == exe).cloned().unwrap_or_default();
                    PaletteItem {
                        title: name.into(),
                        detail: detail.into(),
                        badge: Some("TOOL".into()),
                        shortcut: None,
                        ..Default::default()
                    }
                }
            };
            items.push(item);
            self.shown.push(entry);
        }
        items
    }

    fn run(&mut self, index: usize, window: &mut Window, cx: &mut App) {
        let Some(bench) = self.bench.upgrade() else { return };
        match self.shown.get(index) {
            Some(Entry::Command(c)) => {
                let c = *c;
                record_recent(&bench, c.spec().id, cx);
                bench.update(cx, |b, cx| b.run_command(c, window, cx));
            }
            Some(Entry::Project(key)) => {
                let key = key.clone();
                bench.update(cx, |b, cx| b.select_project(&key, cx));
            }
            Some(Entry::Tool(exe)) => {
                let (exe, tools) = (exe.clone(), bench.read(cx).tools.clone());
                tools.update(cx, |t, cx| t.launch_pinned(&exe, cx));
            }
            Some(Entry::Extra(id)) => {
                let id = id.clone();
                record_recent(&bench, &id, cx);
                bench.update(cx, |b, cx| b.run_extra(&id, window, cx));
            }
            None => {}
        }
    }
}

/// An action run from the palette becomes its most recent (at most eight are kept, BB-PAL-02).
fn record_recent(bench: &Entity<Workbench>, id: &str, cx: &mut App) {
    let settings = bench.read(cx).settings.clone();
    let id = id.to_string();
    settings.update(cx, |s, cx| {
        s.update(cx, |s| s.recent_command_actions = bb_settings::push_recent_command(&s.recent_command_actions, &id))
    });
}
