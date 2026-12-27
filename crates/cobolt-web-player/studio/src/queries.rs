// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The Data card** of the Design step (spec 117 §4.2, R17; T34, T47; spec 118 T27; spec 124): the queries this insight
//! uses, each a card with what it reads and how many visuals read it, and under them the fields of the one chosen: its
//! dimensions and its measures. A click on a field chooses it for the visual being worked on, or takes it out; it can
//! be dragged to its well too. A query that no longer checks says why. A query is made and changed in the Queries step,
//! which the card leads to.
//!
//! An insight made on a semantic model keeps its queries and says how to move to the project's.

use cobolt_insight::fields::{FieldKind, QueryField};
use cobolt_insight::model::insight::Query;

use crate::design_texts::word;
use crate::doc::Doc;
use crate::format::Target;
use crate::texts::Texts;
use crate::{esc, icons};

/// The card's markup. `target` is the visual worked on ([`crate::format::target`]): its query is the one open, and its
/// fields are marked.
pub fn pane(doc: &Doc, target: Option<&Target>, t: &Texts) -> String {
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
    } else if doc.read_only.is_none() {
        out.push_str(&format!("<p class=\"empty\">{}</p>", esc(t.on_model)));
    }
    let mut below = String::new();
    let shown = target.map(|x| x.visual.query.as_str()).and_then(|id| doc.insight.queries.iter().find(|q| q.id == id)).or_else(|| doc.insight.queries.first()).map(|q| q.id.as_str());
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
                below = fields(doc, &q.name, f, target, t);
            }
            // On no model a query reads the project's queries: the first is the one to open.
            if let Some(name) = tables(q).first().filter(|_| doc.insight.model.is_none()) {
                below.push_str(&format!("<button type=\"button\" class=\"btn sm q-open\" data-open-query=\"{}\">{}</button>", esc(name), esc(t.open_query)));
            }
        }
        out.push_str("</li>");
    }
    out.push_str("</ul>");
    out.push_str(&below);
    if doc.insight.queries.is_empty() {
        out.push_str(&format!("<p class=\"empty\">{}</p>", esc(t.no_queries)));
    }
    out
}

/// The logical tables `q` reads, the first first, once each; none when it does not parse.
fn tables(q: &Query) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in q.dataset.iter().flat_map(|d| d.tables.iter()) {
        if !out.contains(&t.table) {
            out.push(t.table.clone());
        }
    }
    out
}

/// The fields of query `name`: its dimensions, then its measures with their aggregation, each with its data type. A key of its
/// logical table is marked as one. Each is a button, pressed and with a tick for its icon while the visual worked on holds it.
fn fields(doc: &Doc, name: &str, fields: &[QueryField], target: Option<&Target>, t: &Texts) -> String {
    let mut out = String::new();
    let off = doc.read_only.is_some();
    if !off {
        out.push_str(&format!("<p class=\"muted hint\">{}</p>", esc(word(t.code, "click_field"))));
    }
    for (measures, title) in [(false, "dims_of"), (true, "measures_of")] {
        let list: Vec<&QueryField> = fields.iter().filter(|f| f.is_measure() == measures).collect();
        if list.is_empty() {
            continue;
        }
        out.push_str(&format!("<div class=\"flds-h\"><h3>{}</h3><span>{}</span></div><ul class=\"flds\">", esc(&word(t.code, title).replacen("{}", name, 1)), esc(word(t.code, "data_type"))));
        for f in list {
            let key = doc.sources.iter().filter(|ds| ds.table.name == f.table).any(|ds| ds.table.keys.iter().any(|k| k == &f.column || k == &f.name));
            let (class, icon, kind, agg) = match f.kind {
                FieldKind::Measure(a) => ("meaf", "measure", t.measure, a.sql().to_ascii_lowercase()),
                FieldKind::Dimension if key => ("keyf", "key", t.key, String::new()),
                FieldKind::Dimension => ("dimf", "dim", t.dimension, String::new()),
            };
            let field = esc(&f.name);
            let used = target.is_some_and(|x| x.holds(&f.name));
            let ty = type_of(doc, f);
            out.push_str(&format!(
                "<li><button type=\"button\" class=\"fld {class}{}\" data-change=\"toggle\" data-value=\"{field}\" data-field=\"{field}\" data-kind=\"{}\" draggable=\"{}\" aria-pressed=\"{used}\" title=\"{}\"{}>{}<span class=\"fl\">{}</span><span class=\"agg\">{}</span><span class=\"ty\">{}</span></button>{}</li>",
                if used { " on" } else { "" },
                if measures { "measure" } else { "dim" },
                !off,
                esc(&format!("{kind} · {} · {ty}", f.name)),
                if off { " disabled" } else { "" },
                icons::icon(if used { "check" } else { icon }),
                esc(&f.label),
                esc(&agg),
                esc(&ty),
                crate::filters::funnel(doc, f, crate::filters::FilterTexts::of(t.code))
            ));
        }
        out.push_str("</ul>");
    }
    out
}

/// The type of `f` as its source declares it (`S9(7)V99`, `numeric(12,2)`), else its kind (`int`, `date`).
pub(crate) fn type_of(doc: &Doc, f: &QueryField) -> String {
    let tables = doc.sources.iter().map(|d| &d.table).chain(doc.queries.iter().map(|q| &q.table));
    let column = tables.filter(|t| t.name.eq_ignore_ascii_case(&f.table)).flat_map(|t| &t.columns).find(|c| c.name.eq_ignore_ascii_case(&f.column));
    column.map_or_else(|| f.ty.short().to_string(), |c| c.type_name())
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
