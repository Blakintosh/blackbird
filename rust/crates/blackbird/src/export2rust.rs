//! Export2Rust (BB-OPS-08): a modeless, single-instance window that queues files (drop or Add files…) and converts
//! them with the built-in converter (`bb_export2rust`, through `bb_services::export2rust`), several at once. The
//! queue's rules are `bb_core::export2rust`; this is the interpreter and the view.

use crate::guard::GuardedSpawn as _;
use std::path::PathBuf;

use bb_core::export2rust::{JobStatus, Queue};
use bb_core::log::LogStore;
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

/// Files converted per background step: results show as they land, and Stop takes effect between steps.
const STEP: usize = 16;

pub struct Export2RustWindow {
    focus: FocusHandle,
    queue: Queue,
    selected: Option<usize>,
    output: Entity<OutputPane>,
    /// The queue as the list draws it, rebuilt when it changes.
    jobs: std::rc::Rc<Vec<bb_core::export2rust::Job>>,
    /// The progress line shows once a run passes 150 ms.
    show_progress: bool,
    list_scroll: UniformListScrollHandle,
    run_task: Option<Task<()>>,
    add_task: Option<Task<()>>,
    reveal: Option<Task<()>>,
}

impl Export2RustWindow {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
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
            queue: Queue::new(),
            selected: None,
            output: cx.new(|_| OutputPane { store: LogStore::new(), scroll: UniformListScrollHandle::new() }),
            jobs: std::rc::Rc::new(Vec::new()),
            show_progress: false,
            list_scroll: UniformListScrollHandle::new(),
            run_task: None,
            add_task: None,
            reveal: None,
        }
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

    /// Export: every file not exported yet, converted in steps of [`STEP`], several files at once.
    fn run(&mut self, cx: &mut Context<Self>) {
        if !self.queue.can_run() {
            return;
        }
        let pending = self.queue.pending_paths();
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
            let Ok(files) = this.update(cx, |this, cx| {
                let (files, first) = this.queue.begin(&exists);
                if first.is_some() {
                    this.selected = first;
                }
                this.refresh_output(cx);
                files
            }) else {
                return;
            };
            for step in files.chunks(STEP) {
                if this.update(cx, |this, _| this.queue.is_stopping()).unwrap_or(true) {
                    break;
                }
                let step = step.to_vec();
                let done = cx.guarded_spawn(async move { bb_services::export2rust::convert_files(&step) }).await;
                this.update(cx, |this, cx| {
                    for file in &done {
                        this.queue.file_done(&file.input, file.result.as_deref().map_err(String::as_str), file.duration);
                    }
                    this.refresh_output(cx);
                })
                .ok();
            }
            this.update(cx, |this, cx| {
                this.queue.finish();
                this.show_progress = false;
                this.reveal = None;
                this.refresh_output(cx);
            })
            .ok();
        }));
        cx.notify();
    }

    /// Stop, and closing the window: the files in hand finish, and the rest stay queued as stopped.
    fn stop(&mut self, cx: &mut Context<Self>) {
        if !self.queue.is_running() || self.queue.is_stopping() {
            return;
        }
        self.queue.stop();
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
                    .subtitle("Converts XMODEL and XANIM EXPORT files to BIN, and BIN files back to EXPORT.")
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
        let status_text = self.queue.status_text();
        let status = hstack()
            .gap(Space::S3)
            .align(Align::Center)
            .grow()
            .children(self.show_progress.then(|| {
                let done = self.queue.progress();
                vstack().width(Width::FieldShort).child(ProgressLine::new((done > 0.0).then_some(done)))
            }))
            .child(text(Text::Caption, status_text).fg(Fg::Muted));

        let primary = if running {
            let mut stop = Button::new("stop", "Stop");
            stop = if self.queue.is_stopping() { stop.disabled("Stopping…") } else { stop.on_click(on(Self::stop)) };
            stop
        } else {
            let mut export = Button::new("export", "Export").kind(ButtonKind::Primary);
            export = match self.queue.run_disabled_reason() {
                Some(reason) => export.disabled(reason),
                None => export.on_click(on(Self::run)),
            };
            export
        };
        (status, primary)
    }
}
