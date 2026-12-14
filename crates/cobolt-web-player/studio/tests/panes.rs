// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T34, T47, T52: the Datasets pane and the Dataset tab on the example's insight, model and data sources, as
//! the Studio's API answers them: each query as its dataset, never its text.

use std::path::{Path, PathBuf};

use cobolt_insight::model::datasource::DataSource;
use cobolt_insight::model::insight::Query;
use cobolt_insight::model::semantic::SemanticModel;
use cobolt_insight_studio::{dataset_change, dataset_patch, dataset_tab, new_dataset, queries_pane};
use serde_json::{json, Value};

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/PowerInsights")
}

/// The insight as `api/insight` answers it (T52): each query's dataset in place of its text, and `queryProblems`.
fn as_studio(mut insight: Value) -> (Value, Value) {
    let mut problems = serde_json::Map::new();
    for q in insight["queries"].as_array_mut().unwrap() {
        let query: Query = serde_json::from_value(q.clone()).unwrap();
        let (shown, problem) = query.for_studio();
        if let Some(p) = problem {
            problems.insert(query.id.clone(), json!(p));
        }
        *q = serde_json::to_value(shown).unwrap();
    }
    (insight, Value::Object(problems))
}

/// `{"lang", "opened", "catalog"}` as `api/insight` and `api/catalog` answer for the example.
fn request(lang: &str, read_only: Option<&str>) -> Value {
    let dir = example();
    let read = |rel: &str| std::fs::read_to_string(dir.join(rel)).unwrap();
    let (insight, problems) = as_studio(serde_json::from_str(&read("insights/sales-performance-2026/insight.cins")).unwrap());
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
        "opened": {"id": "sales-performance-2026", "insight": insight, "state": "created", "readOnly": read_only, "errors": [], "warnings": [], "queryProblems": problems},
        "catalog": {"model": model, "sources": sources, "problems": [], "maxRows": 50000},
    })
}

fn with(mut v: Value, extra: Value) -> String {
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    v.to_string()
}

/// No statement reaches the browser (operator rule, 2026-12-11): nothing the Studio draws reads as SQL or PartiQL.
fn no_statement(markup: &str) {
    for word in ["SELECT", "FROM ", " JOIN ", "WHERE ", "<textarea", "class=\"sql\""] {
        assert!(!markup.contains(word), "{word} in {markup}");
    }
}

/// One change in the Dataset tab, on `draft` (the query's own dataset when null): the draft after it.
fn change(base: &Value, query: &str, draft: &Value, what: Value) -> Value {
    let mut arg = json!({"query": query, "draft": draft});
    for (k, x) in what.as_object().unwrap() {
        arg[k] = x.clone();
    }
    let out: Value = serde_json::from_str(&dataset_change(&with(base.clone(), arg)).unwrap()).unwrap();
    out["dataset"].clone()
}

/// T47, T52: the Datasets pane lists the insight's datasets, not the data sources (kept in the IDE). Each card says the
/// tables it reads and how many visuals read it; the one the inspector shows is open, with its fields typed.
#[test]
fn the_datasets_pane_lists_each_dataset_its_tables_and_the_open_one_s_fields() {
    let pane = queries_pane(&request("en", None).to_string()).unwrap();
    no_statement(&pane);
    // New dataset: from any table of the project's data sources.
    assert!(pane.contains("<select class=\"ds-new\" data-role=\"new-dataset\" aria-label=\"New dataset from a table…\"><option value=\"\">+ New dataset from a table…</option><option value=\"ledger\">ledger · LEDGER</option>"), "{pane}");
    // No data source cards any more.
    assert!(!pane.contains("class=\"src") && !pane.contains("<b>customers</b>"), "{pane}");
    // Each query a card: its name, its language and the tables it reads (FROM, then each JOIN), the visuals that read it
    // (the example: 6 on q-sales-all-sources, 9 on q-ledger-pg, since its heatmap reads CSAT by region from the first).
    assert!(pane.contains("data-query=\"q-sales-all-sources\" aria-pressed=\"true\" title=\"Sales (all sources) — ledger, customers, targets, tickets\"><svg"), "the first is open with none chosen: {pane}");
    assert!(pane.contains("<span class=\"q-m\" aria-hidden=\"true\">SA</span>"), "its letters on the folded rail (T48): {pane}");
    assert!(pane.contains("<b>Sales (all sources)</b><small title=\"ledger, customers, targets, tickets\">ledger, customers, targets, tickets</small></span><span class=\"badge\">6 visuals</span>"), "{pane}");
    assert!(pane.contains("data-query=\"q-ledger-pg\" aria-pressed=\"false\" title=\"LEDGER-PG — ledger\"><svg"), "{pane}");
    assert!(pane.contains("<span class=\"q-m\" aria-hidden=\"true\">LP</span>"), "{pane}");
    assert!(pane.contains("<b>LEDGER-PG</b><small title=\"ledger\">ledger</small></span><span class=\"badge\">9 visuals</span>"), "{pane}");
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

    // A dataset that does not check says why, in its card.
    let mut broken = request("en", None);
    broken["opened"]["insight"]["queries"][1]["dataset"] = json!({"tables": [{"table": "ledger", "alias": "l"}], "fields": [{"table": "l", "column": "nps"}]});
    let pane = queries_pane(&broken.to_string()).unwrap();
    let card = &pane[pane.find("<li class=\"qcard bad\">").expect("a bad card")..];
    assert!(card[..card.find("</li>").unwrap()].contains("nps"), "{card}");

    let pt = queries_pane(&request("pt", None).to_string()).unwrap();
    assert!(pt.contains("9 visuais") && pt.contains("title=\"Medida · revenue\""), "{pt}");
}


/// T52: the Dataset tab shows a dataset as a data and analytics tool does: its tables and how each joins the ones
/// before it, every column ticked or not with the name it is shown by, its filters, whether it checks, and the first
/// rows of a table. No statement anywhere.
#[test]
fn the_dataset_tab_shows_tables_joins_fields_and_first_rows() {
    let base = request("en", None);
    let tab = dataset_tab(&with(base.clone(), json!({"query": "q-sales-all-sources"}))).unwrap();
    no_statement(&tab);
    assert!(tab.contains("<option value=\"q-sales-all-sources\" selected>Sales (all sources)</option>"), "{tab}");
    // Four tables, the first previewed; each joined table with its kind and its pairs of columns.
    assert_eq!(tab.matches("<li class=\"ds-table").count(), 4, "{tab}");
    assert!(tab.contains("<li class=\"ds-table on\"><div class=\"ds-trow\"><button type=\"button\" class=\"ds-tname\" data-preview=\"ledger\" aria-pressed=\"true\""), "{tab}");
    assert!(tab.contains("<span>ledger</span> <small>l</small>"), "the short name the fields are named by: {tab}");
    assert!(tab.contains("<select data-ds=\"join_col\" data-at=\"1\" data-pair=\"0\" data-side=\"0\"><option value=\"l.cust_id\" selected>l.cust_id</option>"), "{tab}");
    assert!(tab.contains("data-at=\"1\" data-pair=\"0\" data-side=\"1\"><option value=\"c.cust_id\" selected>c.cust_id</option>"), "{tab}");
    assert!(tab.contains("data-at=\"2\" data-pair=\"1\" data-side=\"0\">") && tab.contains("<option value=\"l.month\" selected>l.month</option>"), "targets meets two columns: {tab}");
    assert!(tab.contains("<option value=\"inner\" selected>Inner join</option><option value=\"left\">Left join</option>"), "{tab}");
    // The fields: the kept ones ticked with a name to show them by, the others not.
    assert!(tab.contains("data-ds=\"tick\" data-col=\"l.revenue\" checked>"), "{tab}");
    assert!(tab.contains("<li class=\"fld dimf off\" title=\"Dimension · k.channel\">"), "tickets' channel is not kept: {tab}");
    assert!(tab.contains("data-ds=\"label\" data-col=\"l.revenue\" value=\"\" placeholder=\"Revenue\""), "{tab}");
    assert!(tab.contains("<p class=\"diag ok\" role=\"status\">Checks: 11 fields.</p>"), "{tab}");
    assert!(tab.contains("data-action=\"apply\" disabled>") && tab.contains("data-action=\"discard\" disabled>"), "nothing to apply: {tab}");
    // The first rows: being read, then as the IDE answers them, or why not.
    assert!(tab.contains("<h3>First rows of ledger</h3><div class=\"ds-preview\" data-sample=\"ledger\"><p class=\"muted\">Reading the first rows…</p>"), "{tab}");
    let rows = json!({"ledger": {"table": "ledger", "columns": ["month", "revenue"], "rows": [["2026-01", "1200.50"], ["2026-02", "<b>"]]}});
    let tab = dataset_tab(&with(base.clone(), json!({"query": "q-sales-all-sources", "samples": rows}))).unwrap();
    assert!(tab.contains("<thead><tr><th>month</th><th>revenue</th></tr></thead><tbody><tr><td>2026-01</td><td>1200.50</td></tr><tr><td>2026-02</td><td>&lt;b&gt;</td></tr>"), "{tab}");
    let tab = dataset_tab(&with(base.clone(), json!({"query": "q-sales-all-sources", "table": "targets", "samples": {"targets": {"error": "the file is gone"}}}))).unwrap();
    assert!(tab.contains("data-preview=\"targets\" aria-pressed=\"true\"") && tab.contains("<p class=\"problem\">the file is gone</p>"), "{tab}");

    // Read-only: shown, nothing to change.
    let ro = dataset_tab(&with(request("en", Some("a published version is read-only")), json!({"query": "q-ledger-pg"}))).unwrap();
    assert!(!ro.contains("data-action=\"apply\"") && ro.contains("data-ds=\"add_table\" aria-label=\"Add a table…\" disabled>"), "{ro}");
    let ja = dataset_tab(&with(request("ja", None), json!({"query": "q-ledger-pg"}))).unwrap();
    assert!(ja.contains("<h3>テーブル</h3>") && ja.contains("ledger の先頭行"), "{ja}");
}

/// T52: a dataset is changed in the tab and applied as one patch, its dataset; the IDE writes the text.
#[test]
fn a_dataset_changed_in_the_tab_is_applied_as_its_dataset() {
    let base = request("en", None);
    let q = "q-ledger-pg";
    // A table added is joined on the columns it shares with the ones before it, keys first.
    let d = change(&base, q, &Value::Null, json!({"what": "add_table", "value": "customers"}));
    assert_eq!(d["tables"][1], json!({"table": "customers", "join": {"type": "inner", "on": [[{"table": "l", "column": "cust_id"}, {"table": "customers", "column": "cust_id"}]]}}));
    assert_eq!(d["fields"].as_array().unwrap().last().unwrap(), &json!({"table": "customers"}), "every field of it");
    let tab = dataset_tab(&with(base.clone(), json!({"query": q, "draft": d}))).unwrap();
    no_statement(&tab);
    assert!(tab.contains("<p class=\"diag ok\" role=\"status\">Checks: 9 fields.</p>") && !tab.contains("data-action=\"apply\" disabled"), "{tab}");
    assert!(tab.contains("Apply the dataset to see it on the canvas."), "{tab}");

    // A field unticked, another shown under a name of the developer's; a filter on region.
    let d = change(&base, q, &d, json!({"what": "tick", "value": "customers.segment", "checked": false}));
    let d = change(&base, q, &d, json!({"what": "label", "column": "l.revenue", "value": "Net revenue"}));
    let d = change(&base, q, &d, json!({"what": "add_filter", "value": "customers.region"}));
    let tab = dataset_tab(&with(base.clone(), json!({"query": q, "draft": d}))).unwrap();
    assert!(tab.contains("<p class=\"diag bad\" role=\"status\">The filter on region keeps no value: give it one, or remove it.</p>"), "{tab}");
    let d = change(&base, q, &d, json!({"what": "filter_values", "at": 0, "value": "North, South"}));
    assert_eq!(d["filters"], json!([{"table": "customers", "column": "region", "values": [{"text": "North"}, {"text": "South"}]}]));
    let err = dataset_change(&with(base.clone(), json!({"query": q, "draft": d, "what": "add_filter", "value": "l.orders"}))).unwrap();
    let d2: Value = serde_json::from_str(&err).unwrap();
    assert!(dataset_change(&with(base.clone(), json!({"query": q, "draft": d2["dataset"], "what": "filter_values", "at": 1, "value": "ten"}))).unwrap_err().contains("ten is not a number"));
    let tab = dataset_tab(&with(base.clone(), json!({"query": q, "draft": d}))).unwrap();
    assert!(tab.contains("<p class=\"diag ok\" role=\"status\">Checks: 8 fields.</p>"), "{tab}");
    assert!(tab.contains("<span class=\"chip measure\" title=\"Measure · revenue\">Net revenue</span>"), "{tab}");
    assert!(tab.contains("value=\"North, South\""), "{tab}");

    // Apply: the dataset, on the query it is of; nothing names a text.
    let p: Value = serde_json::from_str(&dataset_patch(&with(base.clone(), json!({"query": q, "draft": d}))).unwrap()).unwrap();
    assert_eq!(p[0], json!({"op": "test", "path": "/queries/1/id", "value": q}));
    assert_eq!(p[1]["op"], "add");
    assert_eq!(p[1]["path"], "/queries/1/dataset");
    assert_eq!(p[1]["value"], d);
    assert!(p.as_array().unwrap().iter().all(|op| !op["path"].as_str().unwrap().ends_with("/text")), "{p}");
    // And the IDE writes the text the dataset is.
    let mut stored: Query = serde_json::from_value(base["opened"]["insight"]["queries"][1].clone()).unwrap();
    stored.dataset = Some(serde_json::from_value(d.clone()).unwrap());
    stored.settle();
    assert!(stored.dataset.is_none() && stored.text.contains("JOIN customers ON l.cust_id = customers.cust_id"), "{}", stored.text);
    assert!(stored.text.contains("l.revenue AS \"Net revenue\"") && stored.text.contains("customers.region IN ('North', 'South')"), "{}", stored.text);

    // A joined table removed takes its fields and filters with it.
    let d = change(&base, q, &d, json!({"what": "remove_table", "at": 1}));
    assert_eq!(d["tables"].as_array().unwrap().len(), 1);
    assert!(d.get("filters").is_none() && !d.to_string().contains("customers"), "{d}");
}

/// T52: New dataset starts from a table, with every field of it; one that is just that already is opened instead.
#[test]
fn a_new_dataset_starts_from_a_table() {
    let base = request("en", None);
    let made: Value = serde_json::from_str(&new_dataset(&with(base.clone(), json!({"table": "tickets"}))).unwrap()).unwrap();
    assert_eq!(made["query"], "q-tickets");
    assert_eq!(made["patch"][0]["op"], "add");
    assert_eq!(made["patch"][0]["path"], "/queries/-");
    assert_eq!(made["patch"][0]["value"]["dataset"], json!({"tables": [{"table": "tickets"}], "all": true}));
    assert!(made["patch"][0]["value"].get("text").is_none(), "{made}");
    assert!(new_dataset(&with(base.clone(), json!({"table": "nowhere"}))).unwrap_err().contains("nowhere is not a table"));
}

/// T52: a stored query the grammar cannot read has no dataset; the tab and its card say why, and where to change it.
#[test]
fn a_query_the_studio_cannot_show_says_where_to_change_it() {
    let mut base = request("en", None);
    base["opened"]["insight"]["queries"][1].as_object_mut().unwrap().remove("dataset");
    base["opened"]["queryProblems"] = json!({"q-ledger-pg": "expected FROM"});
    let tab = dataset_tab(&with(base.clone(), json!({"query": "q-ledger-pg"}))).unwrap();
    assert!(tab.contains("<p class=\"problem\">The Studio cannot show this query as a dataset: expected FROM Change it in the IDE, in the insight&#39;s file.</p>"), "{tab}");
    let pane = queries_pane(&base.to_string()).unwrap();
    assert!(pane.contains("<li class=\"qcard bad\">") && pane.contains("expected FROM"), "{pane}");
    assert!(dataset_change(&with(base, json!({"query": "q-ledger-pg", "what": "all", "checked": true}))).is_err());
}
