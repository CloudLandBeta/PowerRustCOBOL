// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The canvas** (spec 117 §4.2, R4; T35): the page as a published insight shows it, drawn by the player's
//! own `insight` part (T21–T24), which the Studio's server serves from the shipped player. The Studio hands
//! the part the draft as a player document (T21), and the part lays the page out, builds each visual's call
//! to `INSIGHT-SERVICE` and draws the answers; the page sends the calls through the Studio's server to the
//! IDE's development backend.
//!
//! A draft is often unfinished, so unlike Publish ([`PlayerDoc::freeze`]) one query that does not check
//! does not stop the page: it is given no fields, and each visual reading it shows why on its card.

use std::collections::BTreeMap;

use cobolt_insight::fields::query_fields;
use cobolt_insight::player::PlayerDoc;
use serde_json::{json, Value};

use crate::doc::Doc;
use crate::texts::Texts;

/// `{"doc", "broken", "pages", "empty"}`: the player document's text, the message of each visual whose
/// query does not check, the pages (id and name), and the pages with no visual.
pub fn document(doc: &Doc, t: &Texts) -> Result<Value, String> {
    let catalog = doc.catalog()?;
    let mut fields = BTreeMap::new();
    let mut bad: BTreeMap<&str, String> = BTreeMap::new();
    for q in &doc.insight.queries {
        match query_fields(q, &catalog) {
            Ok(f) => {
                fields.insert(q.id.clone(), f);
            }
            Err(e) => {
                fields.insert(q.id.clone(), Vec::new());
                bad.insert(&q.id, t.query_broken.replacen("{}", &q.name, 1).replacen("{}", &e.message, 1));
            }
        }
    }
    let mut broken = BTreeMap::new();
    for v in doc.insight.pages.iter().flat_map(|p| p.visuals.iter()) {
        if let Some(m) = bad.get(v.query.as_str()) {
            broken.insert(v.id.clone(), m.clone());
        } else if !fields.contains_key(&v.query) {
            fields.insert(v.query.clone(), Vec::new());
            broken.insert(v.id.clone(), t.query_broken.replacen("{}", &v.query, 1).replacen("{}", "—", 1));
        }
    }
    // The page's document: fields by name, label and type, never a query's text (T39b).
    let player = PlayerDoc::new(&doc.insight, &fields);
    let pages: Vec<Value> = doc.insight.pages.iter().map(|p| json!({"id": p.id, "name": p.name})).collect();
    let empty: Vec<&str> = doc.insight.pages.iter().filter(|p| p.visuals.is_empty()).map(|p| p.id.as_str()).collect();
    Ok(json!({ "doc": player.to_json(), "broken": broken, "pages": pages, "empty": empty }))
}
