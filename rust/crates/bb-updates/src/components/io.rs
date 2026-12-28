//! The component updates' effects (BB-COMP-07..10): checking each installed component through its CLI or the feed,
//! downloading, what blocks an install, and the interpreter that runs a [`ComponentEffect`]. Installing is in
//! `install.rs`. Blocking: run it off the UI thread.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bb_core::build::dragon;

use super::contract::{self, FeedRelease, parse_check, with_feed};
use super::install::conflict_text;
use super::journal::{self, Undone};
use super::registry::{RegistryPaths, install_hash, read_text_field};
use super::spec::{ComponentSpec, ULTRASOUND, specs};
use super::watch::{ComponentEffect, ComponentEvent, UpdateItem};
use crate::app::io::with_suffix as beside;
use crate::feed::{self, BundleProblem, FEED_TIMEOUT, FetchError, Location};
use crate::runner::{CLI_TIMEOUT, PROBE_TIMEOUT, ToolRunner};
use crate::text::{compare_versions, join_and, normalize_bundle_path};

/// Why nothing may touch the tools right now, as a phrase ("a build is running"), or None (BB-COMP-10).
pub trait BusyProbe: Send + Sync {
    fn busy_reason(&self) -> Option<String>;

    /// Keeps the Mod Tools for one install until the answer is dropped, or says what has them.
    fn reserve(&self) -> Result<Box<dyn std::any::Any + Send>, String> {
        self.busy_reason().map_or_else(|| Ok(Box::new(()) as _), Err)
    }
}

impl<F: Fn() -> Option<String> + Send + Sync> BusyProbe for F {
    fn busy_reason(&self) -> Option<String> {
        self()
    }
}

/// Why these components' files are in use right now (a process running from `root`), or None.
pub trait InUseProbe: Send + Sync {
    fn in_use_reason(&self, root: &Path, specs: &[&'static ComponentSpec]) -> Option<String>;
}

/// The real probe: Dragon, `stocklib`, `snd_convert` or Radiant (with the plugin installed) running from this install.
#[derive(Clone, Copy, Debug, Default)]
pub struct ProcessInUse;

impl InUseProbe for ProcessInUse {
    fn in_use_reason(&self, root: &Path, specs: &[&'static ComponentSpec]) -> Option<String> {
        in_use_reason_with(root, specs, &|name, root| running_from(name, root))
    }
}

/// The rule, with "is `name` running from `root`" injected.
pub fn in_use_reason_with(
    root: &Path,
    specs: &[&'static ComponentSpec],
    running: &dyn Fn(&str, &Path) -> bool,
) -> Option<String> {
    for spec in specs {
        if spec.process_names.iter().any(|name| running(name, root)) {
            return Some(
                match spec.id {
                    "dragon" => "Dragon is linking right now. It installs when the link finishes.",
                    "ultrasound" => "Ultrasound is converting sounds right now. It installs when that finishes.",
                    _ => "Apex or Radiant has the Stock Library open. Close them to update it, or wait here.",
                }
                .to_string(),
            );
        }
        if let (Some(radiant), Some(plugin)) = (spec.plugin_process, spec.plugin())
            && let Some(requires) = plugin.requires_file
            && root.join(normalize_bundle_path(requires).replace('/', "\\")).is_file()
            && running(radiant, root)
        {
            return Some("Radiant has the Stock Library plugin open. Close it to update, or wait here.".to_string());
        }
    }
    None
}

/// Whether a process named `name` runs from under `root`. One whose path can't be read counts as in use.
fn running_from(name: &str, root: &Path) -> bool {
    let Ok(pids) = winx::processes::pids_by_name(name) else { return false };
    let root = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf()).to_string_lossy().to_lowercase();
    pids.into_iter().any(|pid| crate::win32::image_path(pid).is_none_or(|path| path.to_lowercase().starts_with(&root)))
}

/// Waits between looks. The real one waits on a channel that nothing sends to, so nothing sleeps a thread.
pub trait Wait: Send + Sync {
    fn wait(&self, duration: Duration);
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ChannelWait;

impl Wait for ChannelWait {
    fn wait(&self, duration: Duration) {
        if duration.is_zero() {
            return;
        }
        let (_keep, rx) = std::sync::mpsc::channel::<()>();
        // Times out by design: the wait is the point.
        if rx.recv_timeout(duration).is_ok() {}
    }
}

/// Everything the component effects need, built once by the app.
#[derive(Clone)]
pub struct ComponentIo {
    pub game_path: String,
    pub tools_path: String,
    pub registry: RegistryPaths,
    /// Where bundles are downloaded: `%TEMP%\gscode-updates`, with a folder per install in it.
    pub download_folder: PathBuf,
    pub log_file: Option<PathBuf>,
    /// `BO3MT_UPDATE_FEED` (legacy `GSCODE_UPDATE_FEED`).
    pub feed_override: Option<String>,
    /// `BLACKBIRD_DRAGON`.
    pub dragon_override: Option<String>,
    /// `blackbird/<version>`.
    pub user_agent: String,
    pub runner: Arc<dyn ToolRunner>,
    pub busy: Arc<dyn BusyProbe>,
    pub in_use: Arc<dyn InUseProbe>,
    pub waiter: Arc<dyn Wait>,
}

/// Why one component's check didn't work: logged, and counted in the summary.
pub(crate) type CheckError = String;

impl ComponentIo {
    /// The tools folder, or the game folder without one.
    pub fn root(&self) -> String {
        if self.tools_path.is_empty() { self.game_path.clone() } else { self.tools_path.clone() }
    }

    /// The folder a component's files are relative to: the tools folder, or the game folder for Ultrasound.
    pub fn root_of(&self, spec: &ComponentSpec) -> PathBuf {
        if spec.uses_game_folder && !self.game_path.is_empty() {
            PathBuf::from(&self.game_path)
        } else {
            PathBuf::from(self.root())
        }
    }

    /// Where a component's bundle and backups are kept for this install.
    pub(super) fn downloads(&self, spec: &ComponentSpec) -> PathBuf {
        self.download_folder.join(install_hash(&self.root_of(spec).to_string_lossy())).join(spec.id)
    }

    pub fn exe_of(&self, spec: &ComponentSpec) -> PathBuf {
        let path = self.root_of(spec).join(normalize_bundle_path(spec.exe_path).replace('/', "\\"));
        std::path::absolute(&path).unwrap_or(path)
    }

    /// `TA_GAME_PATH`/`TA_TOOLS_PATH` for the install, plus the test feed.
    pub(crate) fn cli_env(&self, spec: &ComponentSpec) -> Vec<(String, String)> {
        with_feed(dragon::install_environment(&self.game_path, &self.root()), spec, self.feed_override.as_deref())
    }

    /// Appends `[yyyy-MM-dd HH:mm:ss] Components: <message>` to `updates.log` (BB-COMP-16). Best effort.
    pub fn log(&self, message: &str) {
        if let Some(file) = &self.log_file {
            crate::append_log(file, &crate::text::log_line(chrono::Local::now(), "Components", message));
        }
    }

    /// Runs one effect and sends the events it produces.
    pub fn run(&self, effect: ComponentEffect, send: &mut dyn FnMut(ComponentEvent)) {
        match effect {
            ComponentEffect::ProbeBusy { after } => {
                self.waiter.wait(after);
                send(ComponentEvent::BusyProbed(self.busy.busy_reason()));
            }
            ComponentEffect::RunChecks { user_asked } => match self.clean_leftovers() {
                Ok(conflicts) => {
                    let (updates, mut summary) = self.check_all(user_asked);
                    for conflict in conflicts {
                        summary = format!("{summary} {conflict}");
                    }
                    send(ComponentEvent::Checked { updates, summary });
                }
                // Something took the tools since the last look, so the check goes back to waiting.
                Err(busy) => send(ComponentEvent::BusyProbed(Some(busy))),
            },
            ComponentEffect::Download(item) => {
                let id = item.id().to_string();
                let result = self.download(&item, &mut |progress| {
                    send(ComponentEvent::DownloadProgress { id: id.clone(), progress })
                });
                send(ComponentEvent::Downloaded { id, result });
            }
            ComponentEffect::ProbeBlocker { ids, after, purpose } => {
                self.waiter.wait(after);
                send(ComponentEvent::BlockerProbed { purpose, blocker: self.blocker(&ids) });
            }
            ComponentEffect::Install(item) => send(self.install_if_free(&item)),
            ComponentEffect::Log(message) => self.log(&message),
            ComponentEffect::NotifyInstalled => {}
        }
    }

    /// Installs `item` with the tools reserved, if its files are free and still the ones the check saw.
    fn install_if_free(&self, item: &UpdateItem) -> ComponentEvent {
        let (id, spec) = (item.id().to_string(), item.spec);
        let refused = |why: String| ComponentEvent::Installed { id: id.clone(), error: Some(why) };
        // A build may have started since the last look.
        let _held = match self.busy.reserve() {
            Ok(held) => held,
            Err(busy) => {
                return refused(format!("{}. Try again when that finishes.", crate::text::capitalize(&busy)));
            }
        };
        // Another program may have opened the files since then, or since the item before this one.
        if let Some(blocker) = self.in_use.in_use_reason(&self.root_of(spec), &[spec]) {
            return refused(blocker);
        }
        // One that couldn't be undone still needs the copies this one would replace.
        match self.recover(spec) {
            Ok(None) => {}
            Ok(Some(conflict)) => return refused(conflict),
            Err(_) => {
                return refused(format!(
                    "An earlier update of {} couldn't be undone yet. Close it, then try again.",
                    spec.display_name
                ));
            }
        }
        // Verifying the game's files puts Treyarch's converter back over Ultrasound, and that one is never replaced.
        if feed::sha256_hex(&self.exe_of(spec)).ok().as_ref() != Some(&item.replaces) {
            return ComponentEvent::Changed { id };
        }
        match Self::open_bundle(item) {
            Some(bundle) => ComponentEvent::Installed { error: self.install(item, bundle), id },
            None => ComponentEvent::BundleLost { id },
        }
    }

    /// What blocks installing `ids` now: a build or upload, or a process holding their files.
    pub fn blocker(&self, ids: &[String]) -> Option<String> {
        if ids.is_empty() {
            return None;
        }
        if let Some(busy) = self.busy.busy_reason() {
            return Some(format!("{}. It installs when that finishes.", crate::text::capitalize(&busy)));
        }
        let targets: Vec<&'static ComponentSpec> =
            specs().into_iter().filter(|s| ids.iter().any(|id| id == s.id)).collect();
        // Each component is looked for under its own folder (Ultrasound's is the game folder).
        let mut roots: Vec<(PathBuf, Vec<&'static ComponentSpec>)> = Vec::new();
        for spec in targets {
            let root = self.root_of(spec);
            match roots.iter_mut().find(|(r, _)| *r == root) {
                Some((_, group)) => group.push(spec),
                None => roots.push((root, vec![spec])),
            }
        }
        roots.iter().find_map(|(root, group)| self.in_use.in_use_reason(root, group))
    }

    // ── Checking ────────────────────────────────────────────────────────────

    /// Checks every installed component. Returns the updates and the summary line.
    pub fn check_all(&self, user_asked: bool) -> (Vec<UpdateItem>, String) {
        let mut updates = Vec::new();
        let mut installed = Vec::new();
        let mut failed = Vec::new();
        for spec in specs() {
            let exe = self.exe_of(spec);
            if !exe.is_file() || !self.is_installed(spec, &exe) {
                continue;
            }
            installed.push(spec.display_name);
            match self.check_one(spec, &exe) {
                Ok(Some(update)) => updates.push(update),
                Ok(None) => {}
                Err(why) => {
                    failed.push(spec.display_name);
                    let who = if user_asked { "Check" } else { "Automatic check" };
                    self.log(&format!("{who} of {} failed: {why}", spec.display_name));
                }
            }
        }
        let summary = check_summary(&installed, &failed, &updates);
        (updates, summary)
    }

    /// Whether `exe` is this component. Dragon's and the Stock Library's paths are their own; Ultrasound takes over
    /// Treyarch's `snd_convert.exe`, so it counts only when its version resource names Ultrasound, or its registry
    /// entry names this exe and the exe isn't marked as Treyarch's or Activision's (BB-COMP-04).
    pub fn is_installed(&self, spec: &ComponentSpec, exe: &Path) -> bool {
        if spec.id != ULTRASOUND.id {
            return true;
        }
        let info = crate::win32::version_info(exe).unwrap_or_default();
        let registered = read_text_field(&self.registry.entry(&self.game_path, spec.id), "path");
        ultrasound_rule(&info, registered.as_deref(), exe)
    }

    fn check_one(&self, spec: &'static ComponentSpec, exe: &Path) -> Result<Option<UpdateItem>, CheckError> {
        let replaces = feed::sha256_hex(exe).map_err(|e| format!("its program can't be read ({e})"))?;
        // The component's own check (it caches daily and knows its feed). A build that predates the flag answers
        // with usage text or an error that isn't JSON; then the same question is asked of the feed directly.
        let args: Vec<String> = spec.check_args.iter().map(ToString::to_string).collect();
        let cli = self.runner.run(exe, &args, &self.cli_env(spec), CLI_TIMEOUT);
        let info = if cli.started { parse_check(&cli.output()) } else { None };
        if info.is_none() {
            let how = if cli.started { format!("exit {}", cli.exit_code) } else { "didn't start".into() };
            self.log(&format!("{} has no update check ({how}); reading the release feed.", spec.display_name));
        }
        let Some(current) =
            info.as_ref().and_then(|i| i.current.clone()).or_else(|| self.current_version_of(spec, exe))
        else {
            self.log(&format!("{}: its version can't be read, so no update is offered.", spec.display_name));
            return Ok(None);
        };
        let update = decide_update(spec, &current, info, || self.fetch_release(spec))?;
        Ok(update.map(|item| UpdateItem { replaces, ..item }))
    }

    /// The installed version when the check didn't say: Dragon's `-capabilities`, the exe's product version, or
    /// the component's registry entry (when it names this exe).
    fn current_version_of(&self, spec: &ComponentSpec, exe: &Path) -> Option<String> {
        let mut text = if spec.id == "dragon" { self.dragon_info(exe).and_then(|i| i.version) } else { None };
        if text.is_none() {
            text = crate::win32::version_info(exe)
                .and_then(|v| v.product_version)
                .map(|v| v.split('+').next().unwrap_or("").trim().to_string());
        }
        if text.as_deref().is_none_or(str::is_empty) {
            let entry = self.registry.entry(&self.game_path, spec.id);
            if let Some(registered) = read_text_field(&entry, "version")
                && read_text_field(&entry, "path").is_none_or(|p| same_path(Path::new(&p), exe))
            {
                text = Some(registered);
            }
        }
        text.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
    }

    /// The Dragon Blackbird would link with, for its registry entry (BB-COMP-02): `BLACKBIRD_DRAGON` or the
    /// installed one, and what `-capabilities` says when it's there.
    pub fn dragon_state(&self) -> super::registry::DragonState {
        let configured = dragon::configured_path(self.dragon_override.as_deref(), &self.root());
        let found = Path::new(&configured).is_file();
        let info = if found { self.dragon_info(Path::new(&configured)) } else { None };
        super::registry::DragonState {
            found,
            version: info.as_ref().and_then(|i| i.version.clone()),
            has_stock_carry: info.as_ref().is_some_and(dragon::DragonInfo::has_stock_carry),
            dev_build: dragon::is_override(self.dragon_override.as_deref(), &configured),
            configured,
        }
    }

    /// Rewrites Blackbird's own entry in the registry from the install and the Dragon toggle. Best effort.
    pub fn write_blackbird_entry(&self, version: &str, use_dragon: bool) {
        let dragon = self.dragon_state();
        let exe = std::env::current_exe().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        let inputs = super::registry::EntryInputs {
            install: &self.game_path,
            version,
            exe_path: &exe,
            use_dragon,
            dragon: &dragon,
        };
        super::registry::ComponentRegistry::new(self.registry.clone()).write(&inputs, chrono::Utc::now());
    }

    /// Notes how a project's link went in Blackbird's registry entry (BB-DRAG-06). Best effort.
    pub fn record_link(
        &self,
        version: &str,
        use_dragon: bool,
        project: &str,
        outcome: &bb_core::build::command::LinkOutcome,
    ) {
        let dragon = self.dragon_state();
        let exe = std::env::current_exe().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        let inputs = super::registry::EntryInputs {
            install: &self.game_path,
            version,
            exe_path: &exe,
            use_dragon,
            dragon: &dragon,
        };
        super::registry::ComponentRegistry::new(self.registry.clone()).record_build(
            &inputs,
            project,
            outcome,
            chrono::Utc::now(),
        );
    }

    /// What `dragon -capabilities` says.
    pub fn dragon_info(&self, exe: &Path) -> Option<dragon::DragonInfo> {
        let env = dragon::install_environment(&self.game_path, &self.root());
        let result = self.runner.run(exe, &["-capabilities".to_string()], &env, PROBE_TIMEOUT);
        dragon::parse_capabilities(&format!("{}{}", result.stderr, result.stdout))
    }

    fn fetch_release(&self, spec: &ComponentSpec) -> Result<FeedRelease, CheckError> {
        let url = contract::feed_for(spec, self.feed_override.as_deref());
        let json = feed::read_feed(&url, &self.user_agent, FEED_TIMEOUT).map_err(|e| match e {
            FetchError::Status(404) => "no release has been published yet".to_string(),
            FetchError::Status(code) => format!("the feed answered {code}"),
            FetchError::Timeout => "the feed can't be reached (timed out)".to_string(),
            FetchError::BadUrl | FetchError::Io(_) => format!("the feed can't be reached ({e})"),
        })?;
        contract::parse_feed_release(&json, spec).ok_or_else(|| "the feed's answer can't be read".to_string())
    }

    // ── Downloading ─────────────────────────────────────────────────────────

    /// Downloads and verifies `item`'s bundle to its folder for this install, reusing one already there with the right
    /// digest. Errors are phrases ("the download isn't offered over https").
    pub fn download(&self, item: &UpdateItem, progress: &mut dyn FnMut(f64)) -> Result<PathBuf, String> {
        let folder = self.downloads(item.spec);
        let path = folder.join(item.spec.bundle_name(&item.latest));
        if path.is_file() && feed::sha256_hex(&path).is_ok_and(|h| h == item.digest) {
            validate(&path, item.spec)?;
            return Ok(path);
        }
        let part = beside(&path, ".part");
        let result = self.download_part(item, &folder, &part, progress).and_then(|()| {
            std::fs::rename(&part, &path).map_err(|_| "the download stopped; check your connection".to_string())
        });
        feed::try_delete(&part);
        result?;
        validate(&path, item.spec)?;
        Ok(path)
    }

    fn download_part(
        &self,
        item: &UpdateItem,
        folder: &Path,
        part: &Path,
        progress: &mut dyn FnMut(f64),
    ) -> Result<(), String> {
        let stopped = || "the download stopped; check your connection".to_string();
        std::fs::create_dir_all(folder).map_err(|_| stopped())?;
        let location = Location::parse(&item.bundle_url).ok_or_else(stopped)?;
        if let Location::Http { https: false, loopback: false, .. } = location {
            return Err("the download isn't offered over https".into());
        }
        {
            let mut out = std::fs::File::create(part).map_err(|_| stopped())?;
            let mut report = |received: u64, total: u64| {
                #[allow(clippy::cast_precision_loss)]
                progress(if total > 0 { (received as f64 / total as f64).clamp(0.0, 1.0) } else { 0.0 });
            };
            feed::download_to(&location, &mut out, &self.user_agent, item.bundle_size, &mut report).map_err(
                |e| match e {
                    FetchError::Status(code) => format!("the server answered {code}"),
                    _ => stopped(),
                },
            )?;
        }
        progress(1.0);
        if feed::sha256_hex(part).map_err(|_| stopped())? != item.digest {
            return Err("the download didn't match its checksum, so it wasn't kept".into());
        }
        Ok(())
    }

    /// Clears what an earlier install left beside the components' files, putting back one that was cut off. The tools
    /// are reserved only when there is something to clear; an error is what has them ("a build is running"). Returns a
    /// sentence for each component whose files were changed since, so they weren't put back.
    pub fn clean_leftovers(&self) -> Result<Vec<String>, String> {
        let left: Vec<_> = specs().into_iter().filter(|spec| self.has_leftovers(spec)).collect();
        if left.is_empty() {
            return Ok(Vec::new());
        }
        let _held = self.busy.reserve()?;
        let mut conflicts = Vec::new();
        for spec in left {
            // One that's running keeps its files until the next check or install.
            if self.in_use.in_use_reason(&self.root_of(spec), &[spec]).is_none() {
                // It has logged why, and the next check or install tries again.
                conflicts.extend(self.recover(spec).ok().flatten());
            }
        }
        Ok(conflicts)
    }

    fn has_leftovers(&self, spec: &ComponentSpec) -> bool {
        self.backups(spec).exists()
            || self.targets(spec).iter().any(|t| beside(t, ".old").is_file() || beside(t, ".new").is_file())
    }

    /// Where `spec`'s files go in this install.
    fn targets(&self, spec: &ComponentSpec) -> Vec<PathBuf> {
        let root = self.root_of(spec);
        spec.files.iter().map(|f| root.join(normalize_bundle_path(f.path).replace('/', "\\"))).collect()
    }

    /// Undoes an install of `spec` that was cut off or couldn't be put back, then clears what it left beside the files.
    /// Returns a sentence when files were changed since and stay as they are. An error (logged) means it still has to be
    /// undone.
    pub(super) fn recover(&self, spec: &ComponentSpec) -> std::io::Result<Option<String>> {
        let failed = |error: &std::io::Error| {
            self.log(&format!("{}: an earlier install couldn't be undone: {error}", spec.display_name));
        };
        let targets = self.targets(spec);
        let mut undone = journal::undo(&self.backups(spec), &self.root_of(spec)).inspect_err(failed)?;
        if undone == Undone::Nothing {
            // Blackbird 1.0 kept no journal: when its swap was cut off between two renames, the old file is only here.
            for target in targets.iter().filter(|t| !t.exists() && beside(t, ".old").is_file()) {
                std::fs::rename(beside(target, ".old"), target).inspect_err(failed)?;
                undone = Undone::All;
            }
        }
        for target in &targets {
            feed::try_delete(&beside(target, ".old"));
            feed::try_delete(&beside(target, ".new"));
        }
        let conflict = match undone {
            Undone::Nothing => return Ok(None),
            Undone::All => None,
            Undone::Conflict(kept) => Some(conflict_text(spec.display_name, &kept)),
        };
        let undone = || format!("{}: an interrupted install was undone; the old files are back.", spec.display_name);
        self.log(&conflict.clone().unwrap_or_else(undone));
        Ok(conflict)
    }
}

fn validate(zip: &Path, spec: &ComponentSpec) -> Result<(), String> {
    feed::validate_bundle(zip, spec.exe_path).map_err(|p| match p {
        BundleProblem::NotAZip => "the download isn't a readable zip".to_string(),
        BundleProblem::OutsideFolder => "the download has files outside the Black Ops III folder".to_string(),
        BundleProblem::MissingExe => format!("the download doesn't contain {}", spec.exe_path),
    })
}

pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    let full = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().to_lowercase();
    full(a) == full(b)
}

/// Ultrasound's detection rule over what the exe and the registry say.
pub fn ultrasound_rule(info: &crate::win32::VersionInfo, registered_path: Option<&str>, exe: &Path) -> bool {
    let has = |text: &Option<String>, word: &str| {
        text.as_deref().is_some_and(|t| t.to_lowercase().contains(&word.to_lowercase()))
    };
    if has(&info.product_name, ULTRASOUND.display_name) {
        return true;
    }
    let marks = [&info.product_name, &info.company_name, &info.legal_copyright];
    if marks.iter().any(|t| has(t, "Treyarch") || has(t, "Activision")) {
        return false;
    }
    registered_path.is_some_and(|p| same_path(Path::new(p), exe))
}

/// Whether there is an update, from the check's answer and (when it lacks a bundle or digest) the feed.
pub(crate) fn decide_update(
    spec: &'static ComponentSpec,
    current: &str,
    info: Option<contract::CheckInfo>,
    fetch: impl FnOnce() -> Result<FeedRelease, CheckError>,
) -> Result<Option<UpdateItem>, CheckError> {
    let mut latest = info.as_ref().and_then(|i| i.latest.clone());
    if let Some(info) = &info {
        // It always answers; trouble is part of the answer. It has asked the feed itself, so asking again would only
        // repeat it.
        match &latest {
            None => return info.error.clone().map_or(Ok(None), Err),
            Some(l) if compare_versions(l, current).is_le() => return Ok(None),
            Some(_) => {}
        }
    }
    let (mut bundle_url, mut digest) =
        (info.as_ref().and_then(|i| i.bundle_url.clone()), info.as_ref().and_then(|i| i.digest.clone()));
    let (mut notes, mut page) =
        (info.as_ref().and_then(|i| i.notes.clone()), info.as_ref().and_then(|i| i.page_url.clone()));
    let mut size = 0;
    if bundle_url.is_none() || digest.is_none() {
        // An answer without a bundle or its checksum can't be installed from; the feed's release has both.
        let release = fetch()?;
        if let Some(l) = &latest
            && compare_versions(&release.version, l).is_ne()
        {
            return Err(format!("the feed offers {}, not {l}", release.version));
        }
        if release.bundle_url.is_empty() {
            return Err(format!("release {} has no {}", release.version, spec.bundle_name(&release.version)));
        }
        latest = Some(release.version.clone());
        bundle_url = Some(release.bundle_url);
        digest = release.digest;
        notes = notes.or(release.notes);
        page = page.or(Some(release.page_url));
        size = release.bundle_size;
    }
    let Some(latest) = latest else { return Ok(None) };
    if compare_versions(&latest, current).is_le() {
        return Ok(None);
    }
    let Some(digest) = digest else {
        return Err(format!("release {latest} has no checksum, so it can't be installed"));
    };
    Ok(Some(UpdateItem {
        spec,
        current: Some(current.to_string()),
        page_url: Some(page.unwrap_or_else(|| spec.release_page(&latest))),
        latest,
        notes,
        bundle_url: bundle_url.unwrap_or_default(),
        bundle_size: size,
        digest,
        replaces: String::new(),
        bundle_path: None,
        state: super::watch::ItemState::Available,
        progress: 0.0,
        error: String::new(),
    }))
}

/// The one line on how the check went (the Components view's status).
pub fn check_summary(installed: &[&str], failed: &[&str], updates: &[UpdateItem]) -> String {
    let is_are = |n: usize| if n == 1 { "is" } else { "are" };
    if installed.is_empty() {
        "No updatable components are installed.".into()
    } else if !updates.is_empty() {
        let titles: Vec<String> = updates.iter().map(UpdateItem::title).collect();
        format!("{} {} available.", join_and(&titles), is_are(updates.len()))
    } else if failed.len() == installed.len() {
        format!("Couldn't check for {} updates. Try again in a while.", join_and(failed))
    } else if !failed.is_empty() {
        let fine: Vec<&str> = installed.iter().filter(|n| !failed.contains(n)).copied().collect();
        format!("{} {} up to date. Couldn't check {}.", join_and(&fine), is_are(fine.len()), join_and(failed))
    } else {
        format!("{} {} up to date.", join_and(installed), is_are(installed.len()))
    }
}

#[cfg(test)]
#[path = "io_tests.rs"]
mod tests;
