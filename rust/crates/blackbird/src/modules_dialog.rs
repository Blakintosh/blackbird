//! Tools > Modules…: the runtime modules installed in these Mod Tools, and the ones that can be. A module comes from
//! the first-party releases or from a ZIP: picked with Install from ZIP…, dropped on the window, or handed over by
//! setup's "Continue with Blackbird" (`--install-module`, see `handoff`). A ZIP is checked and summarised first, and
//! installs only on the user's Install. Turning a module on for a project is the build column's.
//!
//! What's installed shows at once; the releases are looked up after, so being offline costs nothing.

use std::path::{Path, PathBuf};

use bb_modules::{Manager, ModuleRow, ModuleStatus, ZipSummary};
use bb_services::build_inputs::Install;
use bb_services::lease::{ToolsLease, Work};
use titanium::prelude::*;

use crate::guard::GuardedSpawn as _;
use crate::workbench::Workbench;

impl Workbench {
    /// Tools > Modules, with `zip` (when given) checked and waiting for Install.
    pub(crate) fn open_modules(&mut self, zip: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(install) = self.install(cx) else {
            self.set_status("Blackbird needs your Black Ops III folder before it can install modules.", cx);
            return;
        };
        let (bench, lease) = (cx.entity().downgrade(), self.updates.read(cx).lease.clone());
        let modules = cx.new(|cx| Modules::new(install, lease, bench, zip, cx));
        window.defer(cx, move |window, cx| show(modules, window, cx));
    }

    /// A ZIP handed over by `--install-module`, once the install is known (it waits until then).
    pub(crate) fn show_handoff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.install(cx).is_none() {
            return;
        }
        let taken = cx.guarded_spawn(async { bb_services::handoff::take(&bb_services::logs::data_dir()) });
        cx.spawn_in(window, async move |this, cx| {
            let taken = taken.await;
            this.update_in(cx, |this, window, cx| match taken {
                Ok(Some(zip)) => this.open_modules(Some(zip), window, cx),
                Ok(None) => {}
                Err(e) => this.set_status(&format!("Couldn't read the module BO3 Mod Tools Setup sent: {e}"), cx),
            })
            .ok();
        })
        .detach();
    }
}

/// A module ZIP on its way to Install: being read, read and waiting for the user, or refused.
#[derive(Clone, Debug)]
enum ZipState {
    Checking(PathBuf),
    Ready(ZipSummary),
    Failed(PathBuf, String),
}

/// What the dialog is doing, on its status line.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Doing {
    Nothing,
    /// Reading what's installed for the first time.
    Reading,
    Changing,
}

struct Modules {
    install: Install,
    lease: ToolsLease,
    bench: WeakEntity<Workbench>,
    /// None until what's installed has been read.
    manager: Option<Manager>,
    rows: Vec<ModuleRow>,
    zip: Option<ZipState>,
    /// Each check replaces the one before, so a slow one can't answer for a newer ZIP.
    zip_task: Option<Task<()>>,
    doing: Doing,
    /// The releases to install from, empty until they've been looked up.
    releases: bb_modules::Catalogue,
    /// Looking for releases. Everything installed can still be changed.
    is_looking: bool,
    message: SharedString,
    error: Option<SharedString>,
    look_up: Option<Task<()>>,
    /// Each reading replaces the one before, so rows from before a change can't land after it.
    rescan: Option<Task<()>>,
}

fn manager(install: &Install, catalogue: bb_modules::Catalogue) -> anyhow::Result<Manager> {
    let local = bb_services::modules::local_dir()
        .ok_or_else(|| anyhow::anyhow!("LOCALAPPDATA isn't set, so modules can't be managed."))?;
    let contributions = bb_services::modules::catalogue_for_setup(install);
    Ok(Manager::new(install.tools.clone().into(), local, contributions, catalogue))
}

fn check(manager: &Manager, path: &Path) -> ZipState {
    match manager.inspect_zip(path) {
        Ok(summary) => ZipState::Ready(summary),
        Err(error) => ZipState::Failed(path.to_path_buf(), format!("{error:#}.")),
    }
}

impl Modules {
    fn new(
        install: Install,
        lease: ToolsLease,
        bench: WeakEntity<Workbench>,
        zip: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            install,
            lease,
            bench,
            manager: None,
            rows: Vec::new(),
            zip: zip.map(ZipState::Checking),
            zip_task: None,
            doing: Doing::Reading,
            releases: Default::default(),
            is_looking: false,
            message: SharedString::default(),
            error: None,
            look_up: None,
            rescan: None,
        };
        this.look_up(cx);
        this
    }

    /// Looks for releases while what's installed is read and shown.
    fn look_up(&mut self, cx: &mut Context<Self>) {
        self.rescan(cx);
        let Some(local) = bb_services::modules::local_dir() else { return };
        self.is_looking = true;
        let offered = cx.guarded_spawn(async move { Manager::catalogue(&local) });
        self.look_up = Some(cx.spawn(async move |this, cx| {
            let offered = offered.await;
            this.update(cx, |s, cx| {
                s.is_looking = false;
                match offered {
                    Ok(catalogue) => {
                        if catalogue.releases.is_empty() && s.doing != Doing::Changing {
                            s.message = "No releases found. You may be offline.".into();
                        }
                        s.releases = catalogue;
                        // A change under way reads the rows again itself when it ends.
                        if s.doing != Doing::Changing {
                            s.rescan(cx);
                        }
                    }
                    Err(error) => s.error = Some(format!("Couldn't look for releases: {error:#}.").into()),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Reads what's installed now, against the releases known now. The rows only ever come from here.
    fn rescan(&mut self, cx: &mut Context<Self>) {
        let (install, releases) = (self.install.clone(), self.releases.clone());
        let read = cx.guarded_spawn(async move {
            let manager = manager(&install, releases)?;
            Ok::<_, anyhow::Error>((manager.inspect(), manager))
        });
        self.rescan = Some(cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |s, cx| {
                s.doing = Doing::Nothing;
                match read {
                    Ok((rows, manager)) => s.found(rows, manager, cx),
                    Err(error) => s.error = Some(format!("{error:#}").into()),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn found(&mut self, rows: Vec<ModuleRow>, manager: Manager, cx: &mut Context<Self>) {
        self.rows = rows;
        self.manager = Some(manager);
        // A ZIP that arrived first, or one missing something a release may offer now.
        let again = match &self.zip {
            Some(ZipState::Checking(path)) => Some(path.clone()),
            Some(ZipState::Ready(summary)) if !summary.can_install() => Some(summary.path.clone()),
            _ => None,
        };
        if let Some(path) = again {
            self.check_zip(path, cx);
        }
        cx.notify();
    }

    fn pick_zip(&mut self, cx: &mut Context<Self>) {
        let picked = titanium::app::pick_file("Install a module from a ZIP".into(), cx);
        self.zip_task = Some(cx.spawn(async move |this, cx| {
            if let Some(path) = picked.await {
                this.update(cx, |s, cx| s.check_zip(path, cx)).ok();
            }
        }));
    }

    fn check_zip(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.zip = Some(ZipState::Checking(path.clone()));
        self.error = None;
        cx.notify();
        let Some(manager) = self.manager.clone() else { return };
        let check = cx.guarded_spawn(async move { check(&manager, &path) });
        self.zip_task = Some(cx.spawn(async move |this, cx| {
            let state = check.await;
            this.update(cx, |s, cx| {
                s.zip = Some(state);
                cx.notify();
            })
            .ok();
        }));
    }

    fn install_zip(&mut self, cx: &mut Context<Self>) {
        let Some(ZipState::Ready(summary)) = self.zip.clone() else { return };
        let label = format!("{} {}", summary.release, summary.version);
        self.change(format!("Installing {label}…"), format!("Installed {label}."), cx, move |m| {
            m.install_zip(&summary)
        });
    }

    /// Changes what's installed. The work holds the lease itself, so it finishes even if the dialog closes.
    fn change(
        &mut self,
        doing: String,
        done: String,
        cx: &mut Context<Self>,
        work: impl FnOnce(&Manager) -> anyhow::Result<Vec<String>> + Send + 'static,
    ) {
        let Some(old) = self.manager.clone().filter(|_| self.doing != Doing::Changing) else { return };
        let held = match self.lease.take(Work::Modules) {
            Ok(held) => held,
            Err(other) => {
                self.error = Some(other.wait().into());
                cx.notify();
                return;
            }
        };
        self.doing = Doing::Changing;
        self.rescan = None;
        self.message = doing.into();
        self.error = None;
        cx.notify();
        let work = cx.guarded_spawn(async move {
            let result = work(&old);
            drop(held);
            result
        });
        let bench = self.bench.clone();
        // detach: the files change whether or not the dialog is still open, and the build column has to hear of it.
        cx.spawn(async move |this, cx| {
            let result = work.await;
            bench.update(cx, |b, cx| b.refresh_launch_env(cx)).ok();
            this.update(cx, |s, cx| {
                s.message = SharedString::default();
                match result {
                    Ok(notes) => {
                        s.zip = None;
                        s.message = std::iter::once(done).chain(notes).collect::<Vec<_>>().join(" ").into();
                    }
                    Err(error) => s.error = Some(format!("{error:#}").into()),
                }
                // Still changing until the rows show it.
                s.rescan(cx);
            })
            .ok();
        })
        .detach();
    }

    fn blocked(&self) -> Option<&'static str> {
        (self.doing == Doing::Changing).then(|| Work::Modules.wait())
    }
}

/// What a row's button does, when it has one: a release to install, update to, or repair from.
fn offer(row: &ModuleRow) -> Option<&'static str> {
    row.offered.as_ref()?;
    match row.status {
        ModuleStatus::Available => Some("Install"),
        ModuleStatus::UpdateAvailable => Some("Update"),
        ModuleStatus::Damaged => Some("Repair"),
        ModuleStatus::Installed | ModuleStatus::Incompatible => None,
    }
}

fn version_line(row: &ModuleRow) -> String {
    match (&row.installed, &row.offered, row.status) {
        (Some(v), Some(new), ModuleStatus::UpdateAvailable) => format!("{v} · {new} is available"),
        (Some(v), _, ModuleStatus::Damaged) => format!("{v} · files are missing or changed"),
        (None, _, ModuleStatus::Damaged) => "Files are missing".into(),
        (Some(v), ..) => format!("{v} installed"),
        (None, Some(v), ModuleStatus::Available) => format!("{v} · not installed"),
        (None, Some(v), _) => v.clone(),
        // Registered by its own setup, which updates and removes it.
        (None, None, _) => "Installed by another program".into(),
    }
}

fn module_row(row: &ModuleRow, state: &Modules, modules: &Entity<Modules>) -> Stack {
    let glyph = match row.status {
        ModuleStatus::Installed => Glyph::new(Icon::CircleCheck, Some(Intent::Positive), "Installed"),
        ModuleStatus::UpdateAvailable => Glyph::new(Icon::CircleCheck, Some(Intent::Positive), "Update available"),
        ModuleStatus::Damaged => Glyph::new(Icon::Warning, Some(Intent::Caution), "Needs repair"),
        ModuleStatus::Available => Glyph::new(Icon::CircleDashed, None, "Not installed"),
        ModuleStatus::Incompatible => Glyph::new(Icon::CircleDashed, None, "Can't be installed"),
    };
    let blocked = state.blocked();
    let button = |id: &str, label: &'static str| {
        let button = Button::new(SharedString::from(format!("module-{id}-{}", row.id)), label)
            .accessible_name(format!("{label} {}", row.name))
            .size(ControlSize::Compact);
        if let Some(reason) = blocked { button.disabled(reason) } else { button }
    };
    let get = offer(row).map(|label| {
        let (modules, id, name) = (modules.clone(), row.id.clone(), row.name.clone());
        button("get", label).on_click(move |_, _, cx| {
            let id = id.clone();
            let (doing, done) = match label {
                "Repair" => (format!("Repairing {name}…"), format!("Repaired {name}.")),
                "Update" => (format!("Updating {name}…"), format!("Updated {name}.")),
                _ => (
                    format!("Installing {name}…"),
                    format!("Installed {name}. Turn it on under Link in the build steps."),
                ),
            };
            modules.update(cx, |s, cx| s.change(doing, done, cx, move |m| m.apply(&id, false)));
        })
    });
    let remove = row.installed.is_some().then(|| {
        let (modules, id, name) = (modules.clone(), row.id.clone(), row.name.clone());
        button("remove", "Remove")
            .kind(ButtonKind::Ghost)
            .on_click(move |_, window, cx| confirm_remove(&modules, id.clone(), name.clone(), window, cx))
    });
    hstack()
        .id(SharedString::from(format!("module-{}", row.id)))
        .gap(Space::S3)
        .pad_x(Space::S3)
        .pad_y(Space::S2)
        .child(glyph)
        .child(
            vstack()
                .grow()
                .gap(Space::S0_5)
                .child(text(Text::BodyStrong, row.name.clone()))
                .child(text(Text::MonoSmall, version_line(row)).fg(Fg::Muted))
                .children((!row.summary.is_empty()).then(|| text(Text::Caption, row.summary.clone()).fg(Fg::Muted)))
                .children(row.note.clone().map(|note| text(Text::Caption, note).intent(Intent::Caution))),
        )
        .child(hstack().gap(Space::S1).align(Align::Center).children(remove).children(get))
}

fn confirm_remove(modules: &Entity<Modules>, id: String, name: String, window: &mut Window, cx: &mut App) {
    let modules = modules.clone();
    let message = "Maps and mods that use it can't link until you turn it off for them or install it again.";
    titanium::overlay::confirm(
        window,
        cx,
        format!("Remove {name}?"),
        message,
        Verb::new("Remove"),
        true,
        move |_, cx| {
            let (id, name) = (id.clone(), name.clone());
            modules.update(cx, |s, cx| {
                s.change(format!("Removing {name}…"), format!("Removed {name}."), cx, move |m| m.apply(&id, true))
            });
        },
    );
}

/// The ZIP's panel: reading it, why it was refused, or what it holds with Install and Cancel.
fn zip_panel(zip: &ZipState, state: &Modules, modules: &Entity<Modules>) -> Stack {
    let file =
        |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string());
    let dismiss = |label: &'static str| {
        let modules = modules.clone();
        Button::new("module-zip-cancel", label).kind(ButtonKind::Ghost).size(ControlSize::Compact).on_click(
            move |_, _, cx| {
                modules.update(cx, |s, cx| {
                    s.zip = None;
                    s.zip_task = None;
                    cx.notify();
                })
            },
        )
    };
    let panel = vstack().gap(Space::S2).pad_x(Space::S3).pad_y(Space::S2);
    match zip {
        ZipState::Checking(path) => panel
            .child(text(Text::Caption, format!("Checking {}…", file(path))).fg(Fg::Muted))
            .child(ProgressLine::new(None)),
        ZipState::Failed(path, error) => panel
            .child(
                Banner::new(
                    "module-zip-error",
                    Intent::Danger,
                    Icon::Error,
                    format!("{} can't be installed", file(path)),
                )
                .message(error.clone()),
            )
            .child(hstack().child(dismiss("Dismiss"))),
        ZipState::Ready(summary) => {
            let mut panel = panel
                .child(text(Text::BodyStrong, format!("Install {} {}?", summary.release, summary.version)))
                .child(text(Text::MonoSmall, summary.path.display().to_string()).fg(Fg::Muted));
            for m in &summary.modules {
                let installed = m.installed.as_ref().map(|v| format!(" · {v} installed now")).unwrap_or_default();
                panel = panel.child(
                    vstack()
                        .gap(Space::S0_5)
                        .child(text(Text::Body, format!("{}{installed}", m.name)))
                        .child(text(Text::Caption, m.summary.clone()).fg(Fg::Muted)),
                );
            }
            // One step is what the title says.
            if summary.steps.len() > 1 {
                panel = panel.child(text(Text::Caption, summary.steps.join(" · ")).fg(Fg::Muted));
            }
            if !summary.problems.is_empty() {
                panel = panel.child(
                    Banner::new("module-zip-problems", Intent::Caution, Icon::Warning, "It can't be installed yet")
                        .message(summary.problems.join("\n")),
                );
            }
            let install =
                Button::new("module-zip-install", "Install").kind(ButtonKind::Primary).size(ControlSize::Compact);
            let install = match state.blocked() {
                Some(reason) => install.disabled(reason),
                None if !summary.can_install() => install.disabled("Resolve the problem above first."),
                None => {
                    let modules = modules.clone();
                    install.on_click(move |_, _, cx| modules.update(cx, |s, cx| s.install_zip(cx)))
                }
            };
            panel.child(hstack().gap(Space::S2).child(install).child(dismiss("Cancel")))
        }
    }
}

fn body(state: &Modules, modules: &Entity<Modules>) -> Stack {
    let mut body = vstack()
        .gap(Space::S3)
        .children(state.zip.as_ref().map(|zip| Card::new().child(zip_panel(zip, state, modules))));
    if state.rows.is_empty() {
        return match state.doing {
            Doing::Nothing if !state.is_looking => body.child(
                text(Text::Body, "No modules are installed. Install one from a ZIP, or drop the ZIP on Blackbird.")
                    .fg(Fg::Muted),
            ),
            _ if state.zip.is_some() => body,
            _ => body.child(
                vstack()
                    .gap(Space::S2)
                    .child(text(Text::Caption, "Looking for modules…").fg(Fg::Muted))
                    .child(ProgressLine::new(None)),
            ),
        };
    }
    let mut list = vstack().gap(Space::S0);
    for (i, row) in state.rows.iter().enumerate() {
        list = list.children((i > 0).then(divider)).child(module_row(row, state, modules));
    }
    body = body.child(Card::new().child(list));
    vstack().max_height(ListHeight::Tall).scroll("modules-scroll").child(body)
}

fn show(modules: Entity<Modules>, window: &mut Window, cx: &mut App) {
    titanium::overlay::open_dialog(window, cx, move |_, cx| {
        let state = modules.read(cx);
        let status = if state.is_looking && state.doing == Doing::Nothing && !state.rows.is_empty() {
            "Looking for updates…".into()
        } else {
            state.message.clone()
        };
        let pick = modules.clone();
        DialogSpec::message("Modules", body(state, &modules), "Close")
            .subtitle(
                "Extra features Dragon can add to a map or mod. You turn them on per project, beside its build steps.",
            )
            .width(Width::Dialog560)
            .status(text(Text::Caption, status))
            .error(state.error.clone())
            .secondary("Install from ZIP…", move |_, cx| pick.update(cx, |s, cx| s.pick_zip(cx)))
    });
}

#[cfg(test)]
// allow: fixtures on disk; the code under test does its IO through bb-modules.
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;

    #[test]
    fn a_row_offers_only_what_would_help() {
        let row = |status, installed: Option<&str>, offered: Option<&str>| ModuleRow {
            id: "m".into(),
            name: "M".into(),
            summary: String::new(),
            status,
            installed: installed.map(Into::into),
            offered: offered.map(Into::into),
            note: None,
        };
        assert_eq!(offer(&row(ModuleStatus::Available, None, Some("1.0.0"))), Some("Install"));
        assert_eq!(offer(&row(ModuleStatus::Installed, Some("1.0.0"), Some("1.0.0"))), None);
        // Offline, a damaged module has nothing to be repaired from.
        assert_eq!(offer(&row(ModuleStatus::Damaged, Some("1.0.0"), None)), None);
        let update = row(ModuleStatus::UpdateAvailable, Some("1.0.0"), Some("1.1.0"));
        assert_eq!((offer(&update), version_line(&update).as_str()), (Some("Update"), "1.0.0 · 1.1.0 is available"));
    }
}
