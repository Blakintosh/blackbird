//! A small, tolerant reader for Valve KeyValues text (`libraryfolders.vdf`, `appmanifest_*.acf`).
//!
//! It never fails. A truncated file, a missing or extra brace, a key without a value or an
//! unterminated string all still yield every pair that can be recognised. Strings keep their
//! backslashes except that `\\` becomes `\`, which is how Steam escapes paths. A quote always ends
//! a string, so a hand-written `"D:\Games\"` reads as `D:\Games\`. `//` starts a comment outside
//! quotes. Keys compare case-insensitively, as Valve's own reader does.

/// One lexical token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    /// A quoted or bare string.
    Str(String),
    /// `{`
    Open,
    /// `}`
    Close,
}

/// Splits KeyValues text into tokens.
#[must_use]
pub fn tokenize(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(&c) = chars.peek() {
        match c {
            '{' => {
                chars.next();
                tokens.push(Token::Open);
            }
            '}' => {
                chars.next();
                tokens.push(Token::Close);
            }
            '"' => {
                chars.next();
                tokens.push(Token::Str(read_quoted(&mut chars)));
            }
            '/' if chars.clone().nth(1) == Some('/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            c if c.is_whitespace() => {
                chars.next();
            }
            _ => {
                let mut bare = String::new();
                while let Some(&c) = chars.peek() {
                    if c.is_whitespace() || matches!(c, '"' | '{' | '}') {
                        break;
                    }
                    bare.push(c);
                    chars.next();
                }
                tokens.push(Token::Str(bare));
            }
        }
    }
    tokens
}

fn read_quoted(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut s = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' if chars.peek() == Some(&'\\') => {
                chars.next();
                s.push('\\');
            }
            _ => s.push(c),
        }
    }
    s
}

/// A value: a string or a nested block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// A string value.
    Str(String),
    /// A nested block of pairs.
    Block(KeyValues),
}

/// An ordered list of key/value pairs. Duplicate keys are kept, in file order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyValues {
    /// The pairs in file order.
    pub entries: Vec<(String, Value)>,
}

impl KeyValues {
    /// Parses KeyValues text tolerantly (see the module docs).
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let tokens = tokenize(text);
        let mut pos = 0;
        let mut root = Self::default();
        while pos < tokens.len() {
            root.entries.extend(parse_block(&tokens, &mut pos).entries);
            // A stray `}` at the top level ends nothing: skip it and keep reading.
            pos += 1;
        }
        root
    }

    /// The first string value under `key` (case-insensitive) directly in this block.
    #[must_use]
    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.entries.iter().find_map(|(k, v)| match v {
            Value::Str(s) if k.eq_ignore_ascii_case(key) => Some(s.as_str()),
            _ => None,
        })
    }

    /// Every block named `key` (case-insensitive) at any depth, in file order.
    #[must_use]
    pub fn blocks_named<'a>(&'a self, key: &str) -> Vec<&'a KeyValues> {
        let mut found = Vec::new();
        self.collect_blocks(key, &mut found);
        found
    }

    fn collect_blocks<'a>(&'a self, key: &str, found: &mut Vec<&'a KeyValues>) {
        for (k, v) in &self.entries {
            if let Value::Block(block) = v {
                if k.eq_ignore_ascii_case(key) {
                    found.push(block);
                }
                block.collect_blocks(key, found);
            }
        }
    }

    /// Every string value under `key` (case-insensitive) at any depth, in file order.
    #[must_use]
    pub fn strings_named(&self, key: &str) -> Vec<&str> {
        let mut found = Vec::new();
        self.collect_strings(key, &mut found);
        found
    }

    fn collect_strings<'a>(&'a self, key: &str, found: &mut Vec<&'a str>) {
        for (k, v) in &self.entries {
            match v {
                Value::Str(s) if k.eq_ignore_ascii_case(key) => found.push(s),
                Value::Str(_) => {}
                Value::Block(block) => block.collect_strings(key, found),
            }
        }
    }
}

/// Reads pairs until a `}` (left at `pos`) or the end of the tokens.
fn parse_block(tokens: &[Token], pos: &mut usize) -> KeyValues {
    let mut block = KeyValues::default();
    while let Some(token) = tokens.get(*pos) {
        let key = match token {
            Token::Close => return block,
            Token::Open => String::new(),
            Token::Str(key) => {
                *pos += 1;
                key.clone()
            }
        };
        match tokens.get(*pos) {
            Some(Token::Str(value)) => {
                *pos += 1;
                block.entries.push((key, Value::Str(value.clone())));
                skip_conditional(tokens, pos);
            }
            Some(Token::Open) => {
                *pos += 1;
                let inner = parse_block(tokens, pos);
                // Step over the matching `}`; a truncated file just ends here.
                *pos += 1;
                block.entries.push((key, Value::Block(inner)));
            }
            // A key with no value: dropped.
            Some(Token::Close) | None => {}
        }
    }
    block
}

/// Skips a platform conditional such as `[$WIN32]` after a value.
fn skip_conditional(tokens: &[Token], pos: &mut usize) {
    if let Some(Token::Str(s)) = tokens.get(*pos)
        && s.starts_with("[$")
        && s.ends_with(']')
    {
        *pos += 1;
    }
}

/// Pairs of adjacent string tokens whose first matches `key_matches` and whose second matches
/// `value_matches`, scanned left to right without overlap, regardless of nesting. This is the
/// structure-blind reading Steam's broken or hand-edited files sometimes need.
pub(crate) fn adjacent_pairs(
    tokens: &[Token],
    key_matches: impl Fn(&str) -> bool,
    value_matches: impl Fn(&str) -> bool,
) -> Vec<&str> {
    let mut found = Vec::new();
    let mut i = 0;
    while i + 1 < tokens.len() {
        if let (Token::Str(k), Token::Str(v)) = (&tokens[i], &tokens[i + 1])
            && key_matches(k)
            && value_matches(v)
        {
            found.push(v.as_str());
            i += 2;
        } else {
            i += 1;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nested_blocks_and_unescapes_backslashes() {
        let kv = KeyValues::parse(
            "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Program Files (x86)\\\\Steam\"\n\t}\n}\n",
        );
        assert_eq!(kv.strings_named("PATH"), vec!["C:\\Program Files (x86)\\Steam"]);
    }

    #[test]
    fn tolerates_truncation_stray_braces_and_dangling_keys() {
        let kv = KeyValues::parse("} \"a\" { \"b\" \"1\" \"dangling\" } } \"c\" \"2\" \"d\" { \"e\" \"unterminated");
        assert_eq!(kv.strings_named("b"), vec!["1"]);
        assert_eq!(kv.strings_named("c"), vec!["2"]);
        assert_eq!(kv.strings_named("e"), vec!["unterminated"]);
    }

    #[test]
    fn a_quote_always_ends_a_string_and_comments_are_skipped() {
        let tokens = tokenize("// \"x\" \"y\"\n\"k\" \"D:\\Games\\\" bare{}");
        assert_eq!(
            tokens,
            vec![
                Token::Str("k".into()),
                Token::Str("D:\\Games\\".into()),
                Token::Str("bare".into()),
                Token::Open,
                Token::Close,
            ]
        );
    }

    #[test]
    fn skips_platform_conditionals() {
        let kv = KeyValues::parse("\"a\" \"1\" [$WIN32] \"b\" \"2\"");
        assert_eq!(kv.get_str("a"), Some("1"));
        assert_eq!(kv.get_str("b"), Some("2"));
    }
}
