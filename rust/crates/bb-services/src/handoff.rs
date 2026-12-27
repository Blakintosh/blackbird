//! The module ZIP waiting for Blackbird's window: `--install-module <zip>` (BO3 Mod Tools Setup's "Continue with
//! Blackbird") writes its path to `install-module.pending` in Blackbird's data folder, whether this start shows it or
//! a Blackbird already running does. The window takes it once the install is known, or when it's next activated.
//! Blocking: run `take` off the UI thread.

use std::path::{Path, PathBuf};

const PENDING_FILE: &str = "install-module.pending";

/// Leaves `zip` for the window (this one's or the running one's) to show.
pub fn forward(data: &Path, zip: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(data)?;
    let temp = data.join(format!("{PENDING_FILE}.tmp"));
    std::fs::write(&temp, zip.to_string_lossy().as_bytes())?;
    std::fs::rename(&temp, data.join(PENDING_FILE))
}

/// The ZIP waiting to be shown, taken: it shows once. Claimed by a rename first, so of two takers only one gets it.
pub fn take(data: &Path) -> Option<PathBuf> {
    static TAKES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = TAKES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let claimed = data.join(format!("{PENDING_FILE}.{}.{n}", std::process::id()));
    std::fs::rename(data.join(PENDING_FILE), &claimed).ok()?;
    let text = std::fs::read_to_string(&claimed);
    std::fs::remove_file(&claimed).ok();
    let text = text.ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| PathBuf::from(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_forwarded_zip_is_taken_once() {
        let data = tempfile::tempdir().unwrap();
        assert_eq!(take(data.path()), None);
        let zip = Path::new(r"C:\Users\me\AppData\Local\BO3ModTools\handoff\weapon-tech-0.1.1.zip");
        forward(data.path(), zip).unwrap();
        assert!(data.path().join(PENDING_FILE).is_file());
        assert_eq!(take(data.path()).as_deref(), Some(zip));
        assert!(!data.path().join(PENDING_FILE).exists());
        assert_eq!(take(data.path()), None);
    }

    #[test]
    fn a_later_handoff_replaces_one_not_yet_shown() {
        let data = tempfile::tempdir().unwrap();
        let nested = data.path().join("Blackbird");
        forward(&nested, Path::new(r"C:\a.zip")).unwrap();
        forward(&nested, Path::new(r"D:\Steam Library\b.zip")).unwrap();
        assert_eq!(take(&nested), Some(PathBuf::from(r"D:\Steam Library\b.zip")));
        assert_eq!(take(&nested), None);
    }

    #[test]
    fn two_takers_never_both_get_it() {
        let data = tempfile::tempdir().unwrap();
        forward(data.path(), Path::new("one.zip")).unwrap();
        let dir = data.path().to_path_buf();
        let got: Vec<_> = (0..4)
            .map(|_| {
                let dir = dir.clone();
                std::thread::spawn(move || take(&dir))
            })
            .collect::<Vec<_>>()
            .into_iter()
            .filter_map(|h| h.join().unwrap())
            .collect();
        assert_eq!(got, [PathBuf::from("one.zip")]);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    }
}
