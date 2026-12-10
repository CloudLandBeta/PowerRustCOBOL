// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! What the player reads and sends (spec 117 T21).
//!
//! **The player's document** ([`PlayerDoc`], a version's `insight.json`) is the insight with each
//! query's fields already resolved (*proposed*, plan §9). The page builds every visual's statement
//! from it, as the Studio does, but never holds a data source: the fields carry logical tables,
//! aliases and columns only, so no physical table, column, connection or path reaches the browser
//! (A9).
//!
//! **What the page sends** is the statement [`crate::cross::plan`] builds, in an `INSIGHT-QUERY`
//! ([`PlayerDoc::query_record`]), in the frame every remote call of the player uses
//! ([`call_frame`]): `INSIGHT-SERVICE`, its one argument, and the `RETURNING` `INSIGHT-ANSWER` wanted.
//! [`Answered::read`] reads that answer back.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::cross::{plan, Filters, Planned};
use crate::fields::{query_fields, Catalog, QueryField};
use crate::model::{Insight, Page, Lang, Visual};
use crate::sql;

/// The version of [`PlayerDoc`]'s layout.
pub const PLAYER_FORMAT: u32 = 1;

/// The program every data request of the page calls.
pub const SERVICE: &str = "INSIGHT-SERVICE";

/// The contract of `INSIGHT-QUERY` the page fills (spec §7.2).
pub const QUERY_CONTRACT: u32 = 2;

/// The insight as the player reads it: the definition, and the fields of each of its queries.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerDoc {
    pub format: u32,
    pub insight: Insight,
    /// The fields of each query, by the query's id.
    pub fields: BTreeMap<String, Vec<QueryField>>,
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
        Ok(PlayerDoc { format: PLAYER_FORMAT, insight: insight.clone(), fields })
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a player document is always JSON")
    }

    /// Read a document. One of a later layout, or one whose visuals read a query it does not
    /// resolve, is refused.
    pub fn from_json(text: &str) -> Result<PlayerDoc, PlayerError> {
        let doc: PlayerDoc = serde_json::from_str(text).map_err(|e| PlayerError::new(format!("The insight's document cannot be read: {e}")))?;
        if doc.format != PLAYER_FORMAT {
            return Err(PlayerError::new(format!("The insight's document has format {}; this player reads format {PLAYER_FORMAT}. Publish the insight again.", doc.format)));
        }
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

    /// The statement `visual` sends under `filters` (the page's own filter is added here), and the
    /// notes of the filters that do not reach it.
    pub fn statement(&self, page: &Page, visual: &Visual, filters: &Filters) -> Result<Planned, PlayerError> {
        let query = self
            .insight
            .queries
            .iter()
            .find(|q| q.id == visual.query)
            .ok_or_else(|| PlayerError::new(format!("Visual {} reads the query {}, which the insight does not have.", visual.id, visual.query)))?;
        let parsed = sql::parse(&query.text, query.lang.into()).map_err(|r| PlayerError::new(format!("Query {}: {r}", query.id)))?;
        let fields = &self.fields[&visual.query];
        let filters = Filters { page: filters.page.or(page.filter.as_ref()), ..*filters };
        plan(visual, &parsed, fields, &filters).map_err(|e| PlayerError::new(format!("{}: {}", visual.title, e.message)))
    }

    /// The `INSIGHT-QUERY` for `sent`, the statement of `visual` on `page`, against `version`
    /// (`draft` or a version number).
    pub fn query_record(&self, page: &Page, visual: &Visual, version: &str, sent: &str) -> Value {
        let lang = self.insight.queries.iter().find(|q| q.id == visual.query).map_or(Lang::Sql, |q| q.lang);
        json!({
            "IQ-CONTRACT": QUERY_CONTRACT,
            "IQ-INSIGHT": self.insight.id,
            "IQ-VERSION": version,
            "IQ-PAGE": page.id,
            "IQ-VISUAL": visual.id,
            "IQ-LANG": match lang { Lang::Sql => "SQL", Lang::Partiql => "PARTIQL" },
            "IQ-TEXT-LEN": sent.len(),
            "IQ-TEXT": sent,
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
        let (columns, rows) = if body.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            let v: Value = serde_json::from_str(&body).map_err(|e| PlayerError::new(format!("IA-JSON is not JSON: {e}")))?;
            let columns = v["columns"].as_array().map(|c| c.iter().map(|n| n.as_str().unwrap_or_default().to_string()).collect()).unwrap_or_default();
            let rows = v["rows"].as_array().map(|r| r.iter().map(|row| row.as_array().cloned().unwrap_or_default()).collect()).unwrap_or_default();
            (columns, rows)
        };
        Ok(Answered { status, truncated: text("IA-TRUNCATED") == "Y", message: text("IA-MESSAGE"), columns, rows })
    }
}
