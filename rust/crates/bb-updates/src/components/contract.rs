//! The check contract (BB-COMP-07): what `dragon -check-update -json`, `stocklib update-check --json` and
//! `snd_convert --check-update --json` print, the verify run's version field, and the feed's release JSON.

use serde_json::{Map, Value};

use super::spec::ComponentSpec;
use crate::feed::{FEED_VARIABLE, normalize_digest};
use crate::text::{NotesStyle, notes_preview};

/// What a component's update check answered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckInfo {
    pub current: Option<String>,
    pub latest: Option<String>,
    /// The release page (`url`).
    pub page_url: Option<String>,
    pub bundle_url: Option<String>,
    /// Lower-case hex, only when it is a well-formed SHA-256.
    pub digest: Option<String>,
    /// The notes preview (three lines, Markdown out).
    pub notes: Option<String>,
    pub error: Option<String>,
}

/// The JSON object from the first `{` of a CLI's output, trailing commas allowed. None for anything else.
fn first_object(output: &str) -> Option<Map<String, Value>> {
    let start = output.find('{')?;
    match serde_json::from_str(&strip_trailing_commas(&output[start..])).ok()? {
        Value::Object(map) => Some(map),
        _ => None,
    }
}

/// `JsonDocumentOptions.AllowTrailingCommas`: drops a comma that only whitespace separates from `}` or `]`.
fn strip_trailing_commas(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let (mut in_string, mut escaped) = (false, false);
    for (i, &c) in chars.iter().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
        } else if c == ',' && chars[i + 1..].iter().find(|c| !c.is_whitespace()).is_some_and(|n| matches!(n, '}' | ']'))
        {
            continue;
        }
        out.push(c);
    }
    out
}

fn text(map: &Map<String, Value>, name: &str) -> Option<String> {
    map.get(name).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(str::to_string)
}

/// Reads the check's JSON: `current, latest, update_available, url, bundle_url, digest, notes, error`. None for
/// usage text, or an object with none of `latest`, `current` and `update_available`. An earlier draft of the
/// contract put the bundle in `url`: a `.zip` there is the bundle.
pub fn parse_check(output: &str) -> Option<CheckInfo> {
    let root = first_object(output)?;
    if !["latest", "current", "update_available"].iter().any(|k| root.contains_key(*k)) {
        return None;
    }
    let mut page = text(&root, "url");
    let mut bundle = text(&root, "bundle_url");
    if bundle.is_none() && page.as_deref().is_some_and(|p| p.to_ascii_lowercase().ends_with(".zip")) {
        bundle = page.take();
    }
    Some(CheckInfo {
        current: text(&root, "current"),
        latest: text(&root, "latest").map(|l| l.trim_start_matches(['v', 'V']).to_string()),
        page_url: page,
        bundle_url: bundle,
        digest: normalize_digest(text(&root, "digest").as_deref()),
        notes: notes_preview(text(&root, "notes").as_deref(), NotesStyle::Component),
        error: text(&root, "error"),
    })
}

/// The version a verify run reports in `field`, build metadata dropped.
pub fn read_field(output: &str, field: &str) -> Option<String> {
    let root = first_object(output)?;
    let value = root.get(field)?.as_str().filter(|t| !t.is_empty())?;
    Some(value.split('+').next().unwrap_or(value).to_string())
}

/// The feed for a component: `BO3MT_UPDATE_FEED` (legacy `GSCODE_UPDATE_FEED`) with `{id}` replaced, or GitHub's latest release.
pub fn feed_for(spec: &ComponentSpec, feed_override: Option<&str>) -> String {
    match feed_override {
        Some(custom) if !custom.is_empty() => custom.replace("{id}", spec.id),
        _ => format!("https://api.github.com/repos/{}/releases/latest", spec.repository),
    }
}

/// The CLI's environment plus, when a test feed is set, `BO3MT_UPDATE_FEED` (legacy `GSCODE_UPDATE_FEED`) for this component.
pub fn with_feed(
    mut env: Vec<(String, String)>,
    spec: &ComponentSpec,
    feed_override: Option<&str>,
) -> Vec<(String, String)> {
    if feed_override.is_some_and(|f| !f.is_empty()) {
        env.retain(|(k, _)| k != FEED_VARIABLE && k != crate::feed::LEGACY_FEED_VARIABLE);
        env.push((crate::feed::LEGACY_FEED_VARIABLE.to_string(), feed_for(spec, feed_override)));
        env.push((FEED_VARIABLE.to_string(), feed_for(spec, feed_override)));
    }
    env
}

/// A component's latest release on the feed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedRelease {
    pub version: String,
    pub page_url: String,
    pub notes: Option<String>,
    /// Empty when the release has no `<id>-X.Y.Z-win-x64.zip`.
    pub bundle_url: String,
    pub bundle_size: u64,
    pub digest: Option<String>,
}

/// Reads GitHub's release JSON for a component. None when it can't be read (no `tag_name`).
pub fn parse_feed_release(json: &str, spec: &ComponentSpec) -> Option<FeedRelease> {
    let root: Value = serde_json::from_str(json).ok()?;
    let root = root.as_object()?;
    let version = root.get("tag_name")?.as_str()?.trim().trim_start_matches(['v', 'V']).to_string();
    let bundle_name = spec.bundle_name(&version);
    let (mut url, mut digest, mut size) = (String::new(), None, 0);
    if let Some(Value::Array(assets)) = root.get("assets") {
        for asset in assets.iter().filter_map(Value::as_object) {
            if text(asset, "name").is_some_and(|n| n.eq_ignore_ascii_case(&bundle_name)) {
                url = text(asset, "browser_download_url").unwrap_or_default();
                digest = normalize_digest(text(asset, "digest").as_deref());
                size = asset.get("size").and_then(Value::as_u64).unwrap_or(0);
            }
        }
    }
    Some(FeedRelease {
        page_url: text(root, "html_url").unwrap_or_else(|| spec.release_page(&version)),
        notes: notes_preview(text(root, "body").as_deref(), NotesStyle::Component),
        version,
        bundle_url: url,
        bundle_size: size,
        digest,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::spec::{DRAGON, STOCK_LIBRARY};

    #[test]
    fn bb_comp_07_contract_golden() {
        let hex = "0123456789abcdef".repeat(4);
        let output = format!(
            "dragon 1.0.0 checking…\n{{\"current\":\"1.0.0\",\"latest\":\"v1.0.1\",\"update_available\":true,\
             \"url\":\"https://github.com/Blakintosh/dragon-releases/releases/tag/v1.0.1\",\
             \"bundle_url\":\"https://x/dragon-1.0.1-win-x64.zip\",\"digest\":\"sha256:{}\",\
             \"notes\":\"# Dragon 1.0.1\\n- Faster [carry](https://x)\\n- **Fix**\\n- Three\\n- Four\",}}",
            hex.to_uppercase()
        );
        assert_eq!(
            parse_check(&output),
            Some(CheckInfo {
                current: Some("1.0.0".into()),
                latest: Some("1.0.1".into()),
                page_url: Some("https://github.com/Blakintosh/dragon-releases/releases/tag/v1.0.1".into()),
                bundle_url: Some("https://x/dragon-1.0.1-win-x64.zip".into()),
                digest: Some(hex),
                notes: Some("• Faster carry\n• Fix\n• Three".into()),
                error: None,
            })
        );
    }

    #[test]
    fn bb_comp_07_contract_odd_answers() {
        assert_eq!(parse_check("usage: dragon [options]"), None);
        assert_eq!(parse_check("{\"version\":\"1.0.0\"}"), None, "not the contract");
        assert_eq!(parse_check("{\"current\":\"1.0.0\"} trailing"), None, "not one JSON document");
        let legacy = parse_check("{\"latest\":\"1.0.1\",\"url\":\"https://x/a.ZIP\",\"digest\":\"nothex\"}").unwrap();
        assert_eq!(
            (legacy.bundle_url.as_deref(), legacy.page_url, legacy.digest),
            (Some("https://x/a.ZIP"), None, None)
        );
        let error = parse_check("{\"current\":\"1.0.0\",\"latest\":null,\"error\":\" feed unreachable \"}").unwrap();
        assert_eq!((error.latest, error.error.as_deref()), (None, Some("feed unreachable")));
        let flag_only = parse_check("{\"update_available\":false}").unwrap();
        assert_eq!(flag_only, CheckInfo::default());
    }

    #[test]
    fn bb_comp_09_verify_field() {
        assert_eq!(read_field("{\"version\":\"1.0.1+abc\",\"capabilities\":[],}", "version").as_deref(), Some("1.0.1"));
        assert_eq!(read_field("{\"current\":\"\"}", "current"), None);
        assert_eq!(read_field("nothing", "version"), None);
    }

    #[test]
    fn bb_comp_07_feed_fallback() {
        assert_eq!(feed_for(&DRAGON, None), "https://api.github.com/repos/Blakintosh/dragon-releases/releases/latest");
        assert_eq!(feed_for(&STOCK_LIBRARY, Some("file:///C:/feeds/{id}.json")), "file:///C:/feeds/stocklib.json");
        let env = with_feed(vec![("TA_GAME_PATH".into(), "C:\\BO3\\".into())], &DRAGON, Some("http://localhost/{id}"));
        assert_eq!(env[2], ("BO3MT_UPDATE_FEED".to_string(), "http://localhost/dragon".to_string()));
        assert_eq!(env[1], ("GSCODE_UPDATE_FEED".to_string(), "http://localhost/dragon".to_string()));
        assert_eq!(with_feed(vec![], &DRAGON, None), vec![]);

        let hex = "ab".repeat(32);
        let json = format!(
            r###"{{"tag_name":"v1.0.2","body":"## 1.0.2\n* One","assets":[
            {{"name":"dragon-1.0.2-win-x64.zip","browser_download_url":"https://x/d.zip","size":99,"digest":"sha256:{hex}"}}]}}"###
        );
        let release = parse_feed_release(&json, &DRAGON).unwrap();
        assert_eq!(
            release,
            FeedRelease {
                version: "1.0.2".into(),
                page_url: "https://github.com/Blakintosh/dragon-releases/releases/tag/v1.0.2".into(),
                notes: Some("• One".into()),
                bundle_url: "https://x/d.zip".into(),
                bundle_size: 99,
                digest: Some(hex),
            }
        );
        assert_eq!(parse_feed_release("{\"assets\":[]}", &DRAGON), None);
    }
}
