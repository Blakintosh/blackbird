//! The project catalogue and selection: what the tree shows (BB-PROJ-*, BB-BATCH-01/09).

use crate::guard::GuardedSpawn as _;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use bb_settings::{BuildStatus, ProjectTypeTag};
use bo3::project::{Project, ProjectKey, ProjectKind, Zone};
use titanium::prelude::*;

use crate::project_filter::{self, ProjectScope};
use crate::settings_model::SettingsModel;

/// Builds a project row's right-click menu (set by the workbench, which owns the commands).
pub type ProjectMenu = Rc<dyn Fn(&Project, &App) -> Vec<MenuEntry>>;

/// What the install scan found.
#[derive(Clone, Debug, Default)]
pub enum InstallState {
    #[default]
    Searching,
    Ready {
        game: String,
        tools: String,
    },
    NotFound,
}

pub struct Projects {
    settings: Entity<SettingsModel>,
    pub install: InstallState,
    pub projects: Vec<Project>,
    pub filter: String,
    /// The filter menu's choice (BB-PROJ-05).
    pub scope: ProjectScope,
    /// Projects with a published Workshop item (BB-PROJ-04), from the last scan.
    published: HashSet<ProjectKey>,
    /// Select this key once the next scan lands (after New, Rename, Duplicate).
    pending_select: Option<String>,
    pub(crate) menu: Option<ProjectMenu>,
    /// Selected project keys, in tree order. One key = the active project.
    pub selected: Vec<ProjectKey>,
    pub hidden_selected: usize,
    anchor: Option<ProjectKey>,
    /// The moving end of a keyboard range (Shift+↑↓).
    cursor: Option<ProjectKey>,
    /// Why the selection can't change right now (a build is running).
    pub locked: Option<SharedString>,
    /// Projects a running batch hasn't reached yet: their Last build cell reads "Queued" (BB-BATCH-06).
    pub queued: Vec<String>,
    rows: Vec<Row>,
    scan: Option<Task<()>>,
    housekeeping: Option<Task<()>>,
}

#[derive(Clone, Debug)]
enum Row {
    /// A group: the category, "Maps" and "Mods" by default (BB-PROJ-06), and how many projects it holds (folded or
    /// not).
    Header(String, usize),
    Item(usize),
    Zone(usize, usize),
}

pub enum ProjectsEvent {
    /// `reveal`: the change came from outside the tree (restore, palette), so scroll it into view.
    SelectionChanged { reveal: bool },
}

impl EventEmitter<ProjectsEvent> for Projects {}

const GROUP_MAPS: &str = "Maps";
const GROUP_MODS: &str = "Mods";

impl Projects {
    /// Paints the cached list first (BB-PROJ-02), then rescans.
    pub fn new(settings: Entity<SettingsModel>, cx: &mut Context<Self>) -> Self {
        let snapshot = settings.read(cx).snapshot.clone();
        let projects: Vec<Project> = snapshot.cached_projects.iter().filter_map(cached_to_project).collect();
        let published = snapshot
            .cached_projects
            .iter()
            .filter(|c| c.is_published)
            .filter_map(cached_to_project)
            .map(|p| p.key())
            .collect();
        let install = if snapshot.game_path.is_empty() || projects.is_empty() {
            InstallState::Searching
        } else {
            InstallState::Ready { game: snapshot.game_path.clone(), tools: snapshot.tools_path.clone() }
        };
        let mut this = Projects {
            settings,
            install,
            projects,
            filter: String::new(),
            scope: ProjectScope::All,
            published,
            pending_select: None,
            menu: None,
            selected: Vec::new(),
            hidden_selected: 0,
            anchor: None,
            cursor: None,
            locked: None,
            queued: Vec::new(),
            rows: Vec::new(),
            scan: None,
            housekeeping: None,
        };
        this.restore_selection(cx);
        this.rebuild_rows(cx);
        this.rescan(cx);
        this
    }

    fn restore_selection(&mut self, cx: &App) {
        let s = self.settings.read(cx).snapshot.clone();
        let wanted: Vec<String> = if s.selected_projects.len() > 1 {
            s.selected_projects.clone()
        } else {
            s.last_active_project_key().into_iter().collect()
        };
        self.selected =
            self.projects.iter().map(Project::key).filter(|k| wanted.iter().any(|w| w == k.as_str())).collect();
        if self.selected.is_empty()
            && let Some(first) = self.projects.first()
        {
            self.selected = vec![first.key()];
        }
        self.anchor = self.selected.first().cloned();
    }

    /// Detects the install (saved paths first, BB-INST-01) and scans projects off the UI thread.
    pub fn rescan(&mut self, cx: &mut Context<Self>) {
        let s = self.settings.read(cx).snapshot.clone();
        let (saved_game, saved_tools) = (s.game_path.clone(), s.tools_path.clone());
        let task = cx.guarded_spawn(async move {
            let probe = bo3::probe::FsProbe::new();
            let inputs = bo3::install::DetectInputs::from_system(saved_game, saved_tools);
            let found = bo3::install::detect_paths(&inputs, &probe);
            match found.game_path {
                Some(game) => {
                    let game = game.to_string_lossy().into_owned();
                    let tools =
                        found.tools_path.map(|t| t.to_string_lossy().into_owned()).unwrap_or_else(|| game.clone());
                    let projects = bo3::project::scan_projects(&game, &probe);
                    let published = projects
                        .iter()
                        .filter(|p| bb_fsops::workshop::published_file_id(&p.path).is_some())
                        .map(Project::key)
                        .collect();
                    (InstallState::Ready { game, tools }, projects, published)
                }
                None => (InstallState::NotFound, Vec::new(), HashSet::new()),
            }
        });
        self.scan = Some(cx.spawn(async move |this, cx| {
            let (install, projects, published) = task.await;
            this.update(cx, |this, cx| this.apply_scan(install, projects, published, cx)).ok();
        }));
    }

    /// Rescans, then selects `key` (a project New, Rename or Duplicate just made).
    pub fn rescan_and_select(&mut self, key: String, cx: &mut Context<Self>) {
        self.pending_select = Some(key);
        self.rescan(cx);
    }

    /// Whether the project has a published Workshop item, from the last scan.
    pub fn is_published(&self, key: &ProjectKey) -> bool {
        self.published.contains(key)
    }

    fn apply_scan(
        &mut self,
        install: InstallState,
        projects: Vec<Project>,
        published: HashSet<ProjectKey>,
        cx: &mut Context<Self>,
    ) {
        let had_selection = !self.selected.is_empty();
        let first_scan = self.projects.is_empty();
        self.install = install.clone();
        self.projects = projects;
        self.published = published;
        self.migrate_name_only_keys(cx);
        let custom = project_filter::custom_categories(&self.projects, &self.settings.read(cx).snapshot);
        self.scope = project_filter::still_offered(std::mem::take(&mut self.scope), &custom);
        // Keep the selection where its projects still exist.
        self.selected.retain(|k| self.projects.iter().any(|p| &p.key() == k));
        // A rescan must not re-tick the last row the user deliberately cleared.
        if self.selected.is_empty() && (first_scan || had_selection) {
            self.restore_selection(cx);
        }
        let cached: Vec<bb_settings::CachedProject> =
            self.projects.iter().map(|p| project_to_cached(p, self.published.contains(&p.key()))).collect();
        self.settings.update(cx, |s, cx| {
            s.update(cx, |s| {
                if let InstallState::Ready { game, tools } = &install {
                    s.game_path = game.clone();
                    s.tools_path = tools.clone();
                }
                s.cached_projects = cached;
            })
        });
        self.rebuild_rows(cx);
        if let Some(key) = self.pending_select.take()
            && self.locked.is_none()
            && self.projects.iter().any(|p| p.key().as_str() == key)
        {
            self.select_key(&key, cx);
        } else if !had_selection || !self.selected.is_empty() {
            cx.emit(ProjectsEvent::SelectionChanged { reveal: true });
        }
        cx.notify();
    }

    /// Settings keyed by folder name alone move to `type:name`, with their build logs (BB-SET-06).
    fn migrate_name_only_keys(&mut self, cx: &mut Context<Self>) {
        let snapshot = self.settings.read(cx).snapshot.clone();
        let on_disk: Vec<(bb_settings::ProjectType, &str)> = self
            .projects
            .iter()
            .map(|p| {
                (
                    if p.kind == ProjectKind::Map {
                        bb_settings::ProjectType::Map
                    } else {
                        bb_settings::ProjectType::Mod
                    },
                    p.name.as_str(),
                )
            })
            .collect();
        let migration = bb_settings::migrate_name_only_keys(&snapshot, &on_disk);
        if !migration.changed {
            return;
        }
        let migrated = migration.settings;
        self.settings.update(cx, |s, cx| s.update(cx, |s| *s = migrated));
        if let Some(data) = self.settings.read(cx).data.clone() {
            let moved = migration.moved;
            self.housekeeping = Some(cx.guarded_spawn(async move {
                for (old, new) in moved {
                    bb_services::settings::move_build_log(&data, &old, &new).ok();
                }
            }));
        }
    }

    pub fn set_scope(&mut self, scope: ProjectScope, cx: &mut Context<Self>) {
        self.scope = scope;
        self.rebuild_rows(cx);
        cx.notify();
    }

    /// The filter menu's own categories, A-Z.
    pub fn custom_categories(&self, cx: &App) -> Vec<String> {
        project_filter::custom_categories(&self.projects, &self.settings.read(cx).snapshot)
    }

    /// Re-reads favourites, names and categories from settings.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.rebuild_rows(cx);
        cx.notify();
    }

    /// Whether the tree shows no rows at all.
    pub fn nothing_shown(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn active(&self) -> Option<&Project> {
        match self.selected.as_slice() {
            [key] => self.projects.iter().find(|p| &p.key() == key),
            _ => None,
        }
    }

    /// The tree row showing `key`, if it's visible (not filtered out or folded).
    pub fn row_of(&self, key: &ProjectKey) -> Option<usize> {
        self.rows.iter().position(|r| matches!(r, Row::Item(i) if &self.projects[*i].key() == key))
    }

    /// What Link covers for `project`: a map's own zone, or a mod's ticked zones in tree order. Empty when a mod has
    /// none ticked.
    pub fn link_scope(&self, project: &Project, cx: &App) -> Vec<String> {
        if project.kind == ProjectKind::Map {
            return vec![project.name.clone()];
        }
        let saved =
            self.settings.read(cx).snapshot.project(project.key().as_str()).and_then(|s| s.checked_zones.clone());
        project.zones.iter().map(|z| z.name.clone()).filter(|z| saved.as_ref().is_none_or(|s| s.contains(z))).collect()
    }

    pub fn selected_projects(&self) -> Vec<&Project> {
        self.projects.iter().filter(|p| self.selected.contains(&p.key())).collect()
    }

    /// Selects one project by key (palette, restore on launch).
    pub fn select_key(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.locked.is_some() {
            return;
        }
        if let Some(project) = self.projects.iter().find(|p| p.key().as_str() == key) {
            self.selected = vec![project.key()];
            self.anchor = Some(project.key());
            self.selection_changed(true, cx);
        }
    }

    /// Visible projects in tree order.
    fn visible_keys(&self) -> Vec<ProjectKey> {
        self.rows
            .iter()
            .filter_map(|r| if let Row::Item(i) = r { Some(self.projects[*i].key()) } else { None })
            .collect()
    }

    /// ↑↓ move to the next visible project; with Shift the range from the anchor grows or shrinks (BB-BATCH-01).
    pub fn step(&mut self, delta: isize, extend: bool, cx: &mut Context<Self>) {
        if self.locked.is_some() {
            return;
        }
        let order = self.visible_keys();
        if order.is_empty() {
            return;
        }
        let from = self
            .cursor
            .clone()
            .filter(|c| self.selected.contains(c))
            .or_else(|| if delta > 0 { self.selected.last().cloned() } else { self.selected.first().cloned() });
        let at = from.and_then(|k| order.iter().position(|o| o == &k));
        let next = match at {
            Some(i) => i.saturating_add_signed(delta).min(order.len() - 1),
            None if delta > 0 => 0,
            None => order.len() - 1,
        };
        let key = order[next].clone();
        if extend && let Some(anchor) = self.anchor.clone().filter(|a| order.contains(a)) {
            let a = order.iter().position(|k| k == &anchor).unwrap_or(next);
            self.selected = order[a.min(next)..=a.max(next)].to_vec();
        } else {
            self.selected = vec![key.clone()];
            self.anchor = Some(key.clone());
        }
        self.cursor = Some(key);
        self.selection_changed(true, cx);
    }

    /// Ctrl+A: every visible project (BB-BATCH-01).
    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        if self.locked.is_some() {
            return;
        }
        let order = self.visible_keys();
        if order.is_empty() {
            return;
        }
        self.anchor = order.first().cloned();
        self.cursor = order.last().cloned();
        self.selected = order;
        self.selection_changed(false, cx);
    }

    pub fn set_filter(&mut self, filter: String, cx: &mut Context<Self>) {
        self.filter = filter;
        self.rebuild_rows(cx);
        cx.notify();
    }

    fn selection_changed(&mut self, reveal: bool, cx: &mut Context<Self>) {
        self.count_hidden();
        let selected: Vec<String> = self.selected.iter().map(|k| k.as_str().to_string()).collect();
        let active = self.active().map(|p| (p.name.clone(), p.kind, p.key().as_str().to_string()));
        self.settings.update(cx, |s, cx| {
            s.update(cx, |s| {
                if let Some((name, kind, key)) = &active {
                    s.last_active_project = name.clone();
                    s.last_active_project_type =
                        if *kind == ProjectKind::Map { ProjectTypeTag::Map } else { ProjectTypeTag::Mod };
                    s.recent_projects = bb_settings::push_recent_project(&s.recent_projects, key);
                }
                s.selected_projects = if selected.len() > 1 { selected } else { Vec::new() };
            })
        });
        cx.emit(ProjectsEvent::SelectionChanged { reveal });
        cx.notify();
    }

    fn matches(&self, project: &Project, cx: &App) -> bool {
        let settings = &self.settings.read(cx).snapshot;
        if !self.scope.keeps(project, self.published.contains(&project.key()), settings) {
            return false;
        }
        if self.filter.is_empty() {
            return true;
        }
        let q = self.filter.to_lowercase();
        let ps = settings.project(project.key().as_str());
        // Name, display name, category, published label and notes (BB-PROJ-07).
        let published = if self.published.contains(&project.key()) { "published" } else { "unpublished" };
        project.name.to_lowercase().contains(&q)
            || published.contains(&q)
            || ps.is_some_and(|p| {
                p.display_name.to_lowercase().contains(&q)
                    || p.category.to_lowercase().contains(&q)
                    || p.notes.to_lowercase().contains(&q)
            })
    }

    fn is_collapsed(&self, group: &str, cx: &App) -> bool {
        self.settings.read(cx).snapshot.collapsed_project_groups.iter().any(|g| g == group)
    }

    /// A project's group: its category, else Maps or Mods.
    fn group_of(&self, project: &Project, settings: &bb_settings::Settings) -> String {
        let category =
            settings.project(project.key().as_str()).map(|s| s.category.trim().to_string()).unwrap_or_default();
        if !category.is_empty() {
            category
        } else if project.kind == ProjectKind::Map {
            GROUP_MAPS.to_string()
        } else {
            GROUP_MODS.to_string()
        }
    }

    /// Groups as C# `RebuildProjectList` orders them: Maps, Mods, then the rest A–Z; a search unfolds them.
    fn rebuild_rows(&mut self, cx: &App) {
        let searching = !self.filter.is_empty();
        let settings = self.settings.read(cx).snapshot.clone();
        let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
        for i in 0..self.projects.len() {
            if !self.matches(&self.projects[i], cx) {
                continue;
            }
            let group = self.group_of(&self.projects[i], &settings);
            match groups.iter_mut().find(|(g, _)| g.eq_ignore_ascii_case(&group)) {
                Some((_, members)) => members.push(i),
                None => groups.push((group, vec![i])),
            }
        }
        let rank = |g: &str| match g {
            GROUP_MAPS => 0,
            GROUP_MODS => 1,
            _ => 2,
        };
        groups.sort_by(|(a, _), (b, _)| rank(a).cmp(&rank(b)).then_with(|| a.to_lowercase().cmp(&b.to_lowercase())));
        let mut rows = Vec::new();
        for (group, mut members) in groups {
            members.sort_by_key(|&i| {
                let p = &self.projects[i];
                let ps = settings.project(p.key().as_str());
                // Recent lists most recent first (C# `SortByRecent`); otherwise favourites first.
                let recent = (self.scope == ProjectScope::Recent)
                    .then(|| project_filter::recent_rank(&settings, p.key().as_str()));
                let favourite = ps.is_some_and(|s| s.is_favorite);
                let shown =
                    ps.map(|s| s.display_name.clone()).filter(|d| !d.is_empty()).unwrap_or_else(|| p.name.clone());
                (recent, !favourite, shown.to_lowercase())
            });
            let collapsed = self.is_collapsed(&group, cx) && !searching;
            rows.push(Row::Header(group, members.len()));
            if collapsed {
                continue;
            }
            for i in members {
                rows.push(Row::Item(i));
                if self.projects[i].kind == ProjectKind::Mod {
                    for z in 0..self.projects[i].zones.len() {
                        rows.push(Row::Zone(i, z));
                    }
                }
            }
        }
        self.rows = rows;
        self.count_hidden();
    }

    // Recount on selection and filter changes, never on a log repaint.
    fn count_hidden(&mut self) {
        let selected: HashSet<_> = self.selected.iter().collect();
        let visible = self
            .rows
            .iter()
            .filter(|row| matches!(row, Row::Item(i) if selected.contains(&self.projects[*i].key())))
            .count();
        self.hidden_selected = self.selected.len().saturating_sub(visible);
    }

    /// Clear filters and unfold only the groups needed to see this build.
    pub fn show_selection(&mut self, cx: &mut Context<Self>) {
        let settings = &self.settings.read(cx).snapshot;
        let groups: Vec<_> = self.selected_projects().iter().map(|p| self.group_of(p, settings)).collect();
        self.settings.update(cx, |s, cx| {
            s.update(cx, |s| {
                s.collapsed_project_groups.retain(|g| !groups.iter().any(|name| name.eq_ignore_ascii_case(g)))
            })
        });
        self.filter.clear();
        self.set_scope(ProjectScope::All, cx);
    }

    /// Enter in the filter (BB-PROJ-07): an exact name or display name, then one that starts with the query, then
    /// the first shown.
    pub fn best_match(&self, query: &str, cx: &App) -> Option<String> {
        let settings = &self.settings.read(cx).snapshot;
        let query = query.trim().to_lowercase();
        let items: Vec<&Project> = self
            .rows
            .iter()
            .filter_map(|r| if let Row::Item(i) = r { Some(&self.projects[*i]) } else { None })
            .collect();
        let names = |p: &Project| {
            let display = settings.project(p.key().as_str()).map(|s| s.display_name.to_lowercase()).unwrap_or_default();
            (p.name.to_lowercase(), display)
        };
        let hit = if query.is_empty() {
            items.first().copied()
        } else {
            items
                .iter()
                .copied()
                .find(|p| {
                    let (n, d) = names(p);
                    n == query || d == query
                })
                .or_else(|| {
                    items.iter().copied().find(|p| {
                        let (n, d) = names(p);
                        n.starts_with(&query) || (!d.is_empty() && d.starts_with(&query))
                    })
                })
                .or_else(|| items.first().copied())
        };
        hit.map(|p| p.key().as_str().to_string())
    }

    pub fn handle(&mut self, event: TreeEvent, cx: &mut Context<Self>) {
        match event {
            // A right-click selects the row first unless it's already selected, as a Windows tree does, so the menu acts
            // on what was clicked.
            TreeEvent::Context { index } => {
                let clicked = match self.rows.get(index) {
                    Some(Row::Item(i)) => Some(self.projects[*i].key()),
                    _ => None,
                };
                if let Some(key) = clicked
                    && !self.selected.contains(&key)
                {
                    self.select_key(key.as_str(), cx);
                }
            }
            TreeEvent::ToggleGroup { index } => {
                if let Some(Row::Header(group, _)) = self.rows.get(index).cloned() {
                    let group = group.as_str();
                    self.settings.update(cx, |s, cx| {
                        s.update(cx, |s| {
                            if let Some(pos) = s.collapsed_project_groups.iter().position(|g| g == group) {
                                s.collapsed_project_groups.remove(pos);
                            } else {
                                s.collapsed_project_groups.push(group.to_string());
                            }
                        })
                    });
                    self.rebuild_rows(cx);
                }
            }
            TreeEvent::Select { index, toggle, range } => {
                if self.locked.is_some() {
                    return;
                }
                let Some(Row::Item(i)) = self.rows.get(index).cloned() else { return };
                let key = self.projects[i].key();
                self.cursor = Some(key.clone());
                if toggle {
                    if let Some(pos) = self.selected.iter().position(|k| k == &key) {
                        self.selected.remove(pos);
                    } else {
                        self.selected.push(key.clone());
                    }
                    self.anchor = Some(key);
                } else if range && let Some(anchor) = self.anchor.clone() {
                    let order: Vec<ProjectKey> = self
                        .rows
                        .iter()
                        .filter_map(|r| if let Row::Item(i) = r { Some(self.projects[*i].key()) } else { None })
                        .collect();
                    let a = order.iter().position(|k| k == &anchor).unwrap_or(0);
                    let b = order.iter().position(|k| k == &key).unwrap_or(0);
                    self.selected = order[a.min(b)..=a.max(b)].to_vec();
                } else {
                    self.selected = vec![key.clone()];
                    self.anchor = Some(key);
                }
                // Keep tree order (BB-BATCH-05 builds in this order).
                let order: Vec<ProjectKey> = self
                    .rows
                    .iter()
                    .filter_map(|r| if let Row::Item(i) = r { Some(self.projects[*i].key()) } else { None })
                    .collect();
                self.selected.sort_by_key(|k| order.iter().position(|o| o == k).unwrap_or(usize::MAX));
                self.selection_changed(false, cx);
            }
            TreeEvent::Check { index, checked } => {
                if let Some(Row::Zone(i, z)) = self.rows.get(index).cloned()
                    && self.projects[i].kind == ProjectKind::Mod
                {
                    let project = &self.projects[i];
                    let key = project.key().as_str().to_string();
                    let all: Vec<String> = project.zones.iter().map(|z| z.name.clone()).collect();
                    let zone = project.zones[z].name.clone();
                    self.settings.update(cx, |s, cx| {
                        s.update_project(&key, cx, |p| {
                            let mut zones = p.checked_zones.clone().unwrap_or_else(|| all.clone());
                            zones.retain(|n| n != &zone);
                            if checked {
                                zones.push(zone.clone());
                            }
                            zones.sort_by_key(|n| all.iter().position(|a| a == n).unwrap_or(usize::MAX));
                            p.checked_zones = Some(zones);
                        })
                    });
                    // Ticking another mod's zone means building that mod: it becomes the selection.
                    let key = self.projects[i].key();
                    if self.locked.is_none() && !self.selected.contains(&key) {
                        self.selected = vec![key.clone()];
                        self.anchor = Some(key);
                        self.selection_changed(false, cx);
                    }
                }
            }
            TreeEvent::Activate { .. } => {}
        }
        cx.notify();
    }
}

fn cached_to_project(c: &bb_settings::CachedProject) -> Option<Project> {
    let kind = match c.project_type {
        ProjectTypeTag::Map => ProjectKind::Map,
        ProjectTypeTag::Mod => ProjectKind::Mod,
        _ => return None,
    };
    let zones = c
        .zone_files
        .iter()
        .map(|f| Zone {
            name: std::path::Path::new(f).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            file: PathBuf::from(f),
        })
        .collect();
    Some(Project { kind, name: c.name.clone(), path: PathBuf::from(&c.folder_path), zones })
}

fn project_to_cached(p: &Project, published: bool) -> bb_settings::CachedProject {
    bb_settings::CachedProject {
        name: p.name.clone(),
        folder_path: p.path.to_string_lossy().into_owned(),
        zone_file_path: p.zones.first().map(|z| z.file.to_string_lossy().into_owned()).unwrap_or_default(),
        project_type: if p.kind == ProjectKind::Map { ProjectTypeTag::Map } else { ProjectTypeTag::Mod },
        zone_files: p.zones.iter().map(|z| z.file.to_string_lossy().into_owned()).collect(),
        is_published: published,
        ..Default::default()
    }
}

/// A map's folded map, a mod's stacked layers: the tree and the steps column show the same pair.
pub(crate) fn icon(kind: ProjectKind) -> Icon {
    if kind == ProjectKind::Map { Icon::Map } else { Icon::Layers }
}

pub(crate) fn last_duration(ps: &bb_settings::ProjectSettings) -> Option<String> {
    ps.last_build_status.as_ref()?;
    let ms = u64::try_from(ps.last_build_duration_ms).ok()?;
    (ms > 0).then(|| bb_core::build::outcome::format_duration(ms))
}

/// The "Last build" cell from the saved result.
fn last_build_cell(ps: Option<&bb_settings::ProjectSettings>) -> Cell {
    let Some(ps) = ps else { return Cell::Status { text: "Not built".into(), intent: None } };
    let status = match &ps.last_build_status {
        None => return Cell::Status { text: "Not built".into(), intent: None },
        Some(status) => status,
    };
    let errors = ps.last_build_error_count;
    let warnings = ps.last_build_warning_count;
    let plural = |n: i32, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
    match status {
        BuildStatus::Failed | BuildStatus::PublishPrepFailed => {
            Cell::Status { text: "Failed".into(), intent: Some(Intent::Danger) }
        }
        BuildStatus::Cancelled | BuildStatus::PublishPrepCancelled => {
            Cell::Status { text: "Cancelled".into(), intent: None }
        }
        _ if errors > 0 => Cell::Status { text: plural(errors, "error").into(), intent: Some(Intent::Danger) },
        BuildStatus::CompletedWithErrors | BuildStatus::PublishPrepWithErrors => {
            Cell::Status { text: "With errors".into(), intent: Some(Intent::Danger) }
        }
        _ if warnings > 0 => Cell::Status { text: plural(warnings, "warning").into(), intent: Some(Intent::Caution) },
        _ => Cell::Status { text: "Succeeded".into(), intent: Some(Intent::Positive) },
    }
}

impl TreeSource for Projects {
    fn row_count(&self) -> usize {
        self.rows.len()
    }

    fn row(&self, index: usize, cx: &App) -> Option<TreeRow> {
        let settings = &self.settings.read(cx).snapshot;
        Some(match self.rows.get(index)? {
            Row::Header(group, count) => TreeRow::Header {
                label: group.clone().into(),
                count: *count,
                collapsed: self.filter.is_empty() && settings.collapsed_project_groups.iter().any(|g| g == group),
            },
            Row::Item(i) => {
                let p = &self.projects[*i];
                let ps = settings.project(p.key().as_str());
                let display = ps.map(|s| s.display_name.clone()).filter(|d| !d.is_empty() && d != &p.name);
                let key = p.key();
                let queued = self.queued.iter().any(|k| k == key.as_str());
                let cells = vec![
                    if self.published.contains(&key) {
                        Cell::Text { text: "Published".into(), fg: Fg::Muted, mono: false }
                    } else {
                        Cell::Empty
                    },
                    if queued {
                        Cell::Status { text: bb_core::build::batch::QUEUED.into(), intent: None }
                    } else {
                        last_build_cell(ps)
                    },
                    Cell::Text {
                        text: if queued { None } else { ps.and_then(last_duration) }
                            .unwrap_or_else(|| "—".into())
                            .into(),
                        fg: Fg::Muted,
                        mono: true,
                    },
                ];
                let selected = self.selected.contains(&key);
                let mut node = TreeNode::new(key.to_string(), p.name.clone())
                    .icon(icon(p.kind))
                    .selection_box(self.locked.clone())
                    .depth(0)
                    .favourite(ps.is_some_and(|s| s.is_favorite))
                    .selected(selected)
                    .cells(cells);
                node.subtitle = display.map(Into::into);
                TreeRow::Node(node)
            }
            Row::Zone(i, z) => {
                let p = &self.projects[*i];
                let zone = &p.zones[*z].name;
                let key = format!("{}:{}", p.key(), zone).into();
                let checked = settings
                    .project(p.key().as_str())
                    .and_then(|s| s.checked_zones.as_ref())
                    .is_none_or(|zones| zones.iter().any(|n| n == zone));
                // A mod that isn't being built keeps its ticks, dimmed, so they never read as part of this build.
                TreeRow::Check { key, label: zone.clone().into(), checked, quiet: !self.selected.contains(&p.key()) }
            }
        })
    }

    fn context_menu(&self, index: usize, cx: &App) -> Vec<MenuEntry> {
        match (self.rows.get(index), &self.menu) {
            (Some(Row::Item(i)), Some(menu)) => menu(&self.projects[*i], cx),
            _ => Vec::new(),
        }
    }
}
