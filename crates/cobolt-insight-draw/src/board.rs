// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A dashboard page as it prints (spec 117 §12): landscape sheets of its visuals, dark on white, with the page's name
//! and its filters above them and the date and the sheet's number below.
//!
//! The player draws them from the answers its page has; a host with no page asks for the same answers first
//! ([`BoardData`]).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use cobolt_insight::contrast::{auto_ink, tone, AA, WHITE};
use cobolt_insight::cross::{shown, CrossFilter, Slicer};
use cobolt_insight::model::{Page, View3d, Visual, VisualKind};
use cobolt_insight::narrative::{text_of, Reader};
use cobolt_insight::paper::board::{board, Board, Frame, FOOT};
use cobolt_insight::paper::data::BoardData;
use cobolt_insight::paper::metrics::{cut, width, wrap};
use cobolt_insight::player::PlayerDoc;

use crate::{esc, num, printed, rgb, Paint};

/// The selections and the filters a page is narrowed to, as its chips say them.
pub fn narrowed(cross: &[CrossFilter], slicers: &[Slicer]) -> String {
    let said: Vec<String> = cross.iter().map(|c| c.selection.chip()).chain(slicers.iter().map(|s| format!("{} = {}", s.label, s.kept()))).collect();
    said.join(" · ")
}

/// A page being printed: its layout, and what each visual shows.
pub struct Printed {
    page: String,
    pub layout: Board,
    data: BoardData,
    date: String,
    language: String,
    /// The clock of whoever prints, `2026-12-25T07:30:00`: what a narrative's parameters say.
    pub now: String,
    /// Where the reader sees each 3D chart from, by visual: it prints as it is seen.
    pub views: BTreeMap<String, View3d>,
    /// The rows the reader folded in each pivot table, by visual ([`cobolt_insight::pivot::Seen`]).
    pub folded: BTreeMap<String, std::collections::BTreeSet<String>>,
}

/// The card's title on the screen, and the space around its picture.
const TITLE: f64 = 34.0;
const SIDE: f64 = 8.0;

impl Printed {
    /// `page` for a reader of `language`, with what its visuals show. `date` is when it is printed, as the reader writes it.
    pub fn new(page: &Page, language: &str, date: &str, data: BoardData) -> Result<Printed, String> {
        if page.paper.is_some() {
            return Err(format!("The page {} is a paper report page: it prints as its own sheets.", page.name));
        }
        Ok(Printed { page: page.id.clone(), layout: board(page, language), data, date: date.to_owned(), language: language.to_owned(), now: String::new(), views: BTreeMap::new(), folded: BTreeMap::new() })
    }

    /// Every sheet, as SVG.
    pub fn sheets(&self, doc: &PlayerDoc) -> Result<Vec<String>, String> {
        (0..self.layout.sheets.len()).map(|at| self.sheet(doc, at)).collect()
    }

    /// The sheet `at`, from 0, as SVG.
    pub fn sheet(&self, doc: &PlayerDoc, at: usize) -> Result<String, String> {
        let page = doc.page(&self.page).map_err(|e| e.message)?;
        let frames = self.layout.sheets.get(at).ok_or_else(|| format!("There is no sheet {}.", at + 1))?;
        let (w, h) = (self.layout.width, self.layout.height);
        let [top, right, bottom, left] = self.layout.setup.margins;
        let ink = auto_ink(WHITE);
        let [ink, muted] = [ink, tone(ink, WHITE, AA)].map(|[r, g, b]| rgb([r, g, b, 255]));

        let mut o = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\" font-family=\"Helvetica, Arial, 'Liberation Sans', sans-serif\"><rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>",
            w = num(w),
            h = num(h)
        );
        let mut text = |x: f64, y: f64, size: f64, color: &str, more: &str, said: &str| {
            let _ = write!(o, "<text x=\"{}\" y=\"{}\" font-size=\"{size}\" fill=\"{color}\"{more}>{}</text>", num(x), num(y), esc(said));
        };
        let across = w - left - right;
        let name = &doc.insight.name;
        let title = if page.name.is_empty() || page.name == *name { name.clone() } else { format!("{name} — {}", page.name) };
        text(left, top + 14.0, 15.0, &ink, " font-weight=\"600\"", &cut(&title, across, 15.0, true));
        text(left, top + 31.0, 10.0, &muted, "", &cut(&self.filters(), across, 10.0, false));
        let number = format!("{} / {}", at + 1, self.layout.sheets.len());
        let foot = h - bottom - FOOT + 20.0;
        text(left, foot, 10.0, &muted, "", &cut(&self.date, across - width(&number, 10.0, false) - 12.0, 10.0, false));
        text(w - right, foot, 10.0, &muted, " text-anchor=\"end\"", &number);

        for f in frames {
            if let Some(v) = page.visuals.iter().find(|v| v.id == f.visual) {
                self.frame(doc, v, f, &mut o);
            }
        }
        o.push_str("</svg>");
        Ok(o)
    }

    /// What the page is narrowed to.
    fn filters(&self) -> String {
        narrowed(&self.data.kept.cross, &self.data.kept.slicers)
    }

    /// One visual at its place on the sheet.
    fn frame(&self, doc: &PlayerDoc, v: &Visual, f: &Frame, o: &mut String) {
        let paint = Paint::printed(&doc.insight.theme, v);
        let title = v.trail(doc.fields_of(v)).map_or_else(|| v.title.clone(), |t| format!("{} — {t}", v.title));
        let (w, h) = (f.w - 2.0 * SIDE, f.h - TITLE - SIDE);
        // Writing to a String does not fail.
        let _ = write!(
            o,
            "<svg x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {fw} {fh}\"><rect x=\"0.5\" y=\"0.5\" width=\"{}\" height=\"{}\" rx=\"8\" fill=\"#ffffff\" stroke=\"{}\"/><text x=\"12\" y=\"23\" font-size=\"13\" font-weight=\"600\" fill=\"{}\">{}</text><svg x=\"{SIDE}\" y=\"{TITLE}\" width=\"{bw}\" height=\"{bh}\" viewBox=\"0 0 {bw} {bh}\">",
            num(f.x),
            num(f.y),
            num(f.w * f.scale),
            num(f.h * f.scale),
            num(f.w - 1.0),
            num(f.h - 1.0),
            rgb(paint.rule),
            rgb(paint.ink),
            esc(&cut(&title, f.w - 24.0, 13.0, true)),
            fw = num(f.w),
            fh = num(f.h),
            bw = num(w.max(1.0)),
            bh = num(h.max(1.0)),
        );
        let fields = doc.fields.get(&v.query).map(Vec::as_slice).unwrap_or_default();
        let drawn = match (self.data.messages.get(&v.id), self.data.answers.get(&v.id)) {
            (Some(said), _) => Err(said.clone()),
            (None, Some(a)) => {
                // The visual the selection was made in shows which values they are.
                let (highlight, band): (Vec<String>, bool) = self.data.kept.cross.iter().find(|c| c.visual == v.id && cobolt_insight::pivot::level_of(v, &c.selection.field).is_some()).map(|c| (c.selection.values.iter().map(shown).collect(), c.selection.brushed)).unwrap_or_default();
                let mut seen = Visual { view: self.views.get(&v.id).copied().or(v.view), ..v.clone() };
                seen.seen.folded = self.folded.get(&v.id).cloned().unwrap_or_default();
                seen.seen.level = self.data.kept.cross.iter().find(|c| c.visual == v.id).and_then(|c| cobolt_insight::pivot::level_of(v, &c.selection.field)).unwrap_or(0);
                if v.kind == VisualKind::Narrative {
                    let page = doc.insight.pages.iter().find(|p| p.id == self.page).map(|p| p.name.clone()).unwrap_or_default();
                    let reader = Reader { now: self.now.clone(), language: self.language.clone(), insight: doc.insight.name.clone(), page, filters: self.filters(), parameters: cobolt_insight::parameters::told(&doc.insight.parameters, &doc.given, &self.language) };
                    seen.text = Some(reader.write_in(text_of(v)));
                }
                printed(&seen, fields, a, w, h, &paint, &highlight, band)
            }
            (None, None) => Ok(String::new()),
        };
        match drawn {
            Ok(picture) => o.push_str(&picture),
            Err(said) => {
                for (n, line) in wrap(&said, w - 8.0, 12.0, false).iter().enumerate() {
                    let _ = write!(o, "<text x=\"4\" y=\"{}\" font-size=\"12\" fill=\"{}\">{}</text>", 16 * (n + 1), rgb(paint.muted), esc(line));
                }
            }
        }
        o.push_str("</svg></svg>");
    }
}
