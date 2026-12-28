//! Project analysis (BB-OPS-07): a modeless window over `bb_fsops::analysis`. Findings sorted by severity, a
//! severity filter and search, Open at the line in VS Code (else with the system), Clean GDT duplicates through
//! the Recycle Bin, Copy report, and Analyze again. Words are the C# `ProjectAnalysisDialog`'s.

use crate::guard::GuardedSpawn as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bb_fsops::analysis::report::{self, IssueFilter};
use bb_fsops::{AnalysisInput, AnalysisIssue, AnalysisResult, IssueStatus};
use bo3::project::Project;
use titanium::actions::{FocusHandle, Focusable};
use titanium::prelude::*;

use crate::tool_windows::CloseTool;

/// What the window is doing.
enum Work {
    Idle,
    /// Analyzing or cleaning, with its progress line.
    Running {
        cleaning: bool,
        label: String,
    },
    /// The last run failed; the list is empty and "Analyze again" is offered.
    Failed(String),
}

type Row = (usize, AnalysisIssue, String);

pub struct AnalysisWindow {
    focus: FocusHandle,
    handle: titanium::actions::gpui::AnyWindowHandle,
    project: Option<(Project, String, PathBuf, PathBuf)>,
    issues: Vec<AnalysisIssue>,
    /// The findings that pass the filter and search: index, finding, location relative to the project.
    shown: std::rc::Rc<Vec<Row>>,
    filter: IssueFilter,
    search: Entity<TextInput>,
    query: String,
    work: Work,
    /// The progress line shows only once work passes 150 ms.
    progress_visible: bool,
    subtitle: String,
    footer: String,
    close_after_cleanup: bool,
    cancel: Arc<AtomicBool>,
    scroll: UniformListScrollHandle,
    task: Option<Task<()>>,
    reveal: Option<Task<()>>,
    debounce: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl AnalysisWindow {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| text_input("Search findings", window, cx));
        let subscriptions = vec![cx.subscribe(&search, |this, input, event: &TextInputEvent, cx| {
            if matches!(event, TextInputEvent::Change) {
                let value = input.read(cx).value().to_string();
                this.search_changed(value, cx);
            }
        })];
        // A cleanup rewrites file after file; the window closes once it finishes rather than between two.
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            this.update(cx, |this, cx| this.request_close(cx)).unwrap_or(true)
        });
        // The keyboard is on the window itself, which Esc closes: the search box is there only while there are findings.
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let lost = titanium::actions::keep_focus(&focus, window, cx);
        AnalysisWindow {
            focus,
            handle: window.window_handle(),
            project: None,
            issues: Vec::new(),
            shown: std::rc::Rc::new(Vec::new()),
            filter: IssueFilter::All,
            search,
            query: String::new(),
            work: Work::Idle,
            progress_visible: false,
            subtitle: String::new(),
            footer: String::new(),
            close_after_cleanup: false,
            cancel: Arc::new(AtomicBool::new(false)),
            scroll: UniformListScrollHandle::new(),
            task: None,
            reveal: None,
            debounce: None,
            _subscriptions: subscriptions.into_iter().chain([lost]).collect(),
        }
    }

    fn cleaning(&self) -> bool {
        matches!(self.work, Work::Running { cleaning: true, .. })
    }

    fn busy(&self) -> bool {
        matches!(self.work, Work::Running { .. })
    }

    /// Analyzes `project`, replacing what the window showed. A run in flight stops walking the project; a GDT
    /// cleanup is never superseded.
    pub fn analyze(&mut self, project: Project, name: String, game: PathBuf, tools: PathBuf, cx: &mut Context<Self>) {
        if self.cleaning() {
            return;
        }
        let switching = self
            .project
            .as_ref()
            .is_none_or(|(p, ..)| !p.path.as_os_str().eq_ignore_ascii_case(project.path.as_os_str()));
        if switching {
            // Another project's findings under this name would be wrong, even briefly.
            self.subtitle = name.clone();
            self.set_issues(Vec::new());
        }
        self.project = Some((project, name, game, tools));
        self.run(false, cx);
    }

    fn retry(&mut self, cx: &mut Context<Self>) {
        if !self.busy() {
            self.run(false, cx);
        }
    }

    fn clean(&mut self, cx: &mut Context<Self>) {
        if self.busy() || !report::has_duplicate_gdt_findings(&self.issues) {
            return;
        }
        self.run(true, cx);
    }

    fn run(&mut self, cleaning: bool, cx: &mut Context<Self>) {
        let Some((project, name, game, tools)) = self.project.clone() else { return };
        self.cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = cancel.clone();
        let label =
            if cleaning { "Removing duplicate GDT assets…".to_string() } else { format!("Analyzing {name}…") };
        self.work = Work::Running { cleaning, label };
        self.footer.clear();
        self.progress_visible = false;
        self.reveal = Some(cx.spawn(async |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
            this.update(cx, |this, cx| {
                this.progress_visible = this.busy();
                cx.notify();
            })
            .ok();
        }));
        let display = name.clone();
        let work = cx.guarded_spawn(async move {
            // A panic in the walk becomes the window's failed state; the app keeps running.
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let input = AnalysisInput { project: &project, display_name: &display, game: &game, tools: &tools };
                if cleaning {
                    Ok(bb_fsops::clean_duplicate_gdt_assets(input, &bb_fsops::ShellRecycleBin))
                } else {
                    bb_fsops::analyze_project(input, &cancel)
                }
            }))
        });
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |this, cx| this.finished(result, cleaning, cx)).ok();
        }));
        cx.notify();
    }

    fn finished(
        &mut self,
        result: std::thread::Result<Result<AnalysisResult, bb_fsops::Cancelled>>,
        cleaning: bool,
        cx: &mut Context<Self>,
    ) {
        let name = self.project.as_ref().map(|(_, n, ..)| n.clone()).unwrap_or_default();
        let result = match result {
            // Superseded by a newer analysis, or the window closed: nothing to show.
            Ok(Err(bb_fsops::Cancelled)) => return,
            Ok(Ok(result)) => result,
            Err(_) => {
                self.set_issues(Vec::new());
                self.progress_visible = false;
                self.work = Work::Failed(if cleaning {
                    "Couldn't clean the GDT files. Something went wrong while reading them.".into()
                } else {
                    format!("Couldn't analyze {name}. Something went wrong while reading the project.")
                });
                cx.notify();
                return;
            }
        };
        self.work = Work::Idle;
        self.progress_visible = false;
        self.reveal = None;
        self.subtitle =
            if result.issues.is_empty() { name } else { format!("{name} \u{00B7} {}", report::summarize(&result)) };
        self.set_issues(report::sorted(&result.issues));
        if cleaning && self.close_after_cleanup {
            let window = self.handle;
            cx.defer(move |cx| {
                window.update(cx, |_, window, _| window.remove_window()).ok();
            });
        }
        cx.notify();
    }

    fn set_issues(&mut self, issues: Vec<AnalysisIssue>) {
        self.issues = issues;
        self.apply_filters();
    }

    fn apply_filters(&mut self) {
        let folder = self.project.as_ref().map(|(p, ..)| p.path.clone()).unwrap_or_default();
        let shown = (0..self.issues.len())
            .filter(|&i| report::matches(&self.issues[i], self.filter, &self.query))
            .map(|i| (i, self.issues[i].clone(), report::relative_location(&self.issues[i], &folder)))
            .collect();
        self.shown = std::rc::Rc::new(shown);
    }

    /// Typing filters once it pauses for 150 ms; clearing the field applies at once.
    fn search_changed(&mut self, value: String, cx: &mut Context<Self>) {
        if value.trim().is_empty() {
            self.debounce = None;
            self.query = value;
            self.apply_filters();
            cx.notify();
            return;
        }
        self.debounce = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
            this.update(cx, |this, cx| {
                this.query = value;
                this.apply_filters();
                cx.notify();
            })
            .ok();
        }));
    }

    fn set_filter(&mut self, filter: IssueFilter, cx: &mut Context<Self>) {
        self.filter = filter;
        self.apply_filters();
        cx.notify();
    }

    fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filter = IssueFilter::All;
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.query.clear();
        self.apply_filters();
        cx.notify();
    }

    fn copy_report(&mut self, cx: &mut Context<Self>) {
        let shown: Vec<&AnalysisIssue> = self.shown.iter().map(|(_, issue, _)| issue).collect();
        cx.write_to_clipboard(ClipboardItem::new_string(report::report_text(&shown)));
        self.footer = "Report copied".into();
        cx.notify();
    }

    /// Open: at the line in VS Code; without VS Code, the file (or its folder) with the system.
    fn open_issue(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(issue) = self.issues.get(index) else { return };
        let (file, line) = (issue.file.clone(), issue.line);
        let opened = cx.guarded_spawn(async move {
            match bb_services::tools::open_in_vscode(&file, line) {
                Ok(()) => None,
                Err(_) => bb_services::tools::open_target(&file),
            }
        });
        self.task = Some(cx.spawn(async move |_, cx| {
            if let Some(target) = opened.await {
                cx.update(|cx| cx.open_with_system(&target));
            }
        }));
    }

    /// Esc clears a search before it closes the window.
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.search.read(cx).value().is_empty() {
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
            self.query.clear();
            self.apply_filters();
            cx.notify();
            return;
        }
        if self.request_close(cx) {
            window.remove_window();
        }
    }

    /// Whether the window may close now. During a cleanup it closes itself when the cleanup finishes.
    fn request_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.cleaning() {
            self.close_after_cleanup = true;
            self.footer = "Closing once the cleanup finishes…".into();
            cx.notify();
            return false;
        }
        self.cancel.store(true, Ordering::Relaxed);
        true
    }
}

impl Focusable for AnalysisWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn glyph(status: IssueStatus) -> Glyph {
    let name = report::status_name(status);
    match status {
        IssueStatus::Blocker => Glyph::new(Icon::Error, Some(Intent::Danger), name),
        IssueStatus::Warning => Glyph::new(Icon::Warning, Some(Intent::Caution), name),
        IssueStatus::Info => Glyph::new(Icon::Info, Some(Intent::Accent), name),
    }
}

impl Render for AnalysisWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let filters = IssueFilter::ALL
            .into_iter()
            .map(|f| {
                let this = this.clone();
                MenuEntry::item(f.label(), move |_, cx| this.update(cx, |v, cx| v.set_filter(f, cx)))
                    .radio(f == self.filter)
            })
            .collect();
        let toolbar = hstack()
            .gap(Space::S2)
            .align(Align::Center)
            .child(MenuButton::new("severity", format!("Show: {}", self.filter.label()), filters).outlined())
            .child(vstack().grow().child(SearchField::new(&self.search)))
            .child(text(Text::Caption, report::filter_summary(self.shown.len(), self.issues.len())).fg(Fg::Muted));
        // Nothing to filter or search when there's nothing.
        let body = vstack()
            .gap(Space::S3)
            .fill()
            .children((!self.issues.is_empty()).then_some(toolbar))
            .child(self.render_main(cx));

        let clean_reason = match &self.work {
            Work::Running { cleaning: true, .. } => Some("Cleaning…"),
            Work::Running { cleaning: false, .. } => Some("Analyzing…"),
            _ if !report::has_duplicate_gdt_findings(&self.issues) => Some("No duplicate GDT assets found"),
            _ => None,
        };
        let mut clean = Button::new("clean-gdt", "Clean GDT duplicates");
        clean = match clean_reason {
            Some(reason) => clean.disabled(reason),
            None => {
                let this = this.clone();
                clean.on_click(move |_, _, cx| this.update(cx, |v, cx| v.clean(cx)))
            }
        };
        let mut copy = Button::new("copy-report", "Copy report");
        copy = if self.busy() || self.shown.is_empty() {
            copy.disabled(if self.busy() { "Wait for the analysis to finish." } else { "No findings to copy." })
        } else {
            let this = this.clone();
            copy.on_click(move |_, _, cx| this.update(cx, |v, cx| v.copy_report(cx)))
        };
        // Everything here is already saved, so Close is the primary.
        let close = {
            let this = this.clone();
            Button::new("close", "Close").kind(ButtonKind::Primary).on_click(move |_, window, cx| {
                if this.update(cx, |v, cx| v.request_close(cx)) {
                    window.remove_window();
                }
            })
        };
        let dismiss = this.clone();
        key_scope("ToolWindow", &self.focus)
            .on_action(move |_: &CloseTool, window, cx| dismiss.update(cx, |v, cx| v.dismiss(window, cx)))
            .child(
                ToolShell::new("Project analysis")
                    .subtitle(self.subtitle.clone())
                    .body(body)
                    .status(text(Text::Caption, self.footer.clone()).fg(Fg::Muted))
                    .button(clean)
                    .button(copy)
                    .button(close),
            )
    }
}

impl AnalysisWindow {
    fn render_main(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let centred = |child: AnyElement| {
            vstack().fill().align(Align::Center).justify(Justify::Center).gap(Space::S3).child(child)
        };
        match &self.work {
            Work::Running { label, .. } if self.progress_visible => {
                return centred(text(Text::Body, label.clone()).fg(Fg::Muted).into_any_element()).into_any_element();
            }
            Work::Failed(error) => {
                let retry = this.clone();
                return centred(text(Text::Body, error.clone()).fg(Fg::Default).into_any_element())
                    .child(
                        Button::new("retry", "Analyze again")
                            .on_click(move |_, _, cx| retry.update(cx, |v, cx| v.retry(cx))),
                    )
                    .into_any_element();
            }
            _ => {}
        }
        if !self.issues.is_empty() && self.shown.is_empty() {
            let clear = this.clone();
            return centred(text(Text::Body, "No findings match the filter.").fg(Fg::Muted).into_any_element())
                .child(
                    Button::new("show-all", "Show all findings")
                        .on_click(move |_, window, cx| clear.update(cx, |v, cx| v.clear_filters(window, cx))),
                )
                .into_any_element();
        }
        if self.issues.is_empty() && !self.busy() && self.project.is_some() {
            return centred(Glyph::new(Icon::Check, Some(Intent::Positive), "No issues found.").into_any_element())
                .child(
                    text(Text::Body, "No issues found. Zone files, script references and GDT assets look consistent.")
                        .fg(Fg::Muted),
                )
                .into_any_element();
        }
        let rows = self.shown.clone();
        let count = rows.len();
        Card::new()
            .grow()
            .child(
                VirtualList::new("findings", count, &self.scroll, move |range, _, _| {
                    range
                        .filter_map(|n| rows.get(n))
                        .map(|(index, issue, location)| {
                            let mut row = ListRow::new(("finding", *index), issue.check.clone())
                                .detail(issue.detail.clone())
                                .leading(glyph(issue.status));
                            if issue.has_location() {
                                let this = this.clone();
                                let index = *index;
                                row = row
                                    .trailing(
                                        vstack()
                                            .width(Width::FieldMedium)
                                            .align(Align::End)
                                            .child(text(Text::MonoSmall, location.clone()).fg(Fg::Muted).truncate()),
                                    )
                                    .trailing(
                                        Button::new(("open", index), "Open")
                                            .size(ControlSize::Compact)
                                            .on_click(move |_, _, cx| this.update(cx, |v, cx| v.open_issue(index, cx))),
                                    );
                            }
                            row.into_any_element()
                        })
                        .collect()
                })
                .label("Findings")
                .row_height(RowHeight::Double),
            )
            .into_any_element()
    }
}
