// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Paper report pages (spec 117 §12; R11): the rows of a page as sheets.
//!
//! [`lay_out`] turns a page's bands and its rows into a [`Document`]: sheets of text lines, rectangles, lines, pictures
//! and barcodes, each at its place. The preview, the browser's print, the PDF and a batch run draw that one document,
//! so they have the same sheets (A12). [`problems`] is what Check says about a page before it has any rows.

pub mod board;
pub mod data;
mod chart;
mod check;
pub mod format;
mod lay_out;
mod sketch;
pub mod metrics;
pub mod pdf;
pub(crate) mod svg;
pub mod tokens;

pub use check::{parameters_of, problems};
pub use format::Locale;
pub use lay_out::lay_out;
pub use sketch::sketch;
pub use svg::{draw, svg};

use crate::barcode::Bar;
use crate::contrast::Rgb;
use crate::model::{ColumnType, Paper, What};
use serde::Serialize;
use std::collections::BTreeSet;

/// The rows a page prints. A cell with no value, or one the reader may not see, is `None` and prints blank.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Data {
    pub fields: Vec<(String, ColumnType)>,
    pub rows: Vec<Vec<Option<String>>>,
}

impl Data {
    /// The rows kept in the insight: all of them text.
    pub fn inline(rows: &crate::model::InlineRows) -> Data {
        Data {
            fields: rows.fields.iter().map(|f| (f.clone(), ColumnType::Text)).collect(),
            rows: rows.rows.iter().map(|r| r.iter().map(|c| Some(c.clone())).collect()).collect(),
        }
    }

    /// The rows of each value of `field`, in the order the values first come; a row without one is under the empty
    /// text. `None` when the rows have no such field.
    pub fn split(&self, field: &str) -> Option<Vec<(String, Data)>> {
        let at = self.fields.iter().position(|(f, _)| f == field)?;
        let mut out: Vec<(String, Data)> = Vec::new();
        let mut places = std::collections::HashMap::new();
        for row in &self.rows {
            let value = row[at].clone().unwrap_or_default();
            let place = *places.entry(value.clone()).or_insert_with(|| {
                out.push((value, Data { fields: self.fields.clone(), rows: Vec::new() }));
                out.len() - 1
            });
            out[place].1.rows.push(row.clone());
        }
        Some(out)
    }
}

/// The fields a page prints or groups by: what its rows are asked for.
pub fn used(paper: &Paper) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = paper.order().map(|(f, _)| f.to_owned()).collect();
    let mut text = |t: &str| {
        for part in tokens::parse(t).unwrap_or_default() {
            if let tokens::Part::Token(tokens::Token::Field(f)) = part {
                out.insert(f);
            }
        }
    };
    let elements = || paper.bands.iter().filter(|b| !b.off).flat_map(|b| &b.elements);
    for e in elements() {
        match &e.what {
            What::Text(t) | What::Paragraph(t) => text(&t.text),
            What::Barcode(b) => text(&b.value),
            _ => {}
        }
    }
    for e in elements() {
        match &e.what {
            What::Field(f) => out.insert(f.field.clone()),
            What::Summary(s) => out.insert(s.field.clone()),
            What::Chart(c) => out.insert(c.by.clone()) | out.insert(c.field.clone()),
            _ => false,
        };
    }
    out
}

/// When a sheet says it was printed: `clock`, a computer's clock as `2026-12-25T07:30:00`, as a reader of `language`
/// writes it. The page on the screen and the PDF both say it so. Another text is kept as it is.
pub fn printed_at(clock: &str, language: &str) -> String {
    match clock.split_once('T') {
        Some((day, time)) if day.len() == 10 && time.is_char_boundary(5.min(time.len())) => {
            format!("{} {}", format::value(day, crate::model::PaperFormat::Date, Locale::of(language), None), &time[..5.min(time.len())])
        }
        _ => clock.to_owned(),
    }
}

/// What a run knows beside its rows: the tokens of §12.4 that are not fields or sheet numbers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Run {
    pub locale: Locale,
    /// The date and time of the run, as the reader writes them.
    pub printed: String,
    pub user: String,
    /// The access policy applied, for example `region = South`.
    pub access: String,
    pub insight: String,
    /// What each parameter of the insight holds, as the reader writes it ([`crate::parameters::told`]).
    pub parameters: crate::parameters::Given,
}

/// The sheets of a page.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Document {
    pub width: f64,
    pub height: f64,
    pub sheets: Vec<Vec<Item>>,
    /// What could not be printed as asked: each element once for each reason, with the first row it happened on.
    pub problems: Vec<Problem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// The row, from 1, in the order printed; `None` outside the rows.
    pub row: Option<usize>,
    pub element: String,
    pub message: String,
}

/// One thing drawn, in px from the sheet's top left corner.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Item {
    /// A line of text. `y` is its baseline and `w` the width it takes.
    Text { x: f64, y: f64, w: f64, size: f64, bold: bool, color: Rgb, text: String },
    Rect { x: f64, y: f64, w: f64, h: f64, fill: Option<Rgb>, stroke: Option<(f64, Rgb)> },
    Line { x1: f64, y1: f64, x2: f64, y2: f64, weight: f64, color: Rgb },
    /// Straight lines from point to point: closed when it is filled.
    Path { points: Vec<(f64, f64)>, fill: Option<Rgb>, stroke: Option<(f64, Rgb)> },
    Image { x: f64, y: f64, w: f64, h: f64, asset: String },
    /// A barcode's bars, from the frame's corner, on its background.
    Barcode { x: f64, y: f64, w: f64, h: f64, light: Rgb, dark: Rgb, bars: Vec<Bar> },
}
