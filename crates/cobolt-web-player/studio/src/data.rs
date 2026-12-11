// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The Data pane** (spec 117 §4.2, R12, R17; T34): each data source as its logical table with its fields,
//! the first marked *Default* (new visuals read it, §7.4), then the queries of this insight and how many
//! visuals use each. A field is listed as a query would read it (its label and whether it is a measure),
//! resolved by `cobolt-insight` from the source's default query.

use cobolt_insight::fields::{default_query_text, resolve, FieldKind};
use cobolt_insight::sql;

use crate::doc::Doc;
use crate::esc;
use crate::texts::Texts;

/// The pane's markup.
pub fn pane(doc: &Doc, t: &Texts) -> String {
    let mut out = String::new();
    out.push_str(&format!("<h2>{}</h2>", esc(t.data)));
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
    for (i, ds) in doc.sources.iter().enumerate() {
        out.push_str(&format!(
            "<details class=\"source\" open><summary><span class=\"table\">{}</span> <span class=\"muted\">{}</span>{}</summary>",
            esc(&ds.table.name),
            esc(&ds.name),
            if i == 0 { format!(" <span class=\"badge\">{}</span>", esc(t.default_source)) } else { String::new() }
        ));
        let fields = catalog.as_ref().ok_or_else(String::new).and_then(|c| {
            let q = sql::parse(&default_query_text(ds), ds.lang().into()).map_err(|e| e.to_string())?;
            resolve(&q, c).map_err(|e| e.message)
        });
        match fields {
            Ok(fields) => {
                out.push_str("<ul class=\"fields\">");
                for f in fields {
                    let (class, mark) = match f.kind {
                        FieldKind::Measure(_) => ("measure", "Σ"),
                        FieldKind::Dimension => ("dimension", "▦"),
                    };
                    let kind = if f.is_measure() { t.measure } else { t.dimension };
                    out.push_str(&format!(
                        "<li class=\"field {class}\" title=\"{}\"><span aria-hidden=\"true\">{mark}</span> {}</li>",
                        esc(&format!("{kind} · {}", f.name)),
                        esc(&f.label)
                    ));
                }
                out.push_str("</ul>");
            }
            Err(e) if !e.is_empty() => out.push_str(&format!("<p class=\"problem\">{}</p>", esc(&e))),
            Err(_) => {}
        }
        out.push_str("</details>");
    }
    out.push_str(&format!("<h3>{}</h3><ul class=\"queries\">", esc(t.queries_here)));
    for q in &doc.insight.queries {
        let n = doc.visuals_of(&q.id).len();
        out.push_str(&format!(
            "<li><button type=\"button\" class=\"query\" data-query=\"{}\">{}</button> <span class=\"muted\">{}</span></li>",
            esc(&q.id),
            esc(&q.name),
            esc(&t.used_by(n))
        ));
    }
    if doc.insight.queries.is_empty() {
        out.push_str(&format!("<li class=\"empty\">{}</li>", esc(t.no_queries)));
    }
    out.push_str("</ul>");
    out
}
