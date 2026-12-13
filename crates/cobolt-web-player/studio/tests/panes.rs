// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T34, T47: the Queries pane and the Query tab on the example's insight, model and data sources, as the
//! Studio's API answers them.

use std::path::{Path, PathBuf};

use cobolt_insight::model::datasource::DataSource;
use cobolt_insight::model::semantic::SemanticModel;
use cobolt_insight_studio::{diagnose, queries_pane, query_patch, query_tab};
use serde_json::{json, Value};

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/PowerInsights")
}

/// `{"lang", "opened", "catalog"}` as `api/insight` and `api/catalog` answer for the example.
fn request(lang: &str, read_only: Option<&str>) -> Value {
    let dir = example();
    let read = |rel: &str| std::fs::read_to_string(dir.join(rel)).unwrap();
    let insight: Value = serde_json::from_str(&read("insights/sales-performance-2026/insight.cins")).unwrap();
    let sources: Vec<Value> = ["LEDGER", "CUSTMAST", "TICKETS", "TARGETS"]
        .iter()
        .map(|n| {
            let rel = format!("insights/datasources/{n}.cdsrc");
            json!({"rel": rel, "source": serde_json::to_value(DataSource::from_toml(&read(&rel)).unwrap()).unwrap()})
        })
        .collect();
    let model = serde_json::to_value(SemanticModel::from_toml(&read("insights/models/sales.csem")).unwrap()).unwrap();
    json!({
        "lang": lang,
        "opened": {"id": "sales-performance-2026", "insight": insight, "state": "created", "readOnly": read_only, "errors": [], "warnings": []},
        "catalog": {"model": model, "sources": sources, "problems": [], "maxRows": 50000},
    })
}

fn with(mut v: Value, extra: Value) -> String {
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    v.to_string()
}

/// T47: the Queries pane lists the insight's queries, not the data sources (kept in the IDE). Each card says the
/// tables it reads and how many visuals read it; the one the inspector shows is open, with its fields typed.
#[test]
fn the_queries_pane_lists_each_query_its_tables_and_the_open_one_s_fields() {
    let pane = queries_pane(&request("en", None).to_string()).unwrap();
    // No data source cards any more.
    assert!(!pane.contains("class=\"src") && !pane.contains("<b>customers</b>"), "{pane}");
    // Each query a card: its name, its language and the tables it reads (FROM, then each JOIN), the visuals that read it
    // (the example: 6 on q-sales-all-sources, 9 on q-ledger-pg, since its heatmap reads CSAT by region from the first).
    assert!(pane.contains("data-query=\"q-sales-all-sources\" aria-pressed=\"true\" title=\"Sales (all sources) — SQL · ledger, customers, targets, tickets\"><svg"), "the first is open with none chosen: {pane}");
    assert!(pane.contains("<span class=\"q-m\" aria-hidden=\"true\">SA</span>"), "its letters on the folded rail (T48): {pane}");
    assert!(pane.contains("<b>Sales (all sources)</b><small title=\"SQL · ledger, customers, targets, tickets\">SQL · ledger, customers, targets, tickets</small></span><span class=\"badge\">6 visuals</span>"), "{pane}");
    assert!(pane.contains("data-query=\"q-ledger-pg\" aria-pressed=\"false\" title=\"LEDGER-PG — SQL · ledger\"><svg"), "{pane}");
    assert!(pane.contains("<span class=\"q-m\" aria-hidden=\"true\">LP</span>"), "{pane}");
    assert!(pane.contains("<b>LEDGER-PG</b><small title=\"SQL · ledger\">SQL · ledger</small></span><span class=\"badge\">9 visuals</span>"), "{pane}");
    assert_eq!(pane.matches("<li class=\"qcard on\">").count(), 1);
    assert_eq!(pane.matches("<ul class=\"flds\">").count(), 1, "only the open one lists its fields");
    // The open one's fields with their kind: revenue a measure with its aggregation, quarter a dimension, month a key.
    assert!(pane.contains("class=\"fld meaf\" title=\"Measure · revenue\""), "{pane}");
    assert!(pane.contains("<span class=\"fl\">Revenue</span><span class=\"agg\">sum</span>"), "{pane}");
    assert!(pane.contains("class=\"fld dimf\" title=\"Dimension · quarter\""), "{pane}");
    assert!(pane.contains("class=\"fld keyf\" title=\"Key · month\""), "{pane}");
    assert!(pane.contains("title=\"Dimension · region\""), "a joined table's field: {pane}");

    // The one the inspector shows is the open one.
    let ledger = queries_pane(&with(request("en", None), json!({"query": "q-ledger-pg"}))).unwrap();
    assert!(ledger.contains("data-query=\"q-ledger-pg\" aria-pressed=\"true\"") && ledger.contains("data-query=\"q-sales-all-sources\" aria-pressed=\"false\""), "{ledger}");
    assert!(!ledger.contains("title=\"Dimension · region\""), "the ledger's own fields only: {ledger}");

    // A query that does not check says why, in its card.
    let mut broken = request("en", None);
    broken["opened"]["insight"]["queries"][1]["text"] = json!("SELECT l.nps FROM ledger AS l");
    let pane = queries_pane(&broken.to_string()).unwrap();
    let card = &pane[pane.find("<li class=\"qcard bad\">").expect("a bad card")..];
    assert!(card[..card.find("</li>").unwrap()].contains("nps"), "{card}");

    let pt = queries_pane(&request("pt", None).to_string()).unwrap();
    assert!(pt.contains("9 visuais") && pt.contains("title=\"Medida · revenue\""), "{pt}");
}

/// T34's Verify: an invalid query, typed, answers the line and column and what to write.
#[test]
fn a_query_typed_wrong_says_the_line_and_column() {
    let base = request("en", None);
    let typed = "SELECT l.month, l.revenue\nFROM ledger AS l\nGROUP BY l.month";
    let d: Value = serde_json::from_str(&diagnose(&with(base.clone(), json!({"query": "q-ledger-pg", "text": typed}))).unwrap()).unwrap();
    assert_eq!(d["ok"], false);
    assert_eq!((d["line"].as_u64(), d["column"].as_u64()), (Some(3), Some(1)), "{d}");
    let text = d["text"].as_str().unwrap();
    assert!(text.starts_with("Line 3, column 1: ") && text.contains("GROUP BY"), "{text}");

    // A column the table does not have: the catalog's message (no position).
    let d: Value = serde_json::from_str(&diagnose(&with(base.clone(), json!({"query": "q-ledger-pg", "text": "SELECT l.nps FROM ledger AS l"}))).unwrap()).unwrap();
    assert_eq!(d["ok"], false);
    assert!(d["text"].as_str().unwrap().contains("nps"), "{d}");

    // A good one: its fields.
    let d: Value = serde_json::from_str(&diagnose(&with(base.clone(), json!({"query": "q-ledger-pg", "text": "SELECT l.month, l.revenue FROM ledger AS l"}))).unwrap()).unwrap();
    assert_eq!(d["ok"], true);
    assert_eq!(d["text"], "Checks: 2 fields.");
    assert_eq!(d["fields"].as_array().unwrap().len(), 2);

    // In the tab, the same message, and Apply stays disabled.
    let tab = query_tab(&with(base.clone(), json!({"query": "q-ledger-pg", "text": typed}))).unwrap();
    assert!(tab.contains("class=\"diag bad\"") && tab.contains("Line 3, column 1: "), "{tab}");
    assert!(tab.contains("data-action=\"apply\" disabled"), "{tab}");
    // Japanese: the position in its own words.
    let ja: Value = serde_json::from_str(&diagnose(&with(request("ja", None), json!({"query": "q-ledger-pg", "text": typed}))).unwrap()).unwrap();
    assert!(ja["text"].as_str().unwrap().starts_with("3 行 1 列: "), "{ja}");
}

#[test]
fn the_query_tab_shows_what_is_sent_what_runs_and_the_plan() {
    let base = request("en", None);
    let tab = query_tab(&with(base.clone(), json!({"query": "q-ledger-pg"}))).unwrap();
    assert!(tab.contains("<option value=\"q-ledger-pg\" selected>LEDGER-PG</option>"), "{tab}");
    assert!(tab.contains("class=\"diag ok\"") && tab.contains("data-action=\"apply\" disabled"), "unchanged text: nothing to apply");
    assert!(tab.contains("For the visual “Revenue by month”"), "the first visual that reads it: {tab}");
    let sent = tab.find("<h3>Sent</h3>").expect("sent");
    let run = tab.find("<h3>Run with the policies</h3>").expect("run");
    let plan = tab.find("<h3>Plan</h3>").unwrap_or_else(|| panic!("plan: {}", &tab[sent..]));
    assert!(sent < run && run < plan);
    assert!(tab[sent..run].contains("SUM(") && tab[sent..run].contains("GROUP BY"), "{}", &tab[sent..run]);
    assert!(tab[run..plan].contains("LIMIT 50000") && tab.contains("max_rows_per_query"), "{}", &tab[run..]);
    assert!(tab[plan..].contains("DS-LEDGER  ledger AS l"), "{}", &tab[plan..]);
    // Another visual of the same query, by id.
    let tab = query_tab(&with(base.clone(), json!({"query": "q-ledger-pg", "visual": "v-donut"}))).unwrap();
    assert!(tab.contains("For the visual “Revenue by channel”"), "{tab}");
    // While a changed text is typed, Apply is on and the statements wait for it.
    let tab = query_tab(&with(base.clone(), json!({"query": "q-ledger-pg", "text": "SELECT l.month, l.revenue FROM ledger AS l"}))).unwrap();
    assert!(!tab.contains("data-action=\"apply\" disabled") && tab.contains("Apply the query to see what runs."), "{tab}");
    assert!(!tab.contains("class=\"results\"") && !tab.contains("<h3>Sent</h3>"), "nothing of the saved query while another text is typed");
    let saved = query_tab(&with(base.clone(), json!({"query": "q-ledger-pg"}))).unwrap();
    assert!(saved.contains("<p class=\"muted pending\" hidden>") && saved.contains("<div class=\"results\">"), "{saved}");
    // Read only: no Apply, and the editor says so.
    let ro = query_tab(&with(request("en", Some("a published version is read-only")), json!({"query": "q-ledger-pg"}))).unwrap();
    assert!(ro.contains(" readonly>") && !ro.contains("data-action=\"apply\""), "{ro}");
}

#[test]
fn applying_a_query_is_a_patch_that_will_not_overwrite_another_change() {
    let base = request("en", None);
    let p: Value = serde_json::from_str(&query_patch(&with(base, json!({"query": "q-ledger-pg", "text": "SELECT l.month FROM ledger AS l"}))).unwrap()).unwrap();
    assert_eq!(p[0], json!({"op": "test", "path": "/queries/1/id", "value": "q-ledger-pg"}));
    assert_eq!(p[1]["op"], "test");
    assert_eq!(p[1]["path"], "/queries/1/text");
    assert_eq!(p[2], json!({"op": "replace", "path": "/queries/1/text", "value": "SELECT l.month FROM ledger AS l"}));
}
