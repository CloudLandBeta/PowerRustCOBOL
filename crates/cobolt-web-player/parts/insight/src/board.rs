// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A dashboard page as it prints (spec 117 §12): landscape sheets of its visuals, dark on white, with the page's name
//! and its filters above them and the date and the sheet's number below.
//!
//! Nothing is asked of the Backend: the sheets show the answers the host already has, under the reader's selection.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use cobolt_insight::contrast::{auto_ink, tone, AA, WHITE};
use cobolt_insight::model::Visual;
use cobolt_insight::paper::board::{board, Board, Frame, FOOT};
use cobolt_insight::paper::metrics::{cut, width, wrap};
use cobolt_insight::player::Answered;
use serde_json::{json, Value};

use crate::visuals::{esc, num, printed, rgb, Paint};
use crate::{text_of, Player};

/// The page being printed: its layout, and what each visual shows.
pub struct Printed {
    page: String,
    layout: Board,
    answers: BTreeMap<String, Answered>,
    /// What a visual says in place of its data.
    messages: BTreeMap<String, String>,
    date: String,
}

/// The card's title on the screen, and the space around its picture.
const TITLE: f64 = 34.0;
const SIDE: f64 = 8.0;

impl Player {
    /// Lay the dashboard page of `arg` out on sheets: `{"page", "answers", "messages", "printed", "language"}`, by
    /// visual. Answers `{"sheets", "width", "height", "problems", "credits"}`, as a paper report page's last step.
    pub fn board(&mut self, arg: &Value) -> Result<Value, String> {
        let page = self.doc.page(&text_of(arg, "page")).map_err(|e| e.message)?;
        if page.paper.is_some() {
            return Err(format!("The page {} is a paper report page: it prints as its own sheets.", page.name));
        }
        fn by_visual<T: serde::de::DeserializeOwned + Default>(v: Option<&Value>) -> Result<T, String> {
            v.map_or_else(|| Ok(T::default()), |v| T::deserialize(v).map_err(|e| format!("What the visuals show cannot be read: {e}")))
        }
        let layout = board(page, &text_of(arg, "language"));
        let said = json!({ "sheets": layout.sheets.len(), "width": layout.width, "height": layout.height, "problems": [], "credits": [] });
        self.sheets.board = Some(Printed { page: page.id.clone(), layout, answers: by_visual(arg.get("answers"))?, messages: by_visual(arg.get("messages"))?, date: text_of(arg, "printed") });
        Ok(said)
    }

    /// The sheet `at` of the page laid out by [`Player::board`].
    pub(crate) fn board_sheet(&self, p: &Printed, at: usize) -> Result<String, String> {
        let page = self.doc.page(&p.page).map_err(|e| e.message)?;
        let frames = p.layout.sheets.get(at).ok_or_else(|| format!("There is no sheet {}.", at + 1))?;
        let (w, h) = (p.layout.width, p.layout.height);
        let [top, right, bottom, left] = p.layout.setup.margins;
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
        let name = &self.doc.insight.name;
        let title = if page.name.is_empty() || page.name == *name { name.clone() } else { format!("{name} — {}", page.name) };
        text(left, top + 14.0, 15.0, &ink, " font-weight=\"600\"", &cut(&title, across, 15.0, true));
        let (cross, slicers) = self.session.filters(&self.doc, page);
        let filters: Vec<String> = cross.iter().map(|c| c.selection.chip()).chain(slicers.iter().map(|s| format!("{} = {}", s.label, s.kept()))).collect();
        text(left, top + 31.0, 10.0, &muted, "", &cut(&filters.join(" · "), across, 10.0, false));
        let number = format!("{} / {}", at + 1, p.layout.sheets.len());
        let foot = h - bottom - FOOT + 20.0;
        text(left, foot, 10.0, &muted, "", &cut(&p.date, across - width(&number, 10.0, false) - 12.0, 10.0, false));
        text(w - right, foot, 10.0, &muted, " text-anchor=\"end\"", &number);

        for f in frames {
            if let Some(v) = page.visuals.iter().find(|v| v.id == f.visual) {
                self.frame(p, v, f, &mut o);
            }
        }
        o.push_str("</svg>");
        Ok(o)
    }

    /// One visual at its place on the sheet.
    fn frame(&self, p: &Printed, v: &Visual, f: &Frame, o: &mut String) {
        let paint = Paint::printed(&self.doc.insight.theme, v);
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
            esc(&cut(&v.title, f.w - 24.0, 13.0, true)),
            fw = num(f.w),
            fh = num(f.h),
            bw = num(w.max(1.0)),
            bh = num(h.max(1.0)),
        );
        let fields = self.doc.fields.get(&v.query).map(Vec::as_slice).unwrap_or_default();
        let drawn = match (p.messages.get(&v.id), p.answers.get(&v.id)) {
            (Some(said), _) => Err(said.clone()),
            (None, Some(a)) => {
                let (highlight, band) = self.doc.page(&p.page).map(|page| self.session.highlight(page, &v.id)).unwrap_or_default();
                printed(v, fields, a, w, h, &paint, &highlight, band)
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
