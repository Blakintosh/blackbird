//! The gdtdb gate (BB-BUILD-06): `gdtdb /update` is skipped when the inputs it reads and the database are
//! exactly as they were around the last clean update. Ported from `Services/GdtDbGate.cs`.
//!
//! bb-services walks the folders and hashes; this module fixes what is walked, the order and bytes that are
//! hashed, the fingerprint and state-file formats, and the comparison. The walk (as gdtdb does it):
//! - `<tools>\gdtdb\gdtdb.exe` and `<tools>\bin\AssetScript64r.dll`;
//! - every file directly in `<game>\deffiles` (hidden and system files included);
//! - for each non-empty line of `<tools>\bin\converter_gdt_dirs_0.txt`, `<game>\<line>`: its own `*.gdt` files,
//!   then every `.gdt` (ignoring case) anywhere below its subfolders.
//!
//! Missing files are skipped. No `converter_gdt_dirs_0.txt` means no fingerprint, and the update always runs.

/// The gate's state, under `%APPDATA%\Blackbird`, never in BO3.
pub const STATE_FILE_NAME: &str = "gdtdb-state.txt";
/// The list of GDT roots gdtdb reads, relative to the tools folder.
pub const DIR_LIST: [&str; 2] = ["bin", "converter_gdt_dirs_0.txt"];

/// One input file: its full path, length and last write time in UTC .NET ticks (100 ns since 0001-01-01).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputFile {
    pub path: String,
    pub length: i64,
    pub ticks: i64,
}

/// A file's size and UTC write time in .NET ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    pub length: i64,
    pub ticks: i64,
}

/// The GDT roots: every non-empty line of `converter_gdt_dirs_0.txt` (`\r\n`, `\n` or `\r`), untrimmed.
pub fn gdt_roots(dir_list: &str) -> Vec<&str> {
    dir_list.split("\r\n").flat_map(|l| l.split(['\r', '\n'])).filter(|l| !l.is_empty()).collect()
}

/// The text hashed first: gdtdb reads its paths from the environment, so a different `TA_GAME_PATH` is a
/// different input. `ta_*` are Blackbird's own environment values ("" when unset).
pub fn inputs_header(ta_game_path: &str, ta_tools_path: &str, dir_list: &str) -> String {
    format!("{ta_game_path}|{ta_tools_path}|{dir_list}")
}

/// The bytes SHA-256 runs over: the header, then each file sorted by path (ignoring case) as its lower-cased
/// path (UTF-8), its length and its ticks (each 8 bytes, little-endian).
pub fn inputs_hash_stream(header: &str, files: &mut [InputFile]) -> Vec<u8> {
    files.sort_by(|a, b| super::text::cmp_ignore_case(&a.path, &b.path));
    let mut out = Vec::with_capacity(header.len() + files.len() * 96);
    out.extend_from_slice(header.as_bytes());
    for file in files.iter() {
        out.extend_from_slice(file.path.to_lowercase().as_bytes());
        out.extend_from_slice(&file.length.to_le_bytes());
        out.extend_from_slice(&file.ticks.to_le_bytes());
    }
    out
}

/// The inputs fingerprint: `<file count>:<SHA-256 in upper-case hex>`.
pub fn inputs_fingerprint(file_count: usize, sha256: &[u8]) -> String {
    let hex: String = sha256.iter().map(|b| format!("{b:02X}")).collect();
    format!("{file_count}:{hex}")
}

/// `<tools>\gdtdb\gdt.db`'s fingerprint: `-` when there's no database or an empty one, else `<len>:<ticks>;<wal>` where the
/// write-ahead log counts only when it holds changes (`<len>:<ticks>`, else `empty`). Any reader creates an
/// empty log just by opening the database.
pub fn database_fingerprint(db: Option<FileStamp>, wal: Option<FileStamp>) -> String {
    let Some(db) = db.filter(|db| db.length > 0) else {
        return NO_DATABASE.to_string();
    };
    let pending = match wal {
        Some(w) if w.length > 0 => format!("{}:{}", w.length, w.ticks),
        _ => "empty".to_string(),
    };
    format!("{}:{};{pending}", db.length, db.ticks)
}

/// The two lines of the state file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GateState {
    pub inputs: String,
    pub database: String,
}

impl GateState {
    /// The first two lines, or None when there aren't two.
    pub fn parse(text: &str) -> Option<Self> {
        let lines = super::text::read_lines(text);
        match lines.as_slice() {
            [inputs, database, ..] => {
                Some(GateState { inputs: (*inputs).to_string(), database: (*database).to_string() })
            }
            _ => None,
        }
    }

    /// What `RecordCleanUpdate` writes: the inputs seen before the update and the database after it.
    pub fn format(&self) -> String {
        format!("{}\n{}\n", self.inputs, self.database)
    }
}

/// The fingerprint of a database that isn't there.
pub const NO_DATABASE: &str = "-";

/// Whether gdtdb can be skipped: the last clean update saw exactly these inputs and this database. No
/// fingerprint (no dir list, a folder that couldn't be read) and no database never skip.
pub fn is_up_to_date(saved: Option<&GateState>, inputs: Option<&str>, database: &str) -> bool {
    match (saved, inputs) {
        (Some(saved), Some(inputs)) => database != NO_DATABASE && saved.inputs == inputs && saved.database == database,
        _ => false,
    }
}

/// The log line when the gate skips the update.
pub const SKIPPED_LINE: &str = "\n[launcher] No GDT changes since the last gdtdb update, so it was skipped.\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_build_06_gate_fingerprints_and_comparison() {
        assert_eq!(gdt_roots("usermaps\r\nmods\n\n share\r"), vec!["usermaps", "mods", " share"]);
        assert_eq!(inputs_header("", "C:\\t\\", "usermaps\n"), "|C:\\t\\|usermaps\n");
        let mut files = vec![
            InputFile { path: "C:\\B\\b.gdt".into(), length: 2, ticks: 3 },
            InputFile { path: "C:\\B\\A.gdt".into(), length: 1, ticks: 258 },
        ];
        let stream = inputs_hash_stream("h", &mut files);
        let mut expected = b"h".to_vec();
        expected.extend_from_slice(b"c:\\b\\a.gdt");
        expected.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0, 2, 1, 0, 0, 0, 0, 0, 0]);
        expected.extend_from_slice(b"c:\\b\\b.gdt");
        expected.extend_from_slice(&[2, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(stream, expected);
        assert_eq!(inputs_fingerprint(2, &[0xAB, 0x01]), "2:AB01");
        assert_eq!(database_fingerprint(None, None), "-");
        let db = FileStamp { length: 10, ticks: 99 };
        assert_eq!(database_fingerprint(Some(db), Some(FileStamp { length: 0, ticks: 5 })), "10:99;empty");
        assert_eq!(database_fingerprint(Some(db), Some(FileStamp { length: 4, ticks: 5 })), "10:99;4:5");
        let state = GateState { inputs: "2:AB01".into(), database: "10:99;empty".into() };
        assert_eq!(state.format(), "2:AB01\n10:99;empty\n");
        assert_eq!(GateState::parse(&state.format()), Some(state.clone()));
        assert_eq!(GateState::parse("2:AB01\r\n10:99;empty\r\n"), Some(state.clone()));
        assert_eq!(GateState::parse("only one\n"), None);
        assert!(is_up_to_date(Some(&state), Some("2:AB01"), "10:99;empty"));
        assert!(!is_up_to_date(Some(&state), Some("2:AB01"), "10:99;4:5"));
        assert!(!is_up_to_date(Some(&state), None, "10:99;empty"));
        assert!(!is_up_to_date(None, Some("2:AB01"), "10:99;empty"));
    }
}
