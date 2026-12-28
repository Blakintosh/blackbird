//! Tools > Packages…: the asset packages (`.zip`) installed for these Mod Tools, and the installer for new ones.
//! A package comes from Install a package…, or is dropped anywhere on the window. It's read and checked first
//! (`bb_packages`), and installs only on the user's Install.

mod summary;

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use bb_packages::{Activity, Inspection, Outcome, Package, Prefer, Removal};
use bb_services::lease::{ToolsLease, Work};
use titanium::prelude::*;

use crate::guard::GuardedSpawn as _;
use crate::workbench::Workbench;

/// The most of a readme or licence the dialog shows.
const MAX_TEXT: usize = 6000;

impl Workbench {
    /// Tools > Packages, with `package` (when given) checked and waiting for Install.
    pub(crate) fn open_packages(&mut self, package: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(install) = self.install(cx) else {
            self.set_status("Blackbird needs your Black Ops III folder before it can install packages.", cx);
            return;
        };
        let lease = self.updates.read(cx).lease.clone();
        if let Some(work) = lease.current() {
            self.set_status(work.wait(), cx);
            return;
        }
        let packages = cx.new(|cx| Packages::new(install.tools.into(), lease, package, cx));
        window.defer(cx, move |window, cx| show(packages, window, cx));
    }
}

impl Workbench {
    /// Opens a ZIP where it installs: a module release in Modules, anything else in Packages.
    fn open_zip(&mut self, zip: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let path = zip.clone();
        let is_module = cx.guarded_spawn(async move { bb_modules::is_module_zip(&path) });
        cx.spawn_in(window, async move |this, cx| {
            let is_module = is_module.await;
            this.update_in(cx, |this, window, cx| {
                if is_module {
                    this.open_modules(Some(zip), window, cx)
                } else {
                    this.open_packages(Some(zip), window, cx)
                }
            })
            .ok();
        })
        .detach();
    }
}

/// Wraps the window under the title bar, so a package dropped on it opens here. The row stretches the overlay to the
/// height left, which it doesn't take by itself.
pub(crate) fn drop_target(content: impl IntoElement, bench: Entity<Workbench>) -> impl IntoElement {
    let overlay = DropOverlay::new("package-drop", "Drop to install this package or module", content)
        .accept(bb_packages::is_package)
        .on_drop(move |paths, window, cx| {
            let busy = titanium::overlay::is_dialog_open(window, cx);
            bench.update(cx, |b, cx| match paths.into_iter().next() {
                Some(_) if busy => b.set_status("Close the open dialog, then drop the ZIP again.", cx),
                Some(zip) => b.open_zip(zip, window, cx),
                None => {}
            });
        });
    hstack().grow().child(overlay)
}

/// A checked package, with its texts cut to what the dialog shows.
struct Ready {
    package: Inspection,
    readme: Option<SharedString>,
    license: Option<SharedString>,
}

impl Ready {
    fn new(package: Inspection) -> Self {
        Self {
            readme: package.readme.as_deref().and_then(shown),
            license: package.license.as_deref().and_then(shown),
            package,
        }
    }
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
    lease: ToolsLease,
    view: View,
    installed: Rc<Vec<Package>>,
    message: Option<SharedString>,
    error: Option<SharedString>,
    prefer: Prefer,
    show_shared: bool,
    show_left_out: bool,
    show_duplicates: bool,
    activity: Arc<Activity>,
    task: Option<Task<()>>,
    ticker: Option<Task<()>>,
}

impl Packages {
    fn new(tools: PathBuf, lease: ToolsLease, package: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            tools,
            lease,
            view: View::Checking,
            installed: Rc::new(Vec::new()),
            message: None,
            error: None,
            prefer: Prefer::Newest,
            show_shared: false,
            show_left_out: false,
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
        let (tools, activity, lease) = (self.tools.clone(), self.activity.clone(), self.lease.clone());
        let work = cx.guarded_try(async move {
            // Held here, so closing the dialog doesn't let a build in before the files are in place.
            let result = match lease.take(Work::Packages) {
                Ok(_held) => work(&tools, &activity),
                Err(other) => Err(anyhow::anyhow!("{}", other.wait().trim_end_matches('.'))),
            };
            (result, bb_packages::installed(&tools))
        });
        self.task = Some(cx.spawn(async move |this, cx| {
            let finished = work.await;
            this.update(cx, |this, cx| {
                this.ticker = None;
                match finished {
                    Some((result, installed)) => match installed.and_then(|installed| {
                        this.installed = Rc::new(installed);
                        result
                    }) {
                        Ok(result) => done(this, result),
                        Err(error) => this.failed(&error),
                    },
                    None => this.panicked(),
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
        self.step_back();
    }

    /// The same for work that panicked, which is said even after Cancel.
    fn panicked(&mut self) {
        let crash_log = bb_services::logs::data_dir().join("crash.log");
        self.error = Some(
            format!(
                "This stopped unexpectedly. Open Packages again to undo anything left half done. Details are in {}.",
                crash_log.display()
            )
            .into(),
        );
        self.step_back();
    }

    fn step_back(&mut self) {
        self.view = match &self.view {
            View::Installing(ready) => View::Ready(ready.clone()),
            _ => View::Installed,
        };
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.view = View::Checking;
        self.run(
            cx,
            |tools, _| bb_packages::recover(tools),
            |this, edited| {
                this.view = View::Installed;
                this.message = put_back(&edited);
            },
        );
    }

    fn check(&mut self, package: PathBuf, cx: &mut Context<Self>) {
        self.view = View::Checking;
        self.run(
            cx,
            move |tools, activity| {
                let edited = bb_packages::recover(tools)?;
                anyhow::ensure!(
                    !bb_modules::is_module_zip(&package),
                    "This ZIP is a module. Install it from Tools > Modules…"
                );
                Ok((bb_packages::inspect(tools, &package, activity)?, edited))
            },
            |this, (package, edited)| {
                this.error = put_back(&edited);
                this.prefer = Prefer::Newest;
                this.show_shared = false;
                this.show_left_out = false;
                this.show_duplicates = false;
                this.view = View::Ready(Rc::new(Ready::new(package)));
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
        let (package, prefer) = (ready.package.clone(), self.prefer);
        self.view = View::Installing(ready.clone());
        self.run(
            cx,
            move |tools, activity| bb_packages::install(tools, &package, prefer, activity),
            |this, outcome| match outcome {
                Outcome::Installed(done) => {
                    this.view = View::Installed;
                    this.message = Some(with_kept(format!("Installed {}.", titled(&done.package)), &done.previous));
                }
                Outcome::Changed(package) => {
                    this.view = View::Ready(Rc::new(Ready::new(*package)));
                    this.error = Some(
                        "The package or your files changed since this was checked, so nothing was installed. This is what installing it does now.".into(),
                    );
                }
            },
        );
    }

    fn remove(&mut self, package: Package, cx: &mut Context<Self>) {
        self.view = View::Removing;
        self.run(
            cx,
            move |tools, _| bb_packages::remove(tools, &package).map(|removal| (package, removal)),
            |this, (package, removal)| {
                this.view = View::Installed;
                this.message = Some(with_kept(format!("Removed {}.", titled(&package)), &removal));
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

fn titled(package: &Package) -> String {
    format!("{} {}", package.name, package.version.as_deref().unwrap_or_default()).trim_end().to_string()
}

/// What finishing off an interrupted change did with files saved since.
fn put_back(edited: &[PathBuf]) -> Option<SharedString> {
    let folder = edited.first()?.parent()?.display();
    Some(
        format!(
            "The last change was cut off, so it was undone. {} you saved since is in {folder}.",
            files(edited.len())
        )
        .into(),
    )
}

/// Adds which files were left alone because the user has changed them, and which originals are lost.
fn with_kept(mut text: String, removal: &Removal) -> SharedString {
    if !removal.kept.is_empty() {
        text.push_str(&format!(
            " {} changed since the install, so you still have your copy.",
            files(removal.kept.len())
        ));
    }
    if let Some(folder) = &removal.backups {
        text.push_str(&format!(" The originals are in {}.", folder.display()));
    }
    if !removal.missing.is_empty() {
        text.push_str(&format!(" Blackbird's copy of the original is gone for {}.", files(removal.missing.len())));
    }
    text.into()
}

fn files(count: usize) -> String {
    if count == 1 { "1 file".into() } else { format!("{count} files") }
}

fn installed_list(state: &Packages, packages: &Entity<Packages>) -> Stack {
    let mut body = vstack().gap(Space::S3);
    if let Some(message) = &state.message {
        body = body.child(Banner::new("package-message", Intent::Positive, Icon::CircleCheck, message.clone()));
    }
    if state.installed.is_empty() {
        return body.child(text(Text::Body, "No packages are installed. Install one from a ZIP.").fg(Fg::Muted));
    }
    let mut list = vstack().gap(Space::S0).scroll("installed-packages").max_height(ListHeight::Medium);
    for (i, package) in state.installed.iter().enumerate() {
        if i > 0 {
            list = list.child(divider());
        }
        let author = package.author.as_ref().map(|a| format!("{a} · ")).unwrap_or_default();
        let (packages, to_remove) = (packages.clone(), package.clone());
        let remove =
            Button::new(SharedString::from(format!("remove-package-{i}")), "Remove").size(ControlSize::Compact);
        list = list.child(
            hstack()
                .gap(Space::S2)
                .pad_x(Space::S3)
                .pad_y(Space::S2)
                .align(Align::Center)
                .child(
                    vstack()
                        .grow()
                        .child(text(Text::BodyStrong, titled(package)))
                        .child(text(Text::Caption, format!("{author}{}", files(package.files.len()))).fg(Fg::Muted)),
                )
                .child(remove.on_click(move |_, window, cx| confirm_remove(&packages, &to_remove, window, cx))),
        );
    }
    body.child(Card::new().child(list))
}

fn confirm_remove(packages: &Entity<Packages>, package: &Package, window: &mut Window, cx: &mut App) {
    let (packages, package) = (packages.clone(), package.clone());
    let message = "What it added goes, and what it replaced comes back. Anything other packages use, or you've changed since, stays.";
    titanium::overlay::confirm(
        window,
        cx,
        format!("Remove {}?", titled(&package)),
        message,
        Verb::new("Remove"),
        true,
        move |_, cx| {
            packages.update(cx, |s, cx| s.remove(package.clone(), cx));
        },
    );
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
            View::Checking => {
                DialogSpec::message("Packages", working("Checking the package…".into(), Some(progress)), "Cancel")
                    .on_close(move |_, _| stop.cancel())
            }
            View::Removing => DialogSpec::message("Packages", working("Removing…".into(), None), "Close")
                .lock_cancel(Some("Wait for the files to be put back".into())),
            View::Ready(ready) | View::Installing(ready) => {
                let info = &ready.package.info;
                let busy = matches!(state.view, View::Installing(_));
                let verb = Verb::new(if ready.package.installed.is_some() { "Update" } else { "Install" });
                let title = format!("{} {}", info.name.trim(), info.version.as_deref().unwrap_or_default());
                let install = packages.clone();
                let mut spec = DialogSpec::new(
                    title.trim_end().to_string(),
                    summary::summary(ready, state, &packages),
                    verb,
                    move |_, cx| {
                        install.update(cx, |s, cx| s.install(cx));
                    },
                )
                .error(state.error.clone())
                .busy(busy);
                if let Some(author) = info.author.as_ref().filter(|a| !a.trim().is_empty()) {
                    spec = spec.subtitle(format!("By {author}"));
                }
                if busy {
                    // Cancel stops the unpacking, and the dialog stays until everything is back as it was.
                    let label = if progress < 1.0 { "Unpacking…" } else { "Moving files into place…" };
                    spec.status(vstack().width(Width::FieldMedium).child(working(label.into(), Some(progress))))
                        .guard_close(move |_, _| {
                            stop.cancel();
                            false
                        })
                } else {
                    spec
                }
            }
        };
        spec.width(Width::Dialog560)
    });
}
