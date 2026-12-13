// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The Queries pane** (spec 117 §4.2, R12, R17; T34, T47): the insight's queries, each a card with the logical
//! tables it reads and how many visuals read it. A click opens the query in the inspector's Query tab. The query
//! shown there is open in the pane too, with its fields typed as a visual binds them: a dimension, a measure with
//! its aggregation, or a key the tables join on. A query that no longer checks says why.
//!
//! The data sources themselves are kept in the IDE (its Data Sources): the pane lists only what the insight uses
//! (operator, 2026-12-13, T47).

use cobolt_insight::fields::{FieldKind, QueryField};
use cobolt_insight::model::insight::{Lang, Query};
use cobolt_insight::sql;

use crate::doc::Doc;
use crate::query::diagnose;
use crate::texts::Texts;
use crate::{esc, icons};

/// The pane's markup. `shown` is the query the inspector shows; with none, the first is open, as the Query tab
/// shows the first.
pub fn pane(doc: &Doc, shown: Option<&str>, t: &Texts) -> String {
    let mut out = String::new();
    for p in &doc.problems {
        out.push_str(&format!("<p class=\"problem\">{}</p>", esc(p)));
    }
    let catalog = match doc.catalog() {
        Ok(c) => Some(c),
        Err(e) => {
            out.push_str(&format!("<p class=\"problem\">{}</p>", esc(&e)));
            None
        }
    };
    if doc.sources.is_empty() {
        out.push_str(&format!("<p class=\"empty\">{}</p>", esc(t.no_sources)));
    }
    let shown = shown.and_then(|id| doc.insight.queries.iter().find(|q| q.id == id)).or_else(|| doc.insight.queries.first()).map(|q| q.id.as_str());
    out.push_str("<ul class=\"qcards\">");
    for q in &doc.insight.queries {
        let open = shown == Some(q.id.as_str());
        let checked = catalog.as_ref().map(|c| diagnose(&q.text, q.lang, c).0);
        let broken = checked.as_ref().filter(|d| !d.ok).map(|d| crate::query::diagnosis_text(d, t));
        let lang = match q.lang {
            Lang::Sql => "SQL",
            Lang::Partiql => "PartiQL",
        };
        let reads = tables(q);
        let meta = if reads.is_empty() { lang.to_string() } else { format!("{lang} · {}", reads.join(", ")) };
        out.push_str(&format!(
            "<li class=\"qcard{}{}\"><button type=\"button\" class=\"query\" data-query=\"{}\" aria-pressed=\"{open}\" title=\"{}\">{}<span class=\"q-m\" aria-hidden=\"true\">{}</span><span class=\"q-t\"><b>{}</b><small title=\"{}\">{}</small></span><span class=\"badge\">{}</span></button>",
            if open { " on" } else { "" },
            if broken.is_some() { " bad" } else { "" },
            esc(&q.id),
            esc(&format!("{} — {}", q.name, broken.as_deref().unwrap_or(&meta))),
            icons::icon("query"),
            esc(&monogram(&q.name)),
            esc(&q.name),
            esc(broken.as_deref().unwrap_or(&meta)),
            esc(broken.as_deref().unwrap_or(&meta)),
            esc(&t.used_by(doc.visuals_of(&q.id).len()))
        ));
        if open {
            if let Some(d) = checked.as_ref().filter(|d| d.ok) {
                out.push_str(&fields(doc, &d.fields, t));
            }
        }
        out.push_str("</li>");
    }
    out.push_str("</ul>");
    if doc.insight.queries.is_empty() {
        out.push_str(&format!("<p class=\"empty\">{}</p>", esc(t.no_queries)));
    }
    out
}

/// The logical tables `q` reads, FROM first, then each JOIN's, once each; none when its text does not parse.
fn tables(q: &Query) -> Vec<String> {
    let Ok(parsed) = sql::parse(&q.text, q.lang.into()) else { return Vec::new() };
    let mut out = vec![parsed.from.table.clone()];
    for j in &parsed.joins {
        if !out.contains(&j.table.table) {
            out.push(j.table.table.clone());
        }
    }
    out
}

/// A query's fields, each with its kind: a key of its logical table, a measure with its aggregation, or a dimension.
fn fields(doc: &Doc, fields: &[QueryField], t: &Texts) -> String {
    let mut out = String::from("<ul class=\"flds\">");
    for f in fields {
        let key = doc.sources.iter().filter(|ds| ds.table.name == f.table).any(|ds| ds.table.keys.iter().any(|k| k == &f.column || k == &f.name));
        let (class, icon, kind, agg) = match f.kind {
            _ if key => ("keyf", "key", t.key, String::new()),
            FieldKind::Measure(a) => ("meaf", "measure", t.measure, a.sql().to_ascii_lowercase()),
            FieldKind::Dimension => ("dimf", "dim", t.dimension, String::new()),
        };
        out.push_str(&format!(
            "<li class=\"fld {class}\" title=\"{}\">{}<span class=\"fl\">{}</span><span class=\"agg\">{}</span></li>",
            esc(&format!("{kind} · {}", f.name)),
            icons::icon(icon),
            esc(&f.label),
            esc(&agg)
        ));
    }
    out.push_str("</ul>");
    out
}


/// The two letters that stand for a query on the folded rail (T48): the first letters of its first two words
/// (*Sales (all sources)* → `SA`, *LEDGER-PG* → `LP`), or the first two of a one-word name.
pub fn monogram(name: &str) -> String {
    let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let letters: String = match words.as_slice() {
        [] => "?".to_string(),
        [one] => one.chars().take(2).collect(),
        [a, b, ..] => a.chars().take(1).chain(b.chars().take(1)).collect(),
    };
    letters.to_uppercase()
}
