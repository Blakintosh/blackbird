//! Export2Rust (BB-OPS-08): a modeless, single-instance window that queues files (drop or Add files…) and runs
//! `<Mod Tools>\bin\export2rust.exe` over them through the process supervisor. The queue's rules are
//! `bb_core::export2rust`; this is the interpreter and the view. Words are the C# `Export2RustDialog`'s.

use crate::guard::GuardedSpawn as _;
use std::path::PathBuf;
use std::sync::mpsc;

use bb_core::export2rust::{JobStatus, Queue};
use bb_core::log::LogStore;
use bb_services::process::{Output, Running, Spec};
use bb_services::tools::Stopwatch;
use titanium::actions::{FocusHandle, Focusable};
use titanium::prelude::*;

use crate::tool_windows::{CloseTool, RemoveJob};

/// The selected file's output, for the Output pane.
pub struct OutputPane {
    store: LogStore,
    pub scroll: UniformListScrollHandle,
}

impl LogSource for OutputPane {
    fn row_count(&self) -> usize {
        self.store.visible_total()
    }

    fn row(&self, row: usize) -> Option<(usize, SharedString, Vec<(std::ops::Range<usize>, LogTone)>)> {
        let line = *self.store.visible().get(row)? as usize;
        Some((line + 1, SharedString::from(self.store.line_text(line).to_string()), Vec::new()))
    }

    fn placeholder(&self) -> Option<SharedString> {
        None
    }
}

pub struct Export2RustWindow {
    focus: FocusHandle,
    exporter: PathBuf,
    exporter_found: bool,
    queue: Queue,
    selected: Option<usize>,
    output: Entity<OutputPane>,
    /// The process tree of the chunk running now; Stop kills it.
    running: Option<Running>,
    stopwatch: Option<Stopwatch>,
    /// Everything the running chunk printed, and its last line while it's incomplete.
    aggregate: String,
    partial: String,
    /// The queue as the list draws it, rebuilt when it changes.
    jobs: std::rc::Rc<Vec<bb_core::export2rust::Job>>,
    /// The progress line shows once a run passes 150 ms.
    show_progress: bool,
    list_scroll: UniformListScrollHandle,
    run_task: Option<Task<()>>,
    add_task: Option<Task<()>>,
    reveal: Option<Task<()>>,
    _check: Option<Task<()>>,
}

impl Export2RustWindow {
    pub fn new(tools: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let exporter = tools.join("bin").join("export2rust.exe");
        let probe = exporter.clone();
        let check = cx.spawn(async move |this, cx| {
            let found = cx.guarded_spawn(async move { bb_services::tools::is_file(&probe) }).await;
            this.update(cx, |this, cx| {
                this.exporter_found = found;
                cx.notify();
            })
            .ok();
        });
        // Closing while an export runs does what Stop does: unfinished files stay queued as stopped.
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            this.update(cx, |this, cx| this.stop(cx)).ok();
            true
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        // Chase sessions can't drop files from Explorer or drive the native picker; they queue files this way.
        #[cfg(feature = "chase")]
        if let Some(files) = std::env::var_os("BLACKBIRD_CHASE_EXPORT2RUST_FILES") {
            let paths: Vec<PathBuf> = std::env::split_paths(&files).collect();
            cx.defer_in(window, move |this: &mut Self, _, cx| this.add_files(paths, cx));
        }
        Export2RustWindow {
            focus,
            exporter,
            exporter_found: true,
            queue: Queue::new(),
            selected: None,
            output: cx.new(|_| OutputPane { store: LogStore::new(), scroll: UniformListScrollHandle::new() }),
            running: None,
            stopwatch: None,
            aggregate: String::new(),
            partial: String::new(),
            jobs: std::rc::Rc::new(Vec::new()),
            show_progress: false,
            list_scroll: UniformListScrollHandle::new(),
            run_task: None,
            add_task: None,
            reveal: None,
            _check: Some(check),
        }
    }

    fn exporter_folder(&self) -> String {
        self.exporter.parent().map(|p| p.display().to_string()).unwrap_or_default()
    }

    fn refresh_output(&mut self, cx: &mut Context<Self>) {
        self.jobs = std::rc::Rc::new(self.queue.jobs.clone());
        let text = self.selected.and_then(|i| self.queue.jobs.get(i)).map(|j| j.output.clone()).unwrap_or_default();
        self.output.update(cx, |pane, cx| {
            // Whole lines only: the store holds a last line without a break back as partial.
            pane.store = if text.trim().is_empty() { LogStore::new() } else { LogStore::from_text(&format!("{}\n", text.trim_end())) };
            cx.notify();
        });
        cx.notify();
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected = Some(index);
        self.refresh_output(cx);
    }

    /// Queues the files that exist and aren't queued yet; the disk is checked off the UI thread.
    fn add_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.queue.is_running() {
            return;
        }
        self.add_task = Some(cx.spawn(async move |this, cx| {
            let found = cx.guarded_spawn(async move { bb_services::tools::existing_files(&paths) }).await;
            this.update(cx, |this, cx| {
                if this.queue.add(found) > 0 && this.selected.is_none() {
                    this.selected = Some(0);
                }
                this.refresh_output(cx);
            })
            .ok();
        }));
    }

    fn pick_files(&mut self, cx: &mut Context<Self>) {
        let picked = pick_files(true, "Add files to export".into(), cx);
        self.add_task = Some(cx.spawn(async move |this, cx| {
            if let Some(paths) = picked.await {
                this.update(cx, |this, cx| this.add_files(paths, cx)).ok();
            }
        }));
    }

    fn remove_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(index) = self.selected {
            if self.queue.is_running() {
                return;
            }
            self.selected = self.queue.remove(index);
            self.refresh_output(cx);
        }
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.queue.clear();
        self.selected = None;
        self.refresh_output(cx);
    }

    /// Export: every file not exported yet, in as few export2rust runs as fit on a command line.
    fn run(&mut self, cx: &mut Context<Self>) {
        if !self.queue.can_run(self.exporter_found) {
            return;
        }
        let pending = self.queue.pending_paths();
        let exporter = self.exporter.clone();
        self.show_progress = false;
        self.reveal = Some(cx.spawn(async |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
            this.update(cx, |this, cx| {
                this.show_progress = this.queue.is_running();
                cx.notify();
            })
            .ok();
        }));
        self.run_task = Some(cx.spawn(async move |this, cx| {
            let exists = cx.guarded_spawn(async move { bb_services::tools::files_exist(&pending) }).await;
            let Ok(chunks) = this.update(cx, |this, cx| {
                let (chunks, first) = this.queue.begin(&exists, &exporter);
                if first.is_some() {
                    this.selected = first;
                }
                this.refresh_output(cx);
                chunks
            }) else {
                return;
            };
            for chunk in chunks {
                let stopping = this.update(cx, |this, _| this.queue.is_stopping()).unwrap_or(true);
                if stopping {
                    break;
                }
                let spec = Spec {
                    program: exporter.clone(),
                    args: chunk.iter().map(|p| p.display().to_string()).collect(),
                    cwd: exporter.parent().map(PathBuf::from),
                    env: [("BO3MT_UPDATES_MANAGED_BY".to_string(), "blackbird".to_string())].into_iter().collect(),
                };
                let (tx, rx) = mpsc::channel();
                let started = cx.guarded_spawn(async move { bb_services::process::spawn(&spec, tx) }).await;
                let ok = this.update(cx, |this, cx| this.chunk_started(&chunk, started, cx)).unwrap_or(false);
                if !ok {
                    continue;
                }
                let mut rx = rx;
                loop {
                    let (next, back) = cx.guarded_spawn(async move { (rx.recv(), rx) }).await;
                    rx = back;
                    let done = this.update(cx, |this, cx| this.chunk_output(&chunk, next, cx)).unwrap_or(true);
                    if done {
                        break;
                    }
                }
            }
            this.update(cx, |this, cx| {
                this.queue.finish();
                this.running = None;
                this.show_progress = false;
                this.reveal = None;
                this.refresh_output(cx);
            })
            .ok();
        }));
        cx.notify();
    }

    /// Returns whether the chunk is running.
    fn chunk_started(&mut self, chunk: &[PathBuf], started: Result<Running, String>, cx: &mut Context<Self>) -> bool {
        self.aggregate.clear();
        self.partial.clear();
        match started {
            Ok(running) => {
                self.running = Some(running);
                self.stopwatch = Some(Stopwatch::start());
                true
            }
            Err(message) => {
                self.queue.chunk_failed(chunk, &message);
                self.refresh_output(cx);
                false
            }
        }
    }

    /// Returns whether the chunk is over.
    fn chunk_output(&mut self, chunk: &[PathBuf], next: Result<Output, mpsc::RecvError>, cx: &mut Context<Self>) -> bool {
        let elapsed = self.stopwatch.map(|s| s.elapsed()).unwrap_or_default();
        match next {
            Ok(Output::Text(text)) => {
                self.aggregate.push_str(&text);
                self.partial.push_str(&text);
                while let Some(end) = self.partial.find('\n') {
                    let line: String = self.partial.drain(..=end).collect();
                    self.queue.line(line.trim_end_matches(['\r', '\n']));
                }
                self.refresh_output(cx);
                false
            }
            Ok(Output::Exited { code }) => {
                let rest = std::mem::take(&mut self.partial);
                self.queue.line(rest.trim_end());
                if !self.queue.is_stopping() {
                    self.queue.chunk_exited(chunk, code, elapsed, &self.aggregate);
                }
                self.running = None;
                self.refresh_output(cx);
                true
            }
            Ok(Output::Failed(message)) => {
                self.queue.chunk_failed(chunk, &message);
                self.running = None;
                self.refresh_output(cx);
                true
            }
            Err(_) => {
                self.running = None;
                true
            }
        }
    }

    /// Stop, and closing the window: the tree is killed and unfinished files stay queued as stopped.
    fn stop(&mut self, cx: &mut Context<Self>) {
        if !self.queue.is_running() || self.queue.is_stopping() {
            return;
        }
        let elapsed = self.stopwatch.map(|s| s.elapsed()).unwrap_or_default();
        self.queue.stop(elapsed, &self.aggregate);
        if let Some(running) = &self.running {
            running.kill();
        }
        self.refresh_output(cx);
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop(cx);
        window.remove_window();
    }
}

impl Focusable for Export2RustWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn glyph(status: JobStatus) -> Glyph {
    let label = status.label();
    match status {
        JobStatus::Running => Glyph::new(Icon::Play, Some(Intent::Accent), label),
        JobStatus::Complete => Glyph::new(Icon::Check, Some(Intent::Positive), label),
        JobStatus::Failed => Glyph::new(Icon::Error, Some(Intent::Danger), label),
        JobStatus::Skipped => Glyph::new(Icon::Warning, Some(Intent::Caution), label),
        JobStatus::Stopped => Glyph::new(Icon::Square, None, label),
        JobStatus::Queued => Glyph::new(Icon::Minus, None, label),
    }
}

impl Render for Export2RustWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let running = self.queue.is_running();
        let on = |f: fn(&mut Self, &mut Context<Self>)| {
            let this = this.clone();
            move |_: &_, _: &mut Window, cx: &mut App| this.update(cx, f)
        };

        let mut add = Button::new("add-files", "Add files…");
        add = if running { add.disabled("Wait for the export to finish.") } else { add.on_click(on(Self::pick_files)) };
        let drop_target = this.clone();
        let drop = DropZone::new("drop-zone", "Drop files here to queue them")
            .action(add)
            .refuse(running)
            .on_drop(move |paths, _, cx| drop_target.update(cx, |v, cx| v.add_files(paths, cx)));

        let queue = if self.queue.jobs.is_empty() {
            vstack()
                .fill()
                .align(Align::Center)
                .justify(Justify::Center)
                .child(text(Text::Caption, "Nothing queued. Drop files above, or use Add files.").fg(Fg::Muted))
                .into_any_element()
        } else {
            let jobs = self.jobs.clone();
            let selected = self.selected;
            let pick = this.clone();
            VirtualList::new("jobs", jobs.len(), &self.list_scroll, move |range, _, _| {
                range
                    .filter_map(|i| jobs.get(i).map(|job| (i, job)))
                    .map(|(i, job)| {
                        let pick = pick.clone();
                        ListRow::new(("job", i), job.file_name())
                            .mono()
                            .detail(job.second_line())
                            .leading(glyph(job.status))
                            .trailing(text(Text::Caption, job.size_text()).fg(Fg::Muted))
                            .trailing(text(Text::Caption, job.duration_text()).fg(Fg::Muted))
                            .selected(selected == Some(i))
                            .on_click(move |_, cx| pick.update(cx, |v, cx| v.select(i, cx)))
                            .into_any_element()
                    })
                    .collect()
            })
            .label("Export queue")
            .row_height(RowHeight::Double)
            .into_any_element()
        };
        let output = Card::new()
            .width(Width::Aside)
            .child(hstack().pad_x(Space::S3).pad_y(Space::S2).child(text(Text::BodyStrong, "Output")))
            .child(LogView::new("output", &self.output, &self.output.read(cx).scroll));
        let middle = hstack().gap(Space::S3).grow().child(Card::new().grow().child(queue)).child(output);

        let mut remove = Button::new("remove", "Remove");
        remove = if running || self.selected.is_none() {
            remove.disabled(if running { "Wait for the export to finish." } else { "Choose a file in the queue first." })
        } else {
            remove.on_click(on(Self::remove_selected))
        };
        let mut clear = Button::new("clear-queue", "Clear queue");
        clear = if self.queue.can_clear() {
            clear.on_click(on(Self::clear))
        } else {
            clear.disabled(if running { "Wait for the export to finish." } else { "Nothing queued." })
        };
        let body = vstack()
            .gap(Space::S3)
            .fill()
            .child(drop)
            .child(middle)
            .child(hstack().gap(Space::S2).child(remove).child(clear));

        let (status, primary) = self.footer(&this);
        let close = this.clone();
        let close = Button::new("close", "Close").on_click(move |_, window, cx| close.update(cx, |v, cx| v.dismiss(window, cx)));
        let (dismiss, remove_key) = (this.clone(), this.clone());
        key_scope("ToolWindow", &self.focus)
            .on_action(move |_: &CloseTool, window, cx| dismiss.update(cx, |v, cx| v.dismiss(window, cx)))
            .on_action(move |_: &RemoveJob, _, cx| remove_key.update(cx, |v, cx| v.remove_selected(cx)))
            .child(
                ToolShell::new("Export2Rust")
                    .subtitle("Queued files are exported together in one export2rust run.")
                    .body(body)
                    .status(status)
                    .button(primary)
                    .button(close),
            )
    }
}

impl Export2RustWindow {
    /// The footer: progress and the status line, and Export (or Stop while running).
    fn footer(&self, this: &Entity<Self>) -> (Stack, Button) {
        let running = self.queue.is_running();
        let on = |f: fn(&mut Self, &mut Context<Self>)| {
            let this = this.clone();
            move |_: &_, _: &mut Window, cx: &mut App| this.update(cx, f)
        };
        let status_text = self.queue.status_text(self.exporter_found, &self.exporter_folder());
        let status = hstack()
            .gap(Space::S3)
            .align(Align::Center)
            .grow()
            .children(self.show_progress.then(|| {
                let done = self.queue.progress();
                vstack().width(Width::FieldShort).child(ProgressLine::new((done > 0.0).then_some(done)))
            }))
            .child(text(Text::Caption, status_text).fg(if self.exporter_found { Fg::Muted } else { Fg::Default }));

        let primary = if running {
            let mut stop = Button::new("stop", "Stop");
            stop = if self.queue.is_stopping() { stop.disabled("Stopping…") } else { stop.on_click(on(Self::stop)) };
            stop
        } else {
            let mut export = Button::new("export", "Export").kind(ButtonKind::Primary);
            export = match self.queue.run_disabled_reason(self.exporter_found) {
                Some(reason) => export.disabled(reason),
                None => export.on_click(on(Self::run)),
            };
            export
        };
        (status, primary)
    }
}
