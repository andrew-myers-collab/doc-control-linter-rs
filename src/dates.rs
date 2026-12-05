//! Calendar dates: strict ISO parse, month math, review state.

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

/// A proleptic Gregorian date. Field order gives chronological ordering.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    pub year: i64,
    pub month: i64,
    pub day: i64,
}

pub fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

pub fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

impl Date {
    /// Return a date when the parts are valid (year 1 to 9999), else None.
    pub fn new(year: i64, month: i64, day: i64) -> Option<Date> {
        if !(1..=9999).contains(&year) || !(1..=12).contains(&month) {
            return None;
        }
        if day < 1 || day > days_in_month(year, month) {
            return None;
        }
        Some(Date { year, month, day })
    }

    /// Days since 1970-01-01.
    pub fn to_days(&self) -> i64 {
        let y = if self.month <= 2 { self.year - 1 } else { self.year };
        let era = (if y >= 0 { y } else { y - 399 }) / 400;
        let yoe = y - era * 400;
        let mp = (self.month + 9) % 12;
        let doy = (153 * mp + 2) / 5 + self.day - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146097 + doe - 719468
    }

    /// The date that is `days` days after 1970-01-01.
    pub fn from_days(days: i64) -> Date {
        let z = days + 719468;
        let era = (if z >= 0 { z } else { z - 146096 }) / 146097;
        let doe = z - era * 146097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let mut year = yoe + era * 400;
        if month <= 2 {
            year += 1;
        }
        Date { year, month, day }
    }

    /// Today in UTC. The standard library has no local time zone.
    pub fn today_utc() -> Date {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Date::from_days((secs / 86400) as i64)
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// Parse a strict YYYY-MM-DD string (surrounding white space is allowed).
pub fn parse_date(text: &str) -> Option<Date> {
    let t = text.trim();
    let b = t.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    for (i, c) in b.iter().enumerate() {
        if i != 4 && i != 7 && !c.is_ascii_digit() {
            return None;
        }
    }
    let year: i64 = t[0..4].parse().ok()?;
    let month: i64 = t[5..7].parse().ok()?;
    let day: i64 = t[8..10].parse().ok()?;
    Date::new(year, month, day)
}

/// Move a date by whole months. Clamp the day to the last day of the target month.
pub fn add_months(d: Date, months: i64) -> Date {
    let total = d.year * 12 + (d.month - 1) + months;
    let year = total.div_euclid(12);
    let month = total.rem_euclid(12) + 1;
    let day = d.day.min(days_in_month(year, month));
    Date { year, month, day }
}

/// Calendar days from today to the due date. Negative means overdue.
pub fn days_left(due: Date, today: Date) -> i64 {
    due.to_days() - today.to_days()
}

/// Return "overdue", "soon", or None.
pub fn review_state(left: i64, window: i64) -> Option<&'static str> {
    if left < 0 {
        Some("overdue")
    } else if left <= window {
        Some("soon")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Date {
        parse_date(text).unwrap()
    }

    #[test]
    fn add_months_clamps_to_month_end() {
        assert_eq!(add_months(d("2024-01-31"), 1), d("2024-02-29"));
        assert_eq!(add_months(d("2025-01-31"), 1), d("2025-02-28"));
        assert_eq!(add_months(d("2025-11-15"), 3), d("2026-02-15"));
        assert_eq!(add_months(d("2023-01-15"), 24), d("2025-01-15"));
    }

    #[test]
    fn parse_date_is_strict() {
        assert!(parse_date("2026-02-29").is_none());
        assert!(parse_date("2026-13-01").is_none());
        assert!(parse_date("2026-1-01").is_none());
        assert!(parse_date("0000-01-01").is_none());
        assert_eq!(parse_date(" 2024-02-29 "), Some(Date { year: 2024, month: 2, day: 29 }));
    }

    #[test]
    fn day_numbers_round_trip() {
        assert_eq!(d("1970-01-01").to_days(), 0);
        assert_eq!(days_left(d("2025-01-15"), d("2026-03-01")), -410);
        for n in [-1000, 0, 19000, 20513, 2_900_000] {
            assert_eq!(Date::from_days(n).to_days(), n);
        }
        assert_eq!(d("2026-03-20").to_string(), "2026-03-20");
    }

    #[test]
    fn review_state_window_edges() {
        assert_eq!(review_state(-1, 30), Some("overdue"));
        assert_eq!(review_state(0, 30), Some("soon"));
        assert_eq!(review_state(30, 30), Some("soon"));
        assert_eq!(review_state(31, 30), None);
    }
}
