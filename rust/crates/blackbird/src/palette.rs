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

/// Everything the palette can offer now, before a query ranks it.
struct Candidate {
    entry: Entry,
    item: PaletteItem,
    /// Where it stands among the actions with nothing typed; projects come after them all.
    order: usize,
    /// Words besides its title that find it. A project is found by its name only.
    keywords: Option<String>,
    /// It removes files at once: never offered until it is asked for, as Enter alone would run it.
    removes: bool,
}

impl Candidate {
    fn is_project(&self) -> bool {
        matches!(self.entry, Entry::Project(_))
    }

    fn score(&self, query: &str) -> Option<usize> {
        let words = |text: &str| self.keywords.is_some().then(|| text_score(text, query)).flatten();
        let keywords = self.keywords.as_deref().unwrap_or_default();
        best([name_score(&self.item.title, query), words(&self.item.detail), words(keywords)])
    }
}

/// Recently run actions come first, then the rest by priority (C# `CommandPaletteDialogViewModel`, BB-PAL-02).
fn candidates(bench: &Workbench, cx: &App) -> Vec<Candidate> {
    let settings = &bench.settings.read(cx).snapshot;
    let position = |list: &[String], id: &str| list.iter().position(|r| r.eq_ignore_ascii_case(id));
    let order =
        |id: &str, priority: u16| position(&settings.recent_command_actions, id).unwrap_or(usize::from(priority) + 100);
    let target = bench.projects.read(cx).active().map(|p| p.name.clone()).unwrap_or_default();
    let mut all = Vec::new();
    for command in Command::ALL {
        let spec = command.spec();
        if !spec.in_palette || bench.blocked(command, cx).is_some() {
            continue;
        }
        let removes = matches!(command, Command::DeleteProject | Command::CleanXpaks);
        let title = if removes { format!("{} · {target}", spec.label) } else { spec.label.to_string() };
        all.push(Candidate {
            removes,
            entry: Entry::Command(command),
            item: PaletteItem {
                title: title.into(),
                detail: spec.detail.into(),
                shortcut: (!spec.shortcut.is_empty()).then(|| spec.shortcut.replace('+', " ").into()),
                ..Default::default()
            },
            order: order(spec.id, spec.priority),
            keywords: Some(spec.keywords.into()),
        });
    }
    all.extend(bench.palette_extras(cx).into_iter().map(|e| Candidate {
        order: order(&e.id, e.priority),
        entry: Entry::Extra(e.id),
        item: PaletteItem { title: e.title.into(), detail: e.detail.into(), ..Default::default() },
        keywords: Some(e.keywords),
        removes: false,
    }));
    all.extend(bench.tools.read(cx).pinned.iter().map(|tool| {
        let exe = tool.exe.to_string_lossy();
        Candidate {
            entry: Entry::Tool(tool.exe.clone()),
            item: PaletteItem {
                title: tool.name.clone().into(),
                detail: format!("{exe} {}", tool.arguments).trim_end().to_string().into(),
                badge: Some("TOOL".into()),
                ..Default::default()
            },
            order: 135,
            keywords: Some("custom tool launch run open exe shortcut external".into()),
            removes: false,
        }
    }));
    all.extend(bench.palette_projects(cx).into_iter().map(|(key, name, kind)| Candidate {
        order: position(&settings.recent_projects, &key).unwrap_or(usize::MAX),
        item: PaletteItem {
            title: name.into(),
            detail: key.clone().into(),
            badge: Some(kind.into()),
            ..Default::default()
        },
        entry: Entry::Project(key),
        keywords: None,
        removes: false,
    }));
    all
}

/// What `query` finds, best first. With nothing typed: actions, then projects. Otherwise the best match, a project
/// before an equal action.
fn ranked(all: Vec<Candidate>, query: &str) -> Vec<Candidate> {
    let mut ranked: Vec<((bool, usize, bool, String), Candidate)> = all
        .into_iter()
        .filter(|c| !(c.removes && query.is_empty()))
        .filter_map(|c| {
            let title = c.item.title.to_lowercase();
            let rank = if query.is_empty() {
                (c.is_project(), c.order, false, title)
            } else {
                (false, c.score(query)?, !c.is_project(), title)
            };
            Some((rank, c))
        })
        .collect();
    ranked.sort_by(|a, b| a.0.cmp(&b.0));
    ranked.into_iter().map(|(_, c)| c).collect()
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
        let all = candidates(bench.read(cx), cx);
        let (shown, items) = ranked(all, query.trim()).into_iter().map(|c| (c.entry, c.item)).unzip();
        self.shown = shown;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_pal_02_what_removes_files_waits_to_be_asked_for() {
        let action = |command, title: &str, order, removes| Candidate {
            entry: Entry::Command(command),
            item: PaletteItem { title: title.to_string().into(), ..Default::default() },
            order,
            keywords: Some(String::new()),
            removes,
        };
        let titles = |query| -> Vec<String> {
            // Delete was run last, so it is the most recent.
            let delete = action(Command::DeleteProject, "Delete project · zm_a", 0, true);
            let all = vec![action(Command::Build, "Build only", 140, false), delete];
            ranked(all, query).iter().map(|c| c.item.title.to_string()).collect()
        };
        assert_eq!(titles(""), ["Build only"]);
        assert_eq!(titles("delete"), ["Delete project · zm_a"]);
    }
}
