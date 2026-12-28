// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! What Check and Publish say about a paper page (§12.9).

use std::collections::BTreeSet;

use super::chart;
use super::lay_out::CODE_TEXT;
use super::tokens::{parse, Part, Token};
use crate::barcode::{encode, scans, Options};
use crate::contrast::{BLACK, WHITE};
use crate::decimal::Dec;
use crate::model::{Aggregation, Band, BandKind, ColumnType, Element, Font, Over, Paper, RowSource, SheetSize, SummaryElement, What};

fn number(t: ColumnType) -> bool {
    matches!(t, ColumnType::Integer | ColumnType::Decimal)
}

struct Check<'a> {
    paper: &'a Paper,
    fields: &'a [(String, ColumnType)],
    out: Vec<(String, String)>,
    /// Each parameter a text names, with where.
    parameters: Vec<(String, String)>,
}

fn checked<'a>(paper: &'a Paper, fields: &'a [(String, ColumnType)]) -> Check<'a> {
    let mut c = Check { paper, fields, out: Vec::new(), parameters: Vec::new() };
    c.sheet();
    c.groups();
    c.sort();
    c.bands();
    c
}

/// The problems of a page whose rows have these fields, each with its path under `paper`.
pub fn problems(paper: &Paper, fields: &[(String, ColumnType)]) -> Vec<(String, String)> {
    checked(paper, fields).out
}

/// The insight's parameters the page's texts name, each with its path under `paper`.
pub fn parameters_of(paper: &Paper) -> Vec<(String, String)> {
    checked(paper, &[]).parameters
}

impl Check<'_> {
    fn say(&mut self, at: impl Into<String>, message: impl Into<String>) {
        self.out.push((at.into(), message.into()));
    }

    fn ty(&self, name: &str) -> Option<ColumnType> {
        self.fields.iter().find(|f| f.0 == name).map(|f| f.1)
    }

    /// Whether the rows have the field; when they do not, says so.
    fn known(&mut self, at: &str, name: &str) -> Option<ColumnType> {
        let ty = self.ty(name);
        if ty.is_none() {
            let names: Vec<&str> = self.fields.iter().map(|f| f.0.as_str()).collect();
            self.say(at, format!("\"{name}\" is not a field of the page's rows (fields: {}).", names.join(", ")));
        }
        ty
    }

    fn sheet(&mut self) {
        let s = &self.paper.sheet;
        let (w, h) = s.px();
        if matches!(s.size, SheetSize::Custom(c) if !c.fits()) {
            self.say("sheet.size", "A sheet is from 10 mm to 5080 mm (0.4 to 200 inches) wide and high.");
        }
        let [top, right, bottom, left] = s.margins;
        if s.margins.iter().any(|m| !m.is_finite() || *m < 0.0) || left + right >= w || top + bottom >= h {
            self.say("sheet.margins", "The margins leave no room on the sheet.");
        }
        if self.paper.money.as_ref().is_some_and(|m| m.matches("{}").count() != 1) {
            self.say("money", "Money holds {} once, where the amount goes (\"US$ {}\").");
        }
        if let RowSource::Inline(rows) = &self.paper.rows {
            let mut seen = BTreeSet::new();
            for (i, f) in rows.fields.iter().enumerate() {
                if f.trim().is_empty() || !seen.insert(f) {
                    self.say(format!("rows.inline.fields[{i}]"), format!("\"{f}\" is not a name of its own. Give each field its own name."));
                }
            }
            for (i, r) in rows.rows.iter().enumerate().filter(|(_, r)| r.len() != rows.fields.len()) {
                self.say(format!("rows.inline.rows[{i}]"), format!("The row has {} values for {} fields.", r.len(), rows.fields.len()));
            }
        }
    }

    fn groups(&mut self) {
        for (i, g) in self.paper.groups.iter().enumerate() {
            let at = format!("groups[{i}].field");
            if self.known(&at, &g.field).is_some() && self.paper.groups[..i].iter().any(|o| o.field == g.field) {
                self.say(at, format!("The page is grouped by \"{}\" already.", g.field));
            }
        }
    }

    fn sort(&mut self) {
        for (i, s) in self.paper.sort.iter().enumerate() {
            let at = format!("sort[{i}].field");
            if self.known(&at, &s.field).is_some() && self.paper.order().filter(|(f, _)| *f == s.field).count() > 1 {
                self.say(at, format!("The rows are in the order of \"{}\" already.", s.field));
            }
        }
    }

    fn bands(&mut self) {
        let mut ids: BTreeSet<&str> = BTreeSet::new();
        for (i, b) in self.paper.bands.iter().enumerate() {
            let at = format!("bands[{i}]");
            if self.paper.bands[..i].iter().any(|o| o.kind == b.kind) {
                self.say(format!("{at}.kind"), "The page has a band of this kind already.");
            }
            if let BandKind::GroupHeader(l) | BandKind::GroupFooter(l) = b.kind {
                if l >= self.paper.groups.len() {
                    self.say(format!("{at}.kind"), format!("The page has no group at level {l}."));
                }
            }
            if !b.height.is_finite() || b.height <= 0.0 {
                self.say(format!("{at}.height"), "A band has a height.");
            }
            if b.zebra && b.kind != BandKind::Detail {
                self.say(format!("{at}.zebra"), "Only the detail band is shaded by rows.");
            }
            if b.grow && matches!(b.kind, BandKind::PageHeader | BandKind::PageFooter | BandKind::ReportHeader | BandKind::ReportFooter) {
                self.say(format!("{at}.grow"), "This band has a fixed height. Detail and group bands can grow.");
            }
            for (k, e) in b.elements.iter().enumerate() {
                let at = format!("{at}.elements[{k}]");
                if e.id.trim().is_empty() || !ids.insert(&e.id) {
                    self.say(format!("{at}.id"), format!("\"{}\" is not an id of its own. Give each element its own id.", e.id));
                }
                self.element(&at, b, e);
            }
        }
        let height = |k: BandKind| self.paper.bands.iter().find(|b| b.kind == k && !b.off).map_or(0.0, |b| b.height);
        let m = self.paper.sheet.margins;
        let room = self.paper.sheet.px().1 - m[0] - m[2];
        let fixed = height(BandKind::PageHeader) + height(BandKind::PageFooter);
        let rows = height(BandKind::Detail);
        if fixed + rows > room {
            self.say("bands", format!("The page header, one row and the page footer take {:.0} px, and the sheet has {room:.0} px.", fixed + rows));
        } else if height(BandKind::ReportHeader) + fixed > room || height(BandKind::ReportFooter) + fixed > room {
            self.say("bands", "The report header or footer does not fit on a sheet with the page header and footer.");
        }
    }

    fn element(&mut self, at: &str, band: &Band, e: &Element) {
        let sizes = [e.x, e.y, e.w, e.h];
        let line = matches!(e.what, What::Line(_));
        if sizes.iter().any(|v| !v.is_finite() || *v < 0.0) || (e.w <= 0.0 && e.h <= 0.0) || (!line && (e.w <= 0.0 || e.h <= 0.0)) {
            self.say(at, "The element has no size.");
        } else if e.x + e.w > self.paper.sheet.printable() + 0.01 || e.y + e.h > band.height + 0.01 {
            self.say(at, "The element is not inside its band and the sheet's margins.");
        }
        let what = format!("{at}.what");
        match &e.what {
            What::Text(t) => {
                self.font(&format!("{what}.text.font"), &t.font);
                self.tokens(&format!("{what}.text.text"), &t.text);
            }
            What::Paragraph(t) => {
                self.font(&format!("{what}.paragraph.font"), &t.font);
                let at = format!("{what}.paragraph.text");
                if self.tokens(&at, &t.text).iter().any(|t| t.is_sheet()) {
                    self.say(at, "A paragraph cannot hold a sheet number: use a line of text.");
                }
            }
            What::Field(f) => {
                self.font(&format!("{what}.field.font"), &f.font);
                self.known(&format!("{what}.field.field"), &f.field);
            }
            What::Summary(s) => self.summary(&format!("{what}.summary"), band, s),
            What::Line(s) => self.weight(&format!("{what}.line.weight"), s.weight),
            What::Box(b) => {
                if let Some(s) = &b.stroke {
                    self.weight(&format!("{what}.box.stroke.weight"), s.weight);
                }
            }
            What::Image(i) => {
                if i.asset.trim().is_empty() {
                    self.say(format!("{what}.image.asset"), "Choose the picture.");
                }
            }
            What::Chart(c) => {
                let at = format!("{what}.chart");
                self.font(&format!("{at}.font"), &c.font);
                self.known(&format!("{at}.by"), &c.by);
                let ty = self.known(&format!("{at}.field"), &c.field);
                if c.agg != Aggregation::Count && ty.is_some_and(|t| !number(t)) {
                    self.say(format!("{at}.agg"), format!("\"{}\" is not a number: a chart can only count it.", c.field));
                }
                self.over(&at, band, c.over);
                if e.w < chart::LEAST.0 || e.h < chart::LEAST.1 {
                    self.say(at, chart::TOO_SMALL);
                }
            }
            What::Barcode(b) => {
                let at = format!("{what}.barcode");
                let (dark, light) = (b.dark.as_ref().map_or(BLACK, |c| c.rgb().into()), b.light.as_ref().map_or(WHITE, |c| c.rgb().into()));
                if !scans(dark, light) {
                    self.say(format!("{at}.dark"), "A scanner cannot tell these colors apart: it reads in red light, so use dark modules, not red ones, on a light background.");
                }
                self.tokens(&format!("{at}.value"), &b.value);
                if b.value.trim().is_empty() {
                    self.say(format!("{at}.value"), "The barcode has no value.");
                } else if let Ok([Part::Text(constant)]) = parse(&b.value).as_deref() {
                    match encode(b.kind, constant, Options { qr: b.qr.unwrap_or_default(), pdf417: b.pdf417 }) {
                        Err(r) => self.say(format!("{at}.value"), r.to_string()),
                        Ok(s) if s.fit(e.w, e.h, if b.readable { CODE_TEXT.1 } else { 0.0 }).is_none() => self.say(at, "Too small for this barcode."),
                        Ok(_) => {}
                    }
                } else if b.pdf417.is_some_and(|l| l > 8) {
                    self.say(format!("{at}.pdf417"), "PDF417 has error-correction levels 0 to 8.");
                }
            }
        }
    }

    fn summary(&mut self, at: &str, band: &Band, s: &SummaryElement) {
        self.font(&format!("{at}.font"), &s.font);
        let ty = self.known(&format!("{at}.field"), &s.field);
        if matches!(s.agg, Aggregation::Sum | Aggregation::Avg) && ty.is_some_and(|t| !number(t)) {
            self.say(format!("{at}.agg"), format!("\"{}\" is not a number: count it, or take its first or last value (\"min\", \"max\").", s.field));
        }
        if let Some(t) = &s.times {
            if Dec::parse(t).is_none() {
                self.say(format!("{at}.times"), format!("\"{t}\" is not a number."));
            } else if s.agg != Aggregation::Count && ty.is_some_and(|t| !number(t)) {
                self.say(format!("{at}.times"), format!("\"{}\" is not a number.", s.field));
            }
        }
        self.over(at, band, s.over);
    }

    fn over(&mut self, at: &str, band: &Band, over: Over) {
        let grouped = matches!(band.kind, BandKind::GroupHeader(_) | BandKind::GroupFooter(_)) || (band.kind == BandKind::Detail && !self.paper.groups.is_empty());
        if over == Over::Group && !grouped {
            self.say(format!("{at}.over"), "This band is in no group: add up the whole report (\"over\": \"report\").");
        }
    }

    fn font(&mut self, at: &str, f: &Font) {
        if !(4.0..=200.0).contains(&f.size) {
            self.say(format!("{at}.size"), "The size of text is from 4 to 200 px.");
        }
    }

    fn weight(&mut self, at: &str, w: f64) {
        if !(0.1..=50.0).contains(&w) {
            self.say(at, "The weight of a line is from 0.1 to 50 px.");
        }
    }

    /// The tokens of a text, after saying which are not known.
    fn tokens(&mut self, at: &str, text: &str) -> Vec<Token> {
        let parts = match parse(text) {
            Ok(p) => p,
            Err(m) => {
                self.say(at, m);
                return Vec::new();
            }
        };
        let tokens: Vec<Token> = parts.into_iter().filter_map(|p| if let Part::Token(t) = p { Some(t) } else { None }).collect();
        for t in &tokens {
            match t {
                Token::Field(name) if self.ty(name).is_none() => self.say(at, format!("{{{name}}} is not a token or a field of the page's rows.")),
                Token::Parameter(name) => self.parameters.push((at.to_string(), name.clone())),
                _ => {}
            }
        }
        tokens
    }
}
