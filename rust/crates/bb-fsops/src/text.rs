//! Modders' text files, read and written without changing their encoding (C# `TextFiles`), and the one list of
//! extensions treated as text (BB-OPS-09).
//!
//! BO3 sources are a mix of ANSI, UTF-8 and UTF-8 with a BOM. Text read here is written back byte for byte except
//! where the text changed: ANSI goes through Latin-1, which maps every byte to one char and back.

use std::io;
use std::path::Path;

/// How a file's text was stored, BOM included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextEncoding {
    /// UTF-8 without a BOM.
    Utf8,
    /// UTF-8 with `EF BB BF`.
    Utf8Bom,
    /// UTF-16 LE with `FF FE`.
    Utf16Le,
    /// UTF-16 BE with `FE FF`.
    Utf16Be,
    /// Not valid UTF-8: ANSI, kept byte for byte through Latin-1.
    Latin1,
}

/// A file's text and the encoding to write it back with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextContent {
    pub text: String,
    pub encoding: TextEncoding,
}

/// Every extension whose files are rewritten as text by New, Rename and Duplicate. Lower case, with the dot; `""` is
/// a file without an extension. The C# had two lists (TemplateService's and MainWindowViewModel's); this is their
/// union, so Rename now also rewrites `.gsh`, `.vision` and `.atr`, and New also `.arena`, `.bat`, `.ini`, `.menu`,
/// `.script`, `.xml` and extensionless files.
pub const TEXT_EXTENSIONS: [&str; 22] = [
    "", ".arena", ".atr", ".bat", ".cfg", ".csc", ".csv", ".gdt", ".gsc", ".gsh", ".ini", ".json", ".lua", ".map",
    ".menu", ".script", ".str", ".szc", ".txt", ".vision", ".xml", ".zone",
];

/// Whether `path` is rewritten as text rather than copied byte for byte.
#[must_use]
pub fn is_text_like(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
    let extension = extension_of(&name).to_ascii_lowercase();
    TEXT_EXTENSIONS.contains(&extension.as_str())
}

/// The extension as .NET's `Path.GetExtension` sees it: from the last dot, or `""` when there's none or the name
/// ends with it. Unlike [`Path::extension`], `.gitignore` has the extension `.gitignore`.
#[must_use]
pub fn extension_of(file_name: &str) -> &str {
    match file_name.rfind('.') {
        Some(dot) if dot + 1 < file_name.len() => &file_name[dot..],
        _ => "",
    }
}

/// Decodes bytes the way `TextFiles.Decode` does: a BOM picks the encoding, then strict UTF-8, then Latin-1.
#[must_use]
pub fn decode(bytes: &[u8]) -> TextContent {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return TextContent { text: String::from_utf8_lossy(rest).into_owned(), encoding: TextEncoding::Utf8Bom };
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return TextContent { text: decode_utf16(rest, u16::from_le_bytes), encoding: TextEncoding::Utf16Le };
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return TextContent { text: decode_utf16(rest, u16::from_be_bytes), encoding: TextEncoding::Utf16Be };
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => TextContent { text: text.to_owned(), encoding: TextEncoding::Utf8 },
        Err(_) => TextContent { text: bytes.iter().map(|&b| char::from(b)).collect(), encoding: TextEncoding::Latin1 },
    }
}

fn decode_utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> String {
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|pair| unit(*pair)).collect();
    let mut text = String::from_utf16_lossy(&units);
    if bytes.len() % 2 == 1 {
        text.push(char::REPLACEMENT_CHARACTER);
    }
    text
}

/// `text` in `encoding`, BOM first (C# `TextFiles.Encode`). Latin-1 writes `?` for a char it can't hold.
#[must_use]
pub fn encode(text: &str, encoding: TextEncoding) -> Vec<u8> {
    match encoding {
        TextEncoding::Utf8 => text.as_bytes().to_vec(),
        TextEncoding::Utf8Bom => [&[0xEF, 0xBB, 0xBF][..], text.as_bytes()].concat(),
        TextEncoding::Utf16Le => {
            [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect()
        }
        TextEncoding::Utf16Be => {
            [0xFE, 0xFF].into_iter().chain(text.encode_utf16().flat_map(u16::to_be_bytes)).collect()
        }
        TextEncoding::Latin1 => text.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect(),
    }
}

/// Reads and decodes a file (C# `TextFiles.Read`).
pub fn read_text(path: &Path) -> io::Result<TextContent> {
    Ok(decode(&std::fs::read(path)?))
}

/// Whether [`write_text`] may replace an existing file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteMode {
    /// Replace what's there, whole.
    Replace,
    /// Fail when the file exists (`FileMode.CreateNew`).
    CreateNew,
}

/// Writes `text` in `encoding`, whole or not at all.
pub fn write_text(path: &Path, text: &str, encoding: TextEncoding, mode: WriteMode) -> io::Result<()> {
    let bytes = encode(text, encoding);
    match mode {
        WriteMode::Replace => crate::atomic::write(path, bytes),
        WriteMode::CreateNew => crate::atomic::create(path, bytes),
    }
}

/// Lines split the way .NET's `ReadLine` splits them: at `\r\n`, `\r` or `\n`, without the endings. A final line
/// ending doesn't start another line.
#[must_use]
pub fn dotnet_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => {
                lines.push(&text[start..i]);
                start = i + 1;
            }
            b'\r' => {
                lines.push(&text[start..i]);
                if bytes.get(i + 1) == Some(&b'\n') {
                    i += 1;
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if start < bytes.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// The reason half of C# `ErrorText.Describe` for a filesystem error: one plain sentence.
#[must_use]
pub fn describe_io(error: &io::Error) -> &'static str {
    const SHARING_VIOLATION: i32 = 32;
    const LOCK_VIOLATION: i32 = 33;
    const HANDLE_DISK_FULL: i32 = 39;
    const DISK_FULL: i32 = 112;
    const PATH_NOT_FOUND: i32 = 3;
    const FILENAME_EXCED_RANGE: i32 = 206;
    match (error.kind(), error.raw_os_error()) {
        (io::ErrorKind::PermissionDenied, _) => {
            "Windows denied access. Close anything using these files, or check the folder's permissions."
        }
        (_, Some(SHARING_VIOLATION | LOCK_VIOLATION)) => "A file is open in another program. Close it and try again.",
        (_, Some(DISK_FULL | HANDLE_DISK_FULL)) => "The disk is full.",
        (_, Some(PATH_NOT_FOUND)) => "A folder it needed isn't there any more.",
        (_, Some(FILENAME_EXCED_RANGE)) => "A path is too long for Windows.",
        (io::ErrorKind::NotFound, _) => "A file it needed isn't there any more.",
        _ => "Windows couldn't read or write a file.",
    }
}

/// `"{what} {why}"` as one line (C# `ErrorText.Describe(what, ex)`).
#[must_use]
pub fn describe(what: &str, error: &io::Error) -> String {
    format!("{what} {}", describe_io(error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_ops_09_one_text_extension_list() {
        assert!(is_text_like(Path::new(r"C:\x\zm_test.GSC")));
        assert!(is_text_like(Path::new(r"C:\x\zm_test.gsh")));
        assert!(is_text_like(Path::new(r"C:\x\readme")));
        assert!(is_text_like(Path::new(r"C:\x\a.vision")));
        assert!(!is_text_like(Path::new(r"C:\x\.gitignore")));
        assert!(!is_text_like(Path::new(r"C:\x\a.xpak")));
        assert!(!is_text_like(Path::new(r"C:\x\a.png")));
        assert_eq!(extension_of("a.b.gsc"), ".gsc");
        assert_eq!(extension_of("trailing."), "");
    }

    #[test]
    fn bb_ops_01_encodings_round_trip_byte_for_byte() {
        let samples: [&[u8]; 5] = [
            b"plain ascii\r\n",
            b"\xEF\xBB\xBFbom \xC3\xA9\n",
            b"ansi caf\xE9 \x80\n",
            b"\xFF\xFEh\x00i\x00",
            b"\xFE\xFF\x00h\x00i",
        ];
        for bytes in samples {
            let content = decode(bytes);
            assert_eq!(encode(&content.text, content.encoding), bytes);
        }
        assert_eq!(decode(b"caf\xE9").text, "café");
        assert_eq!(decode(b"caf\xE9").encoding, TextEncoding::Latin1);
        assert_eq!(encode("π", TextEncoding::Latin1), b"?");
    }

    #[test]
    fn dotnet_line_splitting() {
        assert_eq!(dotnet_lines("a\r\nb\rc\nd"), ["a", "b", "c", "d"]);
        assert_eq!(dotnet_lines("a\n"), ["a"]);
        assert_eq!(dotnet_lines("a\n\n"), ["a", ""]);
        assert!(dotnet_lines("").is_empty());
    }
}
