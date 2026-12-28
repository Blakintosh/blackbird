//! The app updater's effects: reading the feed, downloading and verifying the bundle, the `.new`/`.old` swap with
//! rollback, finishing a previous update at boot and relaunching. Blocking; run off the UI thread.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use super::state::download_error;
use super::{
    AppUpdateOptions, CHECK_TITLE, PARENT_VARIABLE, Release, UpdateEffect, UpdateError, UpdateEvent, parse_release,
};
use crate::feed::{self, BundleProblem, FEED_TIMEOUT, FetchError, Location};
use crate::text::normalize_bundle_path;

/// Runs the app updater's effects for one app.
#[derive(Clone, Debug)]
pub struct AppUpdateIo {
    pub options: AppUpdateOptions,
    /// Held while files are swapped; true once the app is closing and no new swap may start.
    closing: Arc<Mutex<bool>>,
}

impl AppUpdateIo {
    pub fn new(options: AppUpdateOptions) -> Self {
        Self { options, closing: Arc::default() }
    }

    fn user_agent(&self) -> String {
        format!("{}/{}", self.options.product_id, self.options.current_version)
    }

    /// Runs one effect, sending the events it produces. `RequestRestart` is the app's to act on and sends nothing.
    pub fn run(&self, effect: UpdateEffect, send: &mut dyn FnMut(UpdateEvent)) {
        match effect {
            UpdateEffect::Fetch => send(UpdateEvent::Checked(self.fetch_latest())),
            UpdateEffect::Download(release) => {
                let result =
                    self.download(&release, &mut |received, total| send(UpdateEvent::Progress { received, total }));
                send(UpdateEvent::Downloaded(result));
            }
            UpdateEffect::Swap(bundle) => send(UpdateEvent::Swapped(self.swap(&bundle))),
            UpdateEffect::Log(message) => self.log(&message),
            UpdateEffect::FinishSwap => *self.closing.lock().unwrap_or_else(PoisonError::into_inner) = true,
            UpdateEffect::SwapOnExit(bundle) => {
                if let Some(error) = self.swap(&bundle) {
                    self.log(&format!("Install on close failed: {error}"));
                }
            }
            UpdateEffect::Relaunch => self.relaunch(),
            UpdateEffect::RequestRestart => {}
        }
    }

    /// Appends `[yyyy-MM-dd HH:mm:ss] <App> <version>: <message>` to the log file. Best effort.
    pub fn log(&self, message: &str) {
        if let Some(file) = &self.options.log_file {
            let who = format!("{} {}", self.options.display_name, self.options.current_version);
            crate::append_log(file, &crate::text::log_line(chrono::Local::now(), &who, message));
        }
    }

    // ── Checking ────────────────────────────────────────────────────────────

    /// The latest release, or why it couldn't be read.
    pub fn fetch_latest(&self) -> Result<Release, UpdateError> {
        let json =
            feed::read_feed(&self.options.feed_url(), &self.user_agent(), FEED_TIMEOUT).map_err(|e| match e {
                FetchError::Status(404) => UpdateError::new(CHECK_TITLE, "No release has been published yet.")
                    .brief("no release published yet"),
                FetchError::Status(403 | 429) => {
                    UpdateError::new(CHECK_TITLE, "GitHub is limiting requests. Try again in a while.")
                        .brief("GitHub is limiting requests")
                }
                FetchError::Status(code) => {
                    UpdateError::new(CHECK_TITLE, format!("GitHub answered {code}. Try again in a while."))
                        .brief(format!("GitHub answered {code}"))
                }
                FetchError::Timeout => UpdateError::new(CHECK_TITLE, "GitHub didn't answer in time.")
                    .brief("GitHub didn't answer")
                    .cause("timed out"),
                FetchError::BadUrl | FetchError::Io(_) => {
                    UpdateError::new(CHECK_TITLE, "GitHub couldn't be reached. Check your connection.")
                        .brief("can't reach GitHub")
                        .cause(e)
                }
            })?;
        parse_release(&json, &self.options)
    }

    // ── Downloading ─────────────────────────────────────────────────────────

    /// Downloads and verifies the release's bundle into the download folder; reuses one already there that checks
    /// out. Returns the bundle's path.
    pub fn download(&self, release: &Release, progress: &mut dyn FnMut(u64, u64)) -> Result<PathBuf, UpdateError> {
        let Some(digest) = &release.digest else {
            return Err(download_error(&format!("{} has no checksum, so it can't be installed.", release.bundle_name)));
        };
        let path = self.options.download_folder.join(&release.bundle_name);
        if path.is_file() && feed::sha256_hex(&path).is_ok_and(|h| &h == digest) {
            self.validate(&path)?;
            return Ok(path);
        }

        let part = PathBuf::from(format!("{}.part", path.display()));
        let result = self.download_part(release, &part, digest, progress).and_then(|()| {
            std::fs::rename(&part, &path)
                .map_err(|e| download_error("The download stopped. Check your connection and try again.").cause(e))
        });
        feed::try_delete(&part);
        result?;
        self.validate(&path)?;
        Ok(path)
    }

    fn download_part(
        &self,
        release: &Release,
        part: &Path,
        digest: &str,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), UpdateError> {
        let stopped = |cause: &dyn std::fmt::Display| {
            download_error("The download stopped. Check your connection and try again.").cause(cause)
        };
        std::fs::create_dir_all(&self.options.download_folder).map_err(|e| stopped(&e))?;
        let location = Location::parse(&release.bundle_url).ok_or_else(|| stopped(&"not a URL"))?;
        {
            let mut out = std::fs::File::create(part).map_err(|e| stopped(&e))?;
            feed::download_to(&location, &mut out, &self.user_agent(), release.bundle_size, progress).map_err(|e| {
                match e {
                    FetchError::Status(code) => {
                        download_error(&format!("GitHub answered {code}. Try again in a while."))
                    }
                    other => stopped(&other),
                }
            })?;
        }
        if feed::sha256_hex(part).map_err(|e| stopped(&e))? != digest {
            return Err(download_error("The download didn't match its checksum, so it wasn't kept."));
        }
        Ok(())
    }

    fn validate(&self, zip: &Path) -> Result<(), UpdateError> {
        feed::validate_bundle(zip, &self.options.exe_bundle_path).map_err(|problem| match problem {
            BundleProblem::NotAZip => download_error("The download isn't a readable zip."),
            BundleProblem::OutsideFolder => download_error("The download has files outside the Black Ops III folder."),
            BundleProblem::MissingExe => {
                download_error(&format!("The download doesn't contain {}.", self.options.exe_bundle_path))
            }
        })
    }

    // ── Installing ──────────────────────────────────────────────────────────

    /// The BO3 folder: as many folders above the exe as its bundle path is deep.
    pub fn bo3_root(&self) -> PathBuf {
        let exe = std::path::absolute(&self.options.exe_path).unwrap_or_else(|_| self.options.exe_path.clone());
        let mut dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
        let depth = normalize_bundle_path(&self.options.exe_bundle_path).matches('/').count();
        for _ in 0..depth {
            if let Some(parent) = dir.parent() {
                dir = parent.to_path_buf();
            }
        }
        dir
    }

    /// Install is off unless the exe runs from a Black Ops III bin folder (BB-UPD-02): its folder is the bundle's
    /// (`bin`) and the folder above has `BlackOps3.exe` or `share`. Returns why, or None.
    pub fn blocked_reason(&self) -> Option<String> {
        let o = &self.options;
        if o.exe_path.as_os_str().is_empty() {
            return Some(format!("{} can't tell where it's running from, so it can't update itself.", o.display_name));
        }
        let exe = std::path::absolute(&o.exe_path).unwrap_or_else(|_| o.exe_path.clone());
        let exe_folder =
            exe.parent().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let bundle_path = normalize_bundle_path(&o.exe_bundle_path);
        let bundle_folder = bundle_path.split('/').next().unwrap_or("");
        let root = self.bo3_root();
        let looks_like_bo3 = root.join("BlackOps3.exe").is_file() || root.join("share").is_dir();
        if exe_folder.eq_ignore_ascii_case(bundle_folder) && looks_like_bo3 {
            None
        } else {
            Some(format!("This copy isn't in a Black Ops III {bundle_folder} folder, so it can't update itself."))
        }
    }

    /// Where a bundle entry goes. The app's exe goes where the running exe is, under its name.
    fn target_of(&self, root: &Path, entry: &str) -> PathBuf {
        let entry = normalize_bundle_path(entry);
        let path = if entry.eq_ignore_ascii_case(&normalize_bundle_path(&self.options.exe_bundle_path)) {
            self.options.exe_path.clone()
        } else {
            root.join(entry.replace('/', "\\"))
        };
        std::path::absolute(&path).unwrap_or(path)
    }

    /// Puts the bundle's files in place: each new file is written beside its target as `.new`, then every existing
    /// file is renamed to `.old` and the new one moved in. Any failure puts every file back. None, or why it failed.
    pub fn swap(&self, zip_path: &Path) -> Option<String> {
        let closing = self.closing.lock().unwrap_or_else(PoisonError::into_inner);
        if *closing {
            return Some(format!("{} is closing. Nothing was changed.", self.options.display_name));
        }
        let root = self.bo3_root();
        let mut placed: Vec<Placed> = Vec::new();
        match self.try_swap(zip_path, &root, &mut placed) {
            Ok(None) => None,
            Ok(Some(refusal)) => Some(refusal),
            Err(error) => {
                let rolled_back = roll_back(&placed);
                self.log(&format!(
                    "Install failed: {error}{}",
                    if rolled_back { "" } else { " (some files couldn't be put back)" }
                ));
                Some(if !rolled_back {
                    format!(
                        "Some files couldn't be put back. Reinstall {} from the release page.",
                        self.options.display_name
                    )
                } else if error.kind() == io::ErrorKind::PermissionDenied {
                    format!(
                        "{} can't write to its folder in Black Ops III. Nothing was changed.",
                        self.options.display_name
                    )
                } else {
                    "A file was in use or couldn't be replaced. Nothing was changed.".to_string()
                })
            }
        }
    }

    fn try_swap(&self, zip_path: &Path, root: &Path, placed: &mut Vec<Placed>) -> io::Result<Option<String>> {
        let mut archive = zip::ZipArchive::new(std::fs::File::open(zip_path)?).map_err(io::Error::other)?;
        let mut entries = Vec::new();
        for i in 0..archive.len() {
            let Some(name) = archive.name_for_index(i).map(str::to_string) else { continue };
            if name.ends_with('/') || name.ends_with('\\') {
                continue;
            }
            entries.push((i, name.clone(), self.target_of(root, &name)));
        }
        let prefix = format!("{}\\", root.to_string_lossy().trim_end_matches('\\')).to_lowercase();
        for (_, name, target) in &entries {
            if !target.to_string_lossy().to_lowercase().starts_with(&prefix) {
                return Ok(Some("The update has files outside the Black Ops III folder. Nothing was changed.".into()));
            }
            let normalized = normalize_bundle_path(name);
            let known =
                self.options.bundle_files.iter().any(|f| normalize_bundle_path(f).eq_ignore_ascii_case(&normalized));
            if !known && target.is_file() {
                let file = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                return Ok(Some(format!(
                    "The update would replace {file}, which {} didn't install. Nothing was changed.",
                    self.options.display_name
                )));
            }
        }

        for (index, _, target) in &entries {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let staged = with_suffix(target, ".new");
            // Known before it's written, so a copy that stops halfway is cleaned up too.
            placed.push(Placed {
                target: target.clone(),
                staged: staged.clone(),
                had_old: target.is_file(),
                moved: false,
            });
            let mut entry = archive.by_index(*index).map_err(io::Error::other)?;
            let mut out = std::fs::File::create(&staged)?;
            io::copy(&mut entry, &mut out)?;
        }
        move_in(placed)?;
        Ok(None)
    }

    /// At exit after Install now: starts the new version with the same arguments, telling it to wait for this one.
    pub fn relaunch(&self) {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        let spawned = std::process::Command::new(&self.options.exe_path)
            .args(args)
            .env(PARENT_VARIABLE, std::process::id().to_string())
            .spawn();
        if let Err(error) = spawned {
            self.log(&format!("Relaunch failed: {error}"));
        }
    }

    /// First thing at boot: after Install now, wait (up to 15 s) for the version that started this one to exit, then
    /// remove the `.old` files the swap left. `parent` is `GSCODE_UPDATE_PARENT`, taken out of the environment with
    /// [`crate::win32::take_env`] so the tools Blackbird starts don't see it. Never fails.
    pub fn finish_previous_update(&self, parent: Option<&str>) {
        if let Some(pid) = parent.and_then(|p| p.trim().parse::<u32>().ok()) {
            crate::win32::wait_for_exit(pid, std::time::Duration::from_secs(15));
        }
        if self.blocked_reason().is_some() {
            return;
        }
        let root = self.bo3_root();
        for file in &self.options.bundle_files {
            feed::try_delete(&with_suffix(&self.target_of(&root, file), ".old"));
        }
    }
}

/// One file the swap has staged.
#[derive(Debug)]
pub(crate) struct Placed {
    pub target: PathBuf,
    pub staged: PathBuf,
    pub had_old: bool,
    pub moved: bool,
}

pub(crate) fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut text = path.as_os_str().to_os_string();
    text.push(suffix);
    PathBuf::from(text)
}

/// `target → .old`, `.new → target`, in order.
pub(crate) fn move_in(placed: &mut [Placed]) -> io::Result<()> {
    for p in placed.iter_mut() {
        if p.had_old {
            let old = with_suffix(&p.target, ".old");
            if old.is_file() {
                std::fs::remove_file(&old)?;
            }
            std::fs::rename(&p.target, &old)?;
        }
        std::fs::rename(&p.staged, &p.target)?;
        p.moved = true;
    }
    Ok(())
}

/// Puts every file back, last first: the new file goes, the `.old` comes back, the staged `.new` is removed. False
/// when something couldn't be put back.
fn roll_back(placed: &[Placed]) -> bool {
    let mut ok = true;
    for p in placed.iter().rev() {
        let step = || -> io::Result<()> {
            if p.moved {
                std::fs::remove_file(&p.target)?;
            }
            let old = with_suffix(&p.target, ".old");
            if p.had_old && !p.target.is_file() && old.is_file() {
                std::fs::rename(&old, &p.target)?;
            }
            feed::try_delete(&p.staged);
            Ok(())
        };
        if step().is_err() {
            ok = false;
        }
    }
    ok
}

#[cfg(test)]
#[path = "io_tests.rs"]
mod tests;
