//! The log the main window shows: one `LogStore` per project, loaded off the UI thread (BB-LOG-*).

use crate::guard::GuardedSpawn as _;
use bb_core::log::{Filter, LogColor, LogStore, Severity};
use bb_services::settings::Clock as _;
use titanium::prelude::*;

pub struct LogModel {
    pub store: LogStore,
    pub place: LogPlace,
    /// Where the whole log was when a filter took over, for when it goes. None: its end.
    unfiltered: Option<LogMark>,
    /// The filter a line was opened from, and that line, for Esc to go back to.
    matches: Option<(Filter, usize)>,
    /// True while a saved log is being read, so the view stays blank instead of showing the empty state.
    pub loading: bool,
    load: Option<Task<()>>,
    /// How long each saved-log switch took, selection to log swapped in (ms), for `chase set stats switch`.
    pub switch_ms: Vec<u64>,
}

impl LogModel {
    pub fn new() -> Self {
        LogModel {
            store: LogStore::new(),
            place: LogPlace::default(),
            unfiltered: None,
            matches: None,
            loading: false,
            load: None,
            switch_ms: Vec::new(),
        }
    }

    /// Loads `key`'s saved log in the background and swaps it in (BB-LOG-08). Replacing the task cancels a
    /// load that's still running, so a stale log can't overwrite a newer selection.
    pub fn load_saved(&mut self, key: Option<String>, cx: &mut Context<Self>) {
        self.loading = key.is_some();
        self.matches = None;
        let filter = self.store.filter().clone();
        self.store = LogStore::new();
        self.set_filter(filter);
        let Some(key) = key else {
            self.load = None;
            cx.notify();
            return;
        };
        let started = bb_services::settings::SystemClock.now();
        // Behind any save still queued for it.
        let parse = cx.guarded_spawn(bb_services::writes::after_saves(move || {
            LogStore::from_text(
                &bb_services::logs::read_saved_log(&bb_services::logs::data_dir(), &key).unwrap_or_default(),
            )
        }));
        self.load = Some(cx.spawn(async move |this, cx| {
            let store = parse.await;
            this.update(cx, |this, cx| {
                // The filter as it is now: it may have changed while the log was read.
                let filter = this.store.filter().clone();
                this.store = store;
                this.set_filter(filter);
                this.unfiltered = None;
                this.loading = false;
                let took = bb_services::settings::SystemClock.now().duration_since(started).unwrap_or_default();
                this.switch_ms.push(u64::try_from(took.as_millis()).unwrap_or(u64::MAX));
                this.place.to_end();
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Empties the log for a new build. The search stays; showing only the last build's errors doesn't.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        let filter = Filter { severity: Severity::All, ..self.store.filter().clone() };
        self.store = LogStore::new();
        self.set_filter(filter);
        self.unfiltered = None;
        self.place.to_end();
        self.loading = false;
        self.load = None;
        self.matches = None;
        cx.notify();
    }

    /// Appends streamed output; follows the tail only while the view is already at the bottom (BB-LOG-06).
    pub fn append(&mut self, chunk: &str, cx: &mut Context<Self>) {
        self.place.grew();
        self.store.append(chunk);
        cx.notify();
    }

    /// Shows the lines `filter` lets through. Without one, the log is back where it was before the first.
    fn set_filter(&mut self, filter: Filter) {
        let (was, is) = (self.is_filtered(), filter != Filter::default());
        if !was && is {
            self.unfiltered = Some(self.place.mark());
        }
        self.place.refiltered();
        self.store.set_filter(filter);
        if was && !is {
            match self.unfiltered.take() {
                Some(mark) => self.place.back_to(mark),
                None => self.place.to_end(),
            }
        }
    }

    pub fn toggle_severity(&mut self, severity: Severity, cx: &mut Context<Self>) {
        let mut filter = self.store.filter().clone();
        filter.severity = if filter.severity == severity { Severity::All } else { severity };
        self.matches = None;
        self.set_filter(filter);
        cx.notify();
    }

    /// Shows every line again, with the 1-based `line` in the middle. [`Self::back_to_matches`] undoes it.
    pub fn show_line(&mut self, line: usize, cx: &mut Context<Self>) {
        self.matches = Some((self.store.filter().clone(), line));
        self.set_filter(Filter::default());
        self.place.to_row(line.saturating_sub(1));
        cx.notify();
    }

    /// Goes back to the matches a line was opened from, with that line in the middle. Answers with their search.
    pub fn back_to_matches(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let (filter, line) = self.matches.take()?;
        let query = filter.query.clone();
        self.set_filter(filter);
        let row = self.store.visible().partition_point(|&l| (l as usize) + 1 < line);
        self.place.to_row(row);
        cx.notify();
        Some(query)
    }

    pub fn is_filtered(&self) -> bool {
        *self.store.filter() != Filter::default()
    }

    pub fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        if self.store.filter().query == query {
            return;
        }
        self.matches = None;
        let filter = Filter { query, ..self.store.filter().clone() };
        self.set_filter(filter);
        cx.notify();
    }
}

fn tone(color: LogColor) -> LogTone {
    match color {
        LogColor::C1 => LogTone::Danger,
        LogColor::C2 => LogTone::Positive,
        LogColor::C3 => LogTone::Caution,
        LogColor::C4 => LogTone::Blue,
        LogColor::C5 => LogTone::Accent,
        LogColor::C6 => LogTone::Magenta,
        LogColor::C7 => LogTone::Bright,
    }
}

impl LogSource for LogModel {
    fn row_count(&self) -> usize {
        if self.loading { 0 } else { self.store.visible_total() }
    }

    fn row(&self, row: usize) -> Option<(usize, SharedString, Vec<(std::ops::Range<usize>, LogTone)>)> {
        let visible = self.store.visible();
        if let Some(&line) = visible.get(row) {
            let line = line as usize;
            let runs =
                self.store.line_runs(line).iter().map(|r| (r.start as usize..r.end as usize, tone(r.color))).collect();
            return Some((line + 1, SharedString::from(self.store.line_text(line).to_string()), runs));
        }
        // The provisional partial line.
        (row == visible.len())
            .then(|| (self.store.line_count() + 1, SharedString::from(self.store.pending_text()), Vec::new()))
    }

    fn placeholder(&self) -> Option<SharedString> {
        if self.loading {
            return None;
        }
        self.store.summary().placeholder.map(SharedString::from)
    }

    fn longest(&self) -> usize {
        self.store.longest()
    }

    fn search(&self) -> &str {
        &self.store.filter().query
    }

    fn is_match(&self, row: usize) -> bool {
        self.store.visible().get(row).is_none_or(|&line| self.store.passes(line as usize))
    }
}
