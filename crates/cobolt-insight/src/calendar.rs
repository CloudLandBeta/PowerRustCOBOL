// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A dimension's own order ([`crate::model::insight::Sort::Natural`]): days, months, quarters and years by the
//! calendar, whatever order the rows came in. A chart of months therefore keeps its order when a filter or a selection
//! changes which rows come first.
//!
//! The values say what they are: every one must read as the same thing (`Jan`, `Feb`…, in one language; `2026-01`;
//! `Q1 2026`), else they have no calendar order.

/// The months in the product's languages. A value names one by its first letters, three at least: `Jan`, `janv.`, `Sept`.
const MONTHS: [[&str; 12]; 4] = [
    ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"],
    ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"],
    ["janeiro", "fevereiro", "marco", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"],
    ["janvier", "fevrier", "mars", "avril", "mai", "juin", "juillet", "aout", "septembre", "octobre", "novembre", "decembre"],
];

/// What a value is: values are ordered among their own kind only.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Day,
    Month,
    Quarter,
    Year,
}

/// The place of each value in the calendar, or `None` when they are not all days, all months, all quarters or all years.
pub fn places(values: &[&str]) -> Option<Vec<i64>> {
    (0..MONTHS.len()).find_map(|language| {
        let mut read = values.iter().map(|v| place(v, language));
        let (kind, with_year, first) = read.next()??;
        let mut out = vec![first];
        for r in read {
            let (k, y, at) = r?;
            if (k, y) != (kind, with_year) {
                return None;
            }
            out.push(at);
        }
        Some(out)
    })
}

/// `text` as a day, month, quarter or year: what it is, whether it names its year, and its place.
fn place(text: &str, language: usize) -> Option<(Kind, bool, i64)> {
    if let Some(day) = crate::formula::date::parse(text.trim()) {
        return Some((Kind::Day, true, day));
    }
    let folded: String = text.trim().to_lowercase().chars().map(plain).collect();
    let (mut year, mut part) = (None, None);
    for word in folded.split([' ', '-', '/', '.', '年']).filter(|w| !w.is_empty()) {
        let number = word.parse::<i64>().ok().filter(|_| word.bytes().all(|b| b.is_ascii_digit()));
        match number {
            Some(n) if word.len() == 4 && year.is_none() => year = Some(n),
            // `2026-01`: a month by its number, after its year.
            Some(n) if word.len() == 2 && (1..=12).contains(&n) && year.is_some() && part.is_none() => part = Some((Kind::Month, n)),
            None if part.is_none() => part = Some(quarter(word).map(|q| (Kind::Quarter, q)).or_else(|| month(word, language).map(|m| (Kind::Month, m)))?),
            _ => return None,
        }
    }
    match (year, part) {
        (y, Some((kind, n))) => Some((kind, y.is_some(), y.unwrap_or(0) * 12 + n)),
        (Some(y), None) => Some((Kind::Year, true, y)),
        (None, None) => None,
    }
}

/// `Q1`, or `T1` as Spanish, Portuguese and French write it.
fn quarter(word: &str) -> Option<i64> {
    let n = word.strip_prefix(['q', 't'])?.parse().ok()?;
    (1..=4).contains(&n).then_some(n)
}

fn month(word: &str, language: usize) -> Option<i64> {
    // Japanese and Chinese number their months.
    if let Some(n) = word.strip_suffix('月') {
        return n.parse().ok().filter(|n| (1..=12).contains(n));
    }
    let mut found = MONTHS[language].iter().enumerate().filter(|(_, m)| word.len() >= 3 && m.starts_with(word));
    match (found.next(), found.next()) {
        (Some((i, _)), None) => Some(i as i64 + 1),
        _ => None,
    }
}

/// A letter without its accent, for the ones the months have.
fn plain(c: char) -> char {
    match c {
        'é' | 'è' | 'ê' => 'e',
        'ç' => 'c',
        'û' | 'ú' => 'u',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::places;

    fn ordered(values: &[&str]) -> Option<Vec<String>> {
        let at = places(values)?;
        let mut v: Vec<(i64, &str)> = at.into_iter().zip(values.iter().copied()).collect();
        v.sort();
        Some(v.into_iter().map(|(_, t)| t.to_string()).collect())
    }

    #[test]
    fn calendar_values_have_their_own_order_in_each_language() {
        let is = |given: &[&str], wanted: &[&str]| assert_eq!(ordered(given).as_deref().map(|v| v.iter().map(String::as_str).collect::<Vec<_>>()), Some(wanted.to_vec()));
        is(&["Jun", "May", "Mar", "Jan"], &["Jan", "Mar", "May", "Jun"]);
        is(&["DEZ", "fev", "Março"], &["fev", "Março", "DEZ"]);
        is(&["août", "juil.", "juin", "févr."], &["févr.", "juin", "juil.", "août"]);
        is(&["dic", "ene", "abr"], &["ene", "abr", "dic"]);
        is(&["12月", "2月", "10月"], &["2月", "10月", "12月"]);
        is(&["2026年2月", "2025年11月"], &["2025年11月", "2026年2月"]);
        is(&["Jan 2026", "Dec 2025"], &["Dec 2025", "Jan 2026"]);
        is(&["2026-02", "2025-11"], &["2025-11", "2026-02"]);
        is(&["Q3", "Q1", "Q2"], &["Q1", "Q2", "Q3"]);
        is(&["Q1 2026", "2025-Q4"], &["2025-Q4", "Q1 2026"]);
        is(&["2026", "2024"], &["2024", "2026"]);
        is(&["2026-03-02", "2026-02-28"], &["2026-02-28", "2026-03-02"]);
    }

    #[test]
    fn anything_else_has_none() {
        for v in [&["West", "East"][..], &["Jan", "West"], &["Jan", "Fev", "Aug"], &["Jan", "Q1"], &["Jan 2026", "Feb"], &["jui"], &["T9"], &["13-26"], &[""], &[]] {
            assert_eq!(places(v), None, "{v:?}");
        }
    }
}
