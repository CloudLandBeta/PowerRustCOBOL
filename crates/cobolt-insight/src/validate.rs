// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The checks of Open, the Code tab's Apply, Check and Publish (spec 117 §7.4): every query parses
//! and reads tables and columns of the project's data sources, every visual's query exists, and
//! every slot names a field of its query, a measure where the slot is added up. Each problem is named by its path in the insight file,
//! for example `pages[1].visuals[0].measure: "nps" is not a field of its query (fields: month, …)`.

use std::collections::BTreeMap;
use std::fmt;

use crate::fields::{query_fields, Catalog, QueryField, Slot};
use crate::model::Insight;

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
        let at = if q.dataset.is_some() { "dataset" } else { "text" };
        let parsed = match q.parsed() {
            Ok(p) => p,
            Err(r) => {
                out.push(issue(format!("queries[{i}].{at}"), r));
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
            Err(e) => out.push(issue(format!("queries[{i}].{at}"), e.message)),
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
                match available.iter().find(|f| f.name == name) {
                    None => {
                        let names: Vec<&str> = available.iter().map(|f| f.name.as_str()).collect();
                        out.push(issue(
                            format!("{at}.{}", slot.key()),
                            format!("\"{name}\" is not a field of its query (fields: {}).", names.join(", ")),
                        ));
                    }
                    // A measure slot is added up (§7.4), so it takes a measure, or a dimension it counts (T54).
                    Some(f) if slot.wants_measure() && crate::fields::added_up(f.kind, visual.agg.get(slot.key()).copied()).is_none() => {
                        let measures: Vec<&str> = available.iter().filter(|f| f.is_measure()).map(|f| f.name.as_str()).collect();
                        out.push(issue(
                            format!("{at}.{}", slot.key()),
                            format!(
                                "\"{name}\" is a dimension; this slot is added up, so it takes a measure (measures: {}), or counts the dimension (\"agg\": {{\"{}\": \"count\"}}).",
                                measures.join(", "),
                                slot.key()
                            ),
                        ));
                    }
                    Some(_) => {}
                }
            }
            // T53: an aggregation is chosen for a measure slot that holds a field.
            for key in visual.agg.keys() {
                match Slot::from_key(key) {
                    Some(slot) if slot.wants_measure() && slot.get(visual).is_some() => {}
                    Some(slot) if slot.wants_measure() => out.push(issue(format!("{at}.agg.{key}"), format!("The {key} slot holds no field to add up."))),
                    _ => out.push(issue(format!("{at}.agg.{key}"), "An aggregation is chosen for a measure slot: measure, measure2 or measure3.".to_string())),
                }
            }
            // A caption names the field of a slot that has an aggregation, once.
            for (key, caption) in &visual.captions {
                if !visual.agg.contains_key(key) {
                    out.push(issue(format!("{at}.captions.{key}"), format!("A caption is kept only beside an aggregation: the {key} slot has none in \"agg\".")));
                } else if caption.matches("{}").count() != 1 {
                    out.push(issue(format!("{at}.captions.{key}"), "A caption holds {} once, where the field's label goes (\"Average of {}\").".to_string()));
                }
            }
        }
    }
    out
}

/// The warnings Publish lists but does not stop on (spec §4.4): each card whose custom ink reads below
/// 4.5:1 on its card, with the ratio. An Auto ink never does.
pub fn contrast_warnings(insight: &Insight) -> Vec<Issue> {
    use crate::contrast;
    let mut out = Vec::new();
    let theme = contrast::card_colors(&insight.theme, None);
    if theme.flagged() {
        out.push(issue("theme".into(), format!("The text color on the cards is hard to read: {}.", contrast::describe(theme.ratio))));
    }
    for (pi, page) in insight.pages.iter().enumerate() {
        for (vi, v) in page.visuals.iter().enumerate() {
            let Some(style) = v.style.as_ref().filter(|s| s.bg.is_some() || s.ink.is_some()) else { continue };
            let c = contrast::card_colors(&insight.theme, Some(style));
            if c.flagged() && c != theme {
                out.push(issue(format!("pages[{pi}].visuals[{vi}] ({})", v.id), format!("The text color on this card is hard to read: {}.", contrast::describe(c.ratio))));
            }
        }
    }
    out
}
