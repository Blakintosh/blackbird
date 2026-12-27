//! The payload: EXPORT lines as typed records and back, with the token table both directions share.

use std::fmt::Write as _;
use std::sync::OnceLock;

use crate::{Error, Result};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum TokenType {
    Comment = 0,
    Marker = 1,
    I16 = 2,
    U16 = 3,
    I32 = 4,
    U32 = 5,
    U8Norm4 = 6,
    I16Norm3 = 7,
    F32 = 8,
    F32x2 = 9,
    F32x3 = 10,
    F32x4 = 11,
    U16F32 = 12,
    U16F32x2Array = 13,
    U16String = 14,
    U16String3 = 15,
    I32String = 16,
    I32I32String = 17,
    U8x2ZeroX2 = 18,
    U16x2ZeroX2 = 19,
}

impl TokenType {
    const fn seed(self) -> u16 {
        self as u16
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TokenDef {
    pub name: &'static str,
    pub kind: TokenType,
    pub hash: u16,
}

macro_rules! token_defs {
    ($(($name:literal, $kind:ident)),+ $(,)?) => {
        &[
            $(TokenDef { name: $name, kind: TokenType::$kind, hash: token_hash($name, TokenType::$kind.seed()) },)+
        ]
    };
}

pub const TOKENS: &[TokenDef] = token_defs![
    ("//", Comment),
    ("AMBIENTCOLOR", F32x4),
    ("ANIMATION", Marker),
    ("BLINN", F32x2),
    ("BONE", I32I32String),
    ("BONE", U16F32),
    ("BONE", U16),
    ("BONES", U16),
    ("COEFFS", F32x2),
    ("COLOR", U8Norm4),
    ("FIRSTFRAME", U16),
    ("FRAME", I32String),
    ("FRAME", I32),
    ("FRAMERATE", U16),
    ("GLOW", F32x2),
    ("INCANDESCENCE", F32x4),
    ("MATERIAL", U16String3),
    ("MODEL", Marker),
    ("NORMAL", I16Norm3),
    ("NOTETRACK", U16),
    ("NOTETRACKS", Marker),
    ("NUMBONES", U16),
    ("NUMFACES", U32),
    ("NUMFRAMES", U32),
    ("NUMKEYS", U16),
    ("NUMMATERIALS", U16),
    ("NUMOBJECTS", U16),
    ("NUMPARTS", U16),
    ("NUMTRACKS", U16),
    ("NUMVERTS", U16),
    ("NUMVERTS32", U32),
    ("OBJECT", U16String),
    ("OFFSET", F32x3),
    ("PART", U16String),
    ("PART", U16),
    ("PHONG", F32),
    ("REFLECTIVE", F32x2),
    ("REFLECTIVECOLOR", F32x4),
    ("REFRACTIVE", F32x2),
    ("SCALE", F32x3),
    ("SPECULARCOLOR", F32x4),
    ("TRANSPARENCY", F32x4),
    ("TRI", U8x2ZeroX2),
    ("TRI16", U16x2ZeroX2),
    ("UV", U16F32x2Array),
    ("VERSION", U16),
    ("VERT", U16),
    ("VERT32", U32),
    ("X", I16Norm3),
    ("Y", I16Norm3),
    ("Z", I16Norm3),
    ("NUMSBONES", U32),
    ("NUMSWEIGHTS", U32),
    ("QUATERNION", F32x4),
    ("NUMIKPITCHLAYERS", U32),
    ("IKPITCHLAYER", I32),
    ("ROTATION", F32x3),
    ("NUMCOSMETICBONES", U32),
    ("EXTRA", F32x4),
];

pub const fn token_hash(name: &str, seed: u16) -> u16 {
    let bytes = name.as_bytes();
    let mut crc = seed as u32;
    let mut i = 0;
    while i < bytes.len() {
        crc ^= (bytes[i] as u32) << 8;
        let mut bit = 0;
        while bit < 8 {
            crc = if (crc & 0x8000) != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
            crc &= 0xffff;
            bit += 1;
        }
        i += 1;
    }
    crc as u16
}

pub fn export_to_payload(text: &[u8]) -> Result<Vec<u8>> {
    let input = String::from_utf8_lossy(text);
    let mut out = Vec::with_capacity(text.len() / 2);
    for (idx, raw_line) in input.lines().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            continue;
        }
        encode_line(trimmed, idx + 1, &mut out)?;
    }
    Ok(out)
}

pub fn payload_to_export(payload: &[u8]) -> Result<String> {
    let mut reader = PayloadReader::new(payload);
    let mut out = String::with_capacity(payload.len().saturating_mul(3));
    while !reader.is_empty() {
        let start = reader.pos;
        let hash = reader.u16()?;
        let def = token_by_hash(hash)
            .ok_or_else(|| reader.err_at(start, format!("unknown token hash 0x{hash:04X}")))?;
        decode_record(def, &mut reader, &mut out)?;
        out.push('\n');
    }
    Ok(out)
}

pub(crate) fn token_by_hash(hash: u16) -> Option<&'static TokenDef> {
    static LOOKUP: OnceLock<Vec<Option<u8>>> = OnceLock::new();
    let lookup = LOOKUP.get_or_init(|| {
        let mut lookup = vec![None; 65_536];
        for (index, token) in TOKENS.iter().enumerate() {
            lookup[token.hash as usize] = Some(index as u8);
        }
        lookup
    });
    lookup[hash as usize].map(|index| &TOKENS[index as usize])
}

fn tokens_by_name(name: &str) -> impl Iterator<Item = &'static TokenDef> + '_ {
    TOKENS.iter().filter(move |def| def.name == name)
}

fn encode_line(line: &str, line_no: usize, out: &mut Vec<u8>) -> Result<()> {
    let (name, rest) = split_token(line).ok_or_else(|| Error::Parse {
        line: line_no,
        message: "missing token".into(),
    })?;

    let mut last_err = None;
    let mut found_candidate = false;
    for def in tokens_by_name(name) {
        found_candidate = true;
        let mut lexer = Lexer::new(rest);
        let before = out.len();
        match encode_record(def, &mut lexer, out) {
            Ok(()) if lexer.is_finished() => return Ok(()),
            Ok(()) => {
                out.truncate(before);
                last_err = Some(format!("unexpected trailing input {:?}", lexer.remaining()));
            }
            Err(message) => {
                out.truncate(before);
                last_err = Some(message);
            }
        }
    }

    Err(Error::Parse {
        line: line_no,
        message: if found_candidate {
            last_err.unwrap_or_else(|| "token shape did not match input".into())
        } else {
            format!("unrecognized token {name:?}")
        },
    })
}

fn split_token(line: &str) -> Option<(&str, &str)> {
    let token_end = line
        .char_indices()
        .find_map(|(idx, ch)| ch.is_ascii_whitespace().then_some(idx))
        .unwrap_or(line.len());
    let token = &line[..token_end];
    if token.is_empty() {
        None
    } else {
        Some((token, &line[token_end..]))
    }
}

#[allow(clippy::too_many_lines)] // one arm per token type, as the format lists them
fn encode_record(
    def: &TokenDef,
    lexer: &mut Lexer<'_>,
    out: &mut Vec<u8>,
) -> std::result::Result<(), String> {
    push_u16(out, def.hash);
    match def.kind {
        TokenType::Comment => {
            push_zeroes(out, 2);
            let comment = lexer.remaining_trimmed_start();
            push_padded_string(out, comment.as_bytes());
            lexer.finish();
        }
        TokenType::Marker => push_zeroes(out, 2),
        TokenType::I16 => push_i16(
            out,
            lexer.i32_range(i16::MIN as i32, i16::MAX as i32)? as i16,
        ),
        TokenType::U16 => push_u16(out, lexer.u32_range(u16::MAX as u32)? as u16),
        TokenType::I32 => {
            push_zeroes(out, 2);
            push_i32(out, lexer.i32()?);
        }
        TokenType::U32 => {
            push_zeroes(out, 2);
            push_u32(out, lexer.u32()?);
        }
        TokenType::U8Norm4 => {
            push_zeroes(out, 2);
            for _ in 0..4 {
                let mut value = lexer.f32()?;
                if def.name == "COLOR" {
                    value = value.clamp(0.0, 1.0);
                }
                if !(0.0..=1.0).contains(&value) {
                    return Err("normalized u8 value out of range".into());
                }
                out.push(((value * 255.0) + 0.5).trunc() as u8);
            }
        }
        TokenType::I16Norm3 => {
            for _ in 0..3 {
                let value = lexer.f32()?;
                if !(-1.0..=1.0).contains(&value) {
                    return Err("normalized i16 value out of range".into());
                }
                push_i16(out, f32_to_i16_norm(value));
            }
        }
        TokenType::F32 => {
            push_zeroes(out, 2);
            push_f32(out, lexer.f32()?);
        }
        TokenType::F32x2 => {
            push_zeroes(out, 2);
            for _ in 0..2 {
                push_f32(out, lexer.f32()?);
            }
        }
        TokenType::F32x3 => {
            push_zeroes(out, 2);
            for _ in 0..3 {
                push_f32(out, lexer.f32()?);
            }
        }
        TokenType::F32x4 => {
            push_zeroes(out, 2);
            for _ in 0..4 {
                push_f32(out, lexer.f32()?);
            }
        }
        TokenType::U16F32 => {
            let index = lexer.u32_range(u16::MAX as u32)? as u16;
            let mut value = lexer.f32()?;
            if def.name == "BONE" && value > 1.0 {
                value = 1.0;
            }
            if !(0.0..=1.0).contains(&value) {
                return Err("u16/float value out of range".into());
            }
            push_u16(out, index);
            push_f32(out, value);
        }
        TokenType::U16F32x2Array => {
            let first = lexer.u32_range(u16::MAX as u32)? as u16;
            let mut floats = [0.0_f32; 32];
            let mut len = 0;
            while !lexer.is_finished() {
                if len == floats.len() {
                    return Err("too many UV float values".into());
                }
                floats[len] = lexer.f32()?;
                len += 1;
            }
            let count = if len == usize::from(first) * 2 {
                first
            } else if def.name == "UV" && first == 0 && len == 2 {
                // Some exporters write UV set 0 as "UV 0 u v"; the binary format stores
                // one pair as count 1.
                1
            } else {
                return Err(format!(
                    "expected {} float values after count {first}",
                    usize::from(first) * 2
                ));
            };
            if count > 16 {
                return Err("too many UV sets".into());
            }
            push_u16(out, count);
            for value in &floats[..len] {
                push_f32(out, *value);
            }
        }
        TokenType::U16String => {
            push_u16(out, lexer.u32_range(u16::MAX as u32)? as u16);
            push_padded_string(out, lexer.string()?.as_bytes());
        }
        TokenType::U16String3 => {
            push_u16(out, lexer.u32_range(u16::MAX as u32)? as u16);
            for _ in 0..3 {
                push_padded_string(out, lexer.string()?.as_bytes());
            }
        }
        TokenType::I32String => {
            push_zeroes(out, 2);
            push_i32(out, lexer.i32()?);
            push_padded_string(out, lexer.string()?.as_bytes());
        }
        TokenType::I32I32String => {
            push_zeroes(out, 2);
            push_i32(out, lexer.i32()?);
            push_i32(out, lexer.i32()?);
            push_padded_string(out, lexer.string()?.as_bytes());
        }
        TokenType::U8x2ZeroX2 => {
            out.push(lexer.u32_range(u8::MAX as u32)? as u8);
            out.push(lexer.u32_range(u8::MAX as u32)? as u8);
            expect_zero_pair(lexer)?;
        }
        TokenType::U16x2ZeroX2 => {
            push_zeroes(out, 2);
            push_u16(out, lexer.u32_range(u16::MAX as u32)? as u16);
            push_u16(out, lexer.u32_range(u16::MAX as u32)? as u16);
            expect_zero_pair(lexer)?;
        }
    }
    Ok(())
}

fn expect_zero_pair(lexer: &mut Lexer<'_>) -> std::result::Result<(), String> {
    let z0 = lexer.i32()?;
    let z1 = lexer.i32()?;
    if z0 == 0 && z1 == 0 {
        Ok(())
    } else {
        Err("expected trailing zero zero".into())
    }
}

#[allow(clippy::too_many_lines)] // one arm per token type, as the format lists them
fn decode_record(def: &TokenDef, reader: &mut PayloadReader<'_>, out: &mut String) -> Result<()> {
    out.push_str(def.name);
    match def.kind {
        TokenType::Comment => {
            reader.skip(2)?;
            let text = reader.padded_string()?;
            if !text.is_empty() {
                out.push(' ');
                out.push_str(text);
            }
        }
        TokenType::Marker => reader.skip(2)?,
        TokenType::I16 => write_i16(out, reader.i16()?),
        TokenType::U16 => write_u16(out, reader.u16()?),
        TokenType::I32 => {
            reader.skip(2)?;
            write_i32(out, reader.i32()?);
        }
        TokenType::U32 => {
            reader.skip(2)?;
            write_u32(out, reader.u32()?);
        }
        TokenType::U8Norm4 => {
            reader.skip(2)?;
            for _ in 0..4 {
                write_float(out, reader.u8()? as f32 / 255.0);
            }
        }
        TokenType::I16Norm3 => {
            for _ in 0..3 {
                write_float(out, reader.i16()? as f32 / 32767.0);
            }
        }
        TokenType::F32 => {
            reader.skip(2)?;
            write_float(out, reader.f32()?);
        }
        TokenType::F32x2 => {
            reader.skip(2)?;
            for _ in 0..2 {
                write_float(out, reader.f32()?);
            }
        }
        TokenType::F32x3 => {
            reader.skip(2)?;
            for _ in 0..3 {
                write_float(out, reader.f32()?);
            }
        }
        TokenType::F32x4 => {
            reader.skip(2)?;
            for _ in 0..4 {
                write_float(out, reader.f32()?);
            }
        }
        TokenType::U16F32 => {
            write_u16(out, reader.u16()?);
            write_float(out, reader.f32()?);
        }
        TokenType::U16F32x2Array => {
            let count = reader.u16()?;
            write_u16(out, count);
            for _ in 0..count {
                write_float(out, reader.f32()?);
                write_float(out, reader.f32()?);
            }
        }
        TokenType::U16String => {
            write_u16(out, reader.u16()?);
            write_quoted_string(out, reader.padded_string()?);
        }
        TokenType::U16String3 => {
            write_u16(out, reader.u16()?);
            for _ in 0..3 {
                write_quoted_string(out, reader.padded_string()?);
            }
        }
        TokenType::I32String => {
            reader.skip(2)?;
            write_i32(out, reader.i32()?);
            write_quoted_string(out, reader.padded_string()?);
        }
        TokenType::I32I32String => {
            reader.skip(2)?;
            write_i32(out, reader.i32()?);
            write_i32(out, reader.i32()?);
            write_quoted_string(out, reader.padded_string()?);
        }
        TokenType::U8x2ZeroX2 => {
            write_u8(out, reader.u8()?);
            write_u8(out, reader.u8()?);
            out.push_str(" 0 0");
        }
        TokenType::U16x2ZeroX2 => {
            reader.skip(2)?;
            write_u16(out, reader.u16()?);
            write_u16(out, reader.u16()?);
            out.push_str(" 0 0");
        }
    }
    Ok(())
}

fn write_float(out: &mut String, value: f32) {
    out.push(' ');
    if value.is_finite() {
        let mut buffer = ryu::Buffer::new();
        out.push_str(buffer.format_finite(value));
    } else {
        // Writing to a String can't fail.
        write!(out, "{value}").ok();
    }
}

fn write_u8(out: &mut String, value: u8) {
    write_unsigned(out, value);
}

fn write_u16(out: &mut String, value: u16) {
    write_unsigned(out, value);
}

fn write_u32(out: &mut String, value: u32) {
    write_unsigned(out, value);
}

fn write_i16(out: &mut String, value: i16) {
    write_signed(out, value);
}

fn write_i32(out: &mut String, value: i32) {
    write_signed(out, value);
}

fn write_unsigned<T: itoa::Integer>(out: &mut String, value: T) {
    out.push(' ');
    let mut buffer = itoa::Buffer::new();
    out.push_str(buffer.format(value));
}

fn write_signed<T: itoa::Integer>(out: &mut String, value: T) {
    out.push(' ');
    let mut buffer = itoa::Buffer::new();
    out.push_str(buffer.format(value));
}

fn write_quoted_string(out: &mut String, value: &str) {
    out.push_str(" \"");
    out.push_str(value);
    out.push('"');
}

fn push_zeroes(out: &mut Vec<u8>, count: usize) {
    out.resize(out.len() + count, 0);
}

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_i16(out: &mut Vec<u8>, value: i16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_i32(out: &mut Vec<u8>, value: i32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_padded_string(out: &mut Vec<u8>, value: &[u8]) {
    out.extend_from_slice(value);
    let padding = 4 - (value.len() & 3);
    push_zeroes(out, padding);
}

fn f32_to_i16_norm(value: f32) -> i16 {
    let scaled = value * 32767.0;
    if value < 0.0 {
        (scaled - 0.5).trunc() as i16
    } else {
        (scaled + 0.5).trunc() as i16
    }
}

struct Lexer<'a> {
    input: &'a str,
    pos: usize,
}

impl<'a> Lexer<'a> {
    fn new(input: &'a str) -> Self {
        Self { input, pos: 0 }
    }

    fn finish(&mut self) {
        self.pos = self.input.len();
    }

    fn remaining(&self) -> &'a str {
        &self.input[self.pos..]
    }

    fn remaining_trimmed_start(&self) -> &'a str {
        self.remaining().trim_start_matches(is_space)
    }

    fn is_finished(&self) -> bool {
        self.remaining_trimmed_start().is_empty()
    }

    fn token(&mut self) -> std::result::Result<&'a str, String> {
        self.skip_spaces();
        if self.pos >= self.input.len() {
            return Err("expected value".into());
        }
        let start = self.pos;
        while let Some(ch) = self.current_char() {
            if is_space(ch) {
                break;
            }
            self.pos += ch.len_utf8();
        }
        Ok(self.input[start..self.pos].trim_end_matches(','))
    }

    fn string(&mut self) -> std::result::Result<String, String> {
        self.skip_spaces();
        if self.current_char() != Some('"') {
            return Err("expected string".into());
        }
        self.pos += 1;
        let mut out = String::new();
        while let Some(ch) = self.current_char() {
            if ch == '"' {
                self.pos += 1;
                return Ok(out);
            }
            if ch == '\\' {
                out.push(ch);
                self.pos += 1;
                if let Some(next) = self.current_char() {
                    out.push(next);
                    self.pos += next.len_utf8();
                }
                continue;
            }
            out.push(ch);
            self.pos += ch.len_utf8();
        }
        Err("unterminated string".into())
    }

    fn i32(&mut self) -> std::result::Result<i32, String> {
        let token = self.token()?;
        token
            .parse::<i32>()
            .map_err(|_| format!("invalid integer {token:?}"))
    }

    fn u32(&mut self) -> std::result::Result<u32, String> {
        let token = self.token()?;
        token
            .parse::<u32>()
            .map_err(|_| format!("invalid unsigned integer {token:?}"))
    }

    fn u32_range(&mut self, max: u32) -> std::result::Result<u32, String> {
        let value = self.u32()?;
        if value <= max {
            Ok(value)
        } else {
            Err(format!("value {value} is out of range"))
        }
    }

    fn i32_range(&mut self, min: i32, max: i32) -> std::result::Result<i32, String> {
        let value = self.i32()?;
        if (min..=max).contains(&value) {
            Ok(value)
        } else {
            Err(format!("value {value} is out of range"))
        }
    }

    fn f32(&mut self) -> std::result::Result<f32, String> {
        let token = self.token()?;
        token
            .parse::<f32>()
            .map_err(|_| format!("invalid float {token:?}"))
    }

    fn skip_spaces(&mut self) {
        while let Some(ch) = self.current_char() {
            if !is_space(ch) {
                break;
            }
            self.pos += ch.len_utf8();
        }
    }

    fn current_char(&self) -> Option<char> {
        self.input[self.pos..].chars().next()
    }
}

fn is_space(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\r' | '\n')
}

struct PayloadReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> PayloadReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn is_empty(&self) -> bool {
        self.pos >= self.data.len()
    }

    fn err_at(&self, offset: usize, message: String) -> Error {
        Error::Binary { offset, message }
    }

    fn read<const N: usize>(&mut self) -> Result<[u8; N]> {
        if self.pos + N > self.data.len() {
            return Err(self.err_at(self.pos, format!("expected {N} bytes")));
        }
        let mut value = [0; N];
        value.copy_from_slice(&self.data[self.pos..self.pos + N]);
        self.pos += N;
        Ok(value)
    }

    fn skip(&mut self, count: usize) -> Result<()> {
        if self.pos + count > self.data.len() {
            return Err(self.err_at(self.pos, format!("expected {count} padding bytes")));
        }
        self.pos += count;
        Ok(())
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.read::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.read()?))
    }

    fn i16(&mut self) -> Result<i16> {
        Ok(i16::from_le_bytes(self.read()?))
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.read()?))
    }

    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.read()?))
    }

    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.read()?))
    }

    fn padded_string(&mut self) -> Result<&'a str> {
        let start = self.pos;
        loop {
            if self.pos + 4 > self.data.len() {
                return Err(self.err_at(self.pos, "expected padded string chunk".into()));
            }
            let chunk = &self.data[self.pos..self.pos + 4];
            if let Some(zero) = chunk.iter().position(|value| *value == 0) {
                let end = self.pos + zero;
                self.pos += 4;
                return std::str::from_utf8(&self.data[start..end]).map_err(|err| {
                    self.err_at(start, format!("string is not valid UTF-8: {err}"))
                });
            }
            self.pos += 4;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn bb_ops_08_token_hashes_are_unique() {
        let mut seen = HashSet::new();
        for token in TOKENS {
            assert!(seen.insert(token.hash), "duplicate hash for {token:?}");
        }
    }
}
