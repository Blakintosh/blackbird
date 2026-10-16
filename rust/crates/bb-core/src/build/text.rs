//! Small text rules the C# app gets from .NET: `StringComparer.OrdinalIgnoreCase`, `Path.Combine`, `{n:N0}`,
//! `Math.Round` (banker's) and the date formats the build and run-map texts use.

use std::cmp::Ordering;

/// `StringComparer.OrdinalIgnoreCase`: compares the upper-case form of each character. `_` sorts after letters.
pub fn cmp_ignore_case(a: &str, b: &str) -> Ordering {
    let upper = |c: char| c.to_uppercase().next().unwrap_or(c);
    a.chars().map(upper).cmp(b.chars().map(upper))
}

pub fn eq_ignore_case(a: &str, b: &str) -> bool {
    cmp_ignore_case(a, b) == Ordering::Equal
}

/// `a.Contains(b, StringComparison.OrdinalIgnoreCase)`.
pub fn contains_ignore_case(haystack: &str, needle: &str) -> bool {
    haystack.to_uppercase().contains(&needle.to_uppercase())
}

/// `Path.Combine` for the Windows paths Blackbird builds: one `\` between parts, a rooted part restarts the path.
pub fn join(parts: &[&str]) -> String {
    let mut out = String::new();
    for part in parts {
        if part.is_empty() {
            continue;
        }
        let rooted = part.starts_with('\\') || part.starts_with('/') || part.as_bytes().get(1) == Some(&b':');
        if rooted || out.is_empty() {
            out = (*part).to_string();
        } else {
            if !out.ends_with('\\') && !out.ends_with('/') {
                out.push('\\');
            }
            out.push_str(part);
        }
    }
    out
}

/// `Path.GetFileName`: the part after the last `\` or `/`.
pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// `{n:N0}` in en-US: thousands separated by commas.
pub fn group_thousands(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if n < 0 {
        out.push('-');
    }
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `Math.Round(x)`: to the nearest integer, halves to even.
#[allow(clippy::cast_possible_truncation)]
pub fn round_half_even(x: f64) -> i64 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 && (r as i64) % 2 != 0 {
        (r - x.signum()) as i64
    } else {
        r as i64
    }
}

/// `File.ReadAllLines` / `StreamReader.ReadLine`: lines end at `\r\n`, `\n` or `\r`; a final newline doesn't
/// start another line.
pub fn read_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let bytes = text.as_bytes();
    let (mut start, mut i) = (0, 0);
    while i < bytes.len() {
        if bytes[i] == b'\n' || bytes[i] == b'\r' {
            lines.push(&text[start..i]);
            if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
                i += 1;
            }
            start = i + 1;
        }
        i += 1;
    }
    if start < bytes.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// A local date and time, as the caller read it from the clock or a file's write time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Stamp {
    pub year: i32,
    /// 1-12.
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

impl Stamp {
    fn month_name(self) -> &'static str {
        MONTHS.get(usize::from(self.month).saturating_sub(1)).copied().unwrap_or("")
    }

    /// `d MMM`: "3 May".
    pub fn day_month(self) -> String {
        format!("{} {}", self.day, self.month_name())
    }

    /// `d MMM yyyy HH:mm`: "12 Oct 2026 21:04".
    pub fn date_time(self) -> String {
        format!("{} {} {} {:02}:{:02}", self.day, self.month_name(), self.year, self.hour, self.minute)
    }

    /// `d MMM yyyy 'at' HH:mm`: "3 May 2026 at 14:02", the Last build timestamp.
    pub fn date_at_time(self) -> String {
        format!("{} {} {} at {:02}:{:02}", self.day, self.month_name(), self.year, self.hour, self.minute)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinal_ignore_case_puts_underscore_after_letters() {
        assert_eq!(cmp_ignore_case("a_b", "AB"), Ordering::Greater);
        assert_eq!(cmp_ignore_case("zm_Castle", "ZM_castle"), Ordering::Equal);
    }

    #[test]
    fn helpers_match_dotnet() {
        assert_eq!(join(&["C:\\BO3", "usermaps", "zm_x"]), "C:\\BO3\\usermaps\\zm_x");
        assert_eq!(join(&["C:\\BO3\\", "bin"]), "C:\\BO3\\bin");
        assert_eq!(file_name("C:\\t\\bin\\linker_modtools.exe"), "linker_modtools.exe");
        assert_eq!(group_thousands(1900), "1,900");
        assert_eq!(group_thousands(1_234_567), "1,234,567");
        assert_eq!(group_thousands(812), "812");
        assert_eq!(round_half_even(2.5), 2);
        assert_eq!(round_half_even(3.5), 4);
        assert_eq!(round_half_even(0.5), 0);
        assert_eq!(round_half_even(16.6), 17);
        let s = Stamp { year: 2026, month: 10, day: 3, hour: 9, minute: 4 };
        assert_eq!(s.day_month(), "3 Oct");
        assert_eq!(s.date_time(), "3 Oct 2026 09:04");
        assert_eq!(s.date_at_time(), "3 Oct 2026 at 09:04");
    }
}
