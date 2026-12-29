// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! What the player reads and sends (spec 117 T21; T39b).
//!
//! **The player's document** ([`PlayerDoc`], a version's `insight.json`) is what the page needs to
//! lay out and draw the insight, and nothing it would need to query: the pages, the visuals and
//! the theme, and the fields of each query as a [`PageField`] (a name, a label, a kind and a
//! type). No query's text, no table, alias or column, no data source and no model path reaches the
//! browser (A9; operator rule 2026-12-11, plan §9).
//!
//! **What the page sends** is a reference and values: an `INSIGHT-QUERY` of contract 3
//! ([`PlayerDoc::query_record`]) names the insight, the version, the page and the visual, and
//! carries the filters that reach the visual as field names and values ([`FilterValues`]). The
//! Backend builds the statement ([`crate::service`]). The record goes in the frame every remote
//! call of the player uses ([`call_frame`]): `INSIGHT-SERVICE`, its one argument, and the
//! `RETURNING` `INSIGHT-ANSWER` wanted. [`Answered::read`] reads that answer back.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::cross::{literal_for, reach, CrossFilter, FilterValues, Selection, Slicer};
use crate::fields::{query_fields, Catalog, PageField, QueryField};
use crate::model::{FilterKind, Insight, InsightFilter, Page, RowSource, Theme, Visual, VisualKind};
use crate::paper::Data;
use crate::parameters::{self, Given, Parameter};
use crate::exec::Bars;
use crate::service::{RowsOf, ValuesOf, ROWS_VISUAL, VALUES_VISUAL};

/// The version of [`PlayerDoc`]'s layout. 2 since T39b: no query text, fields without their
/// columns.
pub const PLAYER_FORMAT: u32 = 2;

/// The program every data request of the page calls.
pub const SERVICE: &str = "INSIGHT-SERVICE";

/// The contract of `INSIGHT-QUERY` the page fills (spec §7.2, amended by T39b).
pub const QUERY_CONTRACT: u32 = crate::service::QUERY_CONTRACT;

/// The insight as the page sees it: its id and name, how often it refreshes, its pages and its
/// theme. Its queries are known by id only, as the keys of [`PlayerDoc::fields`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerInsight {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh: Option<String>,
    pub pages: Vec<Page>,
    /// What its address may give it ([`crate::parameters`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<Parameter>,
    /// The page's filters (spec 124 R16): each names a field, as the visuals do.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<InsightFilter>,
    /// Where the page shows them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filters_at: Option<crate::model::insight::FiltersAt>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pictures: crate::model::Pictures,
    /// The areas its map visuals draw, by the name each gives.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub maps: crate::maps::Areas,
    /// The Backend keeps notes for this version ([`crate::notes`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notes: bool,
    /// The Backend takes questions in words for this version ([`crate::ask`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ask: bool,
    /// The formats its readers may save a page's data in ([`crate::export`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub export: Vec<String>,
    /// Its readers may change the theme it is seen in ([`crate::look::Dress`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub change_theme: bool,
    #[serde(default)]
    pub theme: Theme,
}

/// The insight as the player reads it: the pages and theme, and the fields of each of its queries.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerDoc {
    pub format: u32,
    pub insight: PlayerInsight,
    /// The fields of each query, by the query's id.
    pub fields: BTreeMap<String, Vec<PageField>>,
    /// What this view of it was given for its parameters ([`PlayerDoc::give`]): not a part of the document.
    #[serde(skip)]
    pub given: Given,
}

/// Why the player cannot read a document or build a request. The message says what is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerError {
    pub message: String,
}

impl PlayerError {
    fn new(message: impl Into<String>) -> Self {
        PlayerError { message: message.into() }
    }
}

impl fmt::Display for PlayerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for PlayerError {}

fn known_format(doc: &Value) -> Result<(), PlayerError> {
    match doc.get("format").and_then(Value::as_u64).filter(|&f| f != u64::from(PLAYER_FORMAT)) {
        Some(f) => Err(PlayerError::new(format!("The insight's document has format {f}; this player reads format {PLAYER_FORMAT}. Publish the insight again."))),
        None => Ok(()),
    }
}

/// An insight's name and its pages (id and name), for a host that shows its page in a frame. The page's own part reads
/// and checks the rest: a host that read it all too would carry that reader in every web application's first download.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outline {
    pub name: String,
    pub pages: Vec<(String, String)>,
    /// It takes questions in words.
    pub ask: bool,
}

impl Outline {
    pub fn from_json(text: &[u8]) -> Result<Outline, PlayerError> {
        let unread = |why: String| PlayerError::new(format!("The insight's document cannot be read: {why}"));
        let doc: Value = serde_json::from_slice(text).map_err(|e| unread(e.to_string()))?;
        known_format(&doc)?;
        let text = |v: &Value, key: &str| v[key].as_str().map(str::to_owned).ok_or_else(|| unread(format!("no {key} where one belongs")));
        let insight = &doc["insight"];
        let pages = insight["pages"].as_array().ok_or_else(|| unread("no pages".into()))?;
        Ok(Outline { name: text(insight, "name")?, pages: pages.iter().map(|p| Ok((text(p, "id")?, text(p, "name")?))).collect::<Result<_, _>>()?, ask: insight["ask"] == true })
    }
}

impl PlayerDoc {
    /// The document of `insight`, its queries resolved against the project's data sources and model.
    pub fn freeze(insight: &Insight, catalog: &Catalog) -> Result<PlayerDoc, PlayerError> {
        let mut fields = BTreeMap::new();
        for q in &insight.queries {
            let f = query_fields(q, catalog).map_err(|e| PlayerError::new(format!("Query {}: {}", q.id, e.message)))?;
            fields.insert(q.id.clone(), f);
        }
        Ok(PlayerDoc::new(insight, &fields))
    }

    /// The document of `insight` whose queries have the fields `fields` (by query id): what the
    /// page may see of them, and of the insight.
    pub fn new(insight: &Insight, fields: &BTreeMap<String, Vec<QueryField>>) -> PlayerDoc {
        let mut doc = PlayerDoc {
            format: PLAYER_FORMAT,
            insight: PlayerInsight {
                id: insight.id.clone(),
                name: insight.name.clone(),
                refresh: insight.refresh.clone(),
                pages: insight.pages.clone(),
                parameters: insight.parameters.clone(),
                filters: insight.filters.clone(),
                filters_at: insight.filters_at,
                pictures: insight.pictures.clone(),
                maps: crate::maps::drawn(insight),
                notes: insight.notes,
                ask: insight.ask,
                export: insight.export.clone(),
                change_theme: insight.change_theme,
                theme: insight.theme.clone(),
            },
            fields: fields.iter().map(|(q, f)| (q.clone(), f.iter().map(QueryField::page_field).collect())).collect(),
            given: Given::new(),
        };
        doc.give_maps();
        doc
    }

    /// Each map visual the area it draws. One the document does not carry says so where it would be drawn.
    fn give_maps(&mut self) {
        let maps: BTreeMap<&String, std::sync::Arc<crate::maps::Area>> = self.insight.maps.iter().map(|(k, a)| (k, a.clone().into())).collect();
        for v in self.insight.pages.iter_mut().flat_map(|p| &mut p.visuals).filter(|v| v.kind == VisualKind::Map) {
            v.drawn_on = maps.get(&crate::maps::key_of(v).to_string()).cloned();
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a player document is always JSON")
    }

    /// Read a document. One of another layout, or one whose visuals read a query it does not
    /// resolve, is refused.
    pub fn from_json(text: &str) -> Result<PlayerDoc, PlayerError> {
        known_format(&serde_json::from_str(text).unwrap_or_default())?;
        let mut doc: PlayerDoc = serde_json::from_str(text).map_err(|e| PlayerError::new(format!("The insight's document cannot be read: {e}")))?;
        for v in doc.insight.pages.iter().flat_map(|p| &p.visuals) {
            if !doc.fields.contains_key(&v.query) {
                return Err(PlayerError::new(format!("Visual {} reads the query {}, which the document does not carry. Publish the insight again.", v.id, v.query)));
            }
        }
        for p in &doc.insight.pages {
            if let Some(RowSource::Query(q)) = p.paper.as_ref().map(|x| &x.rows).filter(|r| !matches!(r, RowSource::Query(q) if doc.fields.contains_key(q))) {
                return Err(PlayerError::new(format!("The page {} prints the query {q}, which the document does not carry. Publish the insight again.", p.id)));
            }
        }
        doc.give_maps();
        Ok(doc)
    }

    /// Take what the address gives the insight's parameters: its filters start with it, and every request sends it. Answers
    /// what does not fit, a sentence for each; such a parameter keeps its default.
    pub fn give(&mut self, given: &Given) -> Vec<String> {
        let (taken, problems) = parameters::read(&self.insight.parameters, given);
        self.given = taken;
        problems
    }

    /// The page `id`, or the first page when `id` is empty.
    pub fn page(&self, id: &str) -> Result<&Page, PlayerError> {
        let pages = &self.insight.pages;
        let found = if id.trim().is_empty() { pages.first() } else { pages.iter().find(|p| p.id == id.trim()) };
        found.ok_or_else(|| {
            let known: Vec<&str> = pages.iter().map(|p| p.id.as_str()).collect();
            PlayerError::new(format!("The insight has no page {} (its pages: {}).", id.trim(), known.join(", ")))
        })
    }

    /// The fields of the query `visual` reads.
    pub fn fields_of(&self, visual: &Visual) -> &[PageField] {
        self.fields.get(&visual.query).map(Vec::as_slice).unwrap_or_default()
    }

    /// The filter of the filter bar on `field`, if the insight has one.
    pub fn filter_on(&self, field: &str) -> Option<&InsightFilter> {
        self.insight.filters.iter().find(|f| f.field == field)
    }

    /// The field `name` as the first query that has it knows it.
    pub fn field_named(&self, name: &str) -> Option<&PageField> {
        self.fields.values().flatten().find(|f| f.name == name)
    }

    /// The slicer `filter` makes with these values or ends, labelled as the filter is; `None` for none, which keeps
    /// every row.
    pub fn slicer(&self, filter: &InsightFilter, values: &[String], from: Option<&str>, to: Option<&str>) -> Option<Slicer> {
        Some(Slicer { label: filter.label.clone(), ..Slicer::on(self.field_named(&filter.field)?, values, from, to)? })
    }

    /// The slicers the insight's filters start with (R16) on the day `now` begins with (`YYYY-MM-DD…`).
    pub fn starting_slicers(&self, now: &str) -> Vec<Slicer> {
        let start = |f: &InsightFilter| {
            if let Some((values, from, to)) = parameters::start_of(f, &self.insight.parameters, &self.given) {
                return self.slicer(f, &values, from.as_deref(), to.as_deref());
            }
            let d = f.default.as_ref()?;
            let (from, to) = d.ends(now);
            self.slicer(f, &d.values, from.as_deref(), to.as_deref())
        };
        self.insight.filters.iter().filter_map(start).collect()
    }

    /// The queries that have the field of `filter`.
    pub fn queries_with(&self, filter: &InsightFilter) -> Vec<&str> {
        self.fields.iter().filter(|(_, f)| f.iter().any(|f| f.name == filter.field)).map(|(q, _)| q.as_str()).collect()
    }

    /// The `INSIGHT-QUERY` that asks the values `filter` offers (R12), one for each query with its field, so the list
    /// holds what every visual it reaches can show; for a range, its lowest and highest; none for a period.
    pub fn values_records(&self, filter: &InsightFilter, version: &str) -> Vec<Value> {
        if filter.kind == FilterKind::Period {
            return Vec::new();
        }
        self.queries_with(filter).into_iter().map(|q| self.values_record(filter, q, Vec::new(), None, version)).collect()
    }

    /// The one that asks how many rows each value of the list `filter` has under the reader's other filters, or each of
    /// the `bars` of a range. None for a list without other filters, when the values' own answer counts every row, and
    /// none where several queries have the field: their rows are not the same things, so the filter says no number.
    pub fn counts_record(&self, filter: &InsightFilter, others: &[Slicer], bars: Option<Bars>, version: &str) -> Option<Value> {
        let [query] = self.queries_with(filter)[..] else { return None };
        let asks = match filter.kind {
            FilterKind::Values => bars.is_none() && !others.is_empty(),
            FilterKind::Range => bars.is_some(),
            FilterKind::Period => false,
        };
        let slicers = others.iter().map(crate::cross::SlicerValues::of).collect();
        asks.then(|| self.values_record(filter, query, slicers, bars, version))
    }

    fn values_record(&self, filter: &InsightFilter, query: &str, slicers: Vec<crate::cross::SlicerValues>, bars: Option<Bars>, version: &str) -> Value {
        let text = serde_json::to_string(&ValuesOf { filter: filter.id.clone(), query: query.into(), slicers, bars, params: self.given.clone() }).expect("ids and values are always JSON");
        json!({
            "IQ-CONTRACT": QUERY_CONTRACT,
            "IQ-INSIGHT": self.insight.id,
            "IQ-VERSION": version,
            "IQ-PAGE": "",
            "IQ-VISUAL": VALUES_VISUAL,
            "IQ-FILTERS-LEN": text.len(),
            "IQ-FILTERS": text,
        })
    }

    /// What `visual` sends of the session's slicers and selections: the ones that reach it, as
    /// values, and the notes of the ones that do not. Whether it can ask at all is
    /// [`crate::cross::ready`].
    pub fn filters(&self, visual: &Visual, slicers: &[Slicer], cross: &[CrossFilter]) -> (FilterValues, Vec<String>) {
        let fields = self.fields_of(visual);
        let reached = reach(visual, &|name| fields.iter().any(|f| f.name == name), slicers, cross);
        (FilterValues { params: self.given.clone(), path: visual.way().to_vec(), ..FilterValues::of(&reached) }, reached.notes)
    }

    /// The `INSIGHT-QUERY` (contract 3) for `visual` on `page` against `version` (`draft` or a
    /// version number), with the filters that reach it.
    pub fn query_record(&self, page: &Page, visual: &Visual, version: &str, filters: &FilterValues) -> Value {
        let text = if filters.is_empty() { String::new() } else { filters.to_json() };
        json!({
            "IQ-CONTRACT": QUERY_CONTRACT,
            "IQ-INSIGHT": self.insight.id,
            "IQ-VERSION": version,
            "IQ-PAGE": page.id,
            "IQ-VISUAL": visual.id,
            "IQ-FILTERS-LEN": text.len(),
            "IQ-FILTERS": text,
        })
    }
}

impl PlayerDoc {
    /// The `INSIGHT-QUERY` that asks the insight's notes, or changes one ([`crate::notes`]).
    pub fn notes_record(&self, version: &str, ask: &crate::notes::NotesAsk) -> Value {
        let text = ask.to_json();
        json!({
            "IQ-CONTRACT": QUERY_CONTRACT,
            "IQ-INSIGHT": self.insight.id,
            "IQ-VERSION": version,
            "IQ-PAGE": "",
            "IQ-VISUAL": crate::notes::NOTES_VISUAL,
            "IQ-FILTERS-LEN": text.len(),
            "IQ-FILTERS": text,
        })
    }

    /// The `INSIGHT-QUERY` that asks `question` in words, on the page `page` ([`crate::ask`]).
    pub fn ask_record(&self, page: &str, version: &str, question: &str) -> Value {
        self.record_of(page, version, crate::ask::ASK_VISUAL, json!({ "question": question }).to_string())
    }

    /// The `INSIGHT-QUERY` that asks the rows of an asked visual.
    pub fn asked_record(&self, page: &str, version: &str, asked: &crate::ask::AskedOf) -> Value {
        self.record_of(page, version, crate::ask::ASKED_VISUAL, asked.to_json())
    }

    fn record_of(&self, page: &str, version: &str, visual: &str, body: String) -> Value {
        json!({
            "IQ-CONTRACT": QUERY_CONTRACT,
            "IQ-INSIGHT": self.insight.id,
            "IQ-VERSION": version,
            "IQ-PAGE": page,
            "IQ-VISUAL": visual,
            "IQ-FILTERS-LEN": body.len(),
            "IQ-FILTERS": body,
        })
    }

    /// The `INSIGHT-QUERY` that asks a paper page's rows from the row `from` on, with the slicers on a field of its
    /// query; `None` for a page whose rows are in the insight ([`PlayerDoc::inline_rows`]) and one that is not paper.
    pub fn rows_record(&self, page: &Page, version: &str, slicers: &[Slicer], from: usize) -> Option<Value> {
        let RowSource::Query(query) = &page.paper.as_ref()?.rows else { return None };
        let has = |s: &&Slicer| self.fields.get(query).is_some_and(|f| f.iter().any(|f| f.name == s.field));
        let reached = crate::cross::Reach { slicers: slicers.iter().filter(has).collect(), cross: Vec::new(), notes: Vec::new() };
        let text = serde_json::to_string(&RowsOf { slicers: FilterValues::of(&reached).slicers, from, params: self.given.clone() }).expect("a rows request is always JSON");
        Some(json!({
            "IQ-CONTRACT": QUERY_CONTRACT,
            "IQ-INSIGHT": self.insight.id,
            "IQ-VERSION": version,
            "IQ-PAGE": page.id,
            "IQ-VISUAL": ROWS_VISUAL,
            "IQ-FILTERS-LEN": text.len(),
            "IQ-FILTERS": text,
        }))
    }

    /// The slicers a form or a page names, typed by the fields of the page's queries; one on a field the insight does not
    /// have is left out.
    pub fn slicers_of(&self, asked: &[crate::cross::SlicerValues]) -> Vec<Slicer> {
        let field = |name: &str| self.fields.values().flatten().find(|f| f.name == name);
        // Labelled as the filter bar does, for one of the insight's filters.
        let named = |s: Slicer| Slicer { label: self.filter_on(&s.field).map_or(s.label, |f| f.label.clone()), ..s };
        asked.iter().filter_map(|s| Slicer::on(field(&s.field)?, &s.values, s.from.as_deref(), s.to.as_deref()).map(named)).collect()
    }

    /// The visual `id` of `page`, for its reader to go down or up its levels.
    pub fn visual_mut(&mut self, page: &str, id: &str) -> Option<&mut Visual> {
        self.insight.pages.iter_mut().find(|p| p.id == page)?.visuals.iter_mut().find(|v| v.id == id)
    }

    /// Every visual back at its top level.
    pub fn climb(&mut self) {
        for v in self.insight.pages.iter_mut().flat_map(|p| &mut p.visuals).filter(|v| !v.way().is_empty()) {
            v.go(Vec::new()).expect("the top is always there");
        }
    }

    /// What the visuals of `page` whose reader went down narrow the others to ([`crate::drill::ways`]).
    pub fn ways(&self, page: &Page) -> Vec<CrossFilter> {
        crate::drill::ways(page, |v| self.fields_of(v))
    }

    /// The selections a request of `page` names, typed by the axis of the visual each was made in; one of a visual the page
    /// does not have is left out.
    pub fn selections_of(&self, page: &Page, asked: &[crate::cross::SelectionValues]) -> Vec<CrossFilter> {
        let of = |s: &crate::cross::SelectionValues| {
            let v = page.visuals.iter().find(|v| v.id == s.visual)?;
            let f = self.fields_of(v).iter().find(|f| f.name == s.field)?;
            let selection = Selection { brushed: s.brushed, ..Selection::points(f, s.values.iter().map(|t| literal_for(f, t)).collect()) };
            Some(CrossFilter { visual: v.id.clone(), title: v.title.clone(), query: v.query.clone(), selection })
        };
        asked.iter().filter_map(of).collect()
    }

    /// All the rows of a paper page, as its host reads them: each part asked with `ask`, which is given an
    /// `INSIGHT-QUERY` and answers the `INSIGHT-ANSWER`, or the rows kept in the insight.
    pub fn read_rows(&self, page: &Page, version: &str, slicers: &[Slicer], ask: &mut dyn FnMut(&Value) -> Result<Value, String>) -> Result<PageParts, String> {
        let Some(paper) = &page.paper else { return Err(format!("The page {} is not a paper report page.", page.name)) };
        let mut parts = PageParts::default();
        if let Some(rows) = self.inline_rows(page) {
            parts.data = rows;
            return Ok(parts);
        }
        let fields = match &paper.rows {
            RowSource::Query(q) => self.fields.get(q).map(Vec::as_slice).unwrap_or_default(),
            RowSource::Inline(_) => &[],
        };
        let mut from = 0;
        while let Some(record) = self.rows_record(page, version, slicers, from) {
            let answer = Answered::read(&ask(&record)?).map_err(|e| e.message)?;
            match parts.add(answer, fields).map_err(|e| e.message)? {
                Next::Ask(next) => from = next,
                Next::Done => break,
            }
        }
        Ok(parts)
    }

    /// The rows a paper page keeps in the insight.
    pub fn inline_rows(&self, page: &Page) -> Option<Data> {
        match &page.paper.as_ref()?.rows {
            RowSource::Inline(rows) => Some(Data::inline(rows)),
            RowSource::Query(_) => None,
        }
    }
}

/// A paper page's rows as their parts arrive ([`ROWS_VISUAL`]).
#[derive(Clone, Debug, Default)]
pub struct PageParts {
    pub data: Data,
    pub user: String,
    pub access: String,
    pub credits: Vec<String>,
    digest: String,
    restarts: usize,
}

/// What to do after a part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Ask the rows from this one on.
    Ask(usize),
    Done,
}

impl PageParts {
    /// Rows that changed while they were read are asked again from the first one, this many times.
    const RESTARTS: usize = 3;

    /// Adds one part, whose fields have the types of `fields`. Parts of two different answers are never joined.
    pub fn add(&mut self, part: Answered, fields: &[PageField]) -> Result<Next, PlayerError> {
        match part.status.as_str() {
            "00" | "10" => {}
            "20" => {
                *self = PageParts { access: part.message, ..PageParts::default() };
                return Ok(Next::Done);
            }
            _ => return Err(PlayerError::new(part.message)),
        }
        let Some(all) = part.page else {
            return Err(PlayerError::new("This Backend does not answer the rows of a paper report page. Update it to this version."));
        };
        if self.data.rows.is_empty() {
            let ty = |c: &String| fields.iter().find(|f| f.name == *c).map_or(crate::model::ColumnType::Text, |f| f.ty);
            self.data.fields = part.columns.iter().map(|c| (c.clone(), ty(c))).collect();
            self.digest.clone_from(&all.digest);
        } else if self.digest != all.digest {
            if self.restarts == Self::RESTARTS {
                return Err(PlayerError::new("The rows of this page change faster than they can be read. Try again."));
            }
            *self = PageParts { restarts: self.restarts + 1, ..PageParts::default() };
            return Ok(Next::Ask(0));
        }
        let before = self.data.rows.len();
        self.data.rows.extend(part.rows.iter().map(|r| {
            r.iter()
                .map(|v| match v {
                    Value::Null => None,
                    Value::String(s) => Some(s.clone()),
                    other => Some(other.to_string()),
                })
                .collect::<Vec<_>>()
        }));
        (self.user, self.access, self.credits) = (all.user, all.access, part.credits);
        let have = self.data.rows.len();
        if have >= all.total {
            Ok(Next::Done)
        } else if have == before {
            Err(PlayerError::new(format!("The Backend answered {have} of the page's {} rows and no more.", all.total)))
        } else {
            Ok(Next::Ask(have))
        }
    }
}

/// What a part of a paper page's rows says of them all ([`crate::exec::PageRows`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AllRows {
    pub total: usize,
    pub digest: String,
    pub user: String,
    pub access: String,
}

/// The frame of a call to `INSIGHT-SERVICE` with `record` (an `INSIGHT-QUERY`): the shape of every
/// remote call the player and the generated module send (`cobolt-wire`).
pub fn call_frame(record: &Value) -> String {
    json!({ "program": SERVICE, "args": [{ "mode": "value", "json": record }], "returning": true }).to_string()
}

/// An `INSIGHT-ANSWER`, read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Answered {
    /// `00` rows, `10` rows left out, `20` no rows, `90` refused or failed.
    pub status: String,
    pub truncated: bool,
    pub message: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
    /// A pivot table's totals ([`crate::pivot`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub totals: Vec<crate::pivot::Totals<Value>>,
    /// What a licence asks to show beside the values (spec 118 T22).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub credits: Vec<String>,
    /// Set in a part of a paper page's rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<AllRows>,
}

impl Answered {
    /// Read the `RETURNING` group of a call to `INSIGHT-SERVICE`.
    pub fn read(answer: &Value) -> Result<Answered, PlayerError> {
        let text = |f: &str| answer.get(f).and_then(Value::as_str).unwrap_or_default().trim_end().to_string();
        let status = text("IA-STATUS");
        if status.is_empty() {
            return Err(PlayerError::new("The answer is not an INSIGHT-ANSWER: it has no IA-STATUS."));
        }
        let body = text("IA-JSON");
        let (columns, rows, totals, credits, page) = if body.is_empty() {
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), None)
        } else {
            let v: Value = serde_json::from_str(&body).map_err(|e| PlayerError::new(format!("IA-JSON is not JSON: {e}")))?;
            let columns = v["columns"].as_array().map(|c| c.iter().map(|n| n.as_str().unwrap_or_default().to_string()).collect()).unwrap_or_default();
            let rows = v["rows"].as_array().map(|r| r.iter().map(|row| row.as_array().cloned().unwrap_or_default()).collect()).unwrap_or_default();
            let totals = v.get("totals").and_then(|t| serde_json::from_value(t.clone()).ok()).unwrap_or_default();
            let credits = v["credits"].as_array().map(|c| c.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
            let page = v.get("total").and_then(|_| serde_json::from_value(v.clone()).ok());
            (columns, rows, totals, credits, page)
        };
        Ok(Answered { status, truncated: text("IA-TRUNCATED") == "Y", message: text("IA-MESSAGE"), columns, rows, totals, credits, page })
    }
}
