//! The Mod Tools programs Blackbird starts and the programs pinned to its title bar (BB-TOOL-01..04): which are
//! there, their icons cached as PNG (`<data>\icons\<sha16>.png`, `IconExtractorService`), and VS Code on PATH.
//! Everything here touches the disk: call it from a background task.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// What the tools check found, once per install (`MainWindowViewModel.BuildToolAvailability`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolsProbe {
    pub asset_editor: Option<PathBuf>,
    pub radiant: Option<PathBuf>,
    pub apex: Option<PathBuf>,
    pub game_exe: bool,
    /// VS Code's `code` command, found through PATH and PATHEXT.
    pub vscode: Option<PathBuf>,
    /// Why Dragon chosen as the linker can't be on (Dragon isn't installed), or None.
    pub dragon_missing: Option<String>,
    /// Why Compile with Crucible can't be on (it isn't installed), or None.
    pub crucible_missing: Option<String>,
}

impl ToolsProbe {
    /// Setup Doctor's chip shows for a tool missing from an install that otherwise works (BB-TOOL-04).
    pub fn has_tool_issues(&self) -> bool {
        self.asset_editor.is_none() || self.radiant.is_none() || !self.game_exe
    }

    /// The chip's tooltip, word for word (`ToolHealthMessage`).
    pub fn health_message(&self) -> String {
        let mut issues = Vec::new();
        if self.asset_editor.is_none() {
            issues.push("Asset Editor is missing");
        }
        if self.radiant.is_none() {
            issues.push("Radiant is missing");
        }
        if !self.game_exe {
            issues.push("BlackOps3.exe is missing");
        }
        if issues.is_empty() { "Setup looks healthy.".into() } else { format!("Open Setup Doctor: {}.", issues.join(", ")) }
    }
}

/// `<tools>\bin\AssetEditor_modtools.exe`.
pub fn asset_editor_exe(tools: &str) -> PathBuf {
    Path::new(tools).join("bin").join("AssetEditor_modtools.exe")
}

/// `<tools>\bin\radiant_modtools.exe`.
pub fn radiant_exe(tools: &str) -> PathBuf {
    Path::new(tools).join("bin").join("radiant_modtools.exe")
}

/// `<tools>\bin\Apex.exe`.
pub fn apex_exe(tools: &str) -> PathBuf {
    Path::new(tools).join("bin").join("Apex.exe")
}

/// Looks for the tools of an install, and for VS Code.
pub fn probe(game: &str, tools: &str) -> ToolsProbe {
    let present = |path: PathBuf| path.is_file().then_some(path);
    ToolsProbe {
        asset_editor: present(asset_editor_exe(tools)),
        radiant: present(radiant_exe(tools)),
        apex: present(apex_exe(tools)),
        game_exe: Path::new(game).join("BlackOps3.exe").is_file(),
        vscode: find_on_path(
            "code",
            std::env::var("PATH").ok().as_deref(),
            std::env::var("PATHEXT").ok().as_deref(),
            &|p: &Path| p.is_file(),
        ),
        dragon_missing: dragon_missing(tools),
        crucible_missing: crate::crucible_probe::missing(tools),
    }
}

/// `DragonLinker.MissingReason`: `BLACKBIRD_DRAGON` or `<tools>\bin\dragon.exe`, when it isn't there.
pub fn dragon_missing(tools: &str) -> Option<String> {
    use bb_core::build::dragon;
    let over = std::env::var(dragon::OVERRIDE_VARIABLE).ok();
    let configured = dragon::configured_path(over.as_deref(), tools);
    let exists = !configured.is_empty() && Path::new(&configured).is_file();
    dragon::missing_reason(over.as_deref(), &configured, exists)
}

/// `IsCommandAvailable`: the first `<dir>\<command><ext>` that exists, for each PATH folder and each PATHEXT
/// extension (`.COM;.EXE;.BAT;.CMD` when PATHEXT isn't set).
pub fn find_on_path(command: &str, path: Option<&str>, pathext: Option<&str>, exists: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    let path = path.filter(|p| !p.trim().is_empty())?;
    let pathext = pathext.unwrap_or(".COM;.EXE;.BAT;.CMD");
    let extensions: Vec<&str> = pathext.split(';').map(str::trim).filter(|e| !e.is_empty()).collect();
    for dir in path.split(';').map(str::trim).filter(|d| !d.is_empty()) {
        for ext in &extensions {
            let candidate = Path::new(dir).join(format!("{command}{ext}"));
            if exists(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

/// Why a folder didn't open in VS Code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VsCodeError {
    NoFolder,
    NoCode,
    Failed(String),
}

/// Opens `folder` in VS Code (`OpenFolderInVsCode`): the folder must be there, and `code` found on PATH.
pub fn open_in_vscode(code: Option<&Path>, folder: &Path) -> Result<(), VsCodeError> {
    use crate::process::{Launch, LaunchError, launch_detached};
    if !folder.is_dir() {
        return Err(VsCodeError::NoFolder);
    }
    let code = code.ok_or(VsCodeError::NoCode)?;
    let launch = Launch { program: code.to_path_buf(), raw_args: format!("\"{}\"", folder.display()), cwd: None };
    match launch_detached(&launch) {
        Ok(_) => Ok(()),
        Err(LaunchError::Missing) => Err(VsCodeError::NoCode),
        Err(LaunchError::Failed(why)) => Err(VsCodeError::Failed(why)),
    }
}

/// The cache file for `exe`'s icon: the first 16 hex digits (upper case) of SHA-256 over the UTF-8 path.
pub fn icon_cache_path(icons_dir: &Path, exe: &Path) -> PathBuf {
    let digest = Sha256::digest(exe.to_string_lossy().as_bytes());
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02X}")).collect();
    icons_dir.join(format!("{hex}.png"))
}

/// The exe's icon as a PNG: the cached copy when it's there, else extracted, encoded and cached (written beside
/// the target and moved in). None when the exe has no icon or can't be read.
pub fn icon_png(icons_dir: &Path, exe: &Path) -> Option<PathBuf> {
    let cache = icon_cache_path(icons_dir, exe);
    if cache.metadata().is_ok_and(|m| m.len() > 0) {
        return Some(cache);
    }
    let image = winx::icons::extract_icon(exe).ok()??;
    let png = encode_png(&image)?;
    std::fs::create_dir_all(icons_dir).ok()?;
    let temp = PathBuf::from(format!("{}.{}.tmp", cache.display(), std::process::id()));
    std::fs::write(&temp, &png).ok()?;
    if std::fs::rename(&temp, &cache).is_err() {
        std::fs::remove_file(&temp).ok();
        return None;
    }
    Some(cache)
}

/// A Mod Tools program's icon (Asset Editor, Radiant, Apex), cached under a name that changes when the exe does, so
/// an updated program shows its new icon at once (and the image cache, which goes by file name, can't hold the old
/// one). Older copies are removed.
pub fn tool_icon_png(icons_dir: &Path, exe: &Path) -> Option<PathBuf> {
    let modified = exe.metadata().and_then(|m| m.modified()).ok()?;
    let stamp = modified.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let base = icon_cache_path(icons_dir, exe);
    let stem = base.file_stem()?.to_string_lossy().into_owned();
    let cache = icons_dir.join(format!("{stem}-{stamp:x}.png"));
    if cache.metadata().is_ok_and(|m| m.len() > 0) {
        return Some(cache);
    }
    let image = winx::icons::extract_icon(exe).ok()??;
    let png = encode_png(&image)?;
    std::fs::create_dir_all(icons_dir).ok()?;
    let temp = PathBuf::from(format!("{}.{}.tmp", cache.display(), std::process::id()));
    std::fs::write(&temp, &png).ok()?;
    if std::fs::rename(&temp, &cache).is_err() {
        std::fs::remove_file(&temp).ok();
        return None;
    }
    let older = format!("{stem}-");
    for entry in std::fs::read_dir(icons_dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(&older) && name.ends_with(".png") && entry.path() != cache {
            std::fs::remove_file(entry.path()).ok();
        }
    }
    Some(cache)
}

/// Removes a pinned tool's cached icon (Remove).
pub fn delete_icon(icons_dir: &Path, exe: &Path) {
    std::fs::remove_file(icon_cache_path(icons_dir, exe)).ok();
}

fn encode_png(image: &winx::icons::RgbaImage) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, image.width, image.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&image.pixels).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_tool_01_icon_cache_name_is_sha16_upper() {
        let digest = Sha256::digest("C:\\x.exe".as_bytes());
        let expected: String = digest.iter().take(8).map(|b| format!("{b:02X}")).collect();
        let path = icon_cache_path(Path::new("D:\\data\\icons"), Path::new("C:\\x.exe"));
        assert_eq!(path, Path::new("D:\\data\\icons").join(format!("{expected}.png")));
        assert_eq!(expected.len(), 16);
        assert_eq!(expected, expected.to_uppercase());
    }

    #[test]
    fn bb_tool_01_icon_is_extracted_and_cached() {
        let dir = tempfile::tempdir().unwrap();
        let exe = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into())).join("notepad.exe");
        let png = icon_png(dir.path(), &exe).expect("notepad has an icon");
        assert!(png.is_file());
        assert_eq!(icon_png(dir.path(), &exe), Some(png.clone()), "the second look reads the cache");
        delete_icon(dir.path(), &exe);
        assert!(!png.exists());
    }

    #[test]
    fn bb_tool_01_tool_icon_follows_the_exe() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("tool.exe");
        let notepad = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into())).join("notepad.exe");
        std::fs::copy(&notepad, &exe).unwrap();
        let icons = dir.path().join("icons");
        let first = tool_icon_png(&icons, &exe).expect("notepad has an icon");
        assert_eq!(tool_icon_png(&icons, &exe), Some(first.clone()), "an unchanged exe reads the cache");
        let later = std::fs::File::options().write(true).open(&exe).unwrap();
        later.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(60)).unwrap();
        drop(later);
        let second = tool_icon_png(&icons, &exe).expect("still has an icon");
        assert_ne!(first, second, "a changed exe gets a new name");
        assert!(!first.exists(), "the old copy goes");
    }

    #[test]
    fn bb_tool_03_vscode_found_through_path_and_pathext() {
        let exists = |p: &Path| p == Path::new("C:\\VS Code\\bin").join("code.CMD");
        assert_eq!(
            find_on_path("code", Some("C:\\Windows; C:\\VS Code\\bin"), Some(".EXE;.CMD"), &exists),
            Some(Path::new("C:\\VS Code\\bin").join("code.CMD"))
        );
        assert_eq!(find_on_path("code", Some("C:\\Windows"), Some(".EXE;.CMD"), &exists), None);
        assert_eq!(find_on_path("code", None, None, &exists), None);
        // Without PATHEXT the default list applies.
        let exe = |p: &Path| p == Path::new("C:\\x").join("code.EXE");
        assert!(find_on_path("code", Some("C:\\x"), None, &exe).is_some());
    }

    #[test]
    fn bb_tool_04_chip_only_for_tool_problems() {
        let healthy = ToolsProbe {
            asset_editor: Some("a".into()),
            radiant: Some("r".into()),
            game_exe: true,
            ..ToolsProbe::default()
        };
        assert!(!healthy.has_tool_issues());
        assert_eq!(healthy.health_message(), "Setup looks healthy.");
        let broken = ToolsProbe { radiant: None, game_exe: false, ..healthy };
        assert!(broken.has_tool_issues());
        assert_eq!(broken.health_message(), "Open Setup Doctor: Radiant is missing, BlackOps3.exe is missing.");
    }
}
