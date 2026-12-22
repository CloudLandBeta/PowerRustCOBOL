// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The Datasets pane** (spec 117 §4.2, R12, R17; T34, T47, T52): the insight's queries as datasets, each a card with
//! the logical tables it reads and how many visuals read it. A click opens the dataset in the inspector's Dataset
//! tab. The one shown there is open in the pane too, with its fields typed as a visual binds them: a dimension, a
//! measure with its aggregation, or a key the tables join on. A dataset that no longer checks says why. *New
//! dataset* starts one from a table of the project's data sources, with every field of it.
//!
//! The data sources themselves are kept in the IDE (its Data Sources): the pane lists only what the insight uses
//! (operator, 2026-12-13, T47).

use cobolt_insight::fields::{FieldKind, QueryField};
use cobolt_insight::model::insight::Query;

use crate::doc::Doc;
use crate::texts::Texts;
use crate::{esc, icons};

/// The pane's markup. `shown` is the query the inspector shows; with none, the first is open, as the Dataset tab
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
    if doc.insight.model.is_none() {
        // An insight on no model reads queries (spec 124 R5): they are made and used in step 2, not here.
        let st = crate::steps::StepTexts::of(t.code);
        if doc.insight.queries.is_empty() {
            out.push_str(&format!("<p class=\"empty\">{}</p>", esc(st.needs_query)));
        }
        if doc.read_only.is_none() {
            out.push_str(&format!("<button type=\"button\" class=\"btn ds-step\" data-mode=\"data\">+ {}</button>", esc(st.new_query)));
        }
    } else if doc.sources.is_empty() {
        out.push_str(&format!("<p class=\"empty\">{}</p>", esc(t.no_sources)));
    } else if doc.read_only.is_none() {
        out.push_str(&format!("<select class=\"ds-new\" data-role=\"new-dataset\" aria-label=\"{0}\"><option value=\"\">+ {0}</option>", esc(t.new_dataset)));
        for s in &doc.sources {
            out.push_str(&format!("<option value=\"{}\">{} · {}</option>", esc(&s.table.name), esc(&s.table.name), esc(&s.name)));
        }
        out.push_str("</select>");
    }
    let shown = shown.and_then(|id| doc.insight.queries.iter().find(|q| q.id == id)).or_else(|| doc.insight.queries.first()).map(|q| q.id.as_str());
    out.push_str("<ul class=\"qcards\">");
    for q in &doc.insight.queries {
        let open = shown == Some(q.id.as_str());
        let checked = catalog.as_ref().map(|c| doc.fields(q, c));
        let broken = checked.as_ref().and_then(|r| r.as_ref().err()).cloned();
        let meta = tables(q).join(", ");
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
            if let Some(Ok(f)) = &checked {
                out.push_str(&fields(doc, f, t));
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

/// The logical tables `q`'s dataset reads, the first first, once each; none without a dataset.
fn tables(q: &Query) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in q.dataset.iter().flat_map(|d| d.tables.iter()) {
        if !out.contains(&t.table) {
            out.push(t.table.clone());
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
