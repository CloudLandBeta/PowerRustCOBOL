// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Exact decimals** for the engine's aggregation (spec 117 T16a) and the flows' formulas (spec 118 T1, plan P2).
//!
//! A [`Dec`] is `m × 10^-s`, an `i128` mantissa and a scale of at most [`MAX_SCALE`] places, always kept in its
//! shortest form (no trailing zero in the fraction), so that two equal values are equal as Rust values. Sums are exact;
//! a product keeps every place up to the scale limit, then rounds; a quotient keeps [`DIV_SCALE`] places; every
//! rounding is half away from zero, as COBOL's `ROUNDED` and a spreadsheet's `ROUND` do. An operation that would leave
//! `i128` answers `None`, never a wrong value.

use std::cmp::Ordering;

/// The most places a value keeps.
pub const MAX_SCALE: u32 = 18;

/// The places a quotient keeps before its trailing zeros are dropped.
pub const DIV_SCALE: u32 = 12;

/// An exact decimal: `m × 10^-s`. Money is summed without rounding; an average keeps six more
/// places than its sum and rounds half away from zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Dec {
    m: i128,
    s: u32,
}

/// `n / d` rounded half away from zero.
fn div_round(n: i128, d: i128) -> Option<i128> {
    if d == 0 {
        return None;
    }
    let q = n / d;
    let r = n % d;
    // |2r| >= |d| rounds away from zero.
    let twice = r.checked_mul(2)?.checked_abs()?;
    if twice >= d.checked_abs()? {
        if (n < 0) != (d < 0) {
            q.checked_sub(1)
        } else {
            q.checked_add(1)
        }
    } else {
        Some(q)
    }
}

impl Dec {
    pub const ZERO: Dec = Dec { m: 0, s: 0 };
    pub const ONE: Dec = Dec { m: 1, s: 0 };

    /// `12`, `-12.50`, `+0.5`, `0007`, and COBOL's trailing sign `12.50-`; spaces around it.
    pub fn parse(text: &str) -> Option<Dec> {
        let t = text.trim();
        let (neg, body) = if let Some(r) = t.strip_prefix('-') {
            (true, r)
        } else if let Some(r) = t.strip_prefix('+') {
            (false, r)
        } else if let Some(r) = t.strip_suffix('-') {
            (true, r)
        } else {
            (false, t.strip_suffix('+').unwrap_or(t))
        };
        let (int, frac) = body.split_once('.').unwrap_or((body, ""));
        if int.is_empty() && frac.is_empty() || !int.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit()) || frac.len() as u32 > MAX_SCALE {
            return None;
        }
        let mut m: i128 = 0;
        for b in int.bytes().chain(frac.bytes()) {
            m = m.checked_mul(10)?.checked_add(i128::from(b - b'0'))?;
        }
        Some(Dec { m: if neg { -m } else { m }, s: frac.len() as u32 }.trimmed())
    }

    /// A whole number.
    pub fn from_i64(n: i64) -> Dec {
        Dec { m: i128::from(n), s: 0 }
    }

    fn trimmed(mut self) -> Dec {
        while self.s > 0 && self.m % 10 == 0 {
            self.m /= 10;
            self.s -= 1;
        }
        self
    }

    fn scaled(self, s: u32) -> Option<i128> {
        self.m.checked_mul(10i128.checked_pow(s - self.s)?)
    }

    pub fn is_zero(self) -> bool {
        self.m == 0
    }

    pub fn is_negative(self) -> bool {
        self.m < 0
    }

    /// The places after the point, in the shortest form.
    pub fn scale(self) -> u32 {
        self.s
    }

    pub fn checked_add(self, o: Dec) -> Option<Dec> {
        let s = self.s.max(o.s);
        Some(Dec { m: self.scaled(s)?.checked_add(o.scaled(s)?)?, s }.trimmed())
    }

    pub fn checked_sub(self, o: Dec) -> Option<Dec> {
        self.checked_add(o.checked_neg()?)
    }

    pub fn checked_neg(self) -> Option<Dec> {
        Some(Dec { m: self.m.checked_neg()?, s: self.s })
    }

    pub fn abs(self) -> Option<Dec> {
        Some(Dec { m: self.m.checked_abs()?, s: self.s })
    }

    /// The product, every place kept up to [`MAX_SCALE`], then rounded.
    pub fn checked_mul(self, o: Dec) -> Option<Dec> {
        let m = self.m.checked_mul(o.m)?;
        let s = self.s + o.s;
        if s <= MAX_SCALE {
            return Some(Dec { m, s }.trimmed());
        }
        let cut = 10i128.checked_pow(s - MAX_SCALE)?;
        Some(Dec { m: div_round(m, cut)?, s: MAX_SCALE }.trimmed())
    }

    /// The quotient with [`DIV_SCALE`] places (fewer when the dividend's size leaves no room), rounded; `None` for a
    /// zero divisor.
    pub fn checked_div(self, o: Dec) -> Option<Dec> {
        if o.m == 0 {
            return None;
        }
        // self / o = (m1 / m2) × 10^(s2 - s1); wanted with `target` places: m1 × 10^(target + s2 - s1) / m2.
        let mut target = DIV_SCALE.max(self.s).min(MAX_SCALE);
        loop {
            let up = i64::from(target) + i64::from(o.s) - i64::from(self.s);
            let attempt = if up >= 0 {
                10i128.checked_pow(up as u32).and_then(|p| self.m.checked_mul(p)).and_then(|n| div_round(n, o.m))
            } else {
                10i128.checked_pow((-up) as u32).and_then(|p| o.m.checked_mul(p)).and_then(|d| div_round(self.m, d))
            };
            match attempt {
                Some(m) => return Some(Dec { m, s: target }.trimmed()),
                None if target > 0 => target -= 1,
                None => return None,
            }
        }
    }

    /// Divided by a whole number, with six more places than the value has (the engine's average).
    pub fn div_count(self, n: i128) -> Option<Dec> {
        let s = (self.s + 6).min(MAX_SCALE);
        let num = self.scaled(s)?;
        Some(Dec { m: div_round(num, n)?, s }.trimmed())
    }

    /// Rounded to `places` after the point, half away from zero; a negative `places` rounds to tens, hundreds…
    pub fn round(self, places: i32) -> Option<Dec> {
        let places = places.min(MAX_SCALE as i32);
        if places >= 0 && self.s <= places as u32 {
            return Some(self);
        }
        // Keep `places` places: divide the mantissa by 10^(s - places).
        let cut = i64::from(self.s) - i64::from(places);
        let unit = 10i128.checked_pow(u32::try_from(cut).ok()?)?;
        let q = div_round(self.m, unit)?;
        if places >= 0 {
            Some(Dec { m: q, s: places as u32 }.trimmed())
        } else {
            Some(Dec { m: q.checked_mul(10i128.checked_pow(places.unsigned_abs())?)?, s: 0 })
        }
    }

    /// The largest whole number not above it.
    pub fn floor(self) -> Option<Dec> {
        let unit = 10i128.checked_pow(self.s)?;
        let q = self.m.div_euclid(unit);
        Some(Dec { m: q, s: 0 })
    }

    /// The smallest whole number not below it.
    pub fn ceiling(self) -> Option<Dec> {
        let unit = 10i128.checked_pow(self.s)?;
        let q = self.m.div_euclid(unit);
        let exact = self.m.rem_euclid(unit) == 0;
        Some(Dec { m: if exact { q } else { q.checked_add(1)? }, s: 0 })
    }

    /// The whole part, toward zero.
    pub fn trunc(self) -> Option<Dec> {
        let unit = 10i128.checked_pow(self.s)?;
        Some(Dec { m: self.m / unit, s: 0 })
    }

    /// The remainder with the divisor's sign, as a spreadsheet's `MOD`: `a - b × FLOOR(a / b)`; `None` for zero.
    pub fn modulo(self, o: Dec) -> Option<Dec> {
        if o.m == 0 {
            return None;
        }
        let s = self.s.max(o.s);
        let (a, b) = (self.scaled(s)?, o.scaled(s)?);
        let r = a.rem_euclid(b);
        // rem_euclid is never negative; a spreadsheet's MOD takes the divisor's sign.
        let r = if b < 0 && r != 0 { r + b } else { r };
        Some(Dec { m: r, s }.trimmed())
    }

    /// The value as a whole `i64`, when it is one.
    pub fn to_i64(self) -> Option<i64> {
        if self.s != 0 {
            return None;
        }
        i64::try_from(self.m).ok()
    }
}

impl Ord for Dec {
    fn cmp(&self, o: &Dec) -> Ordering {
        let s = self.s.max(o.s);
        match (self.scaled(s), o.scaled(s)) {
            (Some(a), Some(b)) => a.cmp(&b),
            // Beyond i128 at this scale: compare as floating point, which orders them correctly.
            _ => (self.m as f64 / 10f64.powi(self.s as i32)).total_cmp(&(o.m as f64 / 10f64.powi(o.s as i32))),
        }
    }
}

impl PartialOrd for Dec {
    fn partial_cmp(&self, o: &Dec) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl std::fmt::Display for Dec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let digits = self.m.unsigned_abs().to_string();
        let sign = if self.m < 0 { "-" } else { "" };
        if self.s == 0 {
            return write!(f, "{sign}{digits}");
        }
        let s = self.s as usize;
        let padded = format!("{digits:0>width$}", width = s + 1);
        let (int, frac) = padded.split_at(padded.len() - s);
        write!(f, "{sign}{int}.{frac}")
    }
}

#[cfg(test)]
mod tests {
    use super::Dec;

    fn d(t: &str) -> Dec {
        Dec::parse(t).unwrap_or_else(|| panic!("{t}"))
    }

    #[test]
    fn arithmetic_is_exact_and_rounds_half_away_from_zero() {
        assert_eq!(d("0.1").checked_add(d("0.2")).unwrap(), d("0.3"));
        assert_eq!(d("10").checked_sub(d("12.5")).unwrap().to_string(), "-2.5");
        assert_eq!(d("1.25").checked_mul(d("4")).unwrap().to_string(), "5");
        assert_eq!(d("19.99").checked_mul(d("3")).unwrap().to_string(), "59.97");
        assert_eq!(d("1").checked_div(d("3")).unwrap().to_string(), "0.333333333333");
        assert_eq!(d("2").checked_div(d("3")).unwrap().to_string(), "0.666666666667");
        assert_eq!(d("-2").checked_div(d("3")).unwrap().to_string(), "-0.666666666667");
        assert_eq!(d("10").checked_div(d("4")).unwrap().to_string(), "2.5");
        assert_eq!(d("0.000001").checked_div(d("1000")).unwrap().to_string(), "0.000000001");
        assert!(d("1").checked_div(Dec::ZERO).is_none(), "no division by zero");
        assert_eq!(d("7").div_count(2).unwrap().to_string(), "3.5");
        assert_eq!(d("2").div_count(3).unwrap().to_string(), "0.666667");
    }

    #[test]
    fn rounding_floor_ceiling_and_mod_match_a_spreadsheet() {
        for (v, places, want) in [("2.345", 2, "2.35"), ("-2.345", 2, "-2.35"), ("2.344", 2, "2.34"), ("1234.5", -2, "1200"), ("1250", -2, "1300"), ("2.5", 0, "3"), ("-2.5", 0, "-3"), ("7", 2, "7")] {
            assert_eq!(d(v).round(places).unwrap().to_string(), want, "ROUND({v}, {places})");
        }
        assert_eq!(d("2.7").floor().unwrap().to_string(), "2");
        assert_eq!(d("-2.2").floor().unwrap().to_string(), "-3");
        assert_eq!(d("2.2").ceiling().unwrap().to_string(), "3");
        assert_eq!(d("-2.7").ceiling().unwrap().to_string(), "-2");
        assert_eq!(d("-2.7").trunc().unwrap().to_string(), "-2");
        assert_eq!(d("7").modulo(d("3")).unwrap().to_string(), "1");
        assert_eq!(d("-7").modulo(d("3")).unwrap().to_string(), "2");
        assert_eq!(d("7").modulo(d("-3")).unwrap().to_string(), "-2");
        assert_eq!(d("5.5").modulo(d("2")).unwrap().to_string(), "1.5");
        assert!(d("1").modulo(Dec::ZERO).is_none());
    }

    #[test]
    fn overflow_is_none_never_a_wrong_value() {
        let big = d("99999999999999999999999999999999999999");
        assert!(big.checked_mul(d("10")).is_none());
        assert!(big.checked_add(big).is_none());
        assert_eq!(d("0.123456789012345678").checked_mul(d("0.5")).unwrap().to_string(), "0.061728394506172839", "rounded at 18 places");
        assert_eq!(d("12.50").to_string(), "12.5", "shortest form");
        assert_eq!(d("12.50"), d("12.5"), "equal values are equal");
        assert_eq!((d("3").to_i64(), d("3.5").to_i64()), (Some(3), None));
    }
}
