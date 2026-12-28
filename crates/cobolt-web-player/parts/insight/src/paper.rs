// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Paper report pages in the player (spec 117 §12, T78); [`crate::board`] prints a dashboard page.
//!
//! A paper page has one card, [`ROWS`], which holds its sheets. The host asks its request as it asks a visual's, but
//! gives each answer to [`Player::paper`], which says what to ask next, as a report's rows come in parts, and at the end
//! how many sheets there are; [`Player::sheet`] then draws one. The sheets are the ones the PDF has (A12).

use cobolt_insight::cross::Slicer;
use cobolt_insight::model::{Page, RowSource};
use cobolt_insight::paper::{lay_out, svg, Data, Document, Locale, Run};
use cobolt_insight::player::{call_frame, Answered, Next, PageParts, PlayerDoc};
use serde_json::{json, Value};

use cobolt_insight_draw::board::Printed;
use crate::{escape, Player};

/// The card of a paper page's sheets, named as its request is.
pub const ROWS: &str = cobolt_insight::service::ROWS_VISUAL;

/// The sheets of the paper page being viewed, or the parts of its rows until they are all here.
#[derive(Default)]
pub struct Sheets {
    page: String,
    parts: PageParts,
    laid_out: Option<Document>,
    /// The rows those sheets print.
    rows: Data,
    /// A dashboard page's print layout, when that is what is shown or printed.
    pub(crate) board: Option<Printed>,
}

impl Sheets {
    /// The rows of the paper report page `page`, once its sheets are laid out.
    pub(crate) fn rows(&self, page: &str) -> Option<&Data> {
        (self.page == page && self.laid_out.is_some() && self.board.is_none()).then_some(&self.rows)
    }
}

/// The page's card, empty.
pub fn card(page: &Page) -> String {
    format!("<section class=\"pr-insight-card pr-insight-sheets\" data-visual=\"{ROWS}\" data-kind=\"paper\" aria-label=\"{}\"><div class=\"pr-insight-body\"></div></section>", escape(&page.name))
}

/// What the page asks for its rows from `from` on: a frame; none when its rows are in the insight.
pub fn frame(doc: &PlayerDoc, page: &Page, slicers: &[Slicer], version: &str, from: usize) -> Option<String> {
    doc.rows_record(page, version, slicers, from).map(|r| call_frame(&r))
}

/// The query a paper page prints.
pub fn query(page: &Page) -> Option<&str> {
    match &page.paper.as_ref()?.rows {
        RowSource::Query(q) => Some(q),
        RowSource::Inline(_) => None,
    }
}

impl Player {
    /// One step of printing `page` on the screen: `answer` is what the last frame answered, or `None` to start.
    /// `{"frame"}` is what to ask next; `{"sheets", "width", "height", "problems", "credits"}` ends it; a refusal is the
    /// error. `printed` is the reader's clock (`2026-12-25T07:30:00`), and `language` how numbers and dates are written.
    pub fn paper(&mut self, page: &str, version: &str, answer: Option<Answered>, printed: &str, language: &str) -> Result<Value, String> {
        let page = self.doc.page(page).map_err(|e| e.message)?;
        let paper = page.paper.as_ref().ok_or_else(|| format!("The page {} is not a paper report page.", page.name))?;
        let slicers = self.session.filters(&self.doc, page).1;
        if answer.is_none() || self.sheets.page != page.id || self.sheets.board.is_some() {
            self.sheets = Sheets { page: page.id.clone(), ..Sheets::default() };
        }
        let next = match (answer, query(page)) {
            (_, None) => {
                self.sheets.parts.data = self.doc.inline_rows(page).unwrap_or_default();
                Next::Done
            }
            (None, Some(_)) => Next::Ask(0),
            (Some(a), Some(q)) => {
                let fields = self.doc.fields.get(q).map(Vec::as_slice).unwrap_or_default();
                self.sheets.parts.add(a, fields).map_err(|e| e.message)?
            }
        };
        if let Next::Ask(from) = next {
            return Ok(json!({ "frame": frame(&self.doc, page, &slicers, version, from) }));
        }
        let parts = std::mem::take(&mut self.sheets.parts);
        let run = Run {
            locale: Locale::of(language),
            printed: cobolt_insight::paper::printed_at(printed, language),
            user: parts.user,
            access: parts.access,
            insight: self.doc.insight.name.clone(),
            parameters: cobolt_insight::parameters::told(&self.doc.insight.parameters, &self.doc.given, language),
        };
        let d = lay_out(paper, &parts.data, &run);
        let said = json!({ "sheets": d.sheets.len(), "width": d.width, "height": d.height, "problems": d.problems, "credits": parts.credits });
        self.sheets.laid_out = Some(d);
        self.sheets.rows = parts.data;
        Ok(said)
    }

    /// The sheet `at`, from 0, as SVG: of the page laid out last.
    pub fn sheet(&self, at: usize) -> Result<String, String> {
        if let Some(b) = &self.sheets.board {
            return b.sheet(&self.doc, at);
        }
        let d = self.sheets.laid_out.as_ref().filter(|d| at < d.sheets.len()).ok_or_else(|| format!("There is no sheet {}.", at + 1))?;
        Ok(svg(d, at, &|name| self.doc.insight.pictures.get(name).cloned()))
    }
}
