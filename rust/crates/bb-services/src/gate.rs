//! The gdtdb gate's disk side (BB-BUILD-06): fingerprint what `gdtdb /update` reads, compare with the state saved
//! around the last clean update, and record or forget it. The rules are bb-core's [`bb_core::build::gate`]; this
//! is the walk, the stamps and the hash. Ported from `GdtDbGate.cs`.
//!
//! Runs on a background thread (about 0.1 s on a large install): the roots' subfolders are walked in parallel.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use bb_core::build::gate::{
    self, DIR_LIST, FileStamp, GateState, InputFile, STATE_FILE_NAME, database_fingerprint, inputs_fingerprint,
    inputs_hash_stream, is_up_to_date,
};
use sha2::{Digest, Sha256};

/// .NET ticks at the Unix epoch.
const UNIX_EPOCH_TICKS: i64 = 621_355_968_000_000_000;

/// The gate for one install. `check` remembers the inputs it saw, for `record_clean`.
#[derive(Debug, Clone)]
pub struct Gate {
    game_path: PathBuf,
    tools_path: PathBuf,
    state_file: PathBuf,
    pending_inputs: Option<String>,
}

impl Gate {
    /// `data_dir` is Blackbird's data folder, where the state file lives (never in BO3).
    pub fn new(game_path: impl Into<PathBuf>, tools_path: impl Into<PathBuf>, data_dir: &Path) -> Self {
        Gate {
            game_path: game_path.into(),
            tools_path: tools_path.into(),
            state_file: data_dir.join(STATE_FILE_NAME),
            pending_inputs: None,
        }
    }

    /// True when the last clean update saw exactly these inputs and this database.
    pub fn check(&mut self) -> bool {
        self.pending_inputs = self.inputs_fingerprint();
        let saved = fs::read_to_string(&self.state_file).ok().and_then(|t| GateState::parse(&t));
        is_up_to_date(saved.as_ref(), self.pending_inputs.as_deref(), &self.database_fingerprint())
    }

    /// After a clean update: the inputs seen before it and the database now.
    pub fn record_clean(&self) {
        let Some(inputs) = &self.pending_inputs else { return };
        let state = GateState { inputs: inputs.clone(), database: self.database_fingerprint() };
        if let Some(parent) = self.state_file.parent() {
            fs::create_dir_all(parent).ok();
        }
        // Best effort: without it the next build runs gdtdb again.
        bb_fsops::atomic::write(&self.state_file, state.format()).ok();
    }

    /// A failed or cancelled update leaves the database unknown: the next build runs it.
    pub fn forget(&self) {
        fs::remove_file(&self.state_file).ok();
    }

    fn database_fingerprint(&self) -> String {
        let db = self.tools_path.join("gdtdb").join("gdt.db");
        let wal = self.tools_path.join("gdtdb").join("gdt.db-wal");
        database_fingerprint(stamp(&db), stamp(&wal))
    }

    fn inputs_fingerprint(&self) -> Option<String> {
        let dir_list_path = self.tools_path.join(DIR_LIST[0]).join(DIR_LIST[1]);
        let dir_list = fs::read_to_string(&dir_list_path).ok()?;
        let env = |k: &str| std::env::var(k).unwrap_or_default();
        let header = gate::inputs_header(&env("TA_GAME_PATH"), &env("TA_TOOLS_PATH"), &dir_list);

        let mut files = Vec::new();
        let mut add = |path: PathBuf| {
            if let Some(s) = stamp(&path) {
                files.push(input(&path, s));
            }
        };
        add(self.tools_path.join("gdtdb").join("gdtdb.exe"));
        add(self.tools_path.join("bin").join("AssetScript64r.dll"));
        for file in list(&self.game_path.join("deffiles"))?.files {
            add(file);
        }

        // As gdtdb walks: each listed root's own GDTs, then every subfolder in full, in parallel.
        let mut subfolders = Vec::new();
        for dir in gate::gdt_roots(&dir_list) {
            let listing = list(&self.game_path.join(dir))?;
            stamp_gdts(&listing.files, &mut files)?;
            subfolders.extend(listing.dirs);
        }
        files.extend(walk_parallel(subfolders)?);

        let count = files.len();
        let stream = inputs_hash_stream(&header, &mut files);
        Some(inputs_fingerprint(count, &Sha256::digest(stream)))
    }
}

struct Listing {
    files: Vec<PathBuf>,
    dirs: Vec<PathBuf>,
}

/// One folder's entries, hidden and system included; symlinked folders aren't followed. A folder that isn't there is
/// empty; one that can't be read, or holds something that can't, is None: what's in it could have changed.
fn list(dir: &Path) -> Option<Listing> {
    let mut listing = Listing { files: Vec::new(), dirs: Vec::new() };
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(listing),
        Err(_) => return None,
    };
    for entry in entries {
        let entry = entry.ok()?;
        let kind = entry.file_type().ok()?;
        if kind.is_dir() {
            listing.dirs.push(entry.path());
        } else if kind.is_file() || fs::metadata(entry.path()).is_ok_and(|m| m.is_file()) {
            listing.files.push(entry.path());
        }
    }
    Some(listing)
}

fn is_gdt(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gdt"))
}

fn walk_parallel(roots: Vec<PathBuf>) -> Option<Vec<InputFile>> {
    if roots.is_empty() {
        return Some(Vec::new());
    }
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(roots.len()).max(1);
    let queue = std::sync::Mutex::new(roots);
    let work = || {
        let mut found = Vec::new();
        while let Some(root) = queue.lock().ok().and_then(|mut q| q.pop()) {
            walk(&root, &mut found)?;
        }
        Some(found)
    };
    std::thread::scope(|scope| {
        // This thread walks too, so with no other to be had it only takes longer.
        let handles: Vec<_> =
            (1..workers).filter_map(|_| std::thread::Builder::new().spawn_scoped(scope, work).ok()).collect();
        let mut found = work()?;
        for handle in handles {
            found.extend(handle.join().ok().flatten()?);
        }
        Some(found)
    })
}

/// Adds the GDTs among `files`. None when one can't be read: left out, it would look as if it weren't there.
fn stamp_gdts(files: &[PathBuf], found: &mut Vec<InputFile>) -> Option<()> {
    for file in files.iter().filter(|p| is_gdt(p)) {
        found.push(input(file, stamp(file)?));
    }
    Some(())
}

fn walk(dir: &Path, found: &mut Vec<InputFile>) -> Option<()> {
    let listing = list(dir)?;
    stamp_gdts(&listing.files, found)?;
    for sub in listing.dirs {
        walk(&sub, found)?;
    }
    Some(())
}

fn input(path: &Path, s: FileStamp) -> InputFile {
    InputFile { path: path.to_string_lossy().into_owned(), length: s.length, ticks: s.ticks }
}

/// A file's length and UTC write time in .NET ticks, or None when it isn't a readable file.
pub fn stamp(path: &Path) -> Option<FileStamp> {
    let meta = fs::metadata(path).ok().filter(fs::Metadata::is_file)?;
    let length = i64::try_from(meta.len()).ok()?;
    Some(FileStamp { length, ticks: ticks(meta.modified().ok()?) })
}

/// UTC .NET ticks (100 ns since 0001-01-01).
pub fn ticks(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(d) => UNIX_EPOCH_TICKS + i64::try_from(d.as_nanos() / 100).unwrap_or(0),
        Err(e) => UNIX_EPOCH_TICKS - i64::try_from(e.duration().as_nanos() / 100).unwrap_or(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn install() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("game");
        fs::create_dir_all(game.join("bin")).unwrap();
        fs::create_dir_all(game.join("usermaps/zm_a/gdts/deep")).unwrap();
        fs::write(game.join("bin/converter_gdt_dirs_0.txt"), "usermaps\r\n").unwrap();
        fs::write(game.join("usermaps/zm_a/gdts/deep/a.gdt"), "{}").unwrap();
        fs::write(game.join("usermaps/zm_a/gdts/readme.txt"), "x").unwrap();
        fs::create_dir_all(game.join("gdtdb")).unwrap();
        fs::write(game.join("gdtdb/gdt.db"), "db").unwrap();
        let data = dir.path().join("data");
        (dir, game, data)
    }

    #[test]
    fn bb_build_06_clean_update_skips_until_a_gdt_changes() {
        let (_dir, game, data) = install();
        let mut gate = Gate::new(&game, &game, &data);
        assert!(!gate.check(), "no saved state never skips");
        gate.record_clean();
        assert!(gate.check());
        fs::write(game.join("usermaps/zm_a/gdts/deep/b.gdt"), "{}").unwrap();
        assert!(!gate.check(), "a new GDT is a new input");
        gate.record_clean();
        fs::write(game.join("usermaps/zm_a/gdts/other.txt"), "x").unwrap();
        assert!(gate.check(), "non-GDT files aren't inputs");
        gate.forget();
        assert!(!gate.check());

        gate.record_clean();
        fs::remove_file(game.join("gdtdb/gdt.db")).unwrap();
        assert!(!gate.check(), "the database was deleted");
        gate.record_clean();
        assert!(!gate.check(), "there's no database to trust");
        fs::write(game.join("gdtdb/gdt.db"), "").unwrap();
        gate.record_clean();
        assert!(!gate.check(), "nor is an empty one");
    }

    #[test]
    fn no_dir_list_never_skips() {
        let (_dir, game, data) = install();
        fs::remove_file(game.join("bin/converter_gdt_dirs_0.txt")).unwrap();
        let mut gate = Gate::new(&game, &game, &data);
        gate.record_clean();
        assert!(!gate.check());
    }

    #[test]
    fn ticks_match_dotnet() {
        // 2020-01-01T00:00:00Z
        let t = UNIX_EPOCH + std::time::Duration::from_secs(1_577_836_800);
        assert_eq!(ticks(t), 637_134_336_000_000_000);
    }
}
