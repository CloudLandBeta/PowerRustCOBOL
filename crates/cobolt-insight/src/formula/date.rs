// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Dates as days since 1970-01-01 in the proleptic Gregorian calendar (the civil-date algorithms of Howard Hinnant's
//! *chrono-Compatible Low-Level Date Algorithms*), for the formulas' date functions.

/// The day number of `y-m-d`, when it is a real date.
pub fn from_ymd(y: i64, m: i64, d: i64) -> Option<i64> {
    if !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) || !(1..=9999).contains(&y) {
        return None;
    }
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// The year, month and day of a day number.
pub fn to_ymd(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

pub fn is_leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}

pub fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(y) => 29,
        2 => 28,
        _ => 0,
    }
}

/// `YYYY-MM-DD` (a time after it is ignored) or `YYYYMMDD`, as databases and COBOL records write dates.
pub fn parse(text: &str) -> Option<i64> {
    let t = text.trim();
    let t = t.split(['T', ' ']).next().unwrap_or(t);
    let num = |s: &str| if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) { s.parse::<i64>().ok() } else { None };
    if let [y, m, d] = t.split('-').collect::<Vec<_>>()[..] {
        if y.len() == 4 {
            return from_ymd(num(y)?, num(m)?, num(d)?);
        }
        return None;
    }
    if t.len() == 8 {
        return from_ymd(num(&t[0..4])?, num(&t[4..6])?, num(&t[6..8])?);
    }
    None
}

/// `YYYY-MM-DD`.
pub fn format(days: i64) -> String {
    let (y, m, d) = to_ymd(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Monday 1 … Sunday 7 (ISO 8601).
pub fn weekday(days: i64) -> i64 {
    // 1970-01-01 was a Thursday (4).
    (days + 3).rem_euclid(7) + 1
}

/// The date `months` months later, its day kept or, past the month's end, the month's last day.
pub fn add_months(days: i64, months: i64) -> Option<i64> {
    let (y, m, d) = to_ymd(days);
    let total = y * 12 + (m - 1) + months;
    let (ny, nm) = (total.div_euclid(12), total.rem_euclid(12) + 1);
    from_ymd(ny, nm, d.min(days_in_month(ny, nm)))
}

/// Whole months from `a` to `b`: positive when `b` is later, a month counted only when its day is reached.
pub fn months_between(a: i64, b: i64) -> i64 {
    let ((ya, ma, da), (yb, mb, db)) = (to_ymd(a), to_ymd(b));
    let mut n = (yb - ya) * 12 + (mb - ma);
    if n > 0 && db < da {
        n -= 1;
    } else if n < 0 && db > da {
        n += 1;
    }
    n
}

/// The English name of a month, 1 to 12.
pub fn month_name(m: i64) -> &'static str {
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"][(m - 1).clamp(0, 11) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_numbers_round_trip_through_the_calendar() {
        assert_eq!(from_ymd(1970, 1, 1), Some(0));
        assert_eq!(from_ymd(2000, 3, 1), Some(11_017));
        for days in [-1000, 0, 59, 60, 11_016, 20_000, 2_932_896] {
            let (y, m, d) = to_ymd(days);
            assert_eq!(from_ymd(y, m, d), Some(days), "{days}");
        }
        assert_eq!(from_ymd(2026, 2, 29), None, "2026 is not a leap year");
        assert!(from_ymd(2024, 2, 29).is_some());
        assert_eq!(parse("2026-12-19").map(format).as_deref(), Some("2026-12-19"));
        assert_eq!(parse("20261219"), parse("2026-12-19"));
        assert_eq!(parse("2026-12-19T10:00:00Z"), parse("2026-12-19"));
        assert_eq!(parse("19/12/2026"), None);
        assert_eq!(weekday(parse("2026-12-19").unwrap()), 6, "a Saturday");
        assert_eq!(format(add_months(parse("2026-01-31").unwrap(), 1).unwrap()), "2026-02-28");
        assert_eq!(months_between(parse("2026-01-31").unwrap(), parse("2026-02-28").unwrap()), 0);
        assert_eq!(months_between(parse("2026-01-15").unwrap(), parse("2026-03-15").unwrap()), 2);
        assert_eq!(months_between(parse("2026-03-15").unwrap(), parse("2026-01-16").unwrap()), -1);
    }
}
