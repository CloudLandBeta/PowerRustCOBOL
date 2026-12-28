// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The pagination of §12.6.
//!
//! The rows become blocks: a row's detail with the group headers printed before it and the group footers printed after
//! it. A block stays on one sheet when a sheet can hold it, so no header is left at the bottom and no total stands
//! without a row of its group. Only a paragraph that may grow goes on to the next sheet, between its lines.
//!
//! Sheet numbers are known at the end, so bands are placed first and written after. A text's height never depends on
//! them: they may stand only in single lines, which [`super::problems`] checks.

use std::collections::HashMap;
use std::ops::Range;

use super::tokens::{parse, Part, Token};
use super::{chart, format, metrics, Data, Document, Item, Problem, Run};
use crate::barcode;
use crate::calendar;
use crate::contrast::{Rgb, BLACK, NEAR_BLACK, WHITE};
use crate::decimal::Dec;
use crate::model::{Aggregation, Align, Band, BandKind, ChartElement, Color, ColumnType, Element, Font, Over, Paper, PaperFormat, Sort, SummaryElement, What};

/// The height of a line of text, to its size.
pub(super) const LEADING: f64 = 1.3;
const ZEBRA: Rgb = [0xf1, 0xf4, 0xf8];
/// The size and the room of the text under a linear barcode.
pub(super) const CODE_TEXT: (f64, f64) = (10.0, 13.0);

/// Lays out the page's rows. The same page, rows and run always give the same sheets.
pub fn lay_out(paper: &Paper, data: &Data, run: &Run) -> Document {
    let rows = order(paper, data);
    let groups = instances(paper, data, &rows);
    let mut engine = Engine { paper, data, run, rows, groups, pieces: Vec::new(), sheets: Vec::new(), y: 0.0, fresh: true, problems: Vec::new(), spans: Vec::new() };
    engine.place_all();
    engine.write()
}

/// The rows in the page's order. Rows it does not tell apart keep the order they came in.
fn order(paper: &Paper, data: &Data) -> Vec<usize> {
    let keys: Vec<(usize, bool, ColumnType)> =
        paper.order().filter_map(|(field, desc)| data.fields.iter().position(|f| f.0 == field).map(|i| (i, desc, data.fields[i].1))).collect();
    let mut rows: Vec<usize> = (0..data.rows.len()).collect();
    rows.sort_by(|a, b| {
        keys.iter().fold(std::cmp::Ordering::Equal, |so_far, &(i, desc, ty)| {
            so_far.then_with(|| {
                let o = compare(data.rows[*a][i].as_deref(), data.rows[*b][i].as_deref(), ty);
                if desc { o.reverse() } else { o }
            })
        })
    });
    rows
}

/// Numbers by value and anything else by its text; no value comes first.
fn compare(a: Option<&str>, b: Option<&str>, ty: ColumnType) -> std::cmp::Ordering {
    if matches!(ty, ColumnType::Integer | ColumnType::Decimal) {
        if let (Some(x), Some(y)) = (a.and_then(Dec::parse), b.and_then(Dec::parse)) {
            return x.cmp(&y);
        }
    }
    a.cmp(&b)
}

/// The values as one; `None` when there are none, or a sum is too large to hold.
fn aggregate<'v>(agg: Aggregation, mut values: impl Iterator<Item = &'v str>, ty: ColumnType) -> Option<String> {
    match agg {
        Aggregation::Count => Some(values.count().to_string()),
        Aggregation::Sum | Aggregation::Avg => {
            let all: Vec<Dec> = values.filter_map(Dec::parse).collect();
            let sum = all.iter().try_fold(Dec::ZERO, |a, b| a.checked_add(*b)).filter(|_| !all.is_empty())?;
            Some(if agg == Aggregation::Sum { sum } else { sum.div_count(all.len() as i128)? }.to_string())
        }
        Aggregation::Min | Aggregation::Max => {
            let first = values.next()?;
            let want = if agg == Aggregation::Min { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
            Some(values.fold(first, |b, v| if compare(Some(v), Some(b), ty) == want { v } else { b }).to_owned())
        }
    }
}

/// The groups of each level, as ranges of the ordered rows. A group ends where its field or an outer group's changes.
fn instances(paper: &Paper, data: &Data, rows: &[usize]) -> Vec<Vec<Range<usize>>> {
    let mut out: Vec<Vec<Range<usize>>> = Vec::new();
    for g in &paper.groups {
        let at = data.fields.iter().position(|f| f.0 == g.field);
        let outer: Vec<Range<usize>> = out.last().cloned().unwrap_or_else(|| if rows.is_empty() { vec![] } else { std::iter::once(0..rows.len()).collect() });
        let value = |r: usize| at.and_then(|i| data.rows[rows[r]][i].as_deref());
        let mut level = Vec::new();
        for o in outer {
            let mut start = o.start;
            for r in o.start + 1..=o.end {
                if r == o.end || value(r) != value(start) {
                    level.push(start..r);
                    start = r;
                }
            }
        }
        out.push(level);
    }
    out
}

/// A band to print, with the row it reads.
struct Piece {
    band: usize,
    row: Option<usize>,
    height: f64,
    /// The lines of each paragraph, by the element's place in the band.
    lines: Vec<(usize, Vec<String>)>,
}

/// A piece, or a part of one, on a sheet.
struct Put {
    piece: usize,
    y: f64,
    height: f64,
    /// Whether it is the start of its band: the rest of a paragraph prints its lines only.
    first: bool,
    /// The lines of each paragraph that are here.
    lines: Vec<Range<usize>>,
}

struct Engine<'a> {
    paper: &'a Paper,
    data: &'a Data,
    run: &'a Run,
    rows: Vec<usize>,
    groups: Vec<Vec<Range<usize>>>,
    pieces: Vec<Piece>,
    sheets: Vec<Vec<Put>>,
    y: f64,
    /// Whether the sheet has nothing under its headers yet.
    fresh: bool,
    problems: Vec<Problem>,
    /// The first and last sheet of each group that `{gpage}` counts, once all are placed.
    spans: Vec<(usize, usize)>,
}

impl Engine<'_> {
    fn band(&self, kind: BandKind) -> Option<usize> {
        self.paper.bands.iter().position(|b| b.kind == kind && !b.off)
    }

    /// The piece of the band of this kind, when the page prints one.
    fn piece(&mut self, kind: BandKind, row: Option<usize>) -> Option<usize> {
        let at = self.band(kind)?;
        let band = &self.paper.bands[at];
        if band.collapse && self.is_blank(band, row) {
            return None;
        }
        let mut height = band.height;
        let mut lines = Vec::new();
        for (i, e) in band.elements.iter().enumerate() {
            let What::Paragraph(t) = &e.what else { continue };
            let leading = t.font.size * LEADING;
            let mut l = metrics::wrap(&self.text(&t.text, &t.font, row, 0), e.w, t.font.size, t.font.bold);
            if band.grow {
                height = height.max(e.y + l.len() as f64 * leading + (band.height - e.y - e.h).max(0.0));
            } else {
                let room = ((e.h + 1e-6) / leading).floor().max(1.0) as usize;
                if l.len() > room {
                    l.truncate(room);
                    let last = format!("{}…", l[room - 1]);
                    l[room - 1] = if metrics::width(&last, t.font.size, t.font.bold) <= e.w { last } else { metrics::cut(&last, e.w - 0.01, t.font.size, t.font.bold) };
                }
            }
            lines.push((i, l));
        }
        self.pieces.push(Piece { band: at, row, height, lines });
        Some(self.pieces.len() - 1)
    }

    /// Whether nothing in the band has a value. Lines and boxes are not values.
    fn is_blank(&self, band: &Band, row: Option<usize>) -> bool {
        band.elements.iter().all(|e| match &e.what {
            What::Text(t) | What::Paragraph(t) => self.text(&t.text, &t.font, row, 0).trim().is_empty(),
            What::Field(f) => self.cell(&f.field, row).is_none_or(|v| v.trim().is_empty()),
            What::Summary(s) => self.summary(s, band, row).is_none(),
            What::Barcode(b) => self.text(&b.value, &Font::default(), row, 0).is_empty(),
            What::Chart(c) => self.marks(c, band, row).0.is_empty(),
            What::Line(_) | What::Box(_) => true,
            What::Image(_) => false,
        })
    }

    fn margins(&self) -> [f64; 4] {
        self.paper.sheet.margins
    }

    /// Where the page footer starts.
    fn bottom(&self) -> f64 {
        let footer = self.band(BandKind::PageFooter).map_or(0.0, |b| self.paper.bands[b].height);
        self.paper.sheet.px().1 - self.margins()[2] - footer
    }

    fn put(&mut self, piece: usize) {
        let p = &self.pieces[piece];
        let (height, lines) = (p.height, p.lines.iter().map(|(_, l)| 0..l.len()).collect());
        self.sheets.last_mut().expect("a sheet").push(Put { piece, y: self.y, height, first: true, lines });
        self.y += height;
    }

    /// A new sheet with its headers. `row` is the next row printed; `inside`, whether it goes on with groups that the
    /// sheet before began.
    fn new_sheet(&mut self, row: Option<usize>, inside: bool) {
        self.sheets.push(Vec::new());
        self.y = self.margins()[0];
        if self.sheets.len() == 1 {
            if let Some(p) = self.piece(BandKind::ReportHeader, row) {
                self.put(p);
            }
        }
        if let Some(p) = self.piece(BandKind::PageHeader, row) {
            self.put(p);
        }
        if let (true, Some(r)) = (inside, row) {
            for level in 0..self.groups.len() {
                let began_before = self.group(level, Some(r)).is_some_and(|g| self.groups[level][g].start < r);
                if self.paper.groups[level].repeat && began_before {
                    if let Some(p) = self.piece(BandKind::GroupHeader(level), row) {
                        self.put(p);
                    }
                }
            }
        }
        self.fresh = true;
    }

    fn close_sheet(&mut self, row: Option<usize>) {
        if let Some(p) = self.piece(BandKind::PageFooter, row) {
            let y = self.y;
            self.y = self.bottom();
            self.put(p);
            self.y = y;
        }
    }

    /// Ends the sheet after the row `before` and starts one for `row`.
    fn turn(&mut self, before: Option<usize>, row: Option<usize>, inside: bool) {
        self.close_sheet(before);
        self.new_sheet(row, inside);
    }

    fn place_all(&mut self) {
        let last = self.rows.len().checked_sub(1);
        self.new_sheet(last.map(|_| 0), false);
        for r in 0..self.rows.len() {
            let starts: Vec<usize> = (0..self.groups.len()).filter(|&l| self.edge(l, r).is_some_and(|g| g.start == r)).collect();
            let ends: Vec<usize> = (0..self.groups.len()).rev().filter(|&l| self.edge(l, r).is_some_and(|g| g.end == r + 1)).collect();
            if !self.fresh && starts.iter().any(|&l| self.paper.groups[l].new_page) {
                self.turn(Some(r - 1), Some(r), true);
            }
            let mut block: Vec<usize> = starts.iter().filter_map(|&l| self.piece(BandKind::GroupHeader(l), Some(r))).collect();
            block.extend(self.piece(BandKind::Detail, Some(r)));
            let after = block.len();
            block.extend(ends.iter().filter_map(|&l| self.piece(BandKind::GroupFooter(l), Some(r))));
            self.place(&block, after, r);
        }
        if let Some(p) = self.piece(BandKind::ReportFooter, last) {
            if self.y + self.pieces[p].height > self.bottom() + 1e-6 && !self.fresh {
                self.turn(last, last, false);
            }
            self.put(p);
        }
        self.close_sheet(last);
    }

    /// Places a row's block. From `after` on, its pieces are footers.
    fn place(&mut self, block: &[usize], after: usize, r: usize) {
        let total: f64 = block.iter().map(|&p| self.pieces[p].height).sum();
        let before = r.checked_sub(1);
        if self.y + total > self.bottom() + 1e-6 {
            // Room for the headers and two lines of a paragraph: the block starts here.
            let head: f64 = block[..after.saturating_sub(1)].iter().map(|&p| self.pieces[p].height).sum();
            let detail = after.checked_sub(1).map(|i| block[i]);
            let starts_here = detail.is_some_and(|d| self.break_at(d, None, self.bottom() - self.y - head).is_some());
            if !starts_here && !self.fresh {
                self.turn(before, Some(r), true);
            }
        }
        for (i, &p) in block.iter().enumerate() {
            self.fresh = false;
            let tail: f64 = if i + 1 == after { block[after..].iter().map(|&f| self.pieces[f].height).sum() } else { 0.0 };
            if self.y + self.pieces[p].height + tail <= self.bottom() + 1e-6 {
                self.put(p);
            } else if self.grows(p) {
                self.split(p, tail, r);
            } else {
                // A block taller than a sheet: its pieces go one by one.
                if self.y + self.pieces[p].height > self.bottom() + 1e-6 {
                    self.turn(Some(r), Some(r), true);
                    self.fresh = false;
                }
                self.put(p);
            }
        }
    }

    fn grows(&self, piece: usize) -> bool {
        self.paper.bands[self.pieces[piece].band].grow && !self.pieces[piece].lines.is_empty()
    }

    /// The lines of each paragraph that go in `room` when `done` are printed, by at least two on each side of the
    /// break; `None` when no break is possible there.
    fn fits(&self, piece: usize, done: Option<&[usize]>, room: f64) -> Option<Vec<usize>> {
        if !self.grows(piece) {
            return None;
        }
        let p = &self.pieces[piece];
        let shift = if done.is_some() { self.top(piece) } else { 0.0 };
        let mut out = Vec::new();
        for (i, (e, l)) in p.lines.iter().enumerate() {
            let from = done.map_or(0, |d| d[i]);
            let left = l.len() - from;
            let (e, leading) = self.paragraph(p.band, *e);
            let n = (((room - (e.y - shift)) + 1e-6) / leading).floor().max(0.0) as usize;
            let n = if n >= left { left } else { n.min(left.saturating_sub(2)) };
            if n < left.min(2) {
                return None;
            }
            out.push(from + n);
        }
        Some(out)
    }

    /// Where a band that does not fit with the footers after it breaks: as [`Engine::fits`], but when all its lines fit
    /// and the footers do not, two lines go with them. `None` when nothing of it goes here.
    fn break_at(&self, piece: usize, done: Option<&[usize]>, room: f64) -> Option<Vec<usize>> {
        let to = self.fits(piece, done, room)?;
        let lines = &self.pieces[piece].lines;
        let from = |i: usize| done.map_or(0, |d| d[i]);
        if to.iter().zip(lines).any(|(t, (_, l))| *t < l.len()) {
            return Some(to);
        }
        let held: Vec<usize> = to.iter().enumerate().map(|(i, t)| if t - from(i) >= 4 { t - 2 } else { from(i) }).collect();
        held.iter().enumerate().any(|(i, t)| *t > from(i)).then_some(held)
    }

    fn paragraph(&self, band: usize, element: usize) -> (&Element, f64) {
        let e = &self.paper.bands[band].elements[element];
        let What::Paragraph(t) = &e.what else { unreachable!("a paragraph") };
        (e, t.font.size * LEADING)
    }

    /// The top of the highest paragraph, which is where the rest of a band starts on the next sheet.
    fn top(&self, piece: usize) -> f64 {
        let p = &self.pieces[piece];
        p.lines.iter().map(|(e, _)| self.paragraph(p.band, *e).0.y).fold(f64::MAX, f64::min)
    }

    /// The height of what is left of a band after `done` lines.
    fn rest(&self, piece: usize, done: &[usize]) -> f64 {
        let p = &self.pieces[piece];
        let shift = self.top(piece);
        let band = &self.paper.bands[p.band];
        p.lines
            .iter()
            .zip(done)
            .map(|((e, l), d)| {
                let (e, leading) = self.paragraph(p.band, *e);
                e.y - shift + (l.len() - d) as f64 * leading + (band.height - e.y - e.h).max(0.0)
            })
            .fold(0.0, f64::max)
    }

    /// Prints a growing band over as many sheets as it takes. `tail` is the height of the footers that must stand with
    /// its last lines.
    fn split(&mut self, piece: usize, tail: f64, r: usize) {
        let mut done: Option<Vec<usize>> = None;
        loop {
            let room = self.bottom() - self.y;
            let count = self.pieces[piece].lines.len();
            let from = done.clone().unwrap_or_else(|| vec![0; count]);
            let whole = if done.is_some() { self.rest(piece, &from) } else { self.pieces[piece].height };
            let ends: Vec<usize> = self.pieces[piece].lines.iter().map(|(_, l)| l.len()).collect();
            let alone = self.sheets.last().is_some_and(|s| s.iter().all(|p| !matches!(self.paper.bands[self.pieces[p.piece].band].kind, BandKind::Detail | BandKind::GroupFooter(_))));
            let to = if whole + tail <= room + 1e-6 {
                ends.clone()
            } else {
                match self.break_at(piece, done.as_deref(), room) {
                    Some(t) => t,
                    // Nothing goes here; and on a sheet of its own something must.
                    None if alone => ends.iter().zip(&from).map(|(l, f)| (f + 1).min(*l)).collect(),
                    None => {
                        self.turn(if done.is_some() { Some(r) } else { r.checked_sub(1) }, Some(r), true);
                        self.fresh = false;
                        continue;
                    }
                }
            };
            let last = to == ends;
            let height = if last { whole } else { room };
            let lines = from.iter().zip(&to).map(|(a, b)| *a..*b).collect();
            self.sheets.last_mut().expect("a sheet").push(Put { piece, y: self.y, height, first: done.is_none(), lines });
            self.y += height;
            if last {
                return;
            }
            done = Some(to);
            self.turn(Some(r), Some(r), true);
            self.fresh = false;
        }
    }

    // ── What the bands say ──────────────────────────────────────────────────────────────────────

    fn field(&self, name: &str) -> Option<(usize, ColumnType)> {
        self.data.fields.iter().position(|f| f.0 == name).map(|i| (i, self.data.fields[i].1))
    }

    /// The row's value of a field; `None` when it has none, or the reader may not see it.
    fn cell(&self, name: &str, row: Option<usize>) -> Option<&str> {
        self.data.rows[self.rows[row?]][self.field(name)?.0].as_deref()
    }

    /// The group of the level that has the row.
    fn group(&self, level: usize, row: Option<usize>) -> Option<usize> {
        let (groups, r) = (self.groups.get(level)?, row?);
        let at = groups.partition_point(|g| g.end <= r);
        groups.get(at).filter(|g| g.contains(&r)).map(|_| at)
    }

    fn edge(&self, level: usize, r: usize) -> Option<&Range<usize>> {
        self.group(level, Some(r)).map(|g| &self.groups[level][g])
    }

    /// The level whose sheets `{gpage}` counts: the outermost that starts new sheets, else the outermost.
    fn paging_level(&self) -> usize {
        self.paper.groups.iter().position(|g| g.new_page).unwrap_or(0)
    }

    /// A text with its tokens. Sheet numbers are those of the sheet at `sheet`, once all are placed.
    fn text(&self, text: &str, font: &Font, row: Option<usize>, sheet: usize) -> String {
        let number = |n: usize| n.to_string();
        let within = || match self.group(self.paging_level(), row).and_then(|g| self.spans.get(g)) {
            Some((a, b)) => (sheet.saturating_sub(*a) + 1, b - a + 1),
            None => (sheet + 1, self.sheets.len()),
        };
        let mut out = String::new();
        for part in parse(text).unwrap_or_else(|_| vec![Part::Text(text.to_owned())]) {
            match part {
                Part::Text(t) => out.push_str(&t),
                Part::Token(t) => match t {
                    Token::Page => out.push_str(&number(sheet + 1)),
                    Token::Pages => out.push_str(&number(self.sheets.len())),
                    Token::GroupPage => out.push_str(&number(within().0)),
                    Token::GroupPages => out.push_str(&number(within().1)),
                    Token::Printed => out.push_str(&self.run.printed),
                    Token::User => out.push_str(&self.run.user),
                    Token::Access => out.push_str(&self.run.access),
                    Token::Insight => out.push_str(&self.run.insight),
                    Token::Parameter(name) => out.push_str(&self.run.parameters.get(&name).map(|v| v.join(", ")).unwrap_or_default()),
                    Token::Rows => out.push_str(&self.run.locale.number(Dec::from_i64(self.rows.len() as i64), Some(0))),
                    Token::Field(name) => {
                        if let (Some(v), Some((_, ty))) = (self.cell(&name, row), self.field(&name)) {
                            // A barcode's value and a sentence both want the value as it is stored, dates apart.
                            let f = if ty == ColumnType::Date { PaperFormat::Date } else { PaperFormat::Text };
                            out.push_str(&format::value(v, f, self.run.locale, None));
                        }
                    }
                },
            }
        }
        if font.upper { out.to_uppercase() } else { out }
    }

    /// The rows that an element of the band adds up.
    fn range(&self, over: Over, band: &Band, row: Option<usize>) -> Option<Range<usize>> {
        let level = match band.kind {
            BandKind::GroupHeader(l) | BandKind::GroupFooter(l) => Some(l),
            BandKind::Detail => self.groups.len().checked_sub(1),
            _ => None,
        };
        Some(match level.filter(|_| over == Over::Group) {
            Some(l) => self.groups[l][self.group(l, row)?].clone(),
            None => 0..self.rows.len(),
        })
    }

    /// A summary's value; `None` when its rows have none, or a sum is too large to hold.
    fn summary(&self, s: &SummaryElement, band: &Band, row: Option<usize>) -> Option<String> {
        let ty = self.field(&s.field)?.1;
        let values = self.range(s.over, band, row)?.filter_map(|r| self.cell(&s.field, Some(r)));
        let value = aggregate(s.agg, values, ty)?;
        match (s.times.as_deref().and_then(Dec::parse), Dec::parse(&value)) {
            (Some(t), Some(n)) => n.checked_mul(t).map(|n| n.to_string()),
            _ => Some(value),
        }
    }

    /// A chart's categories in its order, each with its value, and whether they follow one another. One with no value
    /// has no mark.
    fn marks(&self, c: &ChartElement, band: &Band, row: Option<usize>) -> (Vec<chart::Mark>, bool) {
        let (Some((_, by)), Some((_, ty)), Some(range)) = (self.field(&c.by), self.field(&c.field), self.range(c.over, band, row)) else { return Default::default() };
        let mut found: Vec<(&str, Vec<&str>)> = Vec::new();
        let mut place: HashMap<&str, usize> = HashMap::new();
        for r in range {
            let category = self.cell(&c.by, Some(r)).unwrap_or_default();
            let i = *place.entry(category).or_insert_with(|| {
                found.push((category, Vec::new()));
                found.len() - 1
            });
            found[i].1.extend(self.cell(&c.field, Some(r)));
        }
        let mut marks: Vec<(&str, Dec)> =
            found.into_iter().filter_map(|(k, v)| Some((k, aggregate(c.agg, v.into_iter(), ty).as_deref().and_then(Dec::parse)?))).collect();
        let mut steps = false;
        match c.sort {
            Sort::Natural => {
                let names: Vec<&str> = marks.iter().map(|m| m.0).collect();
                if by != ColumnType::Text {
                    marks.sort_by(|a, b| compare(Some(a.0), Some(b.0), by));
                    steps = true;
                } else if let Some(places) = calendar::places(&names) {
                    let mut both: Vec<_> = places.into_iter().zip(marks).collect();
                    both.sort_by_key(|(p, _)| *p);
                    marks = both.into_iter().map(|(_, m)| m).collect();
                    steps = true;
                }
            }
            Sort::Asc => marks.sort_by(|a, b| a.1.cmp(&b.1)),
            Sort::Desc => marks.sort_by(|a, b| b.1.cmp(&a.1)),
        }
        let format = c.format.unwrap_or(if c.agg == Aggregation::Count { PaperFormat::Int } else { format::of_type(ty) });
        let marks = marks
            .into_iter()
            .map(|(name, value)| chart::Mark {
                name: if name.trim().is_empty() { "—".to_owned() } else { format::value(name, format::of_type(by), self.run.locale, None) },
                value: value.to_string().parse().unwrap_or_default(),
                text: format::value(&value.to_string(), format, self.run.locale, self.paper.money.as_deref()),
            })
            .collect();
        (marks, steps)
    }

    // ── Writing the sheets ──────────────────────────────────────────────────────────────────────

    fn write(mut self) -> Document {
        let (width, height) = self.paper.sheet.px();
        self.count_group_sheets();
        let mut sheets = Vec::new();
        for s in 0..self.sheets.len() {
            let mut items = Vec::new();
            for p in 0..self.sheets[s].len() {
                self.write_band(s, p, &mut items);
            }
            sheets.push(items);
        }
        Document { width, height, sheets, problems: self.problems }
    }

    fn count_group_sheets(&mut self) {
        let level = self.paging_level();
        let mut spans = vec![(usize::MAX, 0); self.groups.get(level).map_or(0, Vec::len)];
        for (s, puts) in self.sheets.iter().enumerate() {
            for p in puts {
                let piece = &self.pieces[p.piece];
                let of_rows = matches!(self.paper.bands[piece.band].kind, BandKind::GroupHeader(_) | BandKind::Detail | BandKind::GroupFooter(_));
                if let Some(g) = self.group(level, piece.row).filter(|_| of_rows) {
                    spans[g] = (spans[g].0.min(s), spans[g].1.max(s));
                }
            }
        }
        self.spans = spans;
    }

    fn write_band(&mut self, sheet: usize, put: usize, items: &mut Vec<Item>) {
        let Put { piece, y, height, first, ref lines } = self.sheets[sheet][put];
        let (Piece { band, row, .. }, lines) = (&self.pieces[piece], lines.clone());
        let (band, row) = (&self.paper.bands[*band], *row);
        let left = self.margins()[3];
        if band.zebra {
            let start = self.group(self.groups.len().wrapping_sub(1), row).map_or(0, |g| self.groups[self.groups.len() - 1][g].start);
            if row.is_some_and(|r| (r - start) % 2 == 1) {
                items.push(Item::Rect { x: left, y, w: self.paper.sheet.printable(), h: height, fill: Some(ZEBRA), stroke: None });
            }
        }
        let shift = if first || lines.is_empty() { 0.0 } else { self.top(piece) };
        for (at, e) in band.elements.iter().enumerate() {
            let (x, top) = (left + e.x, y + e.y - shift);
            if let What::Paragraph(t) = &e.what {
                let Some(i) = self.pieces[piece].lines.iter().position(|(k, _)| *k == at) else { continue };
                let leading = t.font.size * LEADING;
                for (n, line) in self.pieces[piece].lines[i].1[lines[i].clone()].iter().enumerate() {
                    if !line.is_empty() {
                        items.push(line_of(line.clone(), &t.font, x, top + n as f64 * leading, e.w, leading));
                    }
                }
            } else if first {
                self.write_element(e, band, row, sheet, (x, top), items);
            }
        }
    }

    fn write_element(&mut self, e: &Element, band: &Band, row: Option<usize>, sheet: usize, (x, y): (f64, f64), items: &mut Vec<Item>) {
        let money = self.paper.money.as_deref();
        match &e.what {
            What::Paragraph(_) => {}
            What::Text(t) => {
                let text = self.text(&t.text, &t.font, row, sheet);
                if !text.is_empty() {
                    let shown = self.cut(e, row, &text, &t.font);
                    items.push(line_of(shown, &t.font, x, y, e.w, e.h));
                }
            }
            What::Field(f) => {
                if let (Some(v), Some((_, ty))) = (self.cell(&f.field, row), self.field(&f.field)) {
                    let format = f.format.unwrap_or(format::of_type(ty));
                    let text = format::value(v, format, self.run.locale, money);
                    self.write_value(e, text, format, &f.font, row, (x, y), items);
                }
            }
            What::Summary(s) => {
                let format = s.format.unwrap_or(match s.agg {
                    Aggregation::Count => PaperFormat::Int,
                    _ => self.field(&s.field).map_or(PaperFormat::Text, |(_, ty)| format::of_type(ty)),
                });
                if let Some(v) = self.summary(s, band, row) {
                    let text = format::value(&v, format, self.run.locale, money);
                    self.write_value(e, text, format, &s.font, row, (x, y), items);
                }
            }
            What::Line(s) => {
                let color = color(s.color.as_ref(), NEAR_BLACK);
                let (dx, dy) = if e.w >= e.h { (e.w, 0.0) } else { (0.0, e.h) };
                items.push(Item::Line { x1: x, y1: y, x2: x + dx, y2: y + dy, weight: s.weight, color });
            }
            What::Box(b) => {
                let stroke = b.stroke.as_ref().map(|s| (s.weight, color(s.color.as_ref(), NEAR_BLACK)));
                items.push(Item::Rect { x, y, w: e.w, h: e.h, fill: b.fill.as_ref().map(|c| color(Some(c), WHITE)), stroke });
            }
            What::Image(i) => items.push(Item::Image { x, y, w: e.w, h: e.h, asset: i.asset.clone() }),
            What::Chart(c) => {
                let (marks, steps) = self.marks(c, band, row);
                if marks.is_empty() {
                    return;
                }
                let format = c.format.unwrap_or(match (c.agg, self.field(&c.field)) {
                    (Aggregation::Count, _) | (_, None) => PaperFormat::Int,
                    (_, Some((_, ty))) => format::of_type(ty),
                });
                let write = |v: Dec| format::value(&v.to_string(), format, self.run.locale, money);
                match chart::draw(c, &marks, steps, format, &write, (x, y, e.w, e.h)) {
                    Ok(drawn) => items.extend(drawn),
                    Err(reason) => self.refuse(e, row, (x, y), reason, items),
                }
            }
            What::Barcode(b) => {
                let value = self.text(&b.value, &Font::default(), row, sheet);
                if value.is_empty() {
                    return;
                }
                let options = barcode::Options { qr: b.qr.unwrap_or_default(), pdf417: b.pdf417 };
                let placed = barcode::encode(b.kind, &value, options).map_err(|r| r.to_string()).and_then(|s| {
                    let p = s.fit(e.w, e.h, if b.readable { CODE_TEXT.1 } else { 0.0 }).ok_or("Too small for this barcode.")?;
                    Ok((s, p))
                });
                match placed {
                    Ok((s, p)) => {
                        let (dark, light) = (color(b.dark.as_ref(), BLACK), color(b.light.as_ref(), WHITE));
                        items.push(Item::Barcode { x, y, w: e.w, h: e.h, light, dark, bars: p.bars });
                        if let (Some(t), Some((middle, top))) = (s.text, p.text) {
                            let t = metrics::cut(&t, e.w, CODE_TEXT.0, false);
                            let w = metrics::width(&t, CODE_TEXT.0, false);
                            items.push(Item::Text { x: x + middle - w / 2.0, y: y + top + CODE_TEXT.0, w, size: CODE_TEXT.0, bold: false, color: dark, text: t });
                        }
                    }
                    Err(reason) => self.refuse(e, row, (x, y), reason, items),
                }
            }
        }
    }

    /// The reason stands where the barcode or the chart would, so no sheet has one that reads as something else.
    fn refuse(&mut self, e: &Element, row: Option<usize>, (x, y): (f64, f64), reason: String, items: &mut Vec<Item>) {
        let font = Font { size: 9.0, ..Font::default() };
        let leading = font.size * LEADING;
        for (n, l) in metrics::wrap(&reason, e.w, font.size, false).into_iter().enumerate().take((e.h / leading).max(1.0) as usize) {
            items.push(line_of(l, &font, x, y + n as f64 * leading, e.w, leading));
        }
        self.problem(e, row, reason);
    }

    /// A value. A number is never cut, since part of one reads as another: `###` says that its frame is too narrow.
    #[allow(clippy::too_many_arguments)]
    fn write_value(&mut self, e: &Element, text: String, format: PaperFormat, font: &Font, row: Option<usize>, (x, y): (f64, f64), items: &mut Vec<Item>) {
        let text = if font.upper { text.to_uppercase() } else { text };
        if text.is_empty() {
            return;
        }
        let shown = if format == PaperFormat::Text {
            self.cut(e, row, &text, font)
        } else if metrics::width(&text, font.size, font.bold) > e.w + 1e-6 {
            self.problem(e, row, "The value is wider than its frame.".into());
            "#".repeat(((e.w / metrics::width("#", font.size, font.bold)) as usize).max(1))
        } else {
            text
        };
        items.push(line_of(shown, font, x, y, e.w, e.h));
    }

    /// A line of text in its frame's width. One that is cut is a problem too: it may end in the digits that matter.
    fn cut(&mut self, e: &Element, row: Option<usize>, text: &str, font: &Font) -> String {
        let shown = metrics::cut(text, e.w, font.size, font.bold);
        if shown != text {
            self.problem(e, row, "The text is wider than its frame, so it is cut.".into());
        }
        shown
    }

    fn problem(&mut self, e: &Element, row: Option<usize>, message: String) {
        if !self.problems.iter().any(|p| p.element == e.id && p.message == message) {
            self.problems.push(Problem { row: row.map(|r| r + 1), element: e.id.clone(), message });
        }
    }
}

pub(super) fn color(c: Option<&Color>, or: Rgb) -> Rgb {
    c.map_or(or, |c| c.rgb().into())
}

/// A line of text in the middle of a frame's height.
pub(super) fn line_of(text: String, font: &Font, x: f64, y: f64, w: f64, h: f64) -> Item {
    let used = metrics::width(&text, font.size, font.bold);
    let x = match font.align {
        Align::Left => x,
        Align::Center => x + (w - used) / 2.0,
        Align::Right => x + w - used,
    };
    Item::Text { x, y: y + h / 2.0 + font.size * 0.35, w: used, size: font.size, bold: font.bold, color: color(font.color.as_ref(), NEAR_BLACK), text }
}
