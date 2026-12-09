// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The checks of Open, the Code tab's Apply, Check and Publish (spec 117 §7.4): every query parses
//! and reads tables and columns of the project's data sources, every visual's query exists, and
//! every slot names a field of its query. Each problem is named by its path in the insight file,
//! for example `pages[1].visuals[0].measure: "nps" is not a field of its query (fields: month, …)`.

use std::collections::BTreeMap;
use std::fmt;

use crate::fields::{query_fields, Catalog, QueryField, Slot};
use crate::model::Insight;
use crate::sql;

/// One problem: where it is, and what is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub path: String,
    pub message: String,
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

fn issue(path: String, message: impl Into<String>) -> Issue {
    Issue { path, message: message.into() }
}

/// Every problem of `insight` against the project's data sources and model, in file order. An
/// empty list means it opens, checks and publishes.
pub fn validate(insight: &Insight, catalog: &Catalog) -> Vec<Issue> {
    let mut out = Vec::new();
    // The fields of each query that resolves; a query that does not is one problem, and its
    // visuals are not checked against it.
    let mut fields: BTreeMap<&str, Vec<QueryField>> = BTreeMap::new();
    let mut ids: BTreeMap<&str, usize> = BTreeMap::new();

    for (i, q) in insight.queries.iter().enumerate() {
        if let Some(first) = ids.get(q.id.as_str()) {
            out.push(issue(format!("queries[{i}].id"), format!("\"{}\" is the id of queries[{first}] too. Give each query its own id.", q.id)));
            continue;
        }
        ids.insert(q.id.as_str(), i);
        let parsed = match sql::parse(&q.text, q.lang.into()) {
            Ok(p) => p,
            Err(r) => {
                out.push(issue(format!("queries[{i}].text"), r.to_string()));
                continue;
            }
        };
        if !parsed.from.table.eq_ignore_ascii_case(&q.source) {
            out.push(issue(
                format!("queries[{i}].source"),
                format!("\"{}\" is not the table this query reads first ({}).", q.source, parsed.from.table),
            ));
        }
        match query_fields(q, catalog) {
            Ok(f) => {
                fields.insert(q.id.as_str(), f);
            }
            Err(e) => out.push(issue(format!("queries[{i}].text"), e.message)),
        }
    }

    for (p, page) in insight.pages.iter().enumerate() {
        for (v, visual) in page.visuals.iter().enumerate() {
            let at = format!("pages[{p}].visuals[{v}]");
            if !ids.contains_key(visual.query.as_str()) {
                let known: Vec<&str> = insight.queries.iter().map(|q| q.id.as_str()).collect();
                out.push(issue(
                    format!("{at}.query"),
                    format!("\"{}\" is not a query of this insight (queries: {}).", visual.query, known.join(", ")),
                ));
                continue;
            }
            let Some(available) = fields.get(visual.query.as_str()) else { continue };
            for slot in Slot::ALL {
                let Some(name) = slot.get(visual) else { continue };
                if !available.iter().any(|f| f.name == name) {
                    let names: Vec<&str> = available.iter().map(|f| f.name.as_str()).collect();
                    out.push(issue(
                        format!("{at}.{}", slot.key()),
                        format!("\"{name}\" is not a field of its query (fields: {}).", names.join(", ")),
                    ));
                }
            }
        }
    }
    out
}
