//! The Run map picker (BB-RUNMAP-02/04): the main menu, the user's maps, then Treyarch's maps of the mod's
//! modes. Other modes stay out of the list until a search reaches them. Rebuilt each time it opens.

use super::{MapFiles, MapMode, exists, looks_like_map_name, mode_of, title_of};
use crate::build::text::{Stamp, cmp_ignore_case, contains_ignore_case, eq_ignore_case};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowKind {
    Header,
    MainMenu,
    Map,
    UseTyped,
}

/// One line of the picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub kind: RowKind,
    /// What `+devmap` gets; "" for the main menu, None for a heading.
    pub code_name: Option<String>,
    pub title: String,
    /// The title is the code name itself (set in the mono face).
    pub is_title_code: bool,
    /// The code name under a title that isn't it.
    pub code_line: String,
    pub note: String,
    pub selectable: bool,
    pub disabled_reason: Option<String>,
    pub is_current: bool,
}

impl Row {
    pub fn is_item(&self) -> bool {
        self.kind != RowKind::Header
    }

    /// The second line's note follows the code name after a middle dot.
    pub fn note_text(&self) -> String {
        if !self.code_line.is_empty() && !self.note.is_empty() {
            format!("· {}", self.note)
        } else {
            self.note.clone()
        }
    }

    fn header(title: String) -> Row {
        Row {
            kind: RowKind::Header,
            code_name: None,
            title,
            is_title_code: false,
            code_line: String::new(),
            note: String::new(),
            selectable: false,
            disabled_reason: None,
            is_current: false,
        }
    }
}

/// A map project, as the picker lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserMap {
    pub name: String,
    pub display_name: String,
    /// The local write time of `usermaps\<map>\zone\<map>.ff`, or None when it hasn't been built.
    pub built: Option<Stamp>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Candidate {
    code_name: String,
    title: Option<String>,
    mode: Option<MapMode>,
    is_user_map: bool,
    note: String,
    disabled_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picker {
    maps: Vec<Candidate>,
    modes: Vec<MapMode>,
    current: String,
    game_path: String,
}

impl Picker {
    /// Fills the picker for one mod: its modes ([`super::modes_of`]), the user's maps and the saved run map.
    pub fn load(game_path: &str, modes: Vec<MapMode>, user_maps: &[UserMap], current: &str) -> Self {
        let mut maps: Vec<Candidate> = user_maps
            .iter()
            .map(|m| {
                let title = (m.display_name != m.name).then(|| m.display_name.clone());
                let (note, disabled_reason) = match m.built {
                    Some(stamp) => (format!("Built {}", stamp.day_month()), None),
                    None => (
                        "Not built".to_string(),
                        Some(format!("{} hasn't been built. Build it once to run into it.", m.name)),
                    ),
                };
                Candidate {
                    code_name: m.name.clone(),
                    title,
                    mode: mode_of(&m.name),
                    is_user_map: true,
                    note,
                    disabled_reason,
                }
            })
            .collect();
        maps.extend(super::built_in().map(|name| Candidate {
            code_name: name.to_string(),
            title: title_of(name).map(str::to_string),
            mode: mode_of(name),
            is_user_map: false,
            note: String::new(),
            disabled_reason: None,
        }));
        maps.sort_by(|a, b| {
            cmp_ignore_case(a.title.as_deref().unwrap_or(&a.code_name), b.title.as_deref().unwrap_or(&b.code_name))
        });
        Picker { maps, modes, current: current.to_string(), game_path: game_path.to_string() }
    }

    /// "Zombies maps · type to search every mode", or "Type to search maps" for a mod of both modes.
    pub fn footer_text(&self) -> String {
        match self.modes.as_slice() {
            [only] => format!("{} maps · type to search every mode", only.label()),
            _ => "Type to search maps".to_string(),
        }
    }

    pub fn empty_text(query: &str) -> String {
        format!("No map matches “{}”. Map names start with zm_ or mp_.", query.trim())
    }

    /// The rows for a search (`files` answers whether a typed name exists).
    pub fn rows(&self, query: &str, files: &dyn MapFiles) -> Vec<Row> {
        let query = query.trim();
        let matches = |m: &Candidate| {
            query.is_empty()
                || contains_ignore_case(&m.code_name, query)
                || m.title.as_deref().is_some_and(|t| contains_ignore_case(t, query))
        };
        let in_mode = |m: &Candidate| m.mode.is_none_or(|mode| self.modes.contains(&mode));
        let mut rows = Vec::new();
        if query.is_empty() || contains_ignore_case("main menu", query) {
            rows.push(Row {
                kind: RowKind::MainMenu,
                code_name: Some(String::new()),
                title: "Main menu".into(),
                is_title_code: false,
                code_line: String::new(),
                note: "Loads the mod, no map".into(),
                selectable: true,
                disabled_reason: None,
                is_current: self.current.is_empty(),
            });
        }
        self.add_group(
            &mut rows,
            "Your maps".into(),
            self.maps.iter().filter(|m| m.is_user_map && in_mode(m) && matches(m)),
        );
        for mode in &self.modes {
            self.add_group(
                &mut rows,
                mode.label().into(),
                self.maps.iter().filter(|m| !m.is_user_map && m.mode == Some(*mode) && matches(m)),
            );
        }
        if !query.is_empty() {
            for mode in [MapMode::Zombies, MapMode::Multiplayer].into_iter().filter(|m| !self.modes.contains(m)) {
                let heading = format!("{} · other mode", mode.label());
                self.add_group(&mut rows, heading, self.maps.iter().filter(|m| m.mode == Some(mode) && matches(m)));
            }
            if looks_like_map_name(query) && !self.maps.iter().any(|m| eq_ignore_case(&m.code_name, query)) {
                let name = query.to_lowercase();
                let found = exists(&self.game_path, &name, files);
                rows.push(Row {
                    kind: RowKind::UseTyped,
                    code_name: Some(name.clone()),
                    title: format!("Use {name}"),
                    is_title_code: false,
                    code_line: String::new(),
                    // The C# note says "zone folder" even when the map was found in usermaps.
                    note: if found {
                        "Found in the game's zone folder"
                    } else {
                        "Not in usermaps or the game's zone folder"
                    }
                    .into(),
                    selectable: found,
                    disabled_reason: (!found).then(|| format!("The game has no map named {name}.")),
                    is_current: eq_ignore_case(&name, &self.current),
                });
            }
        }
        rows
    }

    fn add_group<'a>(&self, rows: &mut Vec<Row>, heading: String, maps: impl Iterator<Item = &'a Candidate>) {
        let items: Vec<Row> = maps
            .map(|m| Row {
                kind: RowKind::Map,
                code_name: Some(m.code_name.clone()),
                title: m.title.clone().unwrap_or_else(|| m.code_name.clone()),
                is_title_code: m.title.is_none(),
                code_line: if m.title.is_none() { String::new() } else { m.code_name.clone() },
                note: m.note.clone(),
                selectable: m.disabled_reason.is_none(),
                disabled_reason: m.disabled_reason.clone(),
                is_current: eq_ignore_case(&m.code_name, &self.current),
            })
            .collect();
        if items.is_empty() {
            return;
        }
        rows.push(Row::header(heading));
        rows.extend(items);
    }
}

/// The highlighted row after a rebuild: with no query the current map (if it can run) or the first row; with
/// a query the first item that can run.
pub fn initial_selection(rows: &[Row], query: &str) -> Option<usize> {
    if query.trim().is_empty() {
        rows.iter().position(|r| r.is_current && r.selectable).or(if rows.is_empty() { None } else { Some(0) })
    } else {
        first_selectable(rows)
    }
}

fn first_selectable(rows: &[Row]) -> Option<usize> {
    rows.iter().position(|r| r.is_item() && r.selectable)
}

/// What Enter in the search picks: the highlighted row with no query, else the first item that can run.
pub fn best_match(rows: &[Row], query: &str, highlighted: Option<usize>) -> Option<usize> {
    if query.trim().is_empty() { highlighted } else { first_selectable(rows) }
}

/// The run map a committed row sets, or None for a heading or a map that can't run.
pub fn commit(row: Option<&Row>) -> Option<String> {
    row.filter(|r| r.is_item() && r.selectable).and_then(|r| r.code_name.clone())
}
