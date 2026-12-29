// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Cross-filtering, brushing and slicers in the player (spec 117 §7.5, T24).
//!
//! The part keeps the page's **session**: the open selection and the slicers. They are never saved,
//! and they are reset when the page changes, except the slicers of the insight's own filters ([`crate::bar`]),
//! which are on every page and stay as the reader set them (spec 124 R16). Each gesture changes the session and answers what the
//! host does next:
//! - `requests`: the frame of every visual whose request changed, and only those (a visual on
//!   another query sends nothing). A request names the visual and carries the filters that reach it
//!   as field names and values ([`cobolt_insight::cross::reach`]); the Backend builds the statement,
//!   and the page never holds one (operator rule 2026-12-11, T39b).
//! - `chips`: the filter bar, one chip per selection or slicer, with a tooltip naming the source.
//! - `selection`: the selecting visual and its values, for its highlight (it keeps all its data).
//! - `toast`: how many visuals were updated.
//! - `clicked`: for a click (`select`), the visual, the field of its axis and the value, which a host
//!   reports as `onInsightVisualClick`; `null` for every other gesture.
//! - `trails`: the trail of every visual with levels; `moved`: the visual now at another level, whose last answer is of
//!   the one before.
//!
//! | Gesture | Call |
//! |---|---|
//! | Click a point, bar, slice or row; again to clear | `select {page, visual, value}` |
//! | Shift-click to add or remove | `select {…, "add": true}` |
//! | Click a row under another of a pivot table ([`cobolt_insight::pivot`]) | `select {…, "level": 1}`, from 0, the top |
//! | Click a value of a visual with a level below ([`cobolt_insight::drill`]) | the same `select`: it goes down |
//! | A level of the trail on the card | `rise {page, visual, to}`, the level from 0, the top |
//! | Drag across a line or area chart | `brush {page, visual, from, to, answer}` |
//! | A slicer of the filter bar | `slice {page, field, values}`, or `{…, from, to}` for a range (nothing: removed) |
//! | A chip's clear button | `clear {page, what}`: `selection`, a slicer's field, or `all` |
//!
//! Keyboard selection (arrows, Enter, Shift+arrows) is the host's: it makes the same calls.

use std::collections::{BTreeMap, BTreeSet};

use cobolt_insight::cross::{literal_for, ready, CrossFilter, Selection, Slicer};
use cobolt_insight::fields::PageField;
use cobolt_insight::model::{Page, View3d, Visual, VisualKind};
use cobolt_insight::pivot;
use cobolt_insight::player::{call_frame, Answered, PlayerDoc};
use cobolt_insight::sql::Literal;
use serde_json::{json, Value};

use crate::{escape, paper};

/// The page's filters while the viewer works: session state only.
#[derive(Clone, Debug, Default)]
pub struct Session {
    /// The page they belong to: another page starts with none.
    pub page: String,
    pub cross: Option<CrossFilter>,
    pub slicers: Vec<Slicer>,
    /// Where the reader turned each 3D chart to, by visual; it stays from page to page.
    pub views: BTreeMap<String, View3d>,
    /// The rows folded in each pivot table, by visual; they stay too ([`pivot::Seen::folded`]).
    pub folded: BTreeMap<String, BTreeSet<String>>,
    /// The reader's clock when the filters were last written: what *This month* is.
    pub now: String,
}

impl Session {
    /// What a reader starts with: the insight's filters at their defaults, on the day `now` begins with.
    pub fn start(doc: &PlayerDoc, now: &str) -> Session {
        Session { slicers: doc.starting_slicers(now), now: now.into(), ..Session::default() }
    }

    /// The filters of `page`: this session's when it is that page's, else those of the insight's own filters.
    pub fn filters(&self, doc: &PlayerDoc, page: &Page) -> (Vec<CrossFilter>, Vec<Slicer>) {
        if self.page == page.id {
            // The way down a visual narrows the others as a selection does.
            (doc.ways(page).into_iter().chain(self.cross.clone()).collect(), self.slicers.clone())
        } else {
            (Vec::new(), self.kept(doc))
        }
    }

    /// The reader goes to `page`: a selection and an ad-hoc slicer stay behind, the insight's own filters come along.
    pub fn visit(&mut self, doc: &PlayerDoc, page: &Page) {
        if self.page != page.id {
            *self = Session { page: page.id.clone(), slicers: self.kept(doc), cross: None, views: std::mem::take(&mut self.views), folded: std::mem::take(&mut self.folded), now: std::mem::take(&mut self.now) };
        }
    }

    /// The slicers that outlive a change of page.
    fn kept(&self, doc: &PlayerDoc) -> Vec<Slicer> {
        self.slicers.iter().filter(|s| doc.filter_on(&s.field).is_some()).cloned().collect()
    }

    /// The level of the pivot table `v` the reader selected values of.
    pub fn level(&self, v: &Visual) -> usize {
        self.cross.as_ref().filter(|c| c.visual == v.id).and_then(|c| pivot::level_of(v, &c.selection.field)).unwrap_or(0)
    }

    /// The highlight of `visual` on `page`: the values it selected, and whether they were brushed.
    pub fn highlight(&self, page: &Page, visual: &str) -> (Vec<String>, bool) {
        match &self.cross {
            Some(c) if self.page == page.id && c.visual == visual => (c.selection.values.iter().map(shown).collect(), c.selection.brushed),
            _ => (Vec::new(), false),
        }
    }
}

/// A value as the visuals key their marks.
pub fn shown(v: &Literal) -> String {
    match v {
        Literal::Text(s) | Literal::Number(s) => s.clone(),
    }
}

/// A cell of an answer as text: `None` for an empty one, which cannot be selected.
fn cell(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

/// What a gesture asks.
pub enum Gesture<'a> {
    Select { visual: &'a str, value: &'a Value, level: usize, add: bool },
    Brush { visual: &'a str, from: &'a Value, to: &'a Value, answer: &'a Answered },
    Slice { field: &'a str, values: &'a [Value], from: Option<&'a str>, to: Option<&'a str> },
    Rise { visual: &'a str, to: usize },
    Clear { what: &'a str },
}

/// What each visual of `page` sends under `session` (the filters that reach it, as JSON), or why it
/// cannot ask yet.
fn asks(doc: &PlayerDoc, page: &Page, session: &Session) -> BTreeMap<String, Result<String, String>> {
    let (cross, slicers) = session.filters(doc, page);
    let paper = page.paper.as_ref().map(|_| (paper::ROWS.to_owned(), Ok(paper::frame(doc, page, &slicers, "draft", 0).unwrap_or_default())));
    page.visuals
        .iter()
        .map(|v| {
            let sent = ready(v, doc.fields_of(v)).map(|()| doc.filters(v, &slicers, &cross).0.to_json()).map_err(|e| format!("{}: {}", v.title, e.message));
            (v.id.clone(), sent)
        })
        .chain(paper)
        .collect()
}

/// The request of every visual of `page` under `session`: its frame and the notes of the filters
/// that do not reach it, or why it cannot ask yet.
pub fn requests(doc: &PlayerDoc, page: &Page, session: &Session, version: &str, only: Option<&[String]>) -> Vec<Value> {
    let (cross, slicers) = session.filters(doc, page);
    page.visuals
        .iter()
        .filter(|v| only.is_none_or(|o| o.contains(&v.id)))
        .map(|v| match ready(v, doc.fields_of(v)) {
            Ok(()) => {
                let (sent, notes) = doc.filters(v, &slicers, &cross);
                json!({ "visual": v.id, "frame": call_frame(&doc.query_record(page, v, version, &sent)), "notes": notes })
            }
            Err(e) => json!({ "visual": v.id, "error": format!("{}: {}", v.title, e.message) }),
        })
        // A paper page asks step by step, from the first ([`crate::Player::paper`]).
        .chain(page.paper.iter().filter(|_| only.is_none_or(|o| o.iter().any(|id| id == paper::ROWS))).map(|_| json!({ "visual": paper::ROWS, "paper": true })))
        .collect()
}

/// The queries `page` reads.
pub fn queries(page: &Page) -> impl Iterator<Item = &str> {
    page.visuals.iter().map(|v| v.query.as_str()).chain(paper::query(page))
}

/// A field of `query`, by name.
fn field<'a>(doc: &'a PlayerDoc, query: &str, name: &str) -> Option<&'a PageField> {
    doc.fields.get(query)?.iter().find(|f| f.name == name)
}

/// The reader goes to `page`: every visual of another page is at its top when they come back ([`Session::visit`]).
pub fn visit(doc: &mut PlayerDoc, session: &mut Session, page: &str) -> Result<(), String> {
    let id = doc.page(page).map_err(|e| e.message)?.id.clone();
    if session.page != id {
        doc.climb();
    }
    session.visit(doc, doc.page(&id).map_err(|e| e.message)?);
    Ok(())
}

/// The trail of `v`, for its card: a button for each level the reader went through, with the value picked there, the level
/// shown, and the ones below. `None` for a visual with no levels.
pub fn trail(doc: &PlayerDoc, v: &Visual) -> Option<String> {
    let levels = v.levels();
    if levels.len() < 2 {
        return None;
    }
    let label = |name: &str| escape(field(doc, &v.query, name).map_or(name, |f| f.label.as_str()));
    let at = v.way().len();
    let step = |(i, name): (usize, &&str)| match v.way().get(i) {
        Some(value) => format!("<button type=\"button\" data-rise=\"{i}\">{}: {}</button>", label(name), escape(value)),
        None if i == at => format!("<b aria-current=\"step\">{}</b>", label(name)),
        None => format!("<span>{}</span>", label(name)),
    };
    Some(levels.iter().enumerate().map(step).collect::<Vec<_>>().join("<i aria-hidden=\"true\">›</i>"))
}

/// Apply `gesture` on `page` and answer what the host does next (see the module).
pub fn gesture(doc: &mut PlayerDoc, session: &mut Session, page: &str, version: &str, gesture: Gesture) -> Result<Value, String> {
    visit(doc, session, page)?;
    let page = doc.page(page).map_err(|e| e.message)?;
    let before = asks(doc, page, session);
    let mut next = session.clone();
    let visual_of = |id: &str| page.visuals.iter().find(|v| v.id == id).ok_or_else(|| format!("Page {} has no visual {id}.", page.id));
    // A click on a value: the visual, its axis's field and the value, for the host's `onInsightVisualClick`.
    let mut clicked = Value::Null;
    // The visuals that change their level, each with the values picked on the way there.
    let mut moved: Vec<(String, Vec<String>)> = Vec::new();
    match gesture {
        Gesture::Select { visual, value, level, add } => {
            let v = visual_of(visual)?;
            let dim = if v.kind == VisualKind::Pivot { pivot::rows_of(v).nth(level) } else { v.dim.as_deref() }.ok_or_else(|| format!("“{}” has no axis to select on.", v.title))?;
            let f = field(doc, &v.query, dim).ok_or_else(|| format!("“{}” reads {dim}, which its query does not have.", v.title))?;
            let lit = literal_for(f, &cell(value).ok_or("An empty value cannot be selected.")?);
            clicked = json!({ "visual": v.id, "field": f.name, "value": shown(&lit) });
            if v.goes_down() && !add {
                moved.push((v.id.clone(), v.way().iter().cloned().chain([shown(&lit)]).collect()));
            }
            // What this visual has selected by clicking (a brushed period or another visual's selection starts afresh).
            let mut values: Vec<Literal> = match &next.cross {
                Some(c) if c.visual == v.id && !c.selection.brushed && c.selection.field == f.name => c.selection.values.clone(),
                _ => Vec::new(),
            };
            if !moved.is_empty() {
                values.clear(); // what it had selected is a level above now
            } else if add {
                match values.iter().position(|x| *x == lit) {
                    Some(i) => {
                        values.remove(i);
                    }
                    None => values.push(lit),
                }
            } else if values == [lit.clone()] {
                values.clear(); // clicked again: cleared
            } else {
                values = vec![lit];
            }
            // Going down one visual leaves the selection of another.
            if moved.is_empty() || next.cross.as_ref().is_some_and(|c| c.visual == v.id) {
                next.cross = (!values.is_empty()).then(|| CrossFilter { visual: v.id.clone(), title: v.title.clone(), query: v.query.clone(), selection: Selection::points(f, values) });
            }
        }
        Gesture::Brush { visual, from, to, answer } => {
            let v = visual_of(visual)?;
            if !matches!(v.kind, VisualKind::Line | VisualKind::Area) {
                return Err(format!("“{}” cannot be brushed: brushing is for line and area charts. Click its points instead.", v.title));
            }
            let dim = v.dim.as_deref().ok_or_else(|| format!("“{}” has no axis to brush.", v.title))?;
            let f = field(doc, &v.query, dim).ok_or_else(|| format!("“{}” reads {dim}, which its query does not have.", v.title))?;
            let col = answer.columns.iter().position(|c| c.eq_ignore_ascii_case(dim)).ok_or_else(|| format!("The answer has no column {dim}."))?;
            let mut axis: Vec<Literal> = Vec::new();
            for row in &answer.rows {
                if let Some(t) = row.get(col).and_then(cell) {
                    let lit = literal_for(f, &t);
                    if !axis.contains(&lit) {
                        axis.push(lit);
                    }
                }
            }
            let end = |x: &Value| cell(x).map(|t| literal_for(f, &t)).ok_or("An empty value cannot be brushed.");
            let (a, b) = (end(from)?, end(to)?);
            let sel = Selection::brush(f, &axis, &a, &b).ok_or_else(|| format!("{} or {} is not on the axis of “{}”.", shown(&a), shown(&b), v.title))?;
            next.cross = Some(CrossFilter { visual: v.id.clone(), title: v.title.clone(), query: v.query.clone(), selection: sel });
        }
        Gesture::Slice { field: name, values, from, to } => {
            let texts: Vec<String> = values.iter().filter_map(cell).collect();
            // One of the insight's filters is on every page, whether or not a visual of this one has its field.
            let slicer = match doc.filter_on(name) {
                Some(filter) => doc.slicer(filter, &texts, from, to),
                None => {
                    let f = queries(page).find_map(|q| field(doc, q, name)).ok_or_else(|| format!("No query on this page has the field {name}."))?;
                    Slicer::on(f, &texts, from, to)
                }
            };
            next.slicers.retain(|s| s.field != name);
            next.slicers.extend(slicer);
        }
        Gesture::Rise { visual, to } => {
            let v = visual_of(visual)?;
            if to < v.way().len() {
                moved.push((v.id.clone(), v.way()[..to].to_vec()));
                next.cross = next.cross.filter(|c| c.visual != v.id);
            }
        }
        Gesture::Clear { what } => match what.trim() {
            "" | "selection" => next.cross = None,
            "all" => {
                next.cross = None;
                moved.extend(page.visuals.iter().filter(|v| !v.way().is_empty()).map(|v| (v.id.clone(), Vec::new())));
                next.slicers.clear();
            }
            name => {
                if !next.slicers.iter().any(|s| s.field == name) {
                    return Err(format!("There is no slicer on {name} to clear."));
                }
                next.slicers.retain(|s| s.field != name);
            }
        },
    }
    *session = next;
    let id = page.id.clone();
    for (visual, way) in &moved {
        doc.visual_mut(&id, visual).expect("a visual of the page").go(way.clone())?;
    }
    let page = doc.page(&id).map_err(|e| e.message)?;
    let after = asks(doc, page, session);
    let changed: Vec<String> = after.iter().filter(|(id, sent)| before.get(*id) != Some(*sent)).map(|(id, _)| id.clone()).collect();
    let sent = requests(doc, page, session, version, Some(&changed));
    let mut answer = answer_of(doc, session, page, sent);
    answer["clicked"] = clicked;
    answer["moved"] = moved.into_iter().map(|(v, _)| json!(v)).collect();
    Ok(answer)
}

/// The answer of a gesture: the chips, the selection, the requests, the trails and the toast.
fn answer_of(doc: &PlayerDoc, session: &Session, page: &Page, requests: Vec<Value>) -> Value {
    let mut chips: Vec<Value> = Vec::new();
    for v in page.visuals.iter().filter(|v| !v.way().is_empty()) {
        let said: Vec<String> = v.came_by().map(|(name, value)| format!("{} = {value}", field(doc, &v.query, name).map_or(name, |f| f.label.as_str()))).collect();
        chips.push(json!({
            "kind": "drill", "text": said.join(", "), "visual": v.id, "query": v.query,
            "tip": format!("Drilled down in “{}”; filters the visuals on query {}", v.title, v.query),
        }));
    }
    if let Some(c) = &session.cross {
        chips.push(json!({
            "kind": "selection", "text": c.selection.chip(), "visual": c.visual, "query": c.query,
            "tip": format!("Selected in “{}”; filters the visuals on query {}", c.title, c.query),
        }));
    }
    // The insight's own filters show what they keep in their control of the bar.
    for s in session.slicers.iter().filter(|s| doc.filter_on(&s.field).is_none()) {
        chips.push(json!({ "kind": "slicer", "field": s.field, "text": format!("{} = {}", s.label, s.kept()), "tip": "A slicer: filters every visual whose query has this field" }));
    }
    let selection = session.cross.as_ref().map_or(Value::Null, |c| {
        json!({ "visual": c.visual, "values": c.selection.values.iter().map(shown).collect::<Vec<_>>(), "brushed": c.selection.brushed })
    });
    let n = requests.len();
    let toast = match n {
        0 => Value::Null,
        1 => json!("1 visual updated"),
        n => json!(format!("{n} visuals updated")),
    };
    let trails: Vec<Value> = page.visuals.iter().filter_map(|v| Some(json!({ "visual": v.id, "html": trail(doc, v)? }))).collect();
    json!({ "chips": chips, "selection": selection, "requests": requests, "trails": trails, "toast": toast })
}
