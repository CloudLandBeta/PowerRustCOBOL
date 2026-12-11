// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The Query tab** (spec 117 §7.4, R12, R17; T34): a query's text, checked as it is typed with the grammar's
//! own messages (T9: the line and column, and what to write), its fields, and for a visual that reads it the
//! three statements the developer needs to trust what runs:
//!
//! 1. **Sent**: what the page sends for the visual (`cross`, T12), with no selection or slicer;
//! 2. **Run with the policies**: what INSIGHT-SERVICE runs once it has checked it against the query and
//!    added the model's row and column policies and the row cap (`service`, T12), for the developer
//!    ([`developer`]: an Owner in the IDE, §4.3, so every row a policy allows to everyone, `all_rows`);
//! 3. **Plan**: what each data program `DS-<source>` is asked for (`exec`, T13).
//!
//! The text is changed through the draft API (T33): *Apply* is enabled only while the text checks.

use cobolt_insight::cross::{self, Filters};
use cobolt_insight::exec;
use cobolt_insight::fields::{resolve, Catalog, FieldKind, QueryField};
use cobolt_insight::model::insight::Lang;
use cobolt_insight::service::{self, Identity, Outcome};
use cobolt_insight::sql::{self, Query};
use serde::Serialize;

use crate::doc::Doc;
use crate::esc;
use crate::texts::Texts;

/// The developer in the Studio (§4.3: an Owner in the IDE): each row policy's claim set to its value
/// for every row, where the model gives one. A policy with none still applies, as it would to anyone
/// without the claim; *Viewing as* another identity comes later.
pub fn developer(doc: &Doc) -> Identity {
    let mut id = Identity::default();
    for p in doc.model.iter().flat_map(|m| m.row_policies.iter()) {
        if let Some(all) = &p.all_rows {
            id.claims.entry(p.claim.clone()).or_default().push(all.clone());
        }
    }
    id
}

/// What the check of a query's text says.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Diagnosis {
    pub ok: bool,
    /// The grammar's or the catalog's message; empty when it checks.
    pub message: String,
    /// Where, for a grammar refusal (1-based); 0 when the message is about the whole query.
    pub line: u32,
    pub column: u32,
    pub fields: Vec<QueryField>,
}

/// Checks `text` in `lang` against the catalog: the grammar (T9), then the logical tables and fields (T11).
pub fn diagnose(text: &str, lang: Lang, catalog: &Catalog) -> (Diagnosis, Option<Query>) {
    let parsed = match sql::parse(text, lang.into()) {
        Ok(q) => q,
        Err(r) => return (Diagnosis { ok: false, message: r.message, line: r.line, column: r.column, fields: Vec::new() }, None),
    };
    match resolve(&parsed, catalog) {
        Ok(fields) => (Diagnosis { ok: true, message: String::new(), line: 0, column: 0, fields }, Some(parsed)),
        Err(e) => (Diagnosis { ok: false, message: e.message, line: 0, column: 0, fields: Vec::new() }, None),
    }
}

/// The message as the tab shows it: *Line 2, column 7: …*.
pub fn diagnosis_text(d: &Diagnosis, t: &Texts) -> String {
    if d.ok {
        t.query_ok.replacen("{}", &d.fields.len().to_string(), 1)
    } else if d.line > 0 {
        t.at_line.replacen("{}", &d.line.to_string(), 1).replacen("{}", &d.column.to_string(), 1).replacen("{}", &d.message, 1)
    } else {
        d.message.clone()
    }
}

fn chips(fields: &[QueryField], t: &Texts) -> String {
    let mut out = String::from("<div class=\"chips\">");
    for f in fields {
        let (class, kind) = match f.kind {
            FieldKind::Measure(_) => ("measure", t.measure),
            FieldKind::Dimension => ("dimension", t.dimension),
        };
        out.push_str(&format!("<span class=\"chip {class}\" title=\"{}\">{}</span>", esc(&format!("{kind} · {}", f.name)), esc(&f.label)));
    }
    out.push_str("</div>");
    out
}

/// The three statements for `visual` over `query`.
fn statements(doc: &Doc, catalog: &Catalog, query: &Query, fields: &[QueryField], visual_id: Option<&str>, query_id: &str, t: &Texts) -> String {
    let visuals = doc.visuals_of(query_id);
    let Some(visual) = visual_id.and_then(|id| visuals.iter().find(|v| v.id == id)).or_else(|| visuals.first()) else {
        return format!("<p class=\"muted\">{}</p>", esc(t.no_visual_reads));
    };
    let mut out = format!("<p class=\"muted\">{}</p>", esc(&t.for_visual.replacen("{}", &visual.title, 1)));
    let section = |title: &str, body: &str, notes: &[String]| {
        let mut s = format!("<h3>{}</h3><pre class=\"sql\">{}</pre>", esc(title), esc(body));
        for n in notes {
            s.push_str(&format!("<p class=\"note\">-- {}</p>", esc(n)));
        }
        s
    };
    let planned = match cross::plan(visual, query, fields, &Filters::default()) {
        Ok(p) => p,
        Err(e) => {
            out.push_str(&format!("<p class=\"problem\">{}</p>", esc(&e.message)));
            return out;
        }
    };
    out.push_str(&section(t.sent, &planned.sent.to_string(), &planned.notes));
    out.push_str(&format!("<p class=\"muted\">{}</p>", esc(t.as_developer)));
    match service::run(&planned.sent, query, catalog, &developer(doc), doc.max_rows) {
        Err(e) => out.push_str(&format!("<p class=\"problem\">{}</p>", esc(&e.message))),
        Ok(Outcome::NoRows { reason }) => out.push_str(&format!("<h3>{}</h3><p class=\"note\">{}</p>", esc(t.secured), esc(&reason))),
        Ok(Outcome::Run { statement, notes, restricted }) => {
            let mut notes = notes;
            notes.extend(restricted.iter().map(|(f, how)| format!("{f}: {how:?}")));
            out.push_str(&section(t.secured, &statement.to_string(), &notes));
            match exec::plan(&statement, catalog) {
                Ok(plan) => {
                    let mut text = String::new();
                    for r in &plan.requests {
                        text.push_str(&format!("DS-{}  {} AS {}\n  {}\n", r.source, r.table, r.alias, r.fields.join(", ")));
                        for f in &r.filters {
                            text.push_str(&format!("  WHERE {} {} {}\n", f.field, f.op(), f.values.join(", ")));
                        }
                        if let Some(n) = r.limit {
                            text.push_str(&format!("  LIMIT {n}\n"));
                        }
                    }
                    out.push_str(&section(t.plan, text.trim_end(), &[]));
                }
                Err(e) => out.push_str(&format!("<p class=\"problem\">{}</p>", esc(&e.message))),
            }
        }
    }
    out
}

/// The tab's markup for query `query_id` (the first query when it is not found), with `text` in the editor
/// when the developer is typing one, else the query's own; for `visual_id`, or the first visual reading it.
pub fn tab(doc: &Doc, query_id: Option<&str>, text: Option<&str>, visual_id: Option<&str>, t: &Texts) -> String {
    let Some(q) = query_id.and_then(|id| doc.insight.queries.iter().find(|q| q.id == id)).or_else(|| doc.insight.queries.first()) else {
        return format!("<p class=\"empty\">{}</p>", esc(t.no_queries));
    };
    let mut out = String::from("<div class=\"query-head\"><label>");
    out.push_str(&esc(t.query));
    out.push_str(" <select data-role=\"query\">");
    for other in &doc.insight.queries {
        out.push_str(&format!("<option value=\"{}\"{}>{}</option>", esc(&other.id), if other.id == q.id { " selected" } else { "" }, esc(&other.name)));
    }
    out.push_str(&format!("</select></label> <span class=\"muted\">{}</span></div>", esc(match q.lang {
        Lang::Sql => "SQL",
        Lang::Partiql => "PartiQL",
    })));
    let text = text.unwrap_or(&q.text);
    let catalog = match doc.catalog() {
        Ok(c) => c,
        Err(e) => return out + &format!("<p class=\"problem\">{}</p>", esc(&e)),
    };
    let (d, parsed) = diagnose(text, q.lang, &catalog);
    let readonly = if doc.read_only.is_some() { " readonly" } else { "" };
    out.push_str(&format!(
        "<textarea class=\"sql\" data-query=\"{}\" spellcheck=\"false\" rows=\"8\" aria-label=\"{}\"{readonly}>{}</textarea>",
        esc(&q.id),
        esc(t.query),
        esc(text)
    ));
    out.push_str(&format!("<p class=\"diag {}\" role=\"status\">{}</p>", if d.ok { "ok" } else { "bad" }, esc(&diagnosis_text(&d, t))));
    if doc.read_only.is_none() {
        let changed = text != q.text;
        out.push_str(&format!(
            "<p><button type=\"button\" data-action=\"apply\"{}>{}</button></p>",
            if d.ok && changed { "" } else { " disabled" },
            esc(t.apply)
        ));
    }
    // The fields and statements are those of the query as saved: a text being typed is not what runs. The
    // page hides them, and shows this line, as soon as the text differs.
    let changed = text != q.text;
    out.push_str(&format!("<p class=\"muted pending\"{}>{}</p>", if changed { "" } else { " hidden" }, esc(t.apply_to_see)));
    if let (Some(parsed), false) = (parsed, changed) {
        out.push_str("<div class=\"results\">");
        out.push_str(&chips(&d.fields, t));
        out.push_str(&statements(doc, &catalog, &parsed, &d.fields, visual_id, &q.id, t));
        out.push_str("</div>");
    }
    out
}
