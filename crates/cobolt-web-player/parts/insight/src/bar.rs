// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The filter bar: the insight's own filters, as controls the reader sets (spec 124 T7, R12, R16).
//!
//! A filter is a slicer of the session ([`crate::cross`]) that the insight's author chose: it starts with its default,
//! it is on every page, and it stays set when the reader changes page. Its control is one of:
//! - a **list of values**, opened to tick some. The values are asked of the Backend when the list is opened
//!   ([`offer`]), through each query that has the field and under the reader's policies, and kept once answered
//!   ([`offered`]). The page never lists them from the rows it has drawn;
//! - a **range** of numbers or a **period** of days, with two ends, either of which may be left open.
//!
//! The part writes the markup; the host puts it in the page and turns its events into `slice` and `clear`:
//!
//! | In the markup | The host does |
//! |---|---|
//! | `[data-filter][data-field][data-kind]` | the box of one filter |
//! | `details > summary` clicked while closed | sends the frames of `offer {filter}`, then `offered {filter, answers}` |
//! | `input[type=checkbox]` changed | `slice {field, values}` with every ticked value |
//! | `input[data-end]` changed | `slice {field, from, to}` |
//! | `button[data-clear]` clicked | `clear {what: field}` |
//! | `[data-at]` | the same control's name in the next markup, to give the keyboard back to it |

use std::collections::BTreeMap;

use cobolt_insight::model::{ColumnType, FilterKind, InsightFilter, Page};
use cobolt_insight::player::{call_frame, Answered, PlayerDoc};
use serde_json::Value;

use crate::cross::{shown, Session};
use crate::escape;

/// The bar's words. A host in another language sends its own; what it leaves out is in English.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Words {
    /// A filter that keeps every row.
    pub all: String,
    pub from: String,
    pub to: String,
    /// `Clear {}`: `{}` is the filter's label.
    pub clear: String,
    /// The list is being asked.
    pub asking: String,
    /// The list came back empty.
    pub no_values: String,
    /// The list was cut at the Backend's limit.
    pub more: String,
    /// No visual of the page has the field.
    pub nowhere: String,
}

impl Default for Words {
    fn default() -> Self {
        Words {
            all: "All".into(),
            from: "From".into(),
            to: "To".into(),
            clear: "Clear {}".into(),
            asking: "Reading the values…".into(),
            no_values: "No values.".into(),
            more: "The list is longer than what is shown.".into(),
            nowhere: "No visual on this page has this field.".into(),
        }
    }
}

/// The values a filter's queries answered.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offered {
    pub values: Vec<String>,
    /// Some rows were left out.
    pub cut: bool,
    /// Why a query answered none, as the Backend said it.
    pub problem: Option<String>,
}

/// The frames that ask what `filter` offers: one for each query with its field.
pub fn offer(doc: &PlayerDoc, filter: &str, version: &str) -> Result<Vec<String>, String> {
    Ok(doc.values_records(named(doc, filter)?, version).iter().map(call_frame).collect())
}

/// What `filter` offers, from its queries' answers: each value once, numbers by value and the rest by text.
pub fn offered(doc: &PlayerDoc, filter: &str, answers: &[Answered]) -> Result<Offered, String> {
    let filter = named(doc, filter)?;
    let numeric = doc.field_named(&filter.field).is_some_and(|f| matches!(f.ty, ColumnType::Integer | ColumnType::Decimal));
    let mut out = Offered::default();
    for a in answers {
        if a.status == "90" {
            out.problem.get_or_insert_with(|| a.message.clone());
            continue;
        }
        out.cut |= a.truncated || a.status == "10";
        for row in &a.rows {
            let text = match row.first() {
                Some(Value::String(s)) => s.trim_end().to_string(),
                None | Some(Value::Null) => continue,
                Some(other) => other.to_string(),
            };
            if !text.is_empty() && !out.values.contains(&text) {
                out.values.push(text);
            }
        }
    }
    sort(&mut out.values, numeric);
    Ok(out)
}

fn sort(values: &mut [String], numeric: bool) {
    let number = |s: &str| s.parse::<f64>().ok().filter(|_| numeric);
    values.sort_by(|a, b| match (number(a), number(b)) {
        (Some(x), Some(y)) => x.total_cmp(&y),
        _ => a.cmp(b),
    });
}

fn named<'a>(doc: &'a PlayerDoc, id: &str) -> Result<&'a InsightFilter, String> {
    doc.insight.filters.iter().find(|f| f.id == id).ok_or_else(|| format!("The insight has no filter {id}."))
}

/// The bar of `page`: every filter of the insight, in its order; empty for an insight without one.
pub fn markup(doc: &PlayerDoc, session: &Session, page: &Page, offers: &BTreeMap<String, Offered>, w: &Words) -> String {
    doc.insight.filters.iter().map(|f| control(doc, session, page, offers.get(&f.id), f, w)).collect()
}

fn control(doc: &PlayerDoc, session: &Session, page: &Page, offers: Option<&Offered>, f: &InsightFilter, w: &Words) -> String {
    let set = session.slicers.iter().find(|s| s.field == f.field);
    let kind = f.kind.name();
    let (id, label) = (escape(&f.id), escape(&f.label));
    let nowhere = !crate::cross::queries(page).any(|q| doc.fields.get(q).is_some_and(|x| x.iter().any(|x| x.name == f.field)));
    let mut out = format!(
        "<div class=\"pr-insight-filter{}{}\" data-filter=\"{id}\" data-field=\"{}\" data-kind=\"{kind}\"{}>",
        if set.is_some() { " pr-insight-set" } else { "" },
        if nowhere { " pr-insight-nowhere" } else { "" },
        escape(&f.field),
        if nowhere { format!(" title=\"{}\"", escape(&w.nowhere)) } else { String::new() }
    );
    if f.kind == FilterKind::Values {
        let ticked: Vec<String> = set.map(|s| s.values.iter().map(shown).collect()).unwrap_or_default();
        let now = if ticked.is_empty() { w.all.clone() } else { ticked.join(", ") };
        out.push_str(&format!(
            "<details><summary data-at=\"{id}\"><b>{label}</b> <span title=\"{0}\">{0}</span></summary><div class=\"pr-insight-offer\" role=\"group\" aria-label=\"{label}\">",
            escape(&now)
        ));
        // What is ticked stays in the list whatever the Backend offers, so it can be unticked.
        let mut values = offers.map(|o| o.values.clone()).unwrap_or_default();
        let missing: Vec<String> = ticked.iter().filter(|t| !values.contains(t)).cloned().collect();
        values.splice(0..0, missing);
        for v in &values {
            let text = escape(v);
            out.push_str(&format!(
                "<label><input type=\"checkbox\" value=\"{text}\" data-at=\"{id}={text}\"{}>{text}</label>",
                if ticked.contains(v) { " checked" } else { "" }
            ));
        }
        let say = match offers {
            None => Some(&w.asking),
            Some(Offered { problem: Some(p), .. }) => Some(p),
            Some(o) if o.cut => Some(&w.more),
            Some(_) if values.is_empty() => Some(&w.no_values),
            Some(_) => None,
        };
        if let Some(s) = say {
            out.push_str(&format!("<p>{}</p>", escape(s)));
        }
        out.push_str("</div></details>");
    } else {
        let input = if f.kind == FilterKind::Period { "type=\"date\"" } else { "type=\"number\" step=\"any\"" };
        out.push_str(&format!("<b>{label}</b>"));
        for (end, word, now) in [("from", &w.from, set.and_then(|s| s.from.as_ref())), ("to", &w.to, set.and_then(|s| s.to.as_ref()))] {
            out.push_str(&format!(
                "<label><span>{}</span><input {input} data-end=\"{end}\" data-at=\"{id}:{end}\" aria-label=\"{label}: {}\" value=\"{}\"></label>",
                escape(word),
                escape(word),
                escape(&now.map(shown).unwrap_or_default())
            ));
        }
    }
    if set.is_some() {
        out.push_str(&format!("<button type=\"button\" data-clear=\"{}\" aria-label=\"{1}\" title=\"{1}\">×</button>", escape(&f.field), escape(&w.clear.replace("{}", &f.label))));
    }
    out.push_str("</div>");
    out
}
