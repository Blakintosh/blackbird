//! The wire format between the `chase` CLI and the in-app probe: one JSON object per line each way.

use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "verb", rename_all = "snake_case")]
pub enum Request {
    /// The semantic tree: every observed element.
    Tree,
    /// Render the window (or one element) to a PNG at `out`.
    Shot {
        selector: Option<String>,
        out: String,
    },
    Click {
        selector: String,
        /// A right click (context menus).
        #[serde(default)]
        right: bool,
    },
    /// Move the pointer to the element's centre without pressing (hover states, menu bars).
    Hover {
        selector: String,
    },
    /// Press at `from` (an element's centre, or `x,y` in window pixels), move by `by` in steps, release.
    Drag {
        from: String,
        by: [f32; 2],
    },
    /// A keystroke in GPUI syntax, e.g. `ctrl-b`, `escape`.
    Key {
        keys: String,
    },
    /// Typed text, one keystroke per character.
    Type {
        text: String,
    },
    /// Host-defined settings, e.g. `theme slate`, `story button/kinds`.
    Set {
        key: String,
        value: String,
    },
    /// Returns after the next frame has been drawn.
    Wait,
    /// Every element matching `selector`, as a JSON array of `Node`s (hidden ones included; check `visible`).
    Query {
        selector: String,
    },
    /// Where the pointer is and the innermost element under it.
    Pointer,
    /// Closes the app (its quit hooks run, as for a normal close).
    Quit,
    /// Scrolls `steps` times by `delta` px over `selector` (or the window centre) and times each frame on the UI
    /// thread: input dispatch, then layout and paint (`Window::draw`), then present.
    /// Scroll `selector` `steps` times by `delta`, or with `keys`, press them in turn; time each dispatch and draw.
    Perf { selector: Option<String>, steps: u32, delta: f32, #[serde(default)] keys: Option<String> },
    /// One wheel scroll of `delta` px (positive scrolls down) over `selector` or the window centre.
    Scroll { selector: Option<String>, delta: f32 },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Response {
    Ok { text: String },
    Err { message: String },
}

/// One node of the semantic tree.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Node {
    /// Element ids from the root, joined with `/`.
    pub path: String,
    pub role: Option<String>,
    pub label: Option<String>,
    pub value: Option<String>,
    pub states: Vec<String>,
    pub bounds: [f32; 4],
    pub visible: bool,
}

impl Node {
    /// `#id` matches the last path segment, `#log/scrollbar` the last segments; `"text"` matches the label;
    /// `role:button "Build"` both.
    pub fn matches(&self, selector: &str) -> bool {
        let selector = selector.trim();
        if let Some(id) = selector.strip_prefix('#') {
            return self.path == id || self.path.ends_with(&format!("/{id}"));
        }
        let (role, label) = match selector.strip_prefix("role:") {
            Some(rest) => {
                let mut parts = rest.splitn(2, ' ');
                (parts.next(), parts.next())
            }
            None => (None, Some(selector)),
        };
        let role_ok = role.is_none_or(|r| self.role.as_deref().is_some_and(|mine| mine.eq_ignore_ascii_case(r)));
        let label_ok = label.map(|l| l.trim().trim_matches('"')).is_none_or(|l| self.label.as_deref() == Some(l));
        role_ok && label_ok
    }

    /// One line per node, sized for agent context.
    pub fn line(&self) -> String {
        let mut s = self.path.clone();
        if let Some(role) = &self.role {
            s = format!("{role} {s}");
        }
        if let Some(label) = &self.label {
            s.push_str(&format!(" \"{label}\""));
        }
        if let Some(value) = &self.value {
            s.push_str(&format!(" = {value:?}"));
        }
        if !self.states.is_empty() {
            s.push_str(&format!(" [{}]", self.states.join(", ")));
        }
        let [x, y, w, h] = self.bounds;
        s.push_str(&format!(" ({x:.0},{y:.0} {w:.0}×{h:.0})"));
        if !self.visible {
            s.push_str(" hidden");
        }
        s
    }
}

/// How a running probe is reached; it announces itself in `sessions_dir()/<pid>.json`.
#[derive(Debug, Serialize, Deserialize)]
pub struct Session {
    pub pid: u32,
    pub port: u16,
    pub target: String,
}

/// Where probes announce themselves: `chase-sessions` beside the running exe. The app, the story host and the
/// `chase` CLI of one build share a folder (`target/debug`, `target/perf/release`), so a build only ever talks to
/// its own apps, and two worktrees or two agents never pick up each other's session. `CHASE_SESSIONS` overrides it.
pub fn sessions_dir() -> std::path::PathBuf {
    if let Some(dir) = std::env::var_os("CHASE_SESSIONS") {
        return dir.into();
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("chase-sessions")))
        .unwrap_or_else(|| std::env::temp_dir().join("chase"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node() -> Node {
        Node {
            path: "root/toolbar/build".into(),
            role: Some("Button".into()),
            label: Some("Build".into()),
            value: None,
            states: vec![],
            bounds: [0., 0., 10., 10.],
            visible: true,
        }
    }

    #[test]
    fn selectors_match_by_id_label_and_role() {
        let n = node();
        assert!(n.matches("#build"));
        assert!(n.matches("\"Build\""));
        assert!(n.matches("Build"));
        assert!(n.matches("role:button \"Build\""));
        assert!(n.matches("role:button"));
        assert!(!n.matches("role:checkbox \"Build\""));
        assert!(!n.matches("#run"));
        assert!(n.matches("#toolbar/build"));
        assert!(!n.matches("#bar/build"));
    }
}
