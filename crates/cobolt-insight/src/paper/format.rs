// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Values as a page writes them, the same on every host (§12.6, rule 6).

use crate::decimal::Dec;
use crate::formula::date;
use crate::model::{ColumnType, PaperFormat};

/// How a language writes numbers and dates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Locale {
    pub decimal: char,
    /// Between groups of three digits. French has a space that does not break.
    pub thousands: char,
    pub date: DateOrder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateOrder {
    MonthDayYear,
    DayMonthYear,
    YearMonthDay,
}

impl Default for Locale {
    /// English, as [`Locale::of`] reads a language it does not know.
    fn default() -> Self {
        Locale::of("en")
    }
}

impl Locale {
    /// The locale of a language tag (`pt-BR`, `fr`); English as the United States writes it for any other.
    pub fn of(tag: &str) -> Locale {
        let tag = tag.to_ascii_lowercase();
        let (language, region) = tag.split_once(['-', '_']).unwrap_or((&tag, ""));
        let (decimal, thousands, order) = match (language, region) {
            ("es", "mx" | "us" | "gt" | "hn" | "ni" | "pa" | "pr" | "sv" | "do" | "pe") => ('.', ',', DateOrder::DayMonthYear),
            ("es" | "pt" | "de" | "it" | "nl", _) => (',', '.', DateOrder::DayMonthYear),
            ("fr", _) => (',', '\u{a0}', DateOrder::DayMonthYear),
            ("ja" | "zh" | "ko", _) => ('.', ',', DateOrder::YearMonthDay),
            ("en", "gb" | "au" | "nz" | "ie" | "in" | "za") => ('.', ',', DateOrder::DayMonthYear),
            _ => ('.', ',', DateOrder::MonthDayYear),
        };
        Locale { decimal, thousands, date: order }
    }

    /// A number with exactly `places` decimals, or with those it has when `None`.
    pub fn number(self, n: Dec, places: Option<u32>) -> String {
        let shown = places.and_then(|p| n.round(p as i32)).unwrap_or(n);
        let text = shown.to_string();
        let (sign, digits) = text.strip_prefix('-').map_or(("", text.as_str()), |d| ("-", d));
        let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
        let mut out = String::from(sign);
        for (i, c) in whole.chars().enumerate() {
            if i > 0 && (whole.len() - i).is_multiple_of(3) {
                out.push(self.thousands);
            }
            out.push(c);
        }
        let want = places.map_or(part.len(), |p| p as usize);
        if want > 0 {
            out.push(self.decimal);
            out.push_str(part);
            out.extend(std::iter::repeat_n('0', want - part.len().min(want)));
        }
        out
    }

    pub fn day(self, days: i64) -> String {
        let (y, m, d) = date::to_ymd(days);
        match self.date {
            DateOrder::MonthDayYear => format!("{m:02}/{d:02}/{y:04}"),
            DateOrder::DayMonthYear => format!("{d:02}/{m:02}/{y:04}"),
            DateOrder::YearMonthDay => format!("{y:04}/{m:02}/{d:02}"),
        }
    }
}

/// The format a field has when its element names none.
pub fn of_type(ty: ColumnType) -> PaperFormat {
    match ty {
        ColumnType::Integer => PaperFormat::Int,
        ColumnType::Decimal => PaperFormat::Dec,
        ColumnType::Date => PaperFormat::Date,
        ColumnType::Text | ColumnType::Boolean => PaperFormat::Text,
    }
}

/// A row's value as printed. A value that is not what the format expects is printed as it is.
pub fn value(text: &str, format: PaperFormat, locale: Locale, money: Option<&str>) -> String {
    let amount = |places: u32| Dec::parse(text).map(|n| money.unwrap_or("{}").replacen("{}", &locale.number(n, Some(places)), 1));
    match format {
        PaperFormat::Money => amount(0),
        PaperFormat::Cents => amount(2),
        PaperFormat::Int => Dec::parse(text).map(|n| locale.number(n, Some(0))),
        PaperFormat::Dec => Dec::parse(text).map(|n| locale.number(n, None)),
        PaperFormat::Percent => Dec::parse(text).and_then(|n| n.checked_mul(Dec::from_i64(100))).map(|n| format!("{}%", locale.number(n, Some(1)))),
        PaperFormat::Date => date::parse(text.trim()).map(|d| locale.day(d)),
        PaperFormat::Text => None,
    }
    .unwrap_or_else(|| text.to_owned())
}
