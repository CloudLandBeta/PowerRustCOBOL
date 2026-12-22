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

use crate::cross::{reach, CrossFilter, FilterValues, Slicer};
use crate::fields::{query_fields, Catalog, PageField, QueryField};
use crate::model::{FilterKind, Insight, InsightFilter, Page, Theme, Visual};
use crate::service::{ValuesOf, VALUES_VISUAL};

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
    /// The filter bar's filters (spec 124 R16): each names a field, as the visuals do.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<InsightFilter>,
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
        PlayerDoc {
            format: PLAYER_FORMAT,
            insight: PlayerInsight {
                id: insight.id.clone(),
                name: insight.name.clone(),
                refresh: insight.refresh.clone(),
                pages: insight.pages.clone(),
                filters: insight.filters.clone(),
                theme: insight.theme.clone(),
            },
            fields: fields.iter().map(|(q, f)| (q.clone(), f.iter().map(QueryField::page_field).collect())).collect(),
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a player document is always JSON")
    }

    /// Read a document. One of another layout, or one whose visuals read a query it does not
    /// resolve, is refused.
    pub fn from_json(text: &str) -> Result<PlayerDoc, PlayerError> {
        let format = serde_json::from_str::<Value>(text).ok().and_then(|v| v.get("format").and_then(Value::as_u64));
        if let Some(f) = format.filter(|&f| f != u64::from(PLAYER_FORMAT)) {
            return Err(PlayerError::new(format!("The insight's document has format {f}; this player reads format {PLAYER_FORMAT}. Publish the insight again.")));
        }
        let doc: PlayerDoc = serde_json::from_str(text).map_err(|e| PlayerError::new(format!("The insight's document cannot be read: {e}")))?;
        for v in doc.insight.pages.iter().flat_map(|p| &p.visuals) {
            if !doc.fields.contains_key(&v.query) {
                return Err(PlayerError::new(format!("Visual {} reads the query {}, which the document does not carry. Publish the insight again.", v.id, v.query)));
            }
        }
        Ok(doc)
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

    /// The slicers the insight's filters start with (R16).
    pub fn starting_slicers(&self) -> Vec<Slicer> {
        self.insight.filters.iter().filter_map(|f| f.default.as_ref().and_then(|d| self.slicer(f, &d.values, d.from.as_deref(), d.to.as_deref()))).collect()
    }

    /// The `INSIGHT-QUERY` that asks the values `filter` offers (R12), one for each query with its field, so the list
    /// holds what every visual it reaches can show; none for a range or a period.
    pub fn values_records(&self, filter: &InsightFilter, version: &str) -> Vec<Value> {
        if filter.kind != FilterKind::Values {
            return Vec::new();
        }
        let has = |q: &&String| self.fields[*q].iter().any(|f| f.name == filter.field);
        self.fields
            .keys()
            .filter(has)
            .map(|q| {
                let text = serde_json::to_string(&ValuesOf { filter: filter.id.clone(), query: q.clone() }).expect("two ids are always JSON");
                json!({
                    "IQ-CONTRACT": QUERY_CONTRACT,
                    "IQ-INSIGHT": self.insight.id,
                    "IQ-VERSION": version,
                    "IQ-PAGE": "",
                    "IQ-VISUAL": VALUES_VISUAL,
                    "IQ-FILTERS-LEN": text.len(),
                    "IQ-FILTERS": text,
                })
            })
            .collect()
    }

    /// What `visual` sends of the session's slicers and selections: the ones that reach it, as
    /// values, and the notes of the ones that do not. Whether it can ask at all is
    /// [`crate::cross::ready`].
    pub fn filters(&self, visual: &Visual, slicers: &[Slicer], cross: &[CrossFilter]) -> (FilterValues, Vec<String>) {
        let fields = self.fields_of(visual);
        let reached = reach(visual, &|name| fields.iter().any(|f| f.name == name), slicers, cross);
        (FilterValues::of(&reached), reached.notes)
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
    /// What a licence asks to show beside the values (spec 118 T22).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub credits: Vec<String>,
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
        let (columns, rows, credits) = if body.is_empty() {
            (Vec::new(), Vec::new(), Vec::new())
        } else {
            let v: Value = serde_json::from_str(&body).map_err(|e| PlayerError::new(format!("IA-JSON is not JSON: {e}")))?;
            let columns = v["columns"].as_array().map(|c| c.iter().map(|n| n.as_str().unwrap_or_default().to_string()).collect()).unwrap_or_default();
            let rows = v["rows"].as_array().map(|r| r.iter().map(|row| row.as_array().cloned().unwrap_or_default()).collect()).unwrap_or_default();
            let credits = v["credits"].as_array().map(|c| c.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
            (columns, rows, credits)
        };
        Ok(Answered { status, truncated: text("IA-TRUNCATED") == "Y", message: text("IA-MESSAGE"), columns, rows, credits })
    }
}
