//! The default module catalogue: the first-party module repositories' latest GitHub releases, read when neither
//! `BO3MT_MODULE_CATALOGUE` nor `%LOCALAPPDATA%\BO3ModTools\catalogue.json` names one. Each repository is read on its
//! own thread and on its own terms: one with no release yet, no `<release>-X.Y.Z-win-x64.zip`, no digest, or no
//! network is skipped (and noted in `Catalogue::skipped`), never an error. Blocking: run it off the UI thread.

use super::*;
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use bb_updates::feed;

/// The first-party repositories that release modules, `owner/name`.
pub const FIRST_PARTY: &[&str] = &[
    "Blakintosh/weapon-tech",
    "Blakintosh/bo3-devruntime",
    "Blakintosh/bo3-engine-fixes",
    "Blakintosh/bo3-render-improvements",
    "Blakintosh/bo3-shaders",
    "Blakintosh/bo3-mt-patches",
];

/// A repository's release feed: `BO3MT_UPDATE_FEED` (legacy `GSCODE_UPDATE_FEED`) with `{id}` replaced by the
/// repository's name, or GitHub's latest release.
pub fn feed_url(repo: &str, feed_override: Option<&str>) -> String {
    let id = repo.rsplit('/').next().unwrap_or(repo);
    match feed_override.filter(|f| !f.is_empty()) {
        Some(custom) => custom.replace("{id}", id),
        None => format!("https://api.github.com/repos/{repo}/releases/latest"),
    }
}

impl Catalogue {
    /// The first-party catalogue, honouring the test feed override.
    pub fn discover(feed_override: Option<&str>) -> Self {
        Self::discover_from(FIRST_PARTY, |repo| feed_url(repo, feed_override))
    }

    /// Reads each repository's feed in parallel. A component offered twice keeps the first repository's.
    pub fn discover_from(repos: &[&str], feed: impl Fn(&str) -> String + Sync) -> Self {
        let found: Vec<(String, Result<Package>)> = std::thread::scope(|scope| {
            let handles: Vec<_> = repos
                .iter()
                .map(|repo| {
                    let url = feed(repo);
                    (repo.to_string(), scope.spawn(move || release_package(repo, &url)))
                })
                .collect();
            handles
                .into_iter()
                .map(|(repo, h)| (repo, h.join().unwrap_or_else(|_| Err(anyhow!("stopped unexpectedly")))))
                .collect()
        });
        let mut catalogue = Self::default();
        for (repo, result) in found {
            match result {
                Ok(package) => {
                    let taken = package
                        .manifest
                        .components
                        .iter()
                        .any(|c| catalogue.releases.iter().any(|p| p.manifest.component(&c.id).is_some()));
                    if taken {
                        catalogue.skipped.push(format!("{repo}: offers a module another repository already does"));
                    } else {
                        catalogue.releases.push(package);
                    }
                }
                Err(e) => catalogue.skipped.push(format!("{repo}: {e:#}")),
            }
        }
        catalogue
    }
}

struct Asset {
    name: String,
    url: String,
    digest: Option<String>,
}

/// One repository's latest release as a catalogue entry: its zip asset, the zip's digest, and the manifest (from a
/// packed manifest asset when the release has one, otherwise read from the verified zip).
pub(crate) fn release_package(repo: &str, feed_url: &str) -> Result<Package> {
    let text = feed::read_feed(feed_url, "Blackbird", feed::FEED_TIMEOUT).map_err(|e| anyhow!("{e}"))?;
    let root: Value = serde_json::from_str(&text).context("the release feed isn't JSON")?;
    let Some(assets) = root.get("assets").and_then(Value::as_array) else { bail!("no release yet") };
    let assets: Vec<Asset> = assets
        .iter()
        .filter_map(|a| {
            Some(Asset {
                name: a.get("name")?.as_str()?.to_string(),
                url: a.get("browser_download_url")?.as_str()?.to_string(),
                digest: feed::normalize_digest(a.get("digest").and_then(Value::as_str)),
            })
        })
        .collect();
    let short = repo.rsplit('/').next().unwrap_or(repo).to_ascii_lowercase();
    let zips: Vec<_> = assets
        .iter()
        .filter_map(|a| gsi_engine::parse_name(&a.name).map(|(release, version)| (a, release, version)))
        .collect();
    let (zip, release, version) = match zips.iter().find(|(_, r, _)| *r == short) {
        Some(z) => z,
        None if zips.len() == 1 => &zips[0],
        None => bail!("no <release>-X.Y.Z-win-x64.zip in the latest release"),
    };
    let digest = zip.digest.clone().context("the release zip has no SHA-256 digest")?;
    let sha256 = Sha256::new(digest.clone()).map_err(anyhow::Error::msg)?;
    let wanted = [
        format!("{release}.json"),
        format!("{release}-{version}.json"),
        format!("{release}-{version}-win-x64.json"),
        "components.json".to_string(),
    ];
    let manifest = match assets.iter().find(|a| wanted.iter().any(|w| w.eq_ignore_ascii_case(&a.name))) {
        Some(asset) => {
            let text = feed::read_feed(&asset.url, "Blackbird", feed::FEED_TIMEOUT).map_err(|e| anyhow!("{e}"))?;
            let mut m = parse(text.as_bytes()).map_err(|e| anyhow!("{} isn't a valid manifest: {e:?}", asset.name))?;
            m.version.get_or_insert_with(|| version.clone());
            m
        }
        None => {
            let name = zip.name.clone();
            let bytes = fetch(&zip.url, &digest)?;
            gsi_engine::Release::from_zip(bytes, &name, None).map_err(|e| anyhow!("{e}"))?.manifest
        }
    };
    ensure!(
        manifest.release.as_str().eq_ignore_ascii_case(release) && validate(&manifest).is_empty(),
        "the manifest doesn't describe {release}"
    );
    Ok(Package { manifest, url: zip.url.clone(), sha256 })
}

/// Downloads `url` and checks it against `sha256`.
pub(crate) fn fetch(url: &str, sha256: &str) -> Result<Vec<u8>> {
    use std::io::{Read, Seek};
    let location = feed::Location::parse(url).context("Invalid ZIP location")?;
    let mut file = tempfile::NamedTempFile::new()?;
    feed::download_to(&location, file.as_file_mut(), "Blackbird", 0, &mut |_, _| {}).map_err(|e| anyhow!("{e:?}"))?;
    ensure!(feed::sha256_hex(file.path())?.eq_ignore_ascii_case(sha256), "Release SHA-256 mismatch");
    file.rewind()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}
