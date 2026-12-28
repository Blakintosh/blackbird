//! Blackbird's own update (`Services/Updater.cs`, shared byte-for-byte with Apex): GitHub's latest release of the
//! app's repository, a digest-verified bundle, and a `.new`/`.old` swap with rollback. Nothing here names Blackbird
//! except [`AppUpdateOptions::blackbird`]; Apex passes its own options.
//!
//! - [`state`]: the ten states as a reducer (BB-UPD-03) and every text the title-bar control and menu show.
//! - [`io`]: the effects: the feed, the download, the swap, finishing an update at boot, relaunching.

pub mod io;
pub mod state;

use std::path::PathBuf;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::text::{NotesStyle, compare_versions, notes_preview};

pub use io::AppUpdateIo;
pub use state::{AppUpdater, UpdateEffect, UpdateEvent, UpdateState};

/// Set on the relaunched app to the pid of the version that started it, so it waits for that one to exit.
pub const PARENT_VARIABLE: &str = "GSCODE_UPDATE_PARENT";

/// The automatic check runs at most this often.
pub const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

/// What the app is and where it runs: everything app-specific the updater needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppUpdateOptions {
    /// The release id, `blackbird` or `apex` (asset `<id>-X.Y.Z-win-x64.zip`).
    pub product_id: String,
    pub display_name: String,
    /// `owner/repo` on GitHub.
    pub repository: String,
    pub current_version: String,
    /// The bundle path of the app's own exe (`bin/modlauncher.exe`); it installs under the running exe's name.
    pub exe_bundle_path: String,
    /// Every bundle path this app installs, the exe included. Other existing files are never replaced.
    pub bundle_files: Vec<String>,
    /// The running exe. The BO3 folder is as many folders above it as the exe's bundle path is deep.
    pub exe_path: PathBuf,
    /// `updates.log`: failures go here (a failed automatic check shows nothing on screen).
    pub log_file: Option<PathBuf>,
    /// `GSCODE_UPDATE_FEED` when set: read instead of GitHub.
    pub feed_override: Option<String>,
    /// Where bundles are downloaded: `%TEMP%\gscode-updates\<id>`.
    pub download_folder: PathBuf,
}

impl AppUpdateOptions {
    /// Blackbird's options (`AppUpdates.cs`): `Blakintosh/blackbird`, `bin/modlauncher.exe` plus the Steam DLL,
    /// logging to `<data>\updates.log`. The feed override and the exe come from the process.
    pub fn blackbird(current_version: &str, data_folder: &std::path::Path) -> Self {
        Self {
            product_id: "blackbird".into(),
            display_name: "Blackbird".into(),
            repository: "Blakintosh/blackbird".into(),
            current_version: current_version.into(),
            exe_bundle_path: "bin/modlauncher.exe".into(),
            bundle_files: vec!["bin/modlauncher.exe".into(), "bin/steam/steam_api64.dll".into()],
            exe_path: std::env::current_exe().unwrap_or_default(),
            log_file: Some(data_folder.join("updates.log")),
            feed_override: crate::feed::feed_override(),
            download_folder: std::env::temp_dir().join("gscode-updates").join("blackbird"),
        }
    }

    /// The feed: the override, or GitHub's latest release of the repository.
    pub fn feed_url(&self) -> String {
        match &self.feed_override {
            Some(feed) => feed.clone(),
            None => format!("https://api.github.com/repos/{}/releases/latest", self.repository),
        }
    }
}

/// Whether the automatic check is due: never checked, a day or more since, or the clock went back.
pub fn is_check_due(last_check: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    match last_check {
        None => true,
        Some(last) => now < last || (now - last).to_std().is_ok_and(|since| since >= CHECK_INTERVAL),
    }
}

/// What runs after the first frame at boot (BB-BOOT-08).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootChecks {
    /// Blackbird's own check.
    pub app: bool,
    /// The components check (also gated by `CheckComponentUpdates`).
    pub components: bool,
    /// The new `LastUpdateCheckUtc`, when the checks are due.
    pub record: Option<DateTime<Utc>>,
}

/// Once a day both checks run together; the components only when `check_components` is on.
pub fn boot_checks(last_check: Option<DateTime<Utc>>, now: DateTime<Utc>, check_components: bool) -> BootChecks {
    if is_check_due(last_check, now) {
        BootChecks { app: true, components: check_components, record: Some(now) }
    } else {
        BootChecks { app: false, components: false, record: None }
    }
}

/// A release newer than (or as new as) the running app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub page_url: String,
    pub notes_preview: Option<String>,
    pub bundle_name: String,
    /// Empty when the release isn't newer and has no bundle.
    pub bundle_url: String,
    pub bundle_size: u64,
    pub digest: Option<String>,
    pub installer_url: Option<String>,
}

/// Why a check, download or install didn't work, as the control and the log say it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateError {
    pub title: String,
    pub message: String,
    /// The reason in a few words, for "Couldn't check · <brief>".
    pub brief: String,
    /// What lay underneath, for the log only.
    pub cause: Option<String>,
}

impl UpdateError {
    pub fn new(title: &str, message: impl Into<String>) -> Self {
        let message = message.into();
        Self { title: title.into(), brief: message.clone(), message, cause: None }
    }

    pub fn brief(mut self, brief: impl Into<String>) -> Self {
        self.brief = brief.into();
        self
    }

    pub fn cause(mut self, cause: impl std::fmt::Display) -> Self {
        self.cause = Some(cause.to_string());
        self
    }

    /// The log's tail: the message, then the cause in brackets.
    pub fn log_text(&self) -> String {
        match &self.cause {
            Some(cause) => format!("{} ({cause})", self.message),
            None => self.message.clone(),
        }
    }
}

pub(crate) const CHECK_TITLE: &str = "Couldn't check for updates";
pub(crate) const DOWNLOAD_TITLE: &str = "Couldn't download the update";

fn text(element: &Value, name: &str) -> Option<String> {
    element.get(name).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(str::to_string)
}

/// Reads GitHub's release JSON (`Release.Parse`): the tag, the page, `<id>-X.Y.Z-win-x64.zip` and its digest,
/// `<id>-setup.exe`. A newer release without its bundle is an error; an older one doesn't need one.
pub fn parse_release(json: &str, options: &AppUpdateOptions) -> Result<Release, UpdateError> {
    let unreadable =
        || UpdateError::new(CHECK_TITLE, "GitHub's answer couldn't be read.").brief("GitHub's answer couldn't be read");
    let root: Value = serde_json::from_str(json).map_err(|e| unreadable().cause(e))?;
    let tag = root.get("tag_name").and_then(Value::as_str).ok_or_else(unreadable)?;
    let version = tag.trim().trim_start_matches(['v', 'V']).to_string();
    let page =
        text(&root, "html_url").unwrap_or_else(|| format!("https://github.com/{}/releases/latest", options.repository));
    let bundle_name = format!("{}-{version}-win-x64.zip", options.product_id);
    let setup_name = format!("{}-setup.exe", options.product_id);
    let mut bundle = None;
    let mut installer = None;
    if let Some(Value::Array(assets)) = root.get("assets") {
        for asset in assets {
            let name = text(asset, "name").unwrap_or_default();
            if name.eq_ignore_ascii_case(&bundle_name) {
                bundle = Some(asset);
            } else if name.eq_ignore_ascii_case(&setup_name) {
                installer = text(asset, "browser_download_url");
            }
        }
    }

    let Some((asset, url)) = bundle.and_then(|b| text(b, "browser_download_url").map(|u| (b, u))) else {
        if compare_versions(&version, &options.current_version).is_le() {
            return Ok(Release {
                version,
                page_url: page,
                notes_preview: None,
                bundle_name,
                bundle_url: String::new(),
                bundle_size: 0,
                digest: None,
                installer_url: installer,
            });
        }
        return Err(UpdateError::new(CHECK_TITLE, format!("Release {version} has no {bundle_name} to install."))
            .brief(format!("release {version} has nothing to install")));
    };
    let digest = text(asset, "digest").and_then(|d| {
        let prefix = d.get(..7)?;
        prefix.eq_ignore_ascii_case("sha256:").then(|| d[7..].trim().to_lowercase())
    });
    let size = asset.get("size").and_then(Value::as_u64).unwrap_or(0);
    let notes = text(&root, "body");
    Ok(Release {
        version,
        page_url: page,
        notes_preview: notes_preview(notes.as_deref(), NotesStyle::App),
        bundle_name,
        bundle_url: url,
        bundle_size: size,
        digest,
        installer_url: installer,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    pub(crate) fn options(current: &str) -> AppUpdateOptions {
        AppUpdateOptions {
            product_id: "blackbird".into(),
            display_name: "Blackbird".into(),
            repository: "Blakintosh/blackbird".into(),
            current_version: current.into(),
            exe_bundle_path: "bin/modlauncher.exe".into(),
            bundle_files: vec!["bin/modlauncher.exe".into(), "bin/steam/steam_api64.dll".into()],
            exe_path: PathBuf::from("C:\\BO3\\bin\\modlauncher.exe"),
            log_file: None,
            feed_override: None,
            download_folder: PathBuf::from("C:\\Temp\\gscode-updates\\blackbird"),
        }
    }

    #[test]
    fn bb_boot_08_once_a_day() {
        let now = Utc.with_ymd_and_hms(2026, 10, 16, 12, 0, 0).single().unwrap();
        let hours = |h: i64| now - chrono::Duration::hours(h);
        assert!(is_check_due(None, now));
        assert!(!is_check_due(Some(hours(23)), now));
        assert!(is_check_due(Some(hours(24)), now));
        assert!(is_check_due(Some(now + chrono::Duration::hours(1)), now), "a clock that went back checks");
        assert_eq!(
            boot_checks(Some(hours(25)), now, false),
            BootChecks { app: true, components: false, record: Some(now) }
        );
        assert_eq!(boot_checks(None, now, true), BootChecks { app: true, components: true, record: Some(now) });
        assert_eq!(boot_checks(Some(hours(1)), now, true), BootChecks { app: false, components: false, record: None });
    }

    #[test]
    fn bb_upd_01_parses_the_release() {
        let digest = "ab".repeat(32);
        let json = format!(
            r###"{{"tag_name":"v1.3.0","html_url":"https://github.com/Blakintosh/blackbird/releases/tag/v1.3.0",
            "body":"## What's new\n- Faster","assets":[
            {{"name":"blackbird-setup.exe","browser_download_url":"https://x/setup.exe"}},
            {{"name":"Blackbird-1.3.0-win-x64.zip","browser_download_url":"https://x/b.zip","size":1234,"digest":"SHA256:{}"}}]}}"###,
            digest.to_uppercase()
        );
        let release = parse_release(&json, &options("1.2.0")).unwrap();
        assert_eq!(release.version, "1.3.0");
        assert_eq!(release.bundle_url, "https://x/b.zip");
        assert_eq!(release.bundle_size, 1234);
        assert_eq!(release.digest.as_deref(), Some(digest.as_str()));
        assert_eq!(release.installer_url.as_deref(), Some("https://x/setup.exe"));
        assert_eq!(release.notes_preview.as_deref(), Some("What's new\n• Faster"));
    }

    #[test]
    fn bb_upd_01_missing_bundle_only_matters_when_newer() {
        let json = r#"{"tag_name":"1.2.0","assets":[]}"#;
        let same = parse_release(json, &options("1.2.0")).unwrap();
        assert_eq!(same.page_url, "https://github.com/Blakintosh/blackbird/releases/latest");
        let err = parse_release(json, &options("1.1.0")).unwrap_err();
        assert_eq!(err.message, "Release 1.2.0 has no blackbird-1.2.0-win-x64.zip to install.");
        assert_eq!(err.brief, "release 1.2.0 has nothing to install");
        let bad = parse_release("{}", &options("1.0.0")).unwrap_err();
        assert_eq!(
            (bad.message.as_str(), bad.brief.as_str()),
            ("GitHub's answer couldn't be read.", "GitHub's answer couldn't be read")
        );
    }

    #[test]
    fn bb_upd_04_feed_override() {
        let mut o = options("1.0.0");
        assert_eq!(o.feed_url(), "https://api.github.com/repos/Blakintosh/blackbird/releases/latest");
        o.feed_override = Some("file:///C:/feed.json".into());
        assert_eq!(o.feed_url(), "file:///C:/feed.json");
    }
}
