//! The module ZIP waiting for Blackbird's window: `--install-module <zip>` (BO3 Mod Tools Setup's "Continue with
//! Blackbird") writes its path to `install-module.pending` in Blackbird's data folder, whether this start shows it or
//! a Blackbird already running does. The window takes it once the install is known, or when it's next activated.
//! Blocking: run `take` off the UI thread.

use std::path::{Path, PathBuf};

const PENDING_FILE: &str = "install-module.pending";

/// Leaves `zip` for the window (this one's or the running one's) to show.
pub fn forward(data: &Path, zip: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(data)?;
    let pending = data.join(PENDING_FILE);
    retry_while_shared(|| bb_fsops::atomic::write(&pending, zip.to_string_lossy().as_bytes()))
}

/// The ZIP waiting to be shown, taken: it shows once. The file is opened for this taker alone and goes when it's
/// closed, so of two takers one reads it and the other finds nothing. (Claiming by renaming doesn't do that: two
/// renames that opened the file before either finished both succeed.)
pub fn take(data: &Path) -> std::io::Result<Option<PathBuf>> {
    use std::io::Read as _;
    use std::os::windows::fs::OpenOptionsExt as _;
    const GENERIC_READ: u32 = 0x8000_0000;
    const DELETE: u32 = 0x0001_0000;
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    let mut open = std::fs::OpenOptions::new();
    open.access_mode(GENERIC_READ | DELETE).share_mode(0).custom_flags(FILE_FLAG_DELETE_ON_CLOSE);
    let mut file = match retry_while_shared(|| open.open(data.join(PENDING_FILE))) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    let text = text.trim();
    Ok((!text.is_empty()).then(|| PathBuf::from(text)))
}

/// Another taker, a sender or a virus scanner may hold the file for a moment: tries for up to half a second.
fn retry_while_shared<T>(mut step: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    for _ in 0..25 {
        match step() {
            Err(e) if matches!(e.raw_os_error(), Some(ERROR_SHARING_VIOLATION | ERROR_ACCESS_DENIED)) => {
                std::thread::park_timeout(std::time::Duration::from_millis(20));
            }
            done => return done,
        }
    }
    step()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_forwarded_zip_is_taken_once() {
        let data = tempfile::tempdir().unwrap();
        let data = data.path().join("Blackbird");
        forward(&data, Path::new(r"C:\a.zip")).unwrap();
        forward(&data, Path::new(r"D:\Steam Library\b.zip")).unwrap();
        assert_eq!(take(&data).unwrap(), Some(PathBuf::from(r"D:\Steam Library\b.zip")));
        assert_eq!(take(&data).unwrap(), None);
        assert_eq!(std::fs::read_dir(&data).unwrap().count(), 0);
    }

    #[test]
    fn two_takers_never_both_get_it() {
        let data = tempfile::tempdir().unwrap();
        let start = std::sync::Barrier::new(4);
        for _ in 0..8 {
            forward(data.path(), Path::new("one.zip")).unwrap();
            let got: Vec<_> = std::thread::scope(|s| {
                let takers: Vec<_> = (0..4)
                    .map(|_| {
                        s.spawn(|| {
                            start.wait();
                            take(data.path()).unwrap()
                        })
                    })
                    .collect();
                takers.into_iter().filter_map(|t| t.join().unwrap()).collect()
            });
            assert_eq!(got, [PathBuf::from("one.zip")]);
        }
    }
}
