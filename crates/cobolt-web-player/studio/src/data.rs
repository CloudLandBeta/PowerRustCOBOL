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
use cobolt_insight::model::SourceKind;
use cobolt_insight::sql;

use crate::doc::Doc;
use crate::{esc, icons};
use crate::texts::Texts;

/// The pane's markup: each source a card (its logical table, its name, its kind and where it reads, *Default* on the
/// first), its fields typed (a dimension, a measure with its aggregation, a key the other tables join on), then
/// the insight's queries (T45: the prototype's layout).
pub fn pane(doc: &Doc, t: &Texts) -> String {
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
    for (i, ds) in doc.sources.iter().enumerate() {
        let (kind, badge) = match ds.kind {
            SourceKind::Sql => (t.src_sql.replacen("{}", ds.connection.as_deref().unwrap_or("—"), 1), "SQL"),
            SourceKind::Indexed => (t.src_indexed.replacen("{}", ds.cidx.as_deref().unwrap_or("—"), 1), "ISAM"),
            SourceKind::Csv => (t.src_csv.replacen("{}", ds.path.as_deref().unwrap_or("—"), 1), "CSV"),
        };
        let badge = if i == 0 { format!("<span class=\"badge def\">{}</span>", esc(t.default_source)) } else { format!("<span class=\"badge\">{badge}</span>") };
        out.push_str(&format!(
            "<details class=\"src\"{}><summary class=\"src-hd\">{}<span class=\"src-t\"><b>{}</b><small>{} · {}</small></span>{badge}</summary>",
            if i == 0 { " open" } else { "" },
            icons::icon("data"),
            esc(&ds.table.name),
            esc(&ds.name),
            esc(&kind)
        ));
        let fields = catalog.as_ref().ok_or_else(String::new).and_then(|c| {
            let q = sql::parse(&default_query_text(ds), ds.lang().into()).map_err(|e| e.to_string())?;
            resolve(&q, c).map_err(|e| e.message)
        });
        match fields {
            Ok(fields) => {
                out.push_str("<ul class=\"flds\">");
                for f in fields {
                    let key = ds.table.keys.iter().any(|k| k == &f.column || k == &f.name);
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
            }
            Err(e) if !e.is_empty() => out.push_str(&format!("<p class=\"problem\">{}</p>", esc(&e))),
            Err(_) => {}
        }
        out.push_str("</details>");
    }
    out.push_str(&format!("<h4 class=\"cap\">{}</h4><ul class=\"queries\">", esc(t.queries_here)));
    for q in &doc.insight.queries {
        let n = doc.visuals_of(&q.id).len();
        out.push_str(&format!(
            "<li><button type=\"button\" class=\"query\" data-query=\"{}\">{}{}</button> <span class=\"muted\">{}</span></li>",
            esc(&q.id),
            icons::icon("query"),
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
