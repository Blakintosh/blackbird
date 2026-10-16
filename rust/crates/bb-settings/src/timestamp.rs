//! A C# `DateTime` as System.Text.Json writes it, kept as text so a round trip is exact.

use serde::{Deserialize, Serialize, Serializer};

/// 100 ns ticks per second, as .NET counts them.
const TICKS_PER_SECOND: i64 = 10_000_000;

/// A `DateTime` as C# wrote it: `2026-06-02T22:46:18.9961828+01:00` (local, from `DateTime.Now`) or
/// `2026-10-10T19:15:35.5663906Z` (UTC). The text is kept as written; [`Timestamp::unix_ticks`] reads it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
#[serde(transparent)]
pub struct Timestamp(String);

impl Serialize for Timestamp {
    /// System.Text.Json writes a `DateTime` itself rather than through its string encoder, so the `+` of an offset
    /// isn't escaped as `+` the way it would be in any other string. Writing it raw keeps the text identical.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let plain = self.0.bytes().all(|byte| byte.is_ascii_alphanumeric() || b":.+-".contains(&byte));
        match plain.then(|| serde_json::value::RawValue::from_string(format!("\"{}\"", self.0))) {
            Some(Ok(raw)) => raw.serialize(serializer),
            _ => serializer.serialize_str(&self.0),
        }
    }
}

impl Timestamp {
    /// Wraps text as written. It isn't checked: [`Timestamp::unix_ticks`] says whether it reads.
    #[must_use]
    pub fn from_text(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// Formats an instant the way System.Text.Json writes a `DateTime`: 100 ns ticks since the Unix epoch, shown at
    /// `offset_minutes` from UTC. `None` writes a UTC time with `Z` (a `DateTimeKind.Utc` value); `Some` writes the
    /// offset (`DateTime.Now`, `+01:00`). Trailing zeros in the fraction are dropped, as .NET drops them.
    #[must_use]
    pub fn from_unix_ticks(ticks: i64, offset_minutes: Option<i32>) -> Self {
        let shifted = ticks + i64::from(offset_minutes.unwrap_or(0)) * 60 * TICKS_PER_SECOND;
        let seconds = shifted.div_euclid(TICKS_PER_SECOND);
        let fraction = shifted.rem_euclid(TICKS_PER_SECOND);
        let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
        let second_of_day = seconds.rem_euclid(86_400);
        let mut text = format!(
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
            second_of_day / 3600,
            second_of_day / 60 % 60,
            second_of_day % 60
        );
        if fraction != 0 {
            let digits = format!("{fraction:07}");
            text.push('.');
            text.push_str(digits.trim_end_matches('0'));
        }
        match offset_minutes {
            None => text.push('Z'),
            Some(offset) => {
                let sign = if offset < 0 { '-' } else { '+' };
                let offset = offset.unsigned_abs();
                text.push_str(&format!("{sign}{:02}:{:02}", offset / 60, offset % 60));
            }
        }
        Self(text)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The instant, in 100 ns ticks since the Unix epoch, or `None` when the text doesn't read as a timestamp. A time
    /// with no offset (`DateTimeKind.Unspecified`) reads as UTC.
    #[must_use]
    pub fn unix_ticks(&self) -> Option<i64> {
        let text = self.0.as_bytes();
        let number = |range: std::ops::Range<usize>| -> Option<i64> {
            let digits = text.get(range)?;
            if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
                return None;
            }
            digits.iter().try_fold(0_i64, |acc, digit| acc.checked_mul(10)?.checked_add(i64::from(digit - b'0')))
        };
        let separators = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')];
        if separators.iter().any(|&(at, byte)| text.get(at) != Some(&byte)) {
            return None;
        }
        let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
        let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 59 {
            return None;
        }

        let mut at = 19;
        let mut fraction = 0;
        if text.get(at) == Some(&b'.') {
            let start = at + 1;
            let end = start + text[start..].iter().take_while(|byte| byte.is_ascii_digit()).count();
            if end == start || end - start > 7 {
                return None;
            }
            fraction = number(start..end)? * 10_i64.pow(u32::try_from(7 - (end - start)).ok()?);
            at = end;
        }

        let offset_seconds = match text.get(at) {
            None => 0,
            Some(b'Z') if at + 1 == text.len() => 0,
            Some(&sign @ (b'+' | b'-')) if at + 6 == text.len() && text[at + 3] == b':' => {
                let minutes = number(at + 1..at + 3)? * 60 + number(at + 4..at + 6)?;
                if sign == b'-' { -minutes * 60 } else { minutes * 60 }
            }
            Some(_) => return None,
        };

        let days = days_from_civil(year, month, day);
        let seconds = days * 86_400 + hour * 3600 + minute * 60 + second - offset_seconds;
        Some(seconds * TICKS_PER_SECOND + fraction)
    }
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's `days_from_civil`).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The inverse of [`days_from_civil`].
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_set_02_timestamp_reads_offset_and_utc_forms() {
        let local = Timestamp::from_text("2026-06-02T22:46:18.9961828+01:00");
        let utc = Timestamp::from_text("2026-06-02T21:46:18.9961828Z");
        assert_eq!(local.unix_ticks(), utc.unix_ticks());
        assert_eq!(Timestamp::from_text("1970-01-01T00:00:00Z").unix_ticks(), Some(0));
        assert_eq!(Timestamp::from_text("1970-01-01T00:00:01.5").unix_ticks(), Some(15_000_000));
        assert_eq!(Timestamp::from_text("not a date").unix_ticks(), None);
        assert_eq!(Timestamp::from_text("2026-13-01T00:00:00Z").unix_ticks(), None);
    }

    #[test]
    fn bb_set_02_timestamp_writes_like_system_text_json() {
        let ticks = Timestamp::from_text("2026-06-02T22:46:18.9961828+01:00").unix_ticks().unwrap();
        assert_eq!(Timestamp::from_unix_ticks(ticks, Some(60)).as_str(), "2026-06-02T22:46:18.9961828+01:00");
        assert_eq!(Timestamp::from_unix_ticks(ticks, None).as_str(), "2026-06-02T21:46:18.9961828Z");
        assert_eq!(Timestamp::from_unix_ticks(15_000_000, Some(-330)).as_str(), "1969-12-31T18:30:01.5-05:30");
        assert_eq!(Timestamp::from_unix_ticks(0, None).as_str(), "1970-01-01T00:00:00Z");
    }
}
