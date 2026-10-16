//! `chase run`: scenario files, so a check made once stays as a regression test. One step per line:
//!
//! ```text
//! # Opening a menu, then pointing at its neighbour, opens the neighbour.
//! click role:button "File"
//! expect "New map or mod…"
//! hover role:button "Edit"
//! expect "Copy log"
//! expect no "New map or mod…"
//! key escape
//! expect no "Copy log"
//! mark role:log
//! drag 0 60 #split-reach-above
//! expect role:log | moved 0 60
//! expect #scrollbar | value ~ of
//! ```
//!
//! Actions: `click`, `right`, `hover`, `key`, `type`, `scroll <px> [sel]`, `drag <dx> <dy> <sel|x,y>`,
//! `set <key> <value>`, `wait [ms]`, `mark <sel>` (remembers bounds for `moved`), `timeout <ms>`, and
//! `shot <name>` (the window, into `--shots <dir>`, for `chase diff`).
//! Checks: `expect <sel>` (a visible match), `expect no <sel>`, `expect named <sel>` (every visible match has an
//! accessible name), and `expect <sel> | <clause>` where the clause is
//! a state (`focused`, `selected`, `checked`, `expanded`, `disabled`), `value ~ <text>` (contains),
//! `value ^= <text>` (starts with), `value = <text>`, or `moved <dx> <dy>` since its `mark` (within 1.5 px).
//! `not` before any clause inverts it: `expect #log/scrollbar | not value = fits`. Checks retry until they
//! hold or the timeout (3 s by default) runs out, so a scenario never sleeps for animations.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow, bail};
use chase::protocol::{Node, Request};

/// Runs every file in order against the current session. Stops a file at its first failing step.
pub fn run(files: &[String], shots: Option<&Path>, send: &dyn Fn(Request) -> anyhow::Result<String>) -> anyhow::Result<String> {
    if files.is_empty() {
        bail!("usage: chase run <scenario.chase>…");
    }
    let mut report = Vec::new();
    let mut failed = 0;
    for file in files {
        let text = std::fs::read_to_string(file).with_context(|| format!("reading {file}"))?;
        match run_one(&text, shots, send) {
            Ok(steps) => report.push(format!("PASS {file} ({steps} steps)")),
            Err(error) => {
                failed += 1;
                report.push(format!("FAIL {file}:{error:#}"));
            }
        }
    }
    let summary = format!("{} passed, {failed} failed", files.len() - failed);
    report.push(summary);
    if failed > 0 {
        bail!("{}", report.join("\n"));
    }
    Ok(report.join("\n"))
}

fn run_one(text: &str, shots: Option<&Path>, send: &dyn Fn(Request) -> anyhow::Result<String>) -> anyhow::Result<usize> {
    let mut marks: HashMap<String, [f32; 4]> = HashMap::new();
    let mut timeout = Duration::from_secs(3);
    let mut steps = 0;
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        steps += 1;
        step(line, &mut marks, &mut timeout, shots, send).map_err(|e| anyhow!("{}: {line}\n    {e:#}", n + 1))?;
    }
    Ok(steps)
}

fn step(
    line: &str,
    marks: &mut HashMap<String, [f32; 4]>,
    timeout: &mut Duration,
    shots: Option<&Path>,
    send: &dyn Fn(Request) -> anyhow::Result<String>,
) -> anyhow::Result<()> {
    let (verb, rest) = line.split_once(' ').map_or((line, ""), |(v, r)| (v, r.trim()));
    let action = |request: Request| -> anyhow::Result<()> {
        send(request)?;
        send(Request::Wait)?;
        Ok(())
    };
    match verb {
        "click" => action(Request::Click { selector: rest.into(), right: false }),
        "right" => action(Request::Click { selector: rest.into(), right: true }),
        "hover" => action(Request::Hover { selector: rest.into() }),
        "key" => action(Request::Key { keys: rest.into() }),
        "type" => action(Request::Type { text: rest.into() }),
        "scroll" => {
            let (delta, selector) = rest.split_once(' ').map_or((rest, None), |(d, s)| (d, Some(s.to_string())));
            action(Request::Scroll { selector, delta: delta.parse().context("scroll <px> [selector]")? })
        }
        "drag" => {
            let mut parts = rest.splitn(3, ' ');
            let (dx, dy, from) = (parts.next(), parts.next(), parts.next());
            let (Some(dx), Some(dy), Some(from)) = (dx, dy, from) else { bail!("drag <dx> <dy> <selector|x,y>") };
            action(Request::Drag { from: from.into(), by: [dx.parse().context("dx")?, dy.parse().context("dy")?] })
        }
        "set" => {
            let (key, value) = rest.split_once(' ').context("set <key> <value>")?;
            action(Request::Set { key: key.into(), value: value.into() })
        }
        "wait" => {
            send(Request::Wait)?;
            if !rest.is_empty() {
                std::thread::sleep(Duration::from_millis(rest.parse().context("wait [ms]")?));
            }
            Ok(())
        }
        "timeout" => {
            *timeout = Duration::from_millis(rest.parse().context("timeout <ms>")?);
            Ok(())
        }
        "mark" => {
            let found = visible(rest, send)?;
            marks.insert(rest.to_string(), the_one(&found, rest)?.bounds);
            Ok(())
        }
        "expect" => expect(rest, marks, *timeout, send),
        "shot" => {
            if rest.is_empty() || !rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                bail!("shot <name>, letters, digits, - and _");
            }
            let dir = shots.map_or_else(|| PathBuf::from("target/chase/shots"), Path::to_path_buf);
            let out = dir.join(format!("{rest}.png"));
            send(Request::Shot { selector: None, out: out.to_string_lossy().into_owned() })?;
            Ok(())
        }
        _ => bail!("unknown step `{verb}`"),
    }
}

/// A check, retried until it holds or `timeout` runs out. The error is the last reason it didn't hold.
fn expect(
    rest: &str,
    marks: &HashMap<String, [f32; 4]>,
    timeout: Duration,
    send: &dyn Fn(Request) -> anyhow::Result<String>,
) -> anyhow::Result<()> {
    let started = Instant::now();
    loop {
        let outcome = check(rest, marks, send);
        match outcome {
            Ok(()) => return Ok(()),
            Err(error) if started.elapsed() >= timeout => return Err(error),
            Err(_) => std::thread::sleep(Duration::from_millis(80)),
        }
    }
}

fn check(rest: &str, marks: &HashMap<String, [f32; 4]>, send: &dyn Fn(Request) -> anyhow::Result<String>) -> anyhow::Result<()> {
    if let Some(selector) = rest.strip_prefix("named ") {
        let found = visible(selector, send)?;
        let unnamed: Vec<String> = found.iter().filter(|n| n.label.as_deref().is_none_or(str::is_empty)).map(Node::line).collect();
        return if unnamed.is_empty() {
            Ok(())
        } else {
            Err(anyhow!("{} without an accessible name:
      {}", unnamed.len(), unnamed.join("
      ")))
        };
    }
    if let Some(selector) = rest.strip_prefix("no ") {
        let found = visible(selector, send)?;
        return match found.first() {
            None => Ok(()),
            Some(node) => Err(anyhow!("still showing: {}", node.line())),
        };
    }
    let (selector, clause) = match rest.split_once(" | ") {
        Some((s, c)) => (s.trim(), Some(c.trim())),
        None => (rest, None),
    };
    let found = visible(selector, send)?;
    let Some(clause) = clause else {
        return if found.is_empty() { Err(anyhow!("nothing visible matches {selector}")) } else { Ok(()) };
    };
    let node = the_one(&found, selector)?;
    let (negated, clause) = match clause.strip_prefix("not ") {
        Some(inner) => (true, inner.trim()),
        None => (false, clause),
    };
    let (holds, seen) = clause_holds(node, clause, marks.get(selector), selector)?;
    match (holds, negated) {
        (true, false) | (false, true) => Ok(()),
        _ => Err(anyhow!("wanted {}{clause}, but {seen}", if negated { "not " } else { "" })),
    }
}

/// Whether `clause` holds for `node`, and what was actually there (for the failure message).
fn clause_holds(node: &Node, clause: &str, mark: Option<&[f32; 4]>, selector: &str) -> anyhow::Result<(bool, String)> {
    let value = node.value.clone().unwrap_or_default();
    let seen_value = format!("the value is {:?}", node.value);
    if let Some(text) = clause.strip_prefix("value ~ ") {
        return Ok((value.contains(text), seen_value));
    }
    if let Some(text) = clause.strip_prefix("value ^= ") {
        return Ok((value.starts_with(text), seen_value));
    }
    if let Some(text) = clause.strip_prefix("value = ") {
        return Ok((value == text, seen_value));
    }
    if clause == "value =" {
        return Ok((value.is_empty(), seen_value));
    }
    if let Some(by) = clause.strip_prefix("moved ") {
        let mut parts = by.split_whitespace().map(str::parse::<f32>);
        let (Some(Ok(dx)), Some(Ok(dy))) = (parts.next(), parts.next()) else { bail!("moved <dx> <dy>") };
        let before = mark.with_context(|| format!("no `mark {selector}` before this"))?;
        let (mx, my) = (node.bounds[0] - before[0], node.bounds[1] - before[1]);
        return Ok(((mx - dx).abs() <= 1.5 && (my - dy).abs() <= 1.5, format!("it moved {mx:.1} {my:.1}")));
    }
    if ["focused", "selected", "checked", "expanded", "disabled"].contains(&clause) {
        let has = node.states.iter().any(|s| s == clause);
        return Ok((has, format!("its states are [{}]", node.states.join(", "))));
    }
    bail!("unknown check `{clause}`")
}

fn visible(selector: &str, send: &dyn Fn(Request) -> anyhow::Result<String>) -> anyhow::Result<Vec<Node>> {
    let json = send(Request::Query { selector: selector.into() })?;
    let nodes: Vec<Node> = serde_json::from_str(&json).context("reading the probe's nodes")?;
    Ok(nodes.into_iter().filter(|n| n.visible).collect())
}

fn the_one<'a>(found: &'a [Node], selector: &str) -> anyhow::Result<&'a Node> {
    match found {
        [node] => Ok(node),
        [] => Err(anyhow!("nothing visible matches {selector}")),
        many => Err(anyhow!(
            "{selector} matches {} visible elements; narrow it:\n{}",
            many.len(),
            many.iter().map(|n| format!("      {}", n.line())).collect::<Vec<_>>().join("\n")
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(value: &str, states: &[&str], y: f32) -> Node {
        Node {
            path: "log/scrollbar".into(),
            role: Some("ScrollBar".into()),
            label: None,
            value: Some(value.into()),
            states: states.iter().map(|s| s.to_string()).collect(),
            bounds: [0., y, 10., 100.],
            visible: true,
        }
    }

    #[test]
    fn value_clauses() {
        let n = node("120 of 840 px", &[], 0.);
        assert!(clause_holds(&n, "value ~ of 840", None, "#s").unwrap().0);
        assert!(clause_holds(&n, "value ^= 120", None, "#s").unwrap().0);
        assert!(!clause_holds(&n, "value ^= 0 of", None, "#s").unwrap().0);
        assert!(!clause_holds(&n, "value = fits", None, "#s").unwrap().0);
    }

    #[test]
    fn states_and_movement() {
        let n = node("fits", &["focused"], 60.);
        assert!(clause_holds(&n, "focused", None, "#s").unwrap().0);
        assert!(!clause_holds(&n, "checked", None, "#s").unwrap().0);
        assert!(clause_holds(&n, "moved 0 60", Some(&[0., 0., 10., 100.]), "#s").unwrap().0);
        assert!(clause_holds(&n, "moved 0 61", Some(&[0., 0., 10., 100.]), "#s").unwrap().0);
        assert!(!clause_holds(&n, "moved 0 40", Some(&[0., 0., 10., 100.]), "#s").unwrap().0);
        assert!(clause_holds(&n, "moved 0 60", None, "#s").is_err(), "moved needs a mark");
        assert!(clause_holds(&n, "wobbly", None, "#s").is_err(), "unknown clauses are errors, not passes");
    }
}
