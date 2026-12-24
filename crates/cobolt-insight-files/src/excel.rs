// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Excel workbooks (`.xlsx`, `.xlsm`, `.xlsb`, `.xls`) and OpenDocument spreadsheets (`.ods`), read with calamine.
//!
//! A **table** is a sheet by its name, or some of its cells as Excel writes them: `Sales!A4:F200`, `Sales!A4:F` (to the
//! last row), `'My sheet!'!A4:F`.
//!
//! A **column** is its header, or its letter (`A`, `BC`) in a table with no header. The header is the first row with a
//! value in more than half of the table's columns, so a title and a blank line above it are passed over; in a table given
//! by its cells it is the first row. A row with no value at all is not a row.
//!
//! A formula answers the value the workbook was saved with. An error (`#N/A`) is a missing value.

use std::io::Cursor;

use calamine::{Data, Range, Reader, Sheets};
use cobolt_insight::files::{Columns, Sink};

type Book<'a> = Sheets<Cursor<&'a [u8]>>;

fn open(bytes: &[u8]) -> Result<Book<'_>, String> {
    calamine::open_workbook_auto_from_rs(Cursor::new(bytes)).map_err(|e| {
        let why = e.to_string();
        // A protected .xlsx is an encrypted container, which reads as an .xls without its workbook.
        if why.to_ascii_lowercase().contains("password") || bytes.windows(32).any(|w| w == b"E\0n\0c\0r\0y\0p\0t\0e\0d\0P\0a\0c\0k\0a\0g\0e\0") {
            "it is protected by a password".into()
        } else {
            format!("it is not an Excel workbook that can be read ({why})")
        }
    })
}

pub(crate) fn tables(bytes: &[u8]) -> Result<Vec<String>, String> {
    let mut book = open(bytes)?;
    let mut out = Vec::new();
    for sheet in book.sheet_names() {
        // A chart's own sheet has no cells, and an empty one no columns.
        if book.worksheet_range(&sheet).is_ok_and(|r| !r.is_empty()) {
            out.push(sheet);
        }
    }
    if out.is_empty() {
        return Err("none of its sheets has a value".into());
    }
    Ok(out)
}

/// The cells of `table`, and whether it names them itself.
fn cells(bytes: &[u8], table: &str) -> Result<(Range<Data>, bool), String> {
    let mut book = open(bytes)?;
    let names = book.sheet_names();
    let known = |n: &str| names.iter().find(|s| s.eq_ignore_ascii_case(n)).cloned();
    let (sheet, area) = match known(table) {
        Some(s) => (s, None),
        None => {
            let none = || format!("it has no sheet {table}; it has {}", names.join(", "));
            let (name, area) = table.rsplit_once('!').ok_or_else(none)?;
            let name = name.strip_prefix('\'').and_then(|n| n.strip_suffix('\'')).map_or_else(|| name.to_string(), |n| n.replace("''", "'"));
            let area = corners(area).ok_or_else(|| format!("“{area}” does not name cells: write them as A4:F200 or A4:F"))?;
            (known(&name).ok_or_else(none)?, Some(area))
        }
    };
    let all = book.worksheet_range(&sheet).map_err(|e| format!("its sheet {sheet} cannot be read ({e})"))?;
    let Some(last) = all.end() else { return Err(format!("its sheet {sheet} is empty")) };
    Ok(match area {
        None => (all, false),
        Some((from, to)) => {
            let to = (to.0.unwrap_or(last.0).min(last.0), to.1);
            if from.0 > to.0 {
                return Err(format!("its sheet {sheet} has no value in {table}"));
            }
            (all.range(from, to), true)
        }
    })
}

/// `A4:F200` as its first cell and its last one, whose row may be left out; rows and columns from 0.
fn corners(area: &str) -> Option<((u32, u32), (Option<u32>, u32))> {
    let (a, b) = area.split_once(':')?;
    let (from, to) = (cell(a)?, cell(b)?);
    let from = (from.0?, from.1);
    (from.1 <= to.1 && to.0.is_none_or(|r| r >= from.0)).then_some((from, to))
}

fn cell(text: &str) -> Option<(Option<u32>, u32)> {
    let text = text.trim().replace('$', "").to_ascii_uppercase();
    let letters = text.bytes().take_while(u8::is_ascii_uppercase).count();
    let (column, row) = text.split_at(letters);
    if column.is_empty() || column.len() > 3 {
        return None;
    }
    let column = column.bytes().fold(0u32, |n, b| n * 26 + u32::from(b - b'A') + 1) - 1;
    let row = if row.is_empty() { None } else { Some(row.parse::<u32>().ok()?.checked_sub(1)?) };
    Some((row, column))
}

/// A column's letter, from its number (0 is `A`).
fn letter(mut n: u32) -> String {
    let mut out = Vec::new();
    loop {
        out.push(b'A' + (n % 26) as u8);
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    out.iter().rev().map(|b| *b as char).collect()
}

/// The names of a table's columns, `None` for one with no name, and the number of rows to pass over before the first.
fn heads(range: &Range<Data>, header: bool, given: bool) -> (Vec<Option<String>>, usize) {
    let first = range.start().map_or(0, |s| s.1);
    if !header {
        return ((0..range.width() as u32).map(|i| Some(letter(first + i))).collect(), 0);
    }
    let filled = |r: &[Data]| r.iter().filter(|c| text(c).is_some()).count();
    // Columns with a value somewhere: a table's width, whatever a stray cell of the sheet makes the range.
    let used = (0..range.width()).filter(|c| range.rows().any(|r| text(&r[*c]).is_some())).count();
    let at = if given { 0 } else { range.rows().position(|r| filled(r) * 2 > used).unwrap_or(0) };
    let row = range.rows().nth(at).unwrap_or_default();
    // One line, as a query's field is named: a header may be written on two.
    (row.iter().map(|c| text(c).map(|t| t.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|t| !t.is_empty())).collect(), at + 1)
}

pub(crate) fn columns(bytes: &[u8], table: &str, header: bool) -> Result<Columns, String> {
    let (range, given) = cells(bytes, table)?;
    let mut out: Columns = Vec::new();
    for name in heads(&range, header, given).0.into_iter().flatten() {
        // Of two columns with one header, the first is read.
        if !out.iter().any(|o| o.eq_ignore_ascii_case(&name)) {
            out.push(name);
        }
    }
    Ok(out)
}

pub(crate) fn read(bytes: &[u8], table: &str, header: bool, columns: &[String], sink: &mut Sink) -> Result<(), String> {
    let (range, given) = cells(bytes, table)?;
    let (names, skip) = heads(&range, header, given);
    let at: Vec<usize> = columns
        .iter()
        .map(|c| {
            names.iter().position(|n| n.as_deref().is_some_and(|n| n.to_lowercase() == c.trim().to_lowercase())).ok_or_else(|| format!("{table} has no column {c}"))
        })
        .collect::<Result<_, _>>()?;
    for row in range.rows().skip(skip) {
        if row.iter().all(|c| text(c).is_none()) {
            continue;
        }
        sink(at.iter().map(|i| row.get(*i).and_then(text)).collect())?;
    }
    Ok(())
}

/// A cell's value; `None` for an empty cell, a blank text and an error.
fn text(cell: &Data) -> Option<String> {
    match cell {
        Data::Empty | Data::Error(_) => None,
        Data::String(s) => Some(s.trim_end().to_string()).filter(|s| !s.is_empty()),
        Data::Int(i) => Some(i.to_string()),
        Data::Float(f) => Some(number(*f)),
        Data::Bool(b) => Some(b.to_string()),
        Data::DateTime(d) if d.is_datetime() => {
            let (y, mo, d, h, mi, s, _) = d.to_ymd_hms_milli();
            Some(iso(format!("{y:04}-{mo:02}-{d:02}"), format!("{h:02}:{mi:02}:{s:02}")))
        }
        // A duration is a number of days.
        Data::DateTime(d) => Some(number(d.as_f64())),
        Data::DateTimeIso(s) => Some(match s.split_once('T') {
            Some((d, t)) => iso(d.into(), t.into()),
            None => s.clone(),
        }),
        Data::DurationIso(s) => Some(s.clone()),
    }
}

fn iso(date: String, time: String) -> String {
    if time.starts_with("00:00:00") {
        date
    } else {
        format!("{date} {time}")
    }
}

/// A number as Excel shows it whole: 15 significant digits, never an exponent. `0.1 + 0.2` is `0.3`.
fn number(f: f64) -> String {
    let rounded: f64 = format!("{f:.14e}").parse().unwrap_or(f);
    // No `-0`.
    (rounded + 0.0).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_column_has_its_letter_and_cells_read_as_excel_writes_them() {
        for (n, l) in [(0, "A"), (25, "Z"), (26, "AA"), (51, "AZ"), (52, "BA"), (701, "ZZ"), (702, "AAA")] {
            assert_eq!(letter(n), l);
            assert_eq!(cell(l), Some((None, n)));
        }
        assert_eq!(corners("A4:F200"), Some(((3, 0), (Some(199), 5))));
        assert_eq!(corners("$b$2:c"), Some(((1, 1), (None, 2))));
        for bad in ["A4", "A:F", "F4:A9", "A9:F4", "A0:B2", "4:9", "ABCD1:B2", ""] {
            assert_eq!(corners(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_number_is_what_excel_shows() {
        for (f, t) in [(0.1 + 0.2, "0.3"), (1234567.89, "1234567.89"), (1e20, "100000000000000000000"), (-0.0, "0"), (2.5e-7, "0.00000025"), (42.0, "42")] {
            assert_eq!(number(f), t);
        }
    }
}
