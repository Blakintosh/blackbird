//! Dragon's `-progress` stream (BB-BUILD-10) and the status line it feeds (BB-BUILD-17).
//! Ported from `Services/LinkerProgress.cs` and `MainWindowViewModel.UpdateBuildActivityText`.

use serde_json::{Map, Value};

use super::text::{group_thousands, round_half_even};

/// Where a Dragon run is.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkerProgress {
    /// The whole run's estimated percent, 0-100.
    pub percent: f64,
    /// The zone's stage: "Converting assets".
    pub label: String,
    /// "zm_x (german)", "zm_x patch" or "zm_x".
    pub zone: String,
    pub zone_index: i32,
    pub zone_count: i32,
    pub done: i64,
    pub total: Option<i64>,
    pub eta_seconds: Option<f64>,
}

/// One thing the stream (or the build around it) reports.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkerEvent {
    Progress(LinkerProgress),
    /// The linker step is over: whatever it last reported no longer holds.
    StepEnded,
}

impl LinkerProgress {
    /// "41% · Converting assets 812 of 1,900 · zm_x (german) · 17s left"; parts with nothing to say are left out.
    pub fn describe(&self) -> String {
        #[allow(clippy::cast_possible_truncation)]
        let mut parts = vec![format!("{}%", self.percent.floor() as i64)];
        if !self.label.is_empty() {
            let mut step = self.label.clone();
            if self.done > 0 {
                match self.total {
                    Some(total) if self.done <= total => {
                        step.push_str(&format!(" {} of {}", group_thousands(self.done), group_thousands(total)));
                    }
                    _ => step.push_str(&format!(" {}", group_thousands(self.done))),
                }
            }
            parts.push(step);
        }
        if self.zone_count > 1 && !self.zone.is_empty() {
            parts.push(self.zone.clone());
        }
        if let Some(eta) = self.eta_seconds.filter(|e| (3.0..3600.0).contains(e)) {
            parts.push(format!("{} left", format_eta(eta)));
        }
        parts.join(" · ")
    }
}

fn format_eta(seconds: f64) -> String {
    let rounded = round_half_even(seconds);
    if rounded < 60 { format!("{rounded}s") } else { format!("{}:{:02}", rounded / 60, rounded % 60) }
}

/// Folds Dragon's JSON lines (`run`, `zone`, `progress`, `end`) into [`LinkerEvent`]s.
#[derive(Clone, Debug, PartialEq)]
pub struct ProgressParser {
    zone: String,
    zone_index: i32,
    zone_count: i32,
    last: Option<LinkerProgress>,
}

impl Default for ProgressParser {
    fn default() -> Self {
        ProgressParser { zone: String::new(), zone_index: 0, zone_count: 1, last: None }
    }
}

impl ProgressParser {
    /// The event a line amounts to, or None when it changed nothing worth showing (or isn't an event).
    pub fn apply(&mut self, line: &str) -> Option<LinkerEvent> {
        let root: Value = serde_json::from_str(line).ok()?;
        let root = root.as_object()?;
        // The C# reader faults on a non-string "event" and stops reporting; here such a line is ignored.
        match root.get("event")?.as_str()? {
            "run" => {
                self.zone_count = int(root, "zones").unwrap_or(1).max(1);
                None
            }
            "zone" => {
                let (name, language, unit) = (text(root, "zone"), text(root, "language"), text(root, "unit"));
                self.zone = if !language.is_empty() {
                    format!("{name} ({language})")
                } else if !unit.is_empty() {
                    format!("{name} {unit}")
                } else {
                    name
                };
                self.zone_index = int(root, "index").unwrap_or(0);
                self.zone_count = int(root, "count").unwrap_or(self.zone_count).max(1);
                None
            }
            "progress" => {
                let progress = LinkerProgress {
                    percent: number(root, "pct").unwrap_or(0.0).clamp(0.0, 100.0),
                    label: text(root, "label"),
                    zone: self.zone.clone(),
                    zone_index: self.zone_index,
                    zone_count: self.zone_count,
                    done: long(root, "done").unwrap_or(0),
                    total: long(root, "total"),
                    eta_seconds: number(root, "eta"),
                };
                self.last = Some(progress.clone());
                Some(LinkerEvent::Progress(progress))
            }
            "end" => {
                let base = self.last.clone().unwrap_or(LinkerProgress {
                    percent: 0.0,
                    label: String::new(),
                    zone: self.zone.clone(),
                    zone_index: self.zone_index,
                    zone_count: self.zone_count,
                    done: 0,
                    total: None,
                    eta_seconds: None,
                });
                let end = LinkerProgress {
                    percent: 100.0,
                    label: String::new(),
                    done: 0,
                    total: None,
                    eta_seconds: None,
                    ..base
                };
                self.last = Some(end.clone());
                Some(LinkerEvent::Progress(end))
            }
            _ => None,
        }
    }
}

fn text(o: &Map<String, Value>, name: &str) -> String {
    o.get(name).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn number(o: &Map<String, Value>, name: &str) -> Option<f64> {
    o.get(name).and_then(Value::as_f64)
}

fn long(o: &Map<String, Value>, name: &str) -> Option<i64> {
    o.get(name).and_then(Value::as_i64)
}

fn int(o: &Map<String, Value>, name: &str) -> Option<i32> {
    long(o, name).map(|n| i32::try_from(n.clamp(0, i64::from(i32::MAX))).unwrap_or(i32::MAX))
}

/// The build's elapsed time on the status line: "0:42", or "1:02:03" from an hour.
pub fn format_elapsed(elapsed_ms: u64) -> String {
    let total = elapsed_ms / 1000;
    let (h, m, s) = (total / 3600 % 24, total / 60 % 60, total % 60);
    if elapsed_ms >= 3_600_000 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// Which project of how many a batch is building, for its status line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BatchPosition<'a> {
    /// 1-based.
    pub index: usize,
    pub count: usize,
    pub project: &'a str,
}

/// The status line while a build runs: "Building · 41% · Converting assets 812 of 1,900 · zm_x (german) ·
/// 17s left · 0:42", or "Cancelling · 0:42". A batch of more than one names its project:
/// "Building 2 of 3 · zm_cascade · 41% · … · 0:42" (BB-BATCH-08).
pub fn activity_text(
    cancelling: bool,
    progress: Option<&LinkerProgress>,
    elapsed_ms: u64,
    batch: Option<BatchPosition<'_>>,
) -> String {
    let mut head = if cancelling { "Cancelling".to_string() } else { "Building".to_string() };
    if let Some(b) = batch.filter(|b| b.count > 1) {
        head = format!("{head} {} of {} · {}", b.index, b.count, b.project);
    }
    let elapsed = format_elapsed(elapsed_ms);
    match progress {
        Some(p) if !cancelling => format!("{head} · {} · {elapsed}", p.describe()),
        _ => format!("{head} · {elapsed}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(lines: &[&str]) -> Vec<LinkerEvent> {
        let mut parser = ProgressParser::default();
        lines.iter().filter_map(|l| parser.apply(l)).collect()
    }

    fn progress(event: &LinkerEvent) -> &LinkerProgress {
        match event {
            LinkerEvent::Progress(p) => p,
            LinkerEvent::StepEnded => unreachable!(),
        }
    }

    #[test]
    fn bb_build_17_status_line_matches_the_csharp_format() {
        let events = feed(&[
            r#"{"event":"run","zones":2}"#,
            r#"{"event":"zone","zone":"zm_x","language":"german","index":1,"count":2}"#,
            r#"{"event":"progress","pct":41.7,"label":"Converting assets","done":812,"total":1900,"eta":16.6}"#,
        ]);
        assert_eq!(events.len(), 1);
        let p = progress(&events[0]);
        assert_eq!(p.describe(), "41% · Converting assets 812 of 1,900 · zm_x (german) · 17s left");
        assert_eq!(
            activity_text(false, Some(p), 42_000, None),
            "Building · 41% · Converting assets 812 of 1,900 · zm_x (german) · 17s left · 0:42"
        );
        assert_eq!(activity_text(true, Some(p), 42_000, None), "Cancelling · 0:42");
        assert_eq!(activity_text(false, None, 3_723_000, None), "Building · 1:02:03");
        let batch = BatchPosition { index: 2, count: 3, project: "zm_cascade" };
        assert_eq!(
            activity_text(false, Some(p), 42_000, Some(batch)),
            "Building 2 of 3 · zm_cascade · 41% · Converting assets 812 of 1,900 · zm_x (german) · 17s left · 0:42"
        );
        assert_eq!(
            activity_text(false, None, 5_000, Some(BatchPosition { index: 1, count: 1, project: "x" })),
            "Building · 0:05"
        );
    }

    #[test]
    fn bb_build_10_progress_lines() {
        // One zone: no zone part; done beyond total: no "of"; ETA outside [3, 3600): left out; ETA a minute or more.
        let events = feed(&[
            r#"{"event":"zone","zone":"zm_x","unit":"patch"}"#,
            r#"{"event":"progress","pct":150,"label":"Writing","done":5,"total":4,"eta":2.9}"#,
            r#"{"event":"progress","pct":-3,"label":"Writing","done":1234,"eta":75.5}"#,
            r#"{"event":"progress","pct":10,"label":"","done":3,"eta":3600}"#,
            "not json",
            r#"{"event":7}"#,
            r#"{"event":"mystery"}"#,
            r#"{"event":"end"}"#,
        ]);
        assert_eq!(events.len(), 4);
        assert_eq!(progress(&events[0]).describe(), "100% · Writing 5");
        assert_eq!(progress(&events[1]).describe(), "0% · Writing 1,234 · 1:16 left");
        assert_eq!(progress(&events[2]).describe(), "10%");
        let end = progress(&events[3]);
        assert_eq!(end.percent, 100.0);
        assert_eq!(end.zone, "zm_x patch");
        assert_eq!(end.describe(), "100%");
        // An end with nothing before it starts from the zone it knows.
        let only_end = feed(&[r#"{"event":"zone","zone":"z","index":2,"count":3}"#, r#"{"event":"end"}"#]);
        let p = progress(&only_end[0]);
        assert_eq!((p.zone.as_str(), p.zone_index, p.zone_count), ("z", 2, 3));
        assert_eq!(p.describe(), "100% · z");
    }

    #[test]
    fn bb_build_17_elapsed_format() {
        assert_eq!(format_elapsed(0), "0:00");
        assert_eq!(format_elapsed(59_999), "0:59");
        assert_eq!(format_elapsed(600_000), "10:00");
        assert_eq!(format_elapsed(3_600_000), "1:00:00");
    }
}
