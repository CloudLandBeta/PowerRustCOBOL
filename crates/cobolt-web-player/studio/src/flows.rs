// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The Data mode** (spec 118 R6, R7, R9; T15): a prep flow drawn as a graph of steps, and the changes the page
//! makes to it as JSON Patches for `api/flow/patch`.
//!
//! The IDE answers a flow with what the engine infers (`api/flow`, `cobolt-project-tools` `insight_flow`): each
//! step's columns, the curated fields and the problems. [`stage`] draws it: the project's flows and the palette on
//! the left, the steps and their connections as SVG in the middle, the selected step's columns, problems and rows on
//! the right. Each gesture is a patch made here, never by the page: [`add`] a step after the selected one (an Output
//! proposes the fields it reads, a Join its keys once it has two inputs), [`connect`] one step to another (refusing a
//! loop), [`move_to`] where a step sits, [`remove`] a step and every connection to it, [`unlink`] one connection.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use crate::flow_texts::FlowTexts;

/// A step's box on the canvas.
pub const NODE_W: i64 = 172;
pub const NODE_H: i64 = 64;
/// The room between columns and rows of steps.
const GAP_X: i64 = 84;
const GAP_Y: i64 = 32;
const MARGIN: i64 = 32;

/// The kinds the palette adds after a step, in its order.
pub const PALETTE: &[&str] = &["join", "union", "filter", "calculate", "aggregate", "fields", "enrich", "output"];

pub(crate) fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

pub(crate) fn nodes(flow: &Value) -> &[Value] {
    flow["nodes"].as_array().map(Vec::as_slice).unwrap_or(&[])
}

pub(crate) fn id_of(n: &Value) -> &str {
    n["id"].as_str().unwrap_or_default()
}

pub(crate) fn inputs_of(n: &Value) -> Vec<&str> {
    n["inputs"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default()
}

pub(crate) fn index_of(flow: &Value, id: &str) -> Option<usize> {
    nodes(flow).iter().position(|n| id_of(n) == id)
}

/// Where each step sits: the flow's layout, else a column per depth (a step one to the right of what it reads) and a
/// row per step in its column.
pub fn positions(flow: &Value) -> BTreeMap<String, (i64, i64)> {
    let ns = nodes(flow);
    let mut depth: BTreeMap<&str, i64> = BTreeMap::new();
    // Longest path from a source, by repeated relaxation (a flow is small; a loop, which the engine reports, stops it).
    for _ in 0..ns.len() {
        for n in ns {
            let d = inputs_of(n).iter().filter_map(|i| depth.get(i).copied()).map(|d| d + 1).max().unwrap_or(0);
            depth.insert(id_of(n), d.min(ns.len() as i64));
        }
    }
    let mut rows: BTreeMap<i64, i64> = BTreeMap::new();
    let mut out = BTreeMap::new();
    for n in ns {
        let id = id_of(n);
        let stored = flow["layout"][id].as_array().and_then(|p| Some((p.first()?.as_i64()?, p.get(1)?.as_i64()?)));
        let at = stored.unwrap_or_else(|| {
            let d = depth.get(id).copied().unwrap_or(0);
            let r = rows.entry(d).or_insert(0);
            let p = (MARGIN + d * (NODE_W + GAP_X), MARGIN + *r * (NODE_H + GAP_Y));
            *r += 1;
            p
        });
        out.insert(id.to_string(), at);
    }
    out
}

/// The point a connection leaves `from` and the one it reaches `to` at, and its curve.
fn edge_path(from: (i64, i64), to: (i64, i64)) -> String {
    let (x1, y1) = (from.0 + NODE_W, from.1 + NODE_H / 2);
    let (x2, y2) = (to.0, to.1 + NODE_H / 2);
    let bend = ((x2 - x1).abs() / 2).max(40);
    format!("M{x1} {y1} C{} {y1} {} {y2} {x2} {y2}", x1 + bend, x2 - bend)
}

/// The problems of step `id` (or of the flow, for "").
fn problems_of<'a>(analysis: &'a Value, id: &str) -> Vec<&'a str> {
    analysis["problems"].as_array().map(|a| a.iter().filter(|p| p["node"].as_str() == Some(id)).filter_map(|p| p["text"].as_str()).collect()).unwrap_or_default()
}

pub(crate) fn columns_of<'a>(analysis: &'a Value, id: &str) -> &'a [Value] {
    analysis["schemas"][id].as_array().map(Vec::as_slice).unwrap_or(&[])
}

/// A step's subtitle: its source, its formula, its keys.
fn detail(n: &Value) -> String {
    let s = match n["kind"].as_str().unwrap_or_default() {
        "source" => n["source"].as_str().unwrap_or_default().to_string(),
        "filter" => n["formula"].as_str().unwrap_or_default().to_string(),
        "join" => {
            let how = n["how"].as_str().unwrap_or("inner");
            let on: Vec<String> = n["on"].as_array().map(|a| a.iter().filter_map(|p| Some(format!("{}={}", p[0].as_str()?, p[1].as_str()?))).collect()).unwrap_or_default();
            if on.is_empty() { how.to_string() } else { format!("{how}: {}", on.join(", ")) }
        }
        "calculate" => n["columns"].as_array().map(|a| a.iter().filter_map(|c| c["name"].as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default(),
        "aggregate" => n["group"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default(),
        "enrich" => {
            let adds: Vec<&str> = n["add"].as_object().map(|m| m.keys().map(String::as_str).collect()).unwrap_or_default();
            format!("{}: {}", n["provider"].as_str().unwrap_or_default(), adds.join(", "))
        }
        _ => String::new(),
    };
    let mut c: Vec<char> = s.chars().collect();
    if c.len() > 24 {
        c.truncate(23);
        c.push('…');
    }
    c.into_iter().collect()
}

/// The Data mode's markup. `arg`: `{"lang", "flows": api/flows' list, "flow": api/flow's answer or null, "selected":
/// a step id or "", "edge": "from>to" or ""}`; with an insight open, `"used"`, `"sources"`, `"hint"`, and `"opened"`,
/// `"catalog"` and `"filter"` (the filter whose settings show) for its filters.
pub fn stage(arg: &Value) -> String {
    let t = FlowTexts::of(arg["lang"].as_str().unwrap_or("en"));
    let opened = &arg["flow"];
    let name = opened["name"].as_str().unwrap_or_default();
    let selected = arg["selected"].as_str().unwrap_or_default();
    let edge = arg["edge"].as_str().unwrap_or_default();
    // With an insight open (spec 124 T5): the queries it uses, the data sources a new query may read, and the step's
    // line.
    let used: Option<Vec<&str>> = arg["used"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect());
    let st = crate::steps::StepTexts::of(arg["lang"].as_str().unwrap_or("en"));
    let mut out = String::from(if opened.is_null() { "<div class=\"fmain none\">" } else { "<div class=\"fmain\">" });
    if let Some(hint) = arg["hint"].as_str().filter(|h| !h.is_empty()) {
        out.push_str(&format!("<p class=\"shint fhint\">{}</p>", esc(hint)));
    }

    // The left: the flows, and the palette.
    out.push_str(&format!("<aside class=\"fleft glass\" aria-label=\"{0}\"><h3>{0}</h3><ul class=\"flows\">", esc(if used.is_some() { st.queries } else { t.flows })));
    let list = arg["flows"]["flows"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    for f in list {
        let n = f["name"].as_str().unwrap_or_default();
        let problems = f["problems"].as_u64().unwrap_or(0);
        out.push_str(&format!(
            "<li><button type=\"button\" class=\"flowpick{}\" data-flow=\"{}\" title=\"{}\"><span>{}</span>{}{}</button></li>",
            if n == name { " on" } else { "" },
            esc(n),
            esc(n),
            esc(f["label"].as_str().filter(|l| !l.is_empty()).unwrap_or(n)),
            if used.as_ref().is_some_and(|u| u.contains(&n)) { format!("<span class=\"fused\" title=\"{0}\" aria-label=\"{0}\">✓</span>", esc(st.used)) } else { String::new() },
            if problems > 0 { format!("<span class=\"fbad\">{problems}</span>") } else { String::new() }
        ));
    }
    out.push_str("</ul>");
    // A new query: blank, or of a data source (R8), which the IDE writes with every column in its Output.
    let mut from = String::new();
    if let Some(sources) = arg["sources"].as_array().filter(|a| !a.is_empty()) {
        from.push_str(&format!("<select class=\"fsourcenew\" name=\"source\" aria-label=\"{0}\"><option value=\"\">{1}</option>", esc(st.from_source), esc(st.blank)));
        for s in sources {
            let n = s["name"].as_str().unwrap_or_default();
            from.push_str(&format!("<option value=\"{}\">{} ({})</option>", esc(n), esc(n), esc(s["table"].as_str().unwrap_or_default())));
        }
        from.push_str("</select>");
    }
    out.push_str(&format!(
        "<form class=\"fnewform\" data-flowact=\"new\"><input class=\"fname\" name=\"name\" required maxlength=\"64\" pattern=\"[A-Za-z][A-Za-z0-9_]*\" autocomplete=\"off\" spellcheck=\"false\" placeholder=\"{0}\" title=\"{1}\" aria-label=\"{1}\">{3}<button type=\"submit\" class=\"btn fnew\">+ {2}</button></form>",
        esc(t.name_placeholder),
        esc(t.new_flow_name),
        esc(if used.is_some() { st.new_query } else { t.new_flow }),
        from
    ));
    // The open query, used by the insight or not (R9).
    if let (Some(u), false) = (&used, opened.is_null()) {
        let on = u.contains(&name);
        out.push_str(&format!(
            "<button type=\"button\" class=\"btn fuse{}\" data-flowact=\"use\" data-used=\"{on}\" aria-pressed=\"{on}\">{}</button>",
            if on { " on" } else { "" },
            esc(if on { st.stop_using } else { st.use_it })
        ));
        if on {
            out.push_str(&format!("<p class=\"fnote\">✓ {}</p>", esc(st.used)));
        }
    }
    // The insight's filters (T7), on the fields of the queries it uses.
    if used.is_some() {
        if let Ok(d) = crate::doc::Doc::from_value(arg) {
            out.push_str(&crate::filters::pane(&d, arg["filter"].as_str(), crate::filters::FilterTexts::of(arg["lang"].as_str().unwrap_or("en"))));
        }
    }
    if !opened.is_null() {
        out.push_str(&format!("<h3>{}</h3><select class=\"fsource\" data-flowsource aria-label=\"{1}\"><option value=\"\">{1}</option>", esc(t.add_step), esc(t.pick_source)));
        for s in opened["sources"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
            let n = s["name"].as_str().unwrap_or_default();
            out.push_str(&format!("<option value=\"{}\">{} ({})</option>", esc(n), esc(n), esc(s["table"].as_str().unwrap_or_default())));
        }
        out.push_str("</select><div class=\"palette\">");
        for k in PALETTE {
            out.push_str(&format!(
                "<button type=\"button\" class=\"pstep k-{k}\" data-step=\"{k}\" title=\"{}\"{}><i aria-hidden=\"true\"></i>{}</button>",
                esc(t.hint(k)),
                if selected.is_empty() { " disabled" } else { "" },
                esc(t.kind(k))
            ));
        }
        out.push_str(&format!("</div><p class=\"fnote\">{}</p>", esc(t.after_selected)));
    }
    out.push_str("</aside>");

    // The middle: the graph.
    out.push_str("<section class=\"fstage\">");
    if opened.is_null() {
        out.push_str(&format!("<p class=\"fempty\">{}</p></section>", esc(if used.is_some() { st.no_queries } else { t.no_flows })));
        out.push_str("</div>");
        return out;
    }
    let flow = &opened["flow"];
    let analysis = &opened["analysis"];
    let at = positions(flow);
    let w = at.values().map(|p| p.0 + NODE_W + MARGIN * 3).max().unwrap_or(0).max(720);
    let h = at.values().map(|p| p.1 + NODE_H + MARGIN * 3).max().unwrap_or(0).max(420);
    out.push_str(&format!("<svg class=\"fcanvas\" data-flowname=\"{}\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\" role=\"img\" aria-label=\"{}\">", esc(name), esc(name)));
    for n in nodes(flow) {
        let to = id_of(n);
        for from in inputs_of(n) {
            let (Some(&a), Some(&b)) = (at.get(from), at.get(to)) else { continue };
            let d = edge_path(a, b);
            let key = format!("{from}>{to}");
            out.push_str(&format!(
                "<path class=\"fedge{}\" d=\"{d}\"/><path class=\"fedge-hit\" d=\"{d}\" data-edge=\"{}\"/>",
                if key == edge { " sel" } else { "" },
                esc(&key)
            ));
        }
    }
    for n in nodes(flow) {
        let id = id_of(n);
        let kind = n["kind"].as_str().unwrap_or_default();
        let (x, y) = at[id];
        let bad = problems_of(analysis, id);
        let cols = columns_of(analysis, id).len();
        let title = if bad.is_empty() { format!("{} {id}", t.kind(kind)) } else { bad.join("\n") };
        out.push_str(&format!(
            "<g class=\"fnode k-{kind}{}{}\" data-node=\"{}\" transform=\"translate({x} {y})\" tabindex=\"0\"><title>{}</title><rect width=\"{NODE_W}\" height=\"{NODE_H}\" rx=\"12\"/><rect class=\"fband\" width=\"6\" height=\"{NODE_H}\" rx=\"3\"/>",
            if id == selected { " sel" } else { "" },
            if bad.is_empty() { "" } else { " bad" },
            esc(id),
            esc(&title)
        ));
        out.push_str(&format!("<text class=\"fk\" x=\"16\" y=\"20\">{}</text>", esc(&t.kind(kind).to_uppercase())));
        out.push_str(&format!("<text class=\"fid\" x=\"16\" y=\"39\">{}</text>", esc(id)));
        out.push_str(&format!("<text class=\"fdet\" x=\"16\" y=\"55\">{}</text>", esc(&detail(n))));
        if cols > 0 {
            out.push_str(&format!("<text class=\"fcols\" x=\"{}\" y=\"20\" text-anchor=\"end\">{cols}</text>", NODE_W - 12));
        }
        if !bad.is_empty() {
            out.push_str(&format!("<circle class=\"fwarn\" cx=\"{}\" cy=\"50\" r=\"7\"/><text class=\"fwarn-t\" x=\"{}\" y=\"54\" text-anchor=\"middle\">!</text>", NODE_W - 18, NODE_W - 18));
        }
        if kind != "source" {
            out.push_str(&format!("<circle class=\"fin\" cx=\"0\" cy=\"{}\" r=\"6\" data-in=\"{}\"/>", NODE_H / 2, esc(id)));
        }
        if kind != "output" {
            out.push_str(&format!("<circle class=\"fout\" cx=\"{NODE_W}\" cy=\"{}\" r=\"7\" data-out=\"{}\"/>", NODE_H / 2, esc(id)));
        }
        out.push_str("</g>");
    }
    out.push_str("<path class=\"fdrag\" d=\"\"/></svg>");
    if nodes(flow).is_empty() {
        out.push_str(&format!("<p class=\"fempty over\">{}</p>", esc(t.empty_flow)));
    }
    out.push_str(&format!("<p class=\"fhint\">{}</p></section>", esc(t.canvas_hint)));

    // The right: the selected step.
    out.push_str("<aside class=\"finspect glass\">");
    let flow_problems = problems_of(analysis, "");
    match nodes(flow).iter().find(|n| id_of(n) == selected) {
        None => {
            out.push_str(&format!("<p class=\"fnone\">{}</p>", esc(t.no_step)));
            if !flow_problems.is_empty() {
                out.push_str(&problem_list(t, &flow_problems));
            }
        }
        Some(n) => {
            let kind = n["kind"].as_str().unwrap_or_default();
            out.push_str(&format!(
                "<header class=\"fihead k-{kind}\"><span class=\"fk\">{}</span><b>{}</b><button type=\"button\" class=\"ib fdel\" data-flowact=\"remove\" title=\"{2}\" aria-label=\"{2}\">✕</button></header>",
                esc(t.kind(kind)),
                esc(selected),
                esc(t.remove_step)
            ));
            out.push_str(&problem_list(t, &problems_of(analysis, selected)));
            out.push_str(&crate::flow_settings::settings(arg["lang"].as_str().unwrap_or("en"), opened, selected));
            let cols = columns_of(analysis, selected);
            out.push_str(&format!("<h4>{}</h4><table class=\"fcolumns\"><tbody>", esc(&t.columns_n.replacen("{}", &cols.len().to_string(), 1))));
            for c in cols {
                out.push_str(&format!(
                    "<tr><td>{}</td><td class=\"ty\">{}</td>{}</tr>",
                    esc(c["name"].as_str().unwrap_or_default()),
                    esc(c["type"].as_str().unwrap_or_default()),
                    match c["sensitivity"].as_str() {
                        Some(s) if s != "none" => format!("<td class=\"sens\">{}</td>", esc(s)),
                        _ => "<td></td>".to_string(),
                    }
                ));
            }
            out.push_str(&format!("</tbody></table><h4>{}</h4><div class=\"fpreview\" data-preview-of=\"{}\"><p class=\"fnone\">{}</p></div>", esc(t.rows), esc(selected), esc(t.loading)));
        }
    }
    out.push_str("</aside></div>");
    out
}

fn problem_list(t: &FlowTexts, problems: &[&str]) -> String {
    if problems.is_empty() {
        return format!("<p class=\"fok\">{}</p>", esc(t.no_problems));
    }
    let mut out = format!("<h4>{}</h4><ul class=\"fproblems\">", esc(t.problems));
    for p in problems {
        out.push_str(&format!("<li>{}</li>", esc(p)));
    }
    out.push_str("</ul>");
    out
}

/// A step's rows as a grid. `arg`: `{"lang", "preview": api/flow/preview's answer}`.
pub fn preview_grid(arg: &Value) -> String {
    let t = FlowTexts::of(arg["lang"].as_str().unwrap_or("en"));
    let p = &arg["preview"];
    let rows = p["rows"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let columns = p["columns"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    if rows.is_empty() {
        return format!("<p class=\"fnone\">{}</p>", esc(t.no_rows));
    }
    let total = p["total"].as_u64().unwrap_or(rows.len() as u64);
    let mut note = t.preview_note.replacen("{0}", &total.to_string(), 1).replacen("{1}", &p["sampleRows"].as_u64().unwrap_or(0).to_string(), 1);
    if let Some(ms) = p["ms"].as_u64() {
        note.push_str(" · ");
        note.push_str(&t.read_ms.replacen("{}", &ms.to_string(), 1));
    }
    let mut out = format!("<p class=\"fnote\">{}</p>", esc(&note));
    // T17: a page of the rows kept, and the pager when there are more than a page.
    let offset = p["offset"].as_u64().unwrap_or(0);
    let limit = p["limit"].as_u64().unwrap_or(rows.len() as u64).max(1);
    if total > limit {
        let last = offset + rows.len() as u64;
        out.push_str(&format!(
            "<div class=\"fpager\"><button type=\"button\" class=\"btn sm\" data-fpage=\"{}\"{}>‹ {}</button><span>{}</span><button type=\"button\" class=\"btn sm\" data-fpage=\"{}\"{}>{} ›</button></div>",
            offset.saturating_sub(limit),
            if offset == 0 { " disabled" } else { "" },
            esc(t.previous),
            esc(&t.rows_range.replacen("{0}", &(offset + 1).to_string(), 1).replacen("{1}", &last.to_string(), 1).replacen("{2}", &total.to_string(), 1)),
            last,
            if last >= total { " disabled" } else { "" },
            esc(t.next),
        ));
    }
    // T17: a header sorts every row kept by its column; again, the other way.
    let sorted = p["sort"]["column"].as_u64();
    let desc = p["sort"]["desc"].as_bool().unwrap_or(false);
    out.push_str("<div class=\"fgridwrap\"><table class=\"fgrid\"><thead><tr>");
    for (i, c) in columns.iter().enumerate() {
        let (aria, arrow, next_desc) = match sorted {
            Some(s) if s == i as u64 && desc => ("descending", "▼", 0),
            Some(s) if s == i as u64 => ("ascending", "▲", 1),
            _ => ("none", "", 0),
        };
        out.push_str(&format!(
            "<th aria-sort=\"{aria}\"><button type=\"button\" class=\"fsort\" data-fsort=\"{i}\" data-fdesc=\"{next_desc}\" title=\"{}\">{}<span class=\"farrow\">{arrow}</span><small>{}</small></button></th>",
            esc(t.sort_hint),
            esc(c["name"].as_str().unwrap_or_default()),
            esc(c["type"].as_str().unwrap_or_default())
        ));
    }
    out.push_str("</tr></thead><tbody>");
    for r in rows {
        out.push_str("<tr>");
        for v in r.as_array().map(Vec::as_slice).unwrap_or(&[]) {
            match v.as_str() {
                Some(s) => out.push_str(&format!("<td>{}</td>", esc(s))),
                None => out.push_str("<td class=\"null\">NULL</td>"),
            }
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table></div>");
    out
}

// ── The changes ──────────────────────────────────────────────────────────────────────────────

/// A fresh step id from `base`: `base`, else `base_2`, `base_3`…
fn fresh_id(flow: &Value, base: &str) -> String {
    let base: String = base.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c.to_ascii_lowercase() } else { '_' }).collect();
    let base = if base.starts_with(|c: char| c.is_ascii_alphabetic()) { base } else { format!("step_{base}") };
    let taken: BTreeSet<&str> = nodes(flow).iter().map(id_of).collect();
    if !taken.contains(base.as_str()) {
        return base;
    }
    (2..).map(|n| format!("{base}_{n}")).find(|c| !taken.contains(c.as_str())).expect("an unused id")
}

/// The patch that puts step `id` at `at` in the layout.
fn layout_op(flow: &Value, id: &str, at: (i64, i64)) -> Value {
    if flow["layout"].is_object() {
        json!({"op": "add", "path": format!("/layout/{id}"), "value": [at.0, at.1]})
    } else {
        json!({"op": "add", "path": "/layout", "value": {id: [at.0, at.1]}})
    }
}

/// A free place for a new step: right of `after`, else below the sources; lower while another step is there.
fn place(flow: &Value, after: Option<&str>) -> (i64, i64) {
    let at = positions(flow);
    let mut p = match after.and_then(|a| at.get(a)) {
        Some(&(x, y)) => (x + NODE_W + GAP_X, y),
        None => (MARGIN, MARGIN + nodes(flow).iter().filter(|n| n["kind"] == "source").count() as i64 * (NODE_H + GAP_Y)),
    };
    while at.values().any(|q| (q.0 - p.0).abs() < NODE_W && (q.1 - p.1).abs() < NODE_H + GAP_Y / 2) {
        p.1 += NODE_H + GAP_Y;
    }
    p
}

/// The fields an Output proposes for the columns it reads: each a dimension, a number a measure added up, a hidden
/// column (a key, most often) left out.
fn proposed_fields(columns: &[Value]) -> Vec<Value> {
    columns.iter().filter(|c| !c["hidden"].as_bool().unwrap_or(false)).filter_map(field_for).collect()
}

/// The field an Output proposes for a column: a number a measure added up, anything else a dimension, labelled from
/// its name (`unit_price` → "Unit price").
pub(crate) fn field_for(c: &Value) -> Option<Value> {
    let name = c["name"].as_str()?;
    let label: String = name
        .split('_')
        .filter(|w| !w.is_empty())
        .enumerate()
        .map(|(i, w)| {
            let mut ch = w.chars();
            match (i, ch.next()) {
                (0, Some(f)) => f.to_uppercase().chain(ch).collect(),
                _ => w.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    Some(match c["type"].as_str() {
        Some("integer" | "decimal") => json!({"column": name, "label": label, "role": "measure", "agg": "sum"}),
        _ => json!({"column": name, "label": label, "role": "dimension"}),
    })
}

/// The keys a Join proposes between `left` and `right`: the columns of the same name and type that look like keys
/// (`…id`, `…key`, `…code`), else the first such column. The inspector changes them (T16).
pub fn proposed_keys(left: &[Value], right: &[Value]) -> Vec<Value> {
    let common: Vec<&str> = left
        .iter()
        .filter_map(|l| {
            let n = l["name"].as_str()?;
            right.iter().any(|r| r["name"].as_str() == Some(n) && r["type"] == l["type"]).then_some(n)
        })
        .collect();
    let keyish: Vec<&str> = common.iter().copied().filter(|n| n.ends_with("id") || n.ends_with("key") || n.ends_with("code")).collect();
    let chosen = if keyish.is_empty() { common.into_iter().take(1).collect() } else { keyish };
    chosen.into_iter().map(|n| json!([n, n])).collect()
}

/// `arg`: `{"flow": api/flow's answer, "kind", "source": a data source's name (for a source), "after": the selected
/// step or ""}`. Answers `{"patch", "id"}`.
pub fn add(arg: &Value) -> Result<Value, String> {
    let opened = &arg["flow"];
    let flow = &opened["flow"];
    let kind = arg["kind"].as_str().unwrap_or_default();
    let after = arg["after"].as_str().filter(|a| !a.is_empty() && index_of(flow, a).is_some());
    let (id, node) = match kind {
        "source" => {
            let source = arg["source"].as_str().filter(|s| !s.is_empty()).ok_or("a source step names its data source")?;
            let table = opened["sources"].as_array().and_then(|a| a.iter().find(|s| s["name"].as_str() == Some(source))).and_then(|s| s["table"].as_str()).unwrap_or(source);
            let id = fresh_id(flow, table);
            (id.clone(), json!({"id": id, "kind": "source", "source": source}))
        }
        "enrich" => {
            let after = after.ok_or("a step is added after the selected step")?;
            let provider = opened["providers"].as_array().and_then(|a| a.first()).ok_or("this project has no enrichment provider")?;
            let id = fresh_id(flow, "enrich");
            let (map, add) = crate::flow_settings::propose_enrich(provider, columns_of(&opened["analysis"], after));
            (id.clone(), json!({"id": id, "kind": "enrich", "inputs": [after], "provider": provider["name"], "map": map, "add": add}))
        }
        "join" | "union" | "filter" | "calculate" | "aggregate" | "fields" | "output" => {
            let after = after.ok_or("a step is added after the selected step")?;
            let id = fresh_id(flow, if kind == "output" { "out" } else { kind });
            let inputs = vec![after];
            let node = match kind {
                "join" => json!({"id": id, "kind": "join", "inputs": inputs, "how": "inner", "on": []}),
                "union" => json!({"id": id, "kind": "union", "inputs": inputs}),
                "filter" => json!({"id": id, "kind": "filter", "inputs": inputs, "formula": ""}),
                "calculate" => json!({"id": id, "kind": "calculate", "inputs": inputs, "columns": []}),
                "aggregate" => json!({"id": id, "kind": "aggregate", "inputs": inputs, "group": [], "values": [{"name": "row_count", "op": "count"}]}),
                "fields" => json!({"id": id, "kind": "fields", "inputs": inputs, "columns": []}),
                _ => json!({"id": id, "kind": "output", "inputs": inputs, "fields": proposed_fields(columns_of(&opened["analysis"], after))}),
            };
            (id, node)
        }
        other => return Err(format!("{other} is not a step the palette adds")),
    };
    let at = place(flow, if kind == "source" { None } else { after });
    Ok(json!({"id": id, "patch": [{"op": "add", "path": "/nodes/-", "value": node}, layout_op(flow, &id, at)]}))
}

/// Whether `id` reads `target`, through any number of steps.
fn reads(flow: &Value, id: &str, target: &str) -> bool {
    let mut seen = BTreeSet::new();
    let mut stack = vec![id];
    while let Some(s) = stack.pop() {
        if s == target {
            return true;
        }
        if seen.insert(s) {
            if let Some(i) = index_of(flow, s) {
                stack.extend(inputs_of(&nodes(flow)[i]));
            }
        }
    }
    false
}

/// `arg`: `{"lang", "flow": api/flow's answer, "from", "to"}`: `to` reads `from`. A step with one input has it
/// replaced; a Join takes a second (and proposes its keys), a Union one more. Answers `{"patch"}`.
pub fn connect(arg: &Value) -> Result<Value, String> {
    let t = FlowTexts::of(arg["lang"].as_str().unwrap_or("en"));
    let opened = &arg["flow"];
    let flow = &opened["flow"];
    let (from, to) = (arg["from"].as_str().unwrap_or_default(), arg["to"].as_str().unwrap_or_default());
    let (Some(_), Some(i)) = (index_of(flow, from), index_of(flow, to)) else { return Err("no such step".into()) };
    if from == to {
        return Err(t.same_step.into());
    }
    let n = &nodes(flow)[i];
    let kind = n["kind"].as_str().unwrap_or_default();
    if kind == "source" {
        return Err(t.cannot_feed_source.into());
    }
    if reads(flow, from, to) {
        return Err(t.would_loop.into());
    }
    let mut inputs: Vec<&str> = inputs_of(n);
    if inputs.contains(&from) {
        return Ok(json!({"patch": []}));
    }
    match kind {
        "join" if inputs.len() >= 2 => inputs[1] = from,
        "join" | "union" => inputs.push(from),
        _ => inputs = vec![from],
    }
    let mut patch = vec![json!({"op": "replace", "path": format!("/nodes/{i}/inputs"), "value": inputs})];
    let no_keys = n["on"].as_array().is_none_or(Vec::is_empty);
    if kind == "join" && inputs.len() == 2 && no_keys {
        let keys = proposed_keys(columns_of(&opened["analysis"], inputs[0]), columns_of(&opened["analysis"], inputs[1]));
        patch.push(json!({"op": "replace", "path": format!("/nodes/{i}/on"), "value": keys}));
    }
    Ok(json!({"patch": patch}))
}

/// `arg`: `{"flow", "id", "x", "y"}`. Answers `{"patch"}`; nothing when the step is where it was.
pub fn move_to(arg: &Value) -> Result<Value, String> {
    let flow = &arg["flow"]["flow"];
    let id = arg["id"].as_str().unwrap_or_default();
    index_of(flow, id).ok_or("no such step")?;
    let at = (arg["x"].as_f64().unwrap_or(0.0).round().max(0.0) as i64, arg["y"].as_f64().unwrap_or(0.0).round().max(0.0) as i64);
    if positions(flow).get(id) == Some(&at) && flow["layout"][id].is_array() {
        return Ok(json!({"patch": []}));
    }
    Ok(json!({"patch": [layout_op(flow, id, at)]}))
}

/// `arg`: `{"flow", "id"}`: the step, every connection to it, and its place. Answers `{"patch"}`.
pub fn remove(arg: &Value) -> Result<Value, String> {
    let flow = &arg["flow"]["flow"];
    let id = arg["id"].as_str().unwrap_or_default();
    let i = index_of(flow, id).ok_or("no such step")?;
    let mut patch = Vec::new();
    for (j, n) in nodes(flow).iter().enumerate() {
        let inputs = inputs_of(n);
        if j != i && inputs.contains(&id) {
            let kept: Vec<&str> = inputs.into_iter().filter(|x| *x != id).collect();
            patch.push(json!({"op": "replace", "path": format!("/nodes/{j}/inputs"), "value": kept}));
        }
    }
    patch.push(json!({"op": "remove", "path": format!("/nodes/{i}")}));
    if flow["layout"][id].is_array() {
        patch.push(json!({"op": "remove", "path": format!("/layout/{id}")}));
    }
    Ok(json!({"patch": patch}))
}

/// `arg`: `{"flow", "edge": "from>to"}`: `to` no longer reads `from`. Answers `{"patch"}`.
pub fn unlink(arg: &Value) -> Result<Value, String> {
    let flow = &arg["flow"]["flow"];
    let (from, to) = arg["edge"].as_str().unwrap_or_default().split_once('>').ok_or("an edge is from>to")?;
    let i = index_of(flow, to).ok_or("no such step")?;
    let kept: Vec<&str> = inputs_of(&nodes(flow)[i]).into_iter().filter(|x| *x != from).collect();
    Ok(json!({"patch": [{"op": "replace", "path": format!("/nodes/{i}/inputs"), "value": kept}]}))
}

/// A step's setting changed ([`crate::flow_settings::set`]), for the tests and the page alike.
pub fn set_step(arg: &Value) -> Result<Value, String> {
    crate::flow_settings::set(arg)
}

/// A formula as it is typed ([`crate::flow_settings::formula_check`]).
pub fn check_formula(arg: &Value) -> Value {
    crate::flow_settings::formula_check(arg)
}
