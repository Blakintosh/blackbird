//! Tools > Components… (BB-COMP-03/05/13): the Mod Tools apps installed for this game, the "Use directly" verdict,
//! and each component's update. The dialog opens at once with a loader; the scan runs off the UI thread and fills it.
//! Modules install from the catalogue, or from a release ZIP: picked with Install from ZIP…, or handed over by
//! setup's "Continue with Blackbird" (`--install-module`, see `handoff`). A ZIP is verified and summarised first, and
//! installs only on the user's Install.

use crate::guard::GuardedSpawn as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use bb_updates::components::ComponentEvent;
use bb_updates::components::scan::RowState;
use titanium::prelude::*;

use crate::updates::{APP_VERSION, Updates};
use crate::workbench::Workbench;

impl Workbench {
    pub(crate) fn open_components(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_components_with(None, window, cx);
    }

    /// A ZIP handed over by `--install-module`, once the install is known (it waits until then).
    pub(crate) fn show_handoff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.install(cx).is_none() || self.updates.read(cx).component_io().is_none() {
            return;
        }
        let taken = cx.guarded_spawn(async { bb_services::handoff::take(&bb_services::logs::data_dir()) });
        cx.spawn_in(window, async move |this, cx| {
            let taken = taken.await;
            this.update_in(cx, |this, window, cx| match taken {
                Ok(Some(zip)) => this.open_components_with(Some(zip), window, cx),
                Ok(None) => {}
                Err(e) => this.set_status(&format!("Couldn't read the module BO3 Mod Tools Setup sent: {e}"), cx),
            })
            .ok();
        })
        .detach();
    }

    /// Tools > Components, with `zip` (when given) inspected and waiting for Install.
    pub(crate) fn open_components_with(&mut self, zip: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let updates = self.updates.clone();
        let Some(io) = updates.read(cx).component_io() else { return };
        let (use_dragon, use_crucible) = {
            let settings = &self.settings.read(cx).snapshot;
            (settings.use_dragon, settings.use_crucible)
        };
        let install = bb_services::build_inputs::Install { game: io.game_path.clone(), tools: io.tools_path.clone() };
        let modules = cx.new(|_| Modules { zip: zip.clone().map(ZipState::Checking), ..Default::default() });
        let state = modules.clone();
        let scan = cx.guarded_spawn(async move {
            let crucible = bb_services::crucible_probe::component(&install.tools, use_crucible);
            let report = io.scan(use_dragon, crucible.as_ref(), APP_VERSION);
            let mut modules = Modules::scan(install, None);
            if let Some(zip) = zip {
                modules.zip = Some(modules.inspect(&zip));
            }
            (report, modules)
        });
        let task = cx.spawn({
            let updates = updates.clone();
            async move |_, cx| {
                let (report, modules) = scan.await;
                state.update(cx, |s, cx| { *s = modules; cx.notify(); });
                updates.update(cx, |u, cx| {
                    u.components_scan = None;
                    u.components_report = Some(Rc::new(report));
                    cx.notify();
                });
            }
        });
        updates.update(cx, |u, _| {
            u.components_scan = Some(task);
            u.components_report = None;
        });
        show(updates, modules, cx.entity(), window, cx);
    }
}

/// While the scan runs: one line and the indeterminate progress line, in the card the rows will fill.
fn loading() -> Card {
    Card::new().child(
        vstack()
            .gap(Space::S2)
            .pad_x(Space::S3)
            .pad_y(Space::S4)
            .child(text(Text::Caption, "Checking what's installed…").fg(Fg::Muted))
            .child(ProgressLine::new(None)),
    )
}

/// A module ZIP on its way to Install: being read, read and waiting for the user, or refused.
#[derive(Clone, Debug)]
enum ZipState {
    Checking(PathBuf),
    Ready(bb_modules::ZipSummary),
    Failed(PathBuf, String),
}

#[derive(Default)]
struct Modules {
    manager: Option<bb_modules::Manager>,
    rows: Vec<bb_modules::ModuleRow>,
    message: String,
    busy: bool,
    zip: Option<ZipState>,
}

impl Modules {
    /// Reads what's installed. `catalogue` reuses one already read (after an install), so the network isn't asked
    /// twice; None reads it afresh (see `Manager::catalogue`).
    fn scan(install: bb_services::build_inputs::Install, catalogue: Option<bb_modules::Catalogue>) -> Self {
        let contributions = bb_services::build_inputs::module_catalogue(&install);
        let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else {
            return Self { message: "LOCALAPPDATA isn't set, so modules can't be managed.".into(), ..Default::default() };
        };
        let (catalogue, message) = match catalogue.map_or_else(|| bb_modules::Manager::catalogue(&local), Ok) {
            Ok(catalogue) => (catalogue, String::new()),
            Err(error) => (Default::default(), error.to_string()),
        };
        let manager = bb_modules::Manager::new(install.tools.into(), local, contributions, catalogue);
        Self { rows: manager.inspect(), manager: Some(manager), message, ..Default::default() }
    }

    /// Checks and reads a ZIP. Blocking: off the UI thread.
    fn inspect(&self, path: &Path) -> ZipState {
        let failed = |e: String| ZipState::Failed(path.to_path_buf(), e);
        let Some(manager) = &self.manager else { return failed("Modules can't be managed here.".into()) };
        match manager.inspect_zip(path) {
            Ok(summary) => ZipState::Ready(summary),
            Err(error) => failed(format!("{error:#}")),
        }
    }

    /// Install from ZIP…: the file picker, then the same check a handed-over ZIP gets.
    fn pick_zip(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let picked = titanium::app::pick_file("Install a module from a ZIP".into(), cx);
        cx.spawn(async move |this, cx| {
            let Some(path) = picked.await else { return };
            this.update(cx, |s, cx| s.check_zip(path, cx)).ok();
        })
        .detach();
    }

    fn check_zip(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.zip = Some(ZipState::Checking(path.clone()));
        self.message.clear();
        cx.notify();
        let Some(manager) = self.manager.clone() else { return };
        let probe = Self { manager: Some(manager), ..Default::default() };
        let task = cx.guarded_spawn(async move { probe.inspect(&path) });
        cx.spawn(async move |this, cx| {
            let state = task.await;
            this.update(cx, |s, cx| {
                s.zip = Some(state);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Install, confirmed: the ZIP is read and verified again, under the shared setup lock.
    fn install_zip(&mut self, bench: Entity<Workbench>, cx: &mut Context<Self>) {
        let Some(ZipState::Ready(summary)) = self.zip.clone() else { return };
        if !summary.can_install() {
            return;
        }
        let Some((manager, install)) = self.ready(&bench, cx) else { return };
        self.busy = true;
        self.message = format!("Installing {} {}…", summary.release, summary.version);
        cx.notify();
        let task = cx.guarded_spawn(async move {
            let result = manager.install_zip(&summary.path);
            let mut next = Self::scan(install, Some(manager.catalogue.clone()));
            next.message = match result {
                Ok(notes) => {
                    let done = format!("Installed {} {}.", summary.release, summary.version);
                    std::iter::once(done).chain(notes).collect::<Vec<_>>().join(" · ")
                }
                Err(error) => {
                    next.zip = Some(ZipState::Ready(summary));
                    format!("Couldn't install: {error:#}")
                }
            };
            next
        });
        Self::finish(task, bench, cx);
    }

    /// The manager and install, when no other job is running; otherwise says why.
    fn ready(
        &mut self,
        bench: &Entity<Workbench>,
        cx: &mut Context<Self>,
    ) -> Option<(bb_modules::Manager, bb_services::build_inputs::Install)> {
        let install = bench.read(cx).install(cx)?;
        let manager = self.manager.clone()?;
        if self.busy || manager.root != Path::new(&install.tools) {
            return None;
        }
        if let Some(reason) = bench.read(cx).updates.read(cx).busy.reason() {
            self.message = reason;
            cx.notify();
            return None;
        }
        Some((manager, install))
    }

    /// The job's result replaces this state, and the build bar re-reads its module contributions at once.
    fn finish(task: Task<Self>, bench: Entity<Workbench>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let next = task.await;
            bench.update(cx, |b, cx| b.refresh_launch_env(cx));
            this.update(cx, |s, cx| {
                *s = next;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn change(&mut self, bench: Entity<Workbench>, id: String, remove: bool, cx: &mut Context<Self>) {
        let Some((manager, install)) = self.ready(&bench, cx) else { return };
        self.busy = true;
        self.message = format!("Updating {id}…");
        cx.notify();
        let task = cx.guarded_spawn(async move {
            let result = manager.apply(&id, remove);
            let mut next = Self::scan(install, Some(manager.catalogue.clone()));
            next.message = match result {
                Ok(notes) => notes.join(" · "),
                Err(error) => error.to_string(),
            };
            next
        });
        Self::finish(task, bench, cx);
    }
}

/// The ZIP's panel: reading it, why it was refused, or what it holds with Install and Cancel.
fn zip_panel(state: &ZipState, busy: bool, modules: &Entity<Modules>, bench: &Entity<Workbench>) -> AnyElement {
    let file = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string());
    let cancel = {
        let modules = modules.clone();
        Button::new("module-zip-cancel", "Cancel").kind(ButtonKind::Ghost).size(ControlSize::Compact).on_click(
            move |_, _, cx| {
                modules.update(cx, |s, cx| {
                    s.zip = None;
                    cx.notify();
                })
            },
        )
    };
    let panel = vstack().gap(Space::S2).pad_x(Space::S3).pad_y(Space::S2);
    match state {
        ZipState::Checking(path) => panel
            .child(text(Text::Caption, format!("Checking {}…", file(path))).fg(Fg::Muted))
            .child(ProgressLine::new(None))
            .into_any_element(),
        ZipState::Failed(path, error) => panel
            .child(
                Banner::new("module-zip-error", Intent::Danger, Icon::Error, format!("{} can't be installed", file(path)))
                    .message(error.clone()),
            )
            .child(hstack().child(cancel))
            .into_any_element(),
        ZipState::Ready(summary) => {
            let mut panel = panel.child(text(Text::BodyStrong, format!("Install {} {}?", summary.release, summary.version)));
            panel = panel.child(text(Text::MonoSmall, summary.path.display().to_string()).fg(Fg::Muted));
            for m in &summary.modules {
                let installed = m.installed.as_ref().map(|v| format!(" · {v} installed now")).unwrap_or_default();
                panel = panel.child(
                    vstack()
                        .gap(Space::S0_5)
                        .child(text(Text::Body, format!("{}{installed}", m.name)))
                        .child(text(Text::Caption, m.summary.clone()).fg(Fg::Muted)),
                );
            }
            if !summary.steps.is_empty() {
                panel = panel.child(text(Text::Caption, summary.steps.join(" · ")).fg(Fg::Muted));
            }
            if !summary.problems.is_empty() {
                panel = panel.child(
                    Banner::new("module-zip-problems", Intent::Caution, Icon::Warning, "This ZIP can't install yet")
                        .message(summary.problems.join("\n")),
                );
            }
            let install = {
                let (modules, bench) = (modules.clone(), bench.clone());
                let button = Button::new("module-zip-install", "Install").kind(ButtonKind::Primary).size(ControlSize::Compact);
                if busy {
                    button.disabled("A module operation is running")
                } else if !summary.can_install() {
                    button.disabled("Resolve the problems above first")
                } else {
                    button.on_click(move |_, _, cx| modules.update(cx, |s, cx| s.install_zip(bench.clone(), cx)))
                }
            };
            panel.child(hstack().gap(Space::S2).child(install).child(cancel)).into_any_element()
        }
    }
}

fn show(updates: Entity<Updates>, modules: Entity<Modules>, bench: Entity<Workbench>, window: &mut Window, cx: &mut App) {
    titanium::overlay::open_dialog(window, cx, move |_, cx| {
        let u = updates.read(cx);
        let check = updates.clone();
        let Some(report) = u.components_report.clone() else {
            return DialogSpec::message("Components", loading(), "Close")
                .subtitle(u.install_game().map(|g| format!("Installed for {g}")).unwrap_or_default())
                .width(Width::Dialog560)
                .secondary("Check for updates", move |_, cx| check.update(cx, |u, cx| u.check_components(cx)));
        };
        let status = u.components_status();
        let status = if status.is_empty() {
            "Stock Library and Dragon are picked up automatically when they are installed.".to_string()
        } else {
            status
        };
        let (title, intent) = if report.use_directly {
            ("Use directly is on", Intent::Positive)
        } else {
            ("Use directly is off", Intent::Caution)
        };
        let mut rows = vstack().gap(Space::S0);
        for (i, row) in report.rows.iter().enumerate() {
            let update = u.comps.find(row.id).cloned();
            let glyph = match row.state {
                RowState::Ready => Glyph::new(Icon::CircleCheck, Some(Intent::Positive), ""),
                RowState::Attention => Glyph::new(Icon::Warning, Some(Intent::Caution), ""),
                RowState::Missing => Glyph::new(Icon::CircleDashed, None, ""),
            };
            let install = update.as_ref().filter(|u| u.can_install_now()).map(|item| {
                let (updates, id) = (updates.clone(), item.id().to_string());
                Button::new(SharedString::from(format!("update-{}", row.id)), "Update")
                    .kind(ButtonKind::Primary)
                    .size(ControlSize::Compact)
                    .on_click(move |_, _, cx| {
                        let id = Some(id.clone());
                        updates.update(cx, |u, cx| u.comp_event(ComponentEvent::Install { id }, cx));
                    })
            });
            // Get is hidden while an update shows.
            let get = row.action.filter(|_| update.is_none()).map(|(label, url)| {
                Button::new(SharedString::from(format!("get-{}", row.id)), label)
                    .kind(ButtonKind::Ghost)
                    .size(ControlSize::Compact)
                    .on_click(move |_, _, cx| cx.open_url(url))
            });
            if i > 0 {
                rows = rows.child(divider());
            }
            rows = rows.child(
                hstack()
                    .id(SharedString::from(format!("component-{}", row.id)))
                    .gap(Space::S3)
                    .pad_x(Space::S3)
                    .pad_y(Space::S2)
                    .child(glyph)
                    .child(
                        vstack()
                            .grow()
                            .gap(Space::S0_5)
                            .child(text(Text::BodyStrong, row.name))
                            .child(text(Text::MonoSmall, row.state_text.clone()).fg(Fg::Muted))
                            .children(update.as_ref().map(|item| text(Text::Caption, item.state_text())))
                            .child(text(Text::Caption, row.detail.clone()).fg(Fg::Muted)),
                    )
                    .child(vstack().gap(Space::S1).children(install).children(get)),
            );
        }
        let pending_zip = modules.read(cx).zip.as_ref().map(|zip| {
            let busy = modules.read(cx).busy;
            Card::new().child(zip_panel(zip, busy, &modules, &bench))
        });
        rows = modules_rows(rows, &modules, &bench, cx);
        let body = vstack()
            .gap(Space::S3)
            .children(pending_zip)
            .child({
                let icon = match intent {
                    Intent::Positive => Icon::CircleCheck,
                    Intent::Caution => Icon::Warning,
                    Intent::Danger => Icon::Error,
                    _ => Icon::Info,
                };
                Banner::new("use-directly", intent, icon, title).message(report.use_directly_reason.clone())
            })
            .child(Card::new().child(rows));
        let scroll = vstack().max_height(ListHeight::Tall).scroll("components-scroll").child(body);
        DialogSpec::message("Components", scroll, "Close")
            .subtitle(format!("Installed for {}", report.install_path))
            .width(Width::Dialog560)
            .status(text(Text::Caption, status))
            .secondary("Check for updates", move |_, cx| check.update(cx, |u, cx| u.check_components(cx)))
    });
}

/// The Modules part of the card: Install from ZIP…, the ZIP waiting for Install, and each module's actions.
fn modules_rows(mut rows: Stack, modules: &Entity<Modules>, bench: &Entity<Workbench>, cx: &App) -> Stack {
    let state = modules.read(cx);
    let from_zip = {
        let modules = modules.clone();
        let button = Button::new("module-from-zip", "Install from ZIP…").kind(ButtonKind::Ghost).size(ControlSize::Compact);
        if state.busy || state.manager.is_none() {
            button.disabled("A module operation is running")
        } else {
            button.on_click(move |_, _, cx| modules.update(cx, |s, cx| s.pick_zip(cx)))
        }
    };
    rows = rows.child(divider()).child(
        hstack()
            .gap(Space::S2)
            .pad_x(Space::S3)
            .pad_y(Space::S2)
            .child(vstack().grow().child(text(Text::BodyStrong, "Modules")))
            .child(from_zip),
    );
    if state.rows.is_empty() && state.message.is_empty() && state.zip.is_none() {
        rows = rows.child(
            text(Text::Caption, "No modules found yet. Install one from a ZIP, or check your connection and reopen.")
                .fg(Fg::Muted),
        );
    }
    for module in &state.rows {
        let mut line = hstack().gap(Space::S2).pad_x(Space::S3).pad_y(Space::S2)
            .child(vstack().grow().child(text(Text::BodyStrong, module.name.clone()))
                .child(text(Text::Caption, format!("{} {}", module.state, module.version)).fg(Fg::Muted)));
        let action = |label: &'static str, remove: bool| {
            let (modules, bench, id) = (modules.clone(), bench.clone(), module.id.clone());
            let button = Button::new(SharedString::from(format!("module-{label}-{id}")), label)
                .size(ControlSize::Compact)
                .on_click(move |_, _, cx| modules.update(cx, |s, cx| s.change(bench.clone(), id.clone(), remove, cx)));
            if state.busy { button.disabled("A module operation is running") } else { button }
        };
        if module.offered && module.state != "Incompatible" {
            line = line.child(action(match module.state {
                "Update available" => "Update",
                _ if module.managed => "Repair",
                _ => "Install",
            }, false));
        }
        if module.managed { line = line.child(action("Uninstall", true)); }
        rows = rows.child(line);
    }
    if !state.message.is_empty() { rows = rows.child(text(Text::Caption, state.message.clone())); }
    rows
}

#[cfg(test)]
// allow: fixtures on disk; the code under test does its IO through bb-modules.
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn modules(root: &Path, local: &Path) -> Modules {
        let manager = bb_modules::Manager::new(root.into(), local.into(), Default::default(), Default::default());
        Modules { manager: Some(manager), ..Default::default() }
    }

    fn sample_zip(path: &Path) {
        let data = b"sample";
        let payload = path.with_extension("payload");
        std::fs::write(&payload, data).unwrap();
        let sha = bb_updates::feed::sha256_hex(&payload).unwrap();
        let manifest = serde_json::json!({"schema":"bo3mt.components/1","release":"sample","repo":"x/sample","version":"2.0.0",
            "components":[{"id":"sample","name":"Sample","summary":"A test module","files":[
                {"path":"bin/sample.txt","size":data.len(),"sha256":sha}]}]});
        let mut w = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        w.start_file("sample.json", zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(manifest.to_string().as_bytes()).unwrap();
        w.start_file("bin/sample.txt", zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(data).unwrap();
        w.finish().unwrap();
    }

    #[test]
    fn a_handed_over_zip_is_summarised_and_waits_for_install() {
        let temp = tempfile::tempdir().unwrap();
        let (root, local, data) = (temp.path().join("BO3"), temp.path().join("local"), temp.path().join("data"));
        std::fs::create_dir_all(&root).unwrap();
        // As setup hands it over: <release>-<version>.zip, forwarded to the running Blackbird.
        let zip = temp.path().join("sample-2.0.0.zip");
        sample_zip(&zip);
        let arg = crate::handoff::parse(["--install-module".into(), zip.clone().into_os_string()]).unwrap();
        bb_services::handoff::forward(&data, &arg).unwrap();
        let taken = bb_services::handoff::take(&data).unwrap().unwrap();
        assert_eq!(taken, zip);
        let m = modules(&root, &local);
        let state = m.inspect(&taken);
        assert!(matches!(state, ZipState::Ready(_)), "{state:?}");
        let ZipState::Ready(summary) = state else { return };
        assert!(summary.can_install());
        assert_eq!((summary.release.as_str(), summary.version.as_str()), ("sample", "2.0.0"));
        assert_eq!(summary.modules[0].name, "Sample");
        // Inspecting installs nothing: that waits for the Install button.
        assert!(!root.join("bin/sample.txt").exists());
        // Install is what the button runs.
        m.manager.as_ref().unwrap().install_zip(&summary.path).unwrap();
        assert_eq!(std::fs::read(root.join("bin/sample.txt")).unwrap(), b"sample");
    }

    #[test]
    fn a_missing_or_broken_zip_shows_why_inline() {
        let temp = tempfile::tempdir().unwrap();
        let m = modules(&temp.path().join("BO3"), &temp.path().join("local"));
        let error = |p: &Path| match m.inspect(p) {
            ZipState::Failed(path, why) => {
                assert_eq!(path, p);
                why
            }
            other => format!("not refused: {other:?}"),
        };
        assert!(error(&temp.path().join("gone.zip")).contains("isn't there"));
        assert!(error(temp.path()).contains("isn't a file"));
        let corrupt = temp.path().join("corrupt.zip");
        std::fs::write(&corrupt, b"PK nope").unwrap();
        assert!(error(&corrupt).contains("Not a readable ZIP"));
        let text = temp.path().join("notes.txt");
        std::fs::write(&text, b"x").unwrap();
        assert!(error(&text).contains("isn't a .zip"));
        let no_manager = Modules::default();
        assert!(matches!(no_manager.inspect(&corrupt), ZipState::Failed(..)));
    }
}
