//! Reading and writing the file's text the way C# does: System.Text.Json with `WriteIndented = true` on Windows
//! (two-space indent, CRLF, no trailing newline) and its default encoder, which escapes HTML-sensitive characters and
//! everything outside ASCII as `\uXXXX`.

use std::fmt;
use std::io::{self, Write};

use serde::Serialize;
use serde_json::ser::{CharEscape, Formatter, Serializer};

use crate::model::Settings;

/// Why a settings file couldn't be read. Each one is "corrupt" to the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// Empty or only whitespace. C# treats this as damaged, not as "no settings".
    Empty,
    /// The JSON literal `null`, which C# reads as no data and so as damaged.
    Null,
    /// Not valid JSON, or a value of the wrong type.
    Invalid(String),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("the settings file is empty"),
            Self::Null => f.write_str("the settings file holds null"),
            Self::Invalid(reason) => write!(f, "the settings file isn't valid: {reason}"),
        }
    }
}

impl std::error::Error for ParseError {}

/// Reads `settings.json`, applying C#'s defaults and the `UseBbLinker` migration. A UTF-8 byte order mark is
/// ignored, as `File.ReadAllText` ignores it.
pub fn parse(json: &str) -> Result<Settings, ParseError> {
    let json = json.strip_prefix('\u{feff}').unwrap_or(json);
    if json.trim().is_empty() {
        return Err(ParseError::Empty);
    }
    let settings: Option<Settings> =
        serde_json::from_str(json).map_err(|error| ParseError::Invalid(error.to_string()))?;
    settings.ok_or(ParseError::Null)
}

/// Writes `settings.json` as C# writes it, byte for byte for the keys C# knows.
#[must_use]
pub fn to_json(settings: &Settings) -> String {
    to_cs_json(settings)
}

/// Serializes any value as System.Text.Json would. Serializing plain data into memory can't fail; a failure would
/// mean a non-string map key, which this model doesn't have.
pub(crate) fn to_cs_json<T: Serialize>(value: &T) -> String {
    let mut out = Vec::with_capacity(16 * 1024);
    let mut serializer = Serializer::with_formatter(&mut out, CsFormatter::default());
    if value.serialize(&mut serializer).is_err() {
        return String::new();
    }
    String::from_utf8(out).unwrap_or_default()
}

/// System.Text.Json's indented layout and default escaping.
#[derive(Default)]
struct CsFormatter {
    depth: usize,
    has_value: bool,
}

impl CsFormatter {
    fn newline_indent<W: ?Sized + Write>(&self, writer: &mut W) -> io::Result<()> {
        writer.write_all(b"\r\n")?;
        for _ in 0..self.depth {
            writer.write_all(b"  ")?;
        }
        Ok(())
    }

    fn begin<W: ?Sized + Write>(&mut self, writer: &mut W, open: &[u8]) -> io::Result<()> {
        self.depth += 1;
        self.has_value = false;
        writer.write_all(open)
    }

    fn end<W: ?Sized + Write>(&mut self, writer: &mut W, close: &[u8]) -> io::Result<()> {
        self.depth -= 1;
        if self.has_value {
            self.newline_indent(writer)?;
        }
        writer.write_all(close)
    }

    fn begin_item<W: ?Sized + Write>(&self, writer: &mut W, first: bool) -> io::Result<()> {
        if !first {
            writer.write_all(b",")?;
        }
        self.newline_indent(writer)
    }
}

/// How the default `JavaScriptEncoder` writes a character, or `None` when it's written as is.
fn cs_escape(c: char) -> Option<String> {
    match c {
        '\n' => Some("\\n".into()),
        '\r' => Some("\\r".into()),
        '\t' => Some("\\t".into()),
        '\u{8}' => Some("\\b".into()),
        '\u{c}' => Some("\\f".into()),
        '\\' => Some("\\\\".into()),
        '"' | '&' | '\'' | '+' | '<' | '>' | '`' => Some(format!("\\u{:04X}", u32::from(c))),
        ' '..='~' => None,
        _ => {
            let mut units = [0_u16; 2];
            Some(c.encode_utf16(&mut units).iter().map(|unit| format!("\\u{unit:04X}")).collect())
        }
    }
}

impl Formatter for CsFormatter {
    fn write_f64<W: ?Sized + Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        // .NET writes the shortest text that round-trips, as ryu does; only the exponent form differs, and settings
        // never hold values that large.
        let mut buffer = ryu::Buffer::new();
        let text = buffer.format_finite(value);
        writer.write_all(text.strip_suffix(".0").unwrap_or(text).as_bytes())
    }

    fn write_string_fragment<W: ?Sized + Write>(&mut self, writer: &mut W, fragment: &str) -> io::Result<()> {
        let mut start = 0;
        for (at, c) in fragment.char_indices() {
            if let Some(escaped) = cs_escape(c) {
                writer.write_all(&fragment.as_bytes()[start..at])?;
                writer.write_all(escaped.as_bytes())?;
                start = at + c.len_utf8();
            }
        }
        writer.write_all(&fragment.as_bytes()[start..])
    }

    fn write_char_escape<W: ?Sized + Write>(&mut self, writer: &mut W, escape: CharEscape) -> io::Result<()> {
        let byte = match escape {
            CharEscape::Quote => b'"',
            CharEscape::ReverseSolidus => b'\\',
            CharEscape::Solidus => b'/',
            CharEscape::Backspace => 0x08,
            CharEscape::FormFeed => 0x0c,
            CharEscape::LineFeed => b'\n',
            CharEscape::CarriageReturn => b'\r',
            CharEscape::Tab => b'\t',
            CharEscape::AsciiControl(byte) => byte,
        };
        let c = char::from(byte);
        match cs_escape(c) {
            Some(escaped) => writer.write_all(escaped.as_bytes()),
            None => writer.write_all(&[byte]),
        }
    }

    fn begin_array<W: ?Sized + Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.begin(writer, b"[")
    }

    fn end_array<W: ?Sized + Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.end(writer, b"]")
    }

    fn begin_array_value<W: ?Sized + Write>(&mut self, writer: &mut W, first: bool) -> io::Result<()> {
        self.begin_item(writer, first)
    }

    fn end_array_value<W: ?Sized + Write>(&mut self, _writer: &mut W) -> io::Result<()> {
        self.has_value = true;
        Ok(())
    }

    fn begin_object<W: ?Sized + Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.begin(writer, b"{")
    }

    fn end_object<W: ?Sized + Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.end(writer, b"}")
    }

    fn begin_object_key<W: ?Sized + Write>(&mut self, writer: &mut W, first: bool) -> io::Result<()> {
        self.begin_item(writer, first)
    }

    fn begin_object_value<W: ?Sized + Write>(&mut self, writer: &mut W) -> io::Result<()> {
        writer.write_all(b": ")
    }

    fn end_object_value<W: ?Sized + Write>(&mut self, _writer: &mut W) -> io::Result<()> {
        self.has_value = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_set_01_writes_like_system_text_json() {
        // Keys in sorted order, so the test holds whether or not serde_json's preserve_order is on.
        let value = serde_json::json!({
            "Control": "a\nb\tc\u{1}",
            "Empty": [],
            "EmptyObject": {},
            "Half": 0.5,
            "List": ["x"],
            "Null": null,
            "Path": "I:\\Steam\\a+b <c> & 'd' \"e\" `f`",
            "Unicode": "caf\u{e9} \u{1F600}",
            "Whole": 1024.0,
        });
        let text = to_cs_json(&value);
        let expected = "{\r\n  \"Control\": \"a\\nb\\tc\\u0001\",\r\n  \"Empty\": [],\r\n  \"EmptyObject\": {},\r\n  \
                        \"Half\": 0.5,\r\n  \"List\": [\r\n    \"x\"\r\n  ],\r\n  \"Null\": null,\r\n  \
                        \"Path\": \"I:\\\\Steam\\\\a\\u002Bb \\u003Cc\\u003E \\u0026 \\u0027d\\u0027 \\u0022e\\u0022 \
                        \\u0060f\\u0060\",\r\n  \"Unicode\": \"caf\\u00E9 \\uD83D\\uDE00\",\r\n  \"Whole\": 1024\r\n}";
        assert_eq!(text, expected);
        let mut reread: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(reread["Whole"].as_f64(), Some(1024.0), "a whole double reads back as an integer, as from C#");
        reread["Whole"] = value["Whole"].clone();
        assert_eq!(reread, value);
    }

    #[test]
    fn bb_set_05_empty_null_and_garbage_are_damaged() {
        assert_eq!(parse(""), Err(ParseError::Empty));
        assert_eq!(parse(" \r\n"), Err(ParseError::Empty));
        assert_eq!(parse("null"), Err(ParseError::Null));
        assert!(matches!(parse("{\"WindowWidth\": "), Err(ParseError::Invalid(_))));
        assert!(matches!(parse("{\"WindowWidth\": \"wide\"}"), Err(ParseError::Invalid(_))));
        assert!(parse("\u{feff}{}").is_ok());
    }
}
