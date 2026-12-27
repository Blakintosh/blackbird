//! Tools > Packages…: the asset packages (`.harvest`) installed for these Mod Tools, and the installer for new ones.
//! A package comes from Install a package…, or is dropped anywhere on the window. It's read and checked first
//! (`bb_packages`), and installs only on the user's Install.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use bb_packages::{Activity, FileState, Inspection, Receipt, Removal};
use titanium::prelude::*;

use crate::guard::GuardedSpawn as _;
use crate::workbench::Workbench;

/// The most rows a list in the dialog shows before it says how many more there are.
const MAX_ROWS: usize = 100;
/// The most of a readme or licence the dialog shows.
const MAX_TEXT: usize = 6000;

impl Workbench {
    /// Tools > Packages, with `package` (when given) checked and waiting for Install.
    pub(crate) fn open_packages(&mut self, package: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(install) = self.install(cx) else {
            self.set_status("Blackbird needs your Black Ops III folder before it can install packages.", cx);
            return;
        };
        if let Some(reason) = self.updates.read(cx).busy.reason() {
            self.set_status(&reason, cx);
            return;
        }
        let packages = cx.new(|cx| Packages::new(install.tools.into(), package, cx));
        window.defer(cx, move |window, cx| show(packages, window, cx));
    }
}

/// Wraps the window under the title bar, so a package dropped on it opens here. The row stretches the overlay to the
/// height left, which it doesn't take by itself.
pub(crate) fn drop_target(content: impl IntoElement, bench: Entity<Workbench>) -> impl IntoElement {
    let overlay = DropOverlay::new("package-drop", "Drop to install this package", content)
        .accept(bb_packages::is_package)
        .on_drop(move |paths, window, cx| {
            if !titanium::overlay::is_dialog_open(window, cx) {
                let package = paths.into_iter().next();
                bench.update(cx, |b, cx| b.open_packages(package, window, cx));
            }
        });
    hstack().grow().child(overlay)
}

/// A checked package, with its texts cut to what the dialog shows.
struct Ready {
    package: Inspection,
    readme: Option<SharedString>,
    license: Option<SharedString>,
}

#[derive(Clone)]
enum View {
    Installed,
    Checking,
    Ready(Rc<Ready>),
    Installing(Rc<Ready>),
    Removing,
}

struct Packages {
    tools: PathBuf,
    view: View,
    installed: Rc<Vec<Receipt>>,
    message: Option<SharedString>,
    error: Option<SharedString>,
    show_replaced: bool,
    show_duplicates: bool,
    activity: Arc<Activity>,
    task: Option<Task<()>>,
    ticker: Option<Task<()>>,
}

impl Packages {
    fn new(tools: PathBuf, package: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            tools,
            view: View::Checking,
            installed: Rc::new(Vec::new()),
            message: None,
            error: None,
            show_replaced: false,
            show_duplicates: false,
            activity: Arc::new(Activity::default()),
            task: None,
            ticker: None,
        };
        match package {
            Some(package) => this.check(package, cx),
            None => this.refresh(cx),
        }
        this
    }

    /// Runs `work` off the UI thread, then `done` with its result and what's installed afterwards.
    fn run<R: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce(&std::path::Path, &Activity) -> anyhow::Result<R> + Send + 'static,
        done: impl FnOnce(&mut Self, R) + 'static,
    ) {
        self.activity = Arc::new(Activity::default());
        self.message = None;
        self.error = None;
        let (tools, activity) = (self.tools.clone(), self.activity.clone());
        let work = cx.guarded_spawn(async move {
            let result = work(&tools, &activity);
            (result, bb_packages::installed(&tools))
        });
        self.task = Some(cx.spawn(async move |this, cx| {
            let (result, installed) = work.await;
            this.update(cx, |this, cx| {
                this.ticker = None;
                this.installed = Rc::new(installed);
                match result {
                    Ok(result) => done(this, result),
                    Err(error) => this.failed(&error),
                }
                cx.notify();
            })
            .ok();
        }));
        self.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        }));
        cx.notify();
    }

    /// Back to where the work was started from, with the reason unless the user stopped it.
    fn failed(&mut self, error: &anyhow::Error) {
        if !self.activity.is_cancelled() {
            self.error = Some(format!("{error:#}.").into());
        }
        self.view = match &self.view {
            View::Installing(ready) => View::Ready(ready.clone()),
            _ => View::Installed,
        };
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.view = View::Checking;
        self.run(cx, |tools, _| bb_packages::recover(tools), |this, ()| this.view = View::Installed);
    }

    fn check(&mut self, package: PathBuf, cx: &mut Context<Self>) {
        self.view = View::Checking;
        self.run(
            cx,
            move |tools, activity| {
                bb_packages::recover(tools)?;
                bb_packages::inspect(tools, &package, activity)
            },
            |this, package| {
                let ready = Ready {
                    readme: package.readme.as_deref().and_then(shown),
                    license: package.license.as_deref().and_then(shown),
                    package,
                };
                this.show_replaced = false;
                this.show_duplicates = false;
                this.view = View::Ready(Rc::new(ready));
            },
        );
    }

    fn pick(&mut self, cx: &mut Context<Self>) {
        let picked = titanium::app::pick_file("Install a package".into(), cx);
        self.task = Some(cx.spawn(async move |this, cx| {
            if let Some(package) = picked.await {
                this.update(cx, |this, cx| this.check(package, cx)).ok();
            }
        }));
    }

    fn install(&mut self, cx: &mut Context<Self>) {
        let View::Ready(ready) = &self.view else { return };
        let path = ready.package.package.clone();
        self.view = View::Installing(ready.clone());
        self.run(
            cx,
            move |tools, activity| bb_packages::install(tools, &path, activity),
            |this, done| {
                this.view = View::Installed;
                this.message = Some(with_kept(format!("Installed {}.", titled(&done.receipt)), &done.previous));
            },
        );
    }

    fn remove(&mut self, receipt: Receipt, cx: &mut Context<Self>) {
        self.view = View::Removing;
        self.run(
            cx,
            move |tools, _| bb_packages::remove(tools, &receipt.folder).map(|removal| (receipt, removal)),
            |this, (receipt, removal)| {
                this.view = View::Installed;
                this.message = Some(with_kept(format!("Removed {}.", titled(&receipt)), &removal));
            },
        );
    }
}

fn shown(text: &str) -> Option<SharedString> {
    let text = text.trim();
    let cut: String = text.chars().take(MAX_TEXT).collect();
    let more = if cut.len() < text.len() { "…" } else { "" };
    (!text.is_empty()).then(|| format!("{cut}{more}").into())
}

fn titled(receipt: &Receipt) -> String {
    format!("{} {}", receipt.name, receipt.version.as_deref().unwrap_or_default()).trim_end().to_string()
}

/// Adds which files were left alone because the user has changed them.
fn with_kept(mut text: String, removal: &Removal) -> SharedString {
    if !removal.kept.is_empty() {
        text.push_str(&format!(" {} changed since it was installed, so you still have your copy.", files(removal.kept.len())));
    }
    if let Some(folder) = &removal.backups {
        text.push_str(&format!(" The originals are in {}.", folder.display()));
    }
    text.into()
}

fn files(count: usize) -> String {
    if count == 1 { "1 file".into() } else { format!("{count} files") }
}

fn megabytes(bytes: u64) -> String {
    let megabytes = bytes as f64 / (1024.0 * 1024.0);
    if megabytes < 1024.0 { format!("{megabytes:.1} MB") } else { format!("{:.2} GB", megabytes / 1024.0) }
}

/// Up to [`MAX_ROWS`] one-line rows, and how many didn't fit.
fn rows(id: &'static str, count: usize, lines: impl Iterator<Item = String>) -> Vec<AnyElement> {
    let more = (count > MAX_ROWS).then(|| format!("and {} more", count - MAX_ROWS));
    let list = lines.take(MAX_ROWS).chain(more).map(|line| text(Text::MonoSmall, line).fg(Fg::Muted));
    vec![vstack().gap(Space::S0_5).scroll(id).max_height(ListHeight::Short).children(list).into_any_element()]
}

fn heading(title: &'static str, content: SharedString) -> Stack {
    vstack().gap(Space::S1).child(text(Text::BodyStrong, title)).child(text(Text::Caption, content).fg(Fg::Muted))
}

/// What the package is and what installing it does.
fn summary(ready: &Ready, state: &Packages, packages: &Entity<Packages>) -> Stack {
    let package = &ready.package;
    let count = |state: FileState| package.with(state).count();
    let (new, same, replaced) = (count(FileState::New), count(FileState::Same), count(FileState::Replaces));
    let mut facts = vec![format!("{} · {}", files(package.files.len()), megabytes(package.size()))];
    if same > 0 {
        facts.push(format!("{new} new, {same} already there"));
    }
    if let Some(version) = &package.installed {
        facts.push(format!("Replaces the installed version {version}").trim_end().to_string());
    }

    let mut body = vstack().gap(Space::S3);
    if let Some(description) = package.info.description.as_ref().filter(|d| !d.trim().is_empty()) {
        body = body.child(text(Text::Body, description.clone()));
    }
    let mut line = hstack().gap(Space::S2).align(Align::Center);
    line = line.child(vstack().grow().child(text(Text::Caption, facts.join(" · ")).fg(Fg::Muted)));
    if let Some(url) = package.info.website.clone().filter(|u| u.starts_with("https://") || u.starts_with("http://")) {
        let button = Button::new("package-website", "Website").kind(ButtonKind::Ghost).size(ControlSize::Compact);
        line = line.child(button.on_click(move |_, _, cx| cx.open_url(&url)));
    }
    body = body.child(line);

    if replaced > 0 {
        let toggle = packages.clone();
        let list = rows("replaced-files", replaced, package.with(FileState::Replaces).map(|f| f.path.clone()));
        body = body.child(
            Banner::new("package-replaces", Intent::Caution, Icon::Warning, format!("{} will be replaced", files(replaced)))
                .message("What's there now is backed up, and comes back when you remove the package.")
                .rows(list, state.show_replaced)
                .toggle(state.show_replaced, move |_, cx| {
                    toggle.update(cx, |s, cx| {
                        s.show_replaced = !s.show_replaced;
                        cx.notify();
                    })
                }),
        );
    }
    let duplicates = package.duplicates.len();
    if duplicates > 0 {
        let toggle = packages.clone();
        let list = package.duplicates.iter().map(|d| format!("{} {} in {}", d.kind, d.name, d.file));
        let title = if duplicates == 1 { "1 asset is in another GDT already".into() } else { format!("{duplicates} assets are in other GDTs already") };
        body = body.child(
            Banner::new("package-duplicates", Intent::Caution, Icon::Warning, title)
                .message("The Mod Tools report duplicates until one copy of each is deleted.")
                .rows(rows("duplicate-assets", duplicates, list), state.show_duplicates)
                .toggle(state.show_duplicates, move |_, cx| {
                    toggle.update(cx, |s, cx| {
                        s.show_duplicates = !s.show_duplicates;
                        cx.notify();
                    })
                }),
        );
    }
    if ready.readme.is_some() || ready.license.is_some() {
        body = body.child(
            vstack()
                .gap(Space::S3)
                .scroll("package-texts")
                .max_height(ListHeight::Short)
                .children(ready.readme.clone().map(|t| heading("Readme", t)))
                .children(ready.license.clone().map(|t| heading("Licence", t))),
        );
    }
    body
}

fn installed_list(state: &Packages, packages: &Entity<Packages>) -> Stack {
    let mut body = vstack().gap(Space::S3);
    if let Some(message) = &state.message {
        body = body.child(Banner::new("package-message", Intent::Positive, Icon::CircleCheck, message.clone()));
    }
    if state.installed.is_empty() {
        return body.child(
            text(Text::Body, "No packages are installed. Drop a .harvest file on Blackbird, or choose Install a package.").fg(Fg::Muted),
        );
    }
    let mut list = vstack().gap(Space::S0).scroll("installed-packages").max_height(ListHeight::Medium);
    for (i, receipt) in state.installed.iter().enumerate() {
        if i > 0 {
            list = list.child(divider());
        }
        let author = receipt.author.as_ref().map(|a| format!("{a} · ")).unwrap_or_default();
        let (packages, receipt_to_remove) = (packages.clone(), receipt.clone());
        let remove = Button::new(SharedString::from(format!("remove-package-{i}")), "Remove").size(ControlSize::Compact);
        list = list.child(
            hstack()
                .gap(Space::S2)
                .pad_x(Space::S3)
                .pad_y(Space::S2)
                .align(Align::Center)
                .child(
                    vstack()
                        .grow()
                        .child(text(Text::BodyStrong, titled(receipt)))
                        .child(text(Text::Caption, format!("{author}{}", files(receipt.files.len()))).fg(Fg::Muted)),
                )
                .child(remove.on_click(move |_, window, cx| confirm_remove(&packages, &receipt_to_remove, window, cx))),
        );
    }
    body.child(Card::new().child(list))
}

fn confirm_remove(packages: &Entity<Packages>, receipt: &Receipt, window: &mut Window, cx: &mut App) {
    let (packages, receipt) = (packages.clone(), receipt.clone());
    let message = "Its files are deleted, and any it replaced are put back. Files you've changed since are kept.";
    titanium::overlay::confirm(window, cx, format!("Remove {}?", titled(&receipt)), message, Verb::new("Remove"), true, move |_, cx| {
        packages.update(cx, |s, cx| s.remove(receipt.clone(), cx));
    });
}

fn working(label: String, progress: Option<f32>) -> Stack {
    vstack().gap(Space::S2).child(text(Text::Caption, label).fg(Fg::Muted)).child(ProgressLine::new(progress))
}

fn show(packages: Entity<Packages>, window: &mut Window, cx: &mut App) {
    titanium::overlay::open_dialog(window, cx, move |_, cx| {
        let state = packages.read(cx);
        let progress = state.activity.progress();
        let stop = state.activity.clone();
        let spec = match &state.view {
            View::Installed => {
                let pick = packages.clone();
                DialogSpec::message("Packages", installed_list(state, &packages), "Close")
                    .secondary("Install a package…", move |_, cx| pick.update(cx, |s, cx| s.pick(cx)))
                    .error(state.error.clone())
            }
            View::Checking => DialogSpec::message("Packages", working("Checking the package…".into(), Some(progress)), "Cancel")
                .on_close(move |_, _| stop.cancel()),
            View::Removing => DialogSpec::message("Packages", working("Removing…".into(), None), "Close")
                .lock_cancel(Some("Wait for the files to be put back".into())),
            View::Ready(ready) | View::Installing(ready) => {
                let info = &ready.package.info;
                let busy = matches!(state.view, View::Installing(_));
                let verb = Verb::new(if ready.package.installed.is_some() { "Update" } else { "Install" });
                let title = format!("{} {}", info.name.trim(), info.version.as_deref().unwrap_or_default());
                let install = packages.clone();
                let mut spec = DialogSpec::new(title.trim_end().to_string(), summary(ready, state, &packages), verb, move |_, cx| {
                    install.update(cx, |s, cx| s.install(cx));
                })
                .error(state.error.clone())
                .busy(busy);
                if let Some(author) = info.author.as_ref().filter(|a| !a.trim().is_empty()) {
                    spec = spec.subtitle(format!("By {author}"));
                }
                if busy {
                    // Cancel stops the unpacking, and the dialog stays until everything is back as it was.
                    let label = if progress < 1.0 { "Unpacking…" } else { "Moving files into place…" };
                    spec.status(vstack().width(Width::FieldMedium).child(working(label.into(), Some(progress)))).guard_close(
                        move |_, _| {
                            stop.cancel();
                            false
                        },
                    )
                } else {
                    spec
                }
            }
        };
        spec.width(Width::Dialog560)
    });
}
