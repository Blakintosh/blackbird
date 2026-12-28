//! The release feed and bundle downloads both updaters share: where a URL points (https, loopback http or a local
//! file), reading the feed's JSON with a timeout, streaming a bundle to disk with progress, its SHA-256, and the
//! zip check (relative paths only, the exe inside). Blocking: run it off the UI thread.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::text::normalize_bundle_path;

/// `BO3MT_UPDATE_FEED` (legacy `GSCODE_UPDATE_FEED`): a test feed (a URL or a local file) read instead of GitHub's latest release. The component
/// updater replaces `{id}` in it with the component's id.
pub const FEED_VARIABLE: &str = "BO3MT_UPDATE_FEED";
pub const LEGACY_FEED_VARIABLE: &str = "GSCODE_UPDATE_FEED";

pub fn feed_override() -> Option<String> {
    [FEED_VARIABLE, LEGACY_FEED_VARIABLE].into_iter().find_map(|key| std::env::var(key).ok().filter(|v| !v.is_empty()))
}

/// How long reading the feed may take (both updaters).
pub const FEED_TIMEOUT: Duration = Duration::from_secs(15);

/// Where a feed or bundle URL points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    File(PathBuf),
    Http { url: String, https: bool, loopback: bool },
}

impl Location {
    /// Parses the way .NET's `new Uri(...)` reads the URLs the updaters see: `file:` URLs and plain absolute paths are
    /// files, `http(s)` URLs are fetched. None for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if is_absolute_windows_path(text) {
            return Some(Location::File(PathBuf::from(text)));
        }
        let (scheme, rest) = text.split_once("://")?;
        match scheme.to_ascii_lowercase().as_str() {
            "file" => file_url_path(rest).map(Location::File),
            s @ ("http" | "https") => {
                let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
                let host = host_of(authority);
                if host.is_empty() {
                    return None;
                }
                Some(Location::Http { url: text.to_string(), https: s == "https", loopback: is_loopback(&host) })
            }
            _ => None,
        }
    }
}

fn is_absolute_windows_path(text: &str) -> bool {
    let b = text.as_bytes();
    (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/'))
        || text.starts_with("\\\\")
}

/// `file:///C:/a%20b/feed.json` → `C:\a b\feed.json`; `file://server/share/x` → `\\server\share\x`.
fn file_url_path(rest: &str) -> Option<PathBuf> {
    let decoded = percent_decode(rest);
    let path = if let Some(local) = decoded.strip_prefix('/') {
        local.replace('/', "\\")
    } else if decoded.to_ascii_lowercase().starts_with("localhost/") {
        decoded["localhost/".len()..].replace('/', "\\")
    } else {
        format!("\\\\{}", decoded.replace('/', "\\"))
    };
    (!path.is_empty()).then(|| PathBuf::from(path))
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(byte) = text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn host_of(authority: &str) -> String {
    let after_user = authority.rsplit('@').next().unwrap_or(authority);
    if let Some(v6) = after_user.strip_prefix('[') {
        return v6.split(']').next().unwrap_or("").to_ascii_lowercase();
    }
    after_user.split(':').next().unwrap_or("").to_ascii_lowercase()
}

/// .NET's `Uri.IsLoopback`: `localhost`, `127.x.x.x` or `::1`.
fn is_loopback(host: &str) -> bool {
    host == "localhost" || host == "::1" || host.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| ip.is_loopback())
}

/// Why reading a feed or a bundle failed.
#[derive(Debug)]
pub enum FetchError {
    /// The URL isn't one the updaters read.
    BadUrl,
    /// The server answered with this status.
    Status(u16),
    /// It took longer than allowed.
    Timeout,
    /// The network or the disk failed.
    Io(String),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::BadUrl => write!(f, "not a URL the updater reads"),
            FetchError::Status(code) => write!(f, "HTTP {code}"),
            FetchError::Timeout => write!(f, "timed out"),
            FetchError::Io(why) => write!(f, "{why}"),
        }
    }
}

fn from_ureq(error: ureq::Error) -> FetchError {
    match error {
        ureq::Error::StatusCode(code) => FetchError::Status(code),
        ureq::Error::Timeout(_) => FetchError::Timeout,
        other => FetchError::Io(other.to_string()),
    }
}

/// Reads a release feed: a local file, or an HTTP GET with GitHub's `Accept` header, `user_agent` and `timeout`.
pub fn read_feed(url: &str, user_agent: &str, timeout: Duration) -> Result<String, FetchError> {
    match Location::parse(url).ok_or(FetchError::BadUrl)? {
        Location::File(path) => std::fs::read_to_string(path).map_err(|e| FetchError::Io(e.to_string())),
        Location::Http { url, .. } => {
            let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(timeout)).build().into();
            let mut response = agent
                .get(&url)
                .header("User-Agent", user_agent)
                .header("Accept", "application/vnd.github+json")
                .call()
                .map_err(from_ureq)?;
            response.body_mut().read_to_string().map_err(from_ureq)
        }
    }
}

/// Streams `url` into `out`, reporting `(received, total)` every 1 % (at least every 64 KB) and once at the end.
/// `expected_size` stands in for a missing `Content-Length`.
pub fn download_to(
    location: &Location,
    out: &mut File,
    user_agent: &str,
    expected_size: u64,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), FetchError> {
    match location {
        Location::File(path) => {
            let mut input = File::open(path).map_err(|e| FetchError::Io(e.to_string()))?;
            let total = input.metadata().map(|m| m.len()).unwrap_or(0);
            copy_with_progress(&mut input, out, total, progress).map_err(|e| FetchError::Io(e.to_string()))
        }
        Location::Http { url, .. } => {
            let response = ureq::get(url).header("User-Agent", user_agent).call().map_err(from_ureq)?;
            let total = response.body().content_length().unwrap_or(expected_size);
            let mut input = response.into_body().into_reader();
            copy_with_progress(&mut input, out, total, progress).map_err(|e| FetchError::Io(e.to_string()))
        }
    }
}

fn copy_with_progress(
    input: &mut dyn Read,
    out: &mut File,
    total: u64,
    progress: &mut dyn FnMut(u64, u64),
) -> io::Result<()> {
    let step = (total / 100).max(65_536);
    let mut buffer = vec![0u8; 81_920];
    let (mut received, mut reported) = (0u64, 0u64);
    loop {
        let read = input.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        out.write_all(&buffer[..read])?;
        received += read as u64;
        if received - reported >= step {
            reported = received;
            progress(received, total);
        }
    }
    out.flush()?;
    progress(received, total);
    Ok(())
}

/// The file's SHA-256 as lower-case hex.
pub fn sha256_hex(path: &Path) -> io::Result<String> {
    sha256_of(&mut File::open(path)?)
}

/// The SHA-256 of what is left to read in `input`, as lower-case hex.
pub fn sha256_of(input: &mut impl Read) -> io::Result<String> {
    let mut hasher = Sha256::new();
    io::copy(input, &mut hasher)?;
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// A digest as the feeds give it (`sha256:<hex>`, or bare hex), lower-cased; None unless it is 64 hex digits.
pub fn normalize_digest(digest: Option<&str>) -> Option<String> {
    let digest = digest?;
    let hex = match digest.get(..7) {
        Some(prefix) if prefix.eq_ignore_ascii_case("sha256:") => &digest[7..],
        _ => digest,
    };
    let hex = hex.trim().to_ascii_lowercase();
    (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then_some(hex)
}

/// What is wrong with a downloaded bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BundleProblem {
    NotAZip,
    OutsideFolder,
    MissingExe,
}

/// The file entries' names (folders left out), normalised.
pub fn bundle_entries(zip_path: &Path) -> Result<Vec<String>, BundleProblem> {
    let file = File::open(zip_path).map_err(|_| BundleProblem::NotAZip)?;
    let archive = zip::ZipArchive::new(file).map_err(|_| BundleProblem::NotAZip)?;
    Ok(archive.file_names().filter(|n| !n.ends_with('/') && !n.ends_with('\\')).map(normalize_bundle_path).collect())
}

/// A bundle holds `exe_bundle_path` and only relative paths inside the Black Ops III folder.
pub fn validate_bundle(zip_path: &Path, exe_bundle_path: &str) -> Result<(), BundleProblem> {
    let names = bundle_entries(zip_path)?;
    if names.iter().any(|n| is_rooted(n) || n.split('/').any(|part| part == "..")) {
        return Err(BundleProblem::OutsideFolder);
    }
    let exe = normalize_bundle_path(exe_bundle_path);
    if !names.iter().any(|n| n.eq_ignore_ascii_case(&exe)) {
        return Err(BundleProblem::MissingExe);
    }
    Ok(())
}

/// `Path.IsPathRooted` on a normalised entry name: a drive (`C:`) or a leading separator.
fn is_rooted(name: &str) -> bool {
    let b = name.as_bytes();
    name.starts_with('/') || name.starts_with('\\') || (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
}

/// Extracts one entry of `zip_path` to `dest`, replacing it.
pub fn extract_entry(zip_path: &Path, entry_name: &str, dest: &Path) -> io::Result<()> {
    let file = File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file).map_err(io::Error::other)?;
    let index = (0..archive.len())
        .find(|&i| archive.name_for_index(i).is_some_and(|n| n == entry_name))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, entry_name.to_string()))?;
    let mut entry = archive.by_index(index).map_err(io::Error::other)?;
    let mut out = File::create(dest)?;
    io::copy(&mut entry, &mut out)?;
    out.flush()
}

/// Deletes a file if it is there; a failure is left for the next start.
pub fn try_delete(path: &Path) {
    if path.is_file() {
        // Best effort: a leftover is cleaned on the next run.
        drop(std::fs::remove_file(path));
    }
}

/// Removes a folder an updater made. A link (reparse point) is left alone.
pub fn try_delete_folder(path: &Path) {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return };
    if meta.is_dir() && !meta.file_type().is_symlink() {
        // Best effort: the temp folder is cleared by the system eventually.
        drop(std::fs::remove_dir_all(path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_comp_08_locations() {
        assert_eq!(
            Location::parse("file:///C:/a%20b/feed.json"),
            Some(Location::File(PathBuf::from("C:\\a b\\feed.json")))
        );
        assert_eq!(Location::parse("C:\\feeds\\x.json"), Some(Location::File(PathBuf::from("C:\\feeds\\x.json"))));
        assert_eq!(
            Location::parse("file://server/share/x.zip"),
            Some(Location::File(PathBuf::from("\\\\server\\share\\x.zip")))
        );
        let https = Location::parse("https://api.github.com/repos/a/b").unwrap();
        assert!(matches!(https, Location::Http { https: true, loopback: false, .. }));
        for local in ["http://localhost:8080/x", "http://127.0.0.1/x", "http://[::1]:9/x"] {
            assert!(
                matches!(Location::parse(local), Some(Location::Http { https: false, loopback: true, .. })),
                "{local}"
            );
        }
        assert!(matches!(
            Location::parse("http://example.com/x"),
            Some(Location::Http { https: false, loopback: false, .. })
        ));
        assert_eq!(Location::parse("ftp://x/y"), None);
        assert_eq!(Location::parse("nonsense"), None);
    }

    #[test]
    fn bb_comp_07_digests() {
        let hex = "AB".repeat(32);
        assert_eq!(normalize_digest(Some(&format!("sha256:{hex}"))), Some("ab".repeat(32)));
        assert_eq!(normalize_digest(Some(&format!("SHA256: {hex} "))), Some("ab".repeat(32)));
        assert_eq!(normalize_digest(Some(&hex)), Some("ab".repeat(32)));
        assert_eq!(normalize_digest(Some("sha256:abc")), None);
        assert_eq!(normalize_digest(Some(&"zz".repeat(32))), None);
        assert_eq!(normalize_digest(None), None);
    }
}
