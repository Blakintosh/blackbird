//! Export2Rust's converter (BB-OPS-08), built into Blackbird so it's always there: XMODEL/XANIM EXPORT text to the
//! LZ4 BIN files the linker reads, and back. In memory only; the host reads and writes the files.
//!
//! A BIN is `*LZ4*`, the payload's length (u32 LE) and the payload as one raw LZ4 block. The payload is one typed
//! record per EXPORT line: the token's hash (u16 LE), then its values as the token's type lays them out.

mod codec;

use std::fmt;
use std::path::{Path, PathBuf};

pub use codec::{TOKENS, TokenDef, TokenType, token_hash};

const MAGIC: &[u8; 5] = b"*LZ4*";

#[derive(Debug)]
pub enum Error {
    InvalidHeader,
    LengthMismatch {
        expected: usize,
        actual: usize,
    },
    Lz4(String),
    /// A line of EXPORT text that doesn't parse (1-based).
    Parse {
        line: usize,
        message: String,
    },
    /// A BIN payload that doesn't decode, at a byte offset.
    Binary {
        offset: usize,
        message: String,
    },
    UnsupportedExtension(PathBuf),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidHeader => write!(f, "invalid BIN header"),
            Error::LengthMismatch { expected, actual } => {
                write!(f, "BIN payload length {actual} does not match expected length {expected}")
            }
            Error::Lz4(message) => write!(f, "LZ4 error: {message}"),
            Error::Parse { line, message } => write!(f, "line {line}: {message}"),
            Error::Binary { offset, message } => write!(f, "binary payload offset {offset}: {message}"),
            Error::UnsupportedExtension(path) => write!(f, "unsupported file extension for {}", path.display()),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// Which way a file converts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// EXPORT text to BIN.
    Encode,
    /// BIN back to canonical EXPORT text.
    Decode,
}

impl Direction {
    /// From the file's extension: `*xmodel_export`/`*xanim_export` encode, `*xmodel_bin`/`*xanim_bin` decode.
    pub fn of(path: &Path) -> Result<Direction> {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| Error::UnsupportedExtension(path.to_path_buf()))?
            .to_ascii_lowercase();
        if name.ends_with("xmodel_export") || name.ends_with("xanim_export") {
            Ok(Direction::Encode)
        } else if name.ends_with("xmodel_bin") || name.ends_with("xanim_bin") {
            Ok(Direction::Decode)
        } else {
            Err(Error::UnsupportedExtension(path.to_path_buf()))
        }
    }

    /// The file a conversion writes: the same name with the matching extension, beside the input.
    pub fn output_path(self, input: &Path) -> Result<PathBuf> {
        match self {
            Direction::Encode => {
                replace_known_extension(input, &[("xmodel_export", "XMODEL_BIN"), ("xanim_export", "XANIM_BIN")])
            }
            Direction::Decode => {
                replace_known_extension(input, &[("xmodel_bin", "XMODEL_EXPORT"), ("xanim_bin", "XANIM_EXPORT")])
            }
        }
    }

    pub fn convert(self, input: &[u8]) -> Result<Vec<u8>> {
        match self {
            Direction::Encode => export_to_bin_bytes(input),
            Direction::Decode => bin_to_export_bytes(input),
        }
    }
}

pub fn export_to_bin_bytes(text: &[u8]) -> Result<Vec<u8>> {
    payload_to_bin(&codec::export_to_payload(text)?)
}

pub fn bin_to_export_bytes(bin: &[u8]) -> Result<Vec<u8>> {
    codec::payload_to_export(&bin_to_payload(bin)?).map(String::into_bytes)
}

pub fn payload_to_bin(payload: &[u8]) -> Result<Vec<u8>> {
    let compressed = lz4_flex::block::compress(payload);
    let len = u32::try_from(payload.len()).map_err(|_| Error::Lz4("payload too large".into()))?;
    let mut out = Vec::with_capacity(MAGIC.len() + 4 + compressed.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&compressed);
    Ok(out)
}

pub fn bin_to_payload(bin: &[u8]) -> Result<Vec<u8>> {
    let (Some(magic), Some(&[a, b, c, d])) = (bin.get(..5), bin.get(5..9)) else { return Err(Error::InvalidHeader) };
    if magic != MAGIC {
        return Err(Error::InvalidHeader);
    }
    let expected = u32::from_le_bytes([a, b, c, d]) as usize;
    let payload = lz4_flex::block::decompress(&bin[9..], expected).map_err(|err| Error::Lz4(err.to_string()))?;
    if payload.len() != expected {
        return Err(Error::LengthMismatch { expected, actual: payload.len() });
    }
    Ok(payload)
}

fn replace_known_extension(input: &Path, mappings: &[(&str, &str)]) -> Result<PathBuf> {
    let name =
        input.file_name().and_then(|n| n.to_str()).ok_or_else(|| Error::UnsupportedExtension(input.to_path_buf()))?;
    let lower = name.to_ascii_lowercase();
    for (from, to) in mappings {
        if lower.ends_with(from) {
            let keep = name.len() - from.len();
            return Ok(input.with_file_name(format!("{}{to}", &name[..keep])));
        }
    }
    Err(Error::UnsupportedExtension(input.to_path_buf()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_ops_08_container_round_trips_payload() {
        let payload = b"\x01\x02typed payload bytes";
        let bin = payload_to_bin(payload).unwrap();
        assert_eq!(&bin[..5], MAGIC);
        assert_eq!(bin_to_payload(&bin).unwrap(), payload);
        assert!(matches!(bin_to_payload(b"*LZ4"), Err(Error::InvalidHeader)));
    }

    #[test]
    fn bb_ops_08_direction_and_output_follow_the_extension() {
        let model = Path::new("C:\\m\\gun.XMODEL_EXPORT");
        assert_eq!(Direction::of(model).unwrap(), Direction::Encode);
        assert_eq!(Direction::Encode.output_path(model).unwrap(), Path::new("C:\\m\\gun.XMODEL_BIN"));
        let anim = Path::new("walk.xanim_bin");
        assert_eq!(Direction::of(anim).unwrap(), Direction::Decode);
        assert_eq!(Direction::Decode.output_path(anim).unwrap(), Path::new("walk.XANIM_EXPORT"));
        assert!(Direction::of(Path::new("notes.txt")).is_err());
    }

    #[test]
    fn bb_ops_08_text_round_trip_is_stable() {
        let text = br#"
// generated by test
MODEL
VERSION 7
NUMBONES 2
BONE 0 -1 "tag_origin"
BONE 1 0 "j_mainroot"
BONE 0
OFFSET 0.000000, 1.500000, -2.250000
SCALE 1.000000 1.000000 1.000000
X 1.000000 0.000000 0.000000
COLOR 1.000000 0.500000 0.000000 1.000000
NUMVERTS 1
VERT 0
NORMAL 0.000000 0.000000 1.000000
UV 1 0.25 0.75
UV 0 0.125 0.875
BONES 1
BONE 1 1.000000
MATERIAL 0 "mat" "Phong" ""
TRI 1 2 0 0
"#;
        let bin = export_to_bin_bytes(text).unwrap();
        let decoded = bin_to_export_bytes(&bin).unwrap();
        assert_eq!(export_to_bin_bytes(&decoded).unwrap(), bin);
    }

    #[test]
    fn bb_ops_08_a_bad_line_says_which() {
        let err = export_to_bin_bytes(b"MODEL\nVERSION banana\n").unwrap_err();
        assert!(matches!(err, Error::Parse { line: 2, .. }), "{err}");
        let err = export_to_bin_bytes(b"NOTATOKEN 1\n").unwrap_err();
        assert_eq!(err.to_string(), "line 1: unrecognized token \"NOTATOKEN\"");
    }
}
