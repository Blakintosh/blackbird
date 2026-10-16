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
        let commands: Vec<Command> = Command::ALL.into_iter().filter(|c| c.spec().in_palette && bench.can_run(*c, cx)).collect();
        let projects: Vec<(String, String, &'static str)> = bench.palette_projects(cx);
        let extras = bench.palette_extras(cx);
        let query = query.trim();
        let mut ranked: Vec<(usize, u8, String, Entry)> = Vec::new();
        if query.is_empty() {
            let mut cmds = commands;
            cmds.sort_by_key(|c| (c.spec().priority + 100, c.spec().label.to_lowercase()));
            let mut browse: Vec<(u16, String, Entry)> =
                cmds.into_iter().map(|c| (c.spec().priority, c.spec().label.to_lowercase(), Entry::Command(c))).collect();
            browse.extend(extras.iter().map(|e| (e.priority, e.title.to_lowercase(), Entry::Extra(e.id.clone()))));
            browse.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
            for (_, _, entry) in browse {
                ranked.push((0, 0, String::new(), entry));
            }
            for (key, name, _) in &projects {
                ranked.push((1, 0, name.to_lowercase(), Entry::Project(key.clone())));
            }
        } else {
            for c in commands {
                let s = c.spec();
                if let Some(score) = best([name_score(s.label, query), text_score(s.detail, query), text_score(s.keywords, query)]) {
                    ranked.push((score, 1, s.label.to_lowercase(), Entry::Command(c)));
                }
            }
            for e in &extras {
                if let Some(score) = best([name_score(&e.title, query), text_score(&e.detail, query), text_score(&e.keywords, query)]) {
                    ranked.push((score, 1, e.title.to_lowercase(), Entry::Extra(e.id.clone())));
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
                    }
                }
                Entry::Extra(id) => {
                    let e = extras.iter().find(|e| &e.id == id);
                    PaletteItem {
                        title: e.map(|e| e.title.clone()).unwrap_or_default().into(),
                        detail: e.map(|e| e.detail.clone()).unwrap_or_default().into(),
                        badge: None,
                        shortcut: None,
                    }
                }
                Entry::Project(key) => {
                    let (_, name, kind) = projects.iter().find(|(k, _, _)| k == key).cloned().unwrap_or_default();
                    PaletteItem { title: name.into(), detail: key.clone().into(), badge: Some(kind.into()), shortcut: None }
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
                bench.update(cx, |b, cx| b.run_command(c, window, cx));
            }
            Some(Entry::Project(key)) => {
                let key = key.clone();
                bench.update(cx, |b, cx| b.select_project(&key, cx));
            }
            Some(Entry::Extra(id)) => {
                let id = id.clone();
                bench.update(cx, |b, cx| b.run_extra(&id, window, cx));
            }
            None => {}
        }
    }
}
