// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T34, T47 and spec 118 T27: the Data card on the example's insight, model and data sources, as the Studio's
//! API answers them (each query as its parts, never its text), and on the same insight once it reads queries.

use std::path::{Path, PathBuf};

use cobolt_insight::model::datasource::DataSource;
use cobolt_insight::model::insight::Query;
use cobolt_insight::model::semantic::SemanticModel;
use cobolt_insight_studio::queries_pane;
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

/// T47: the Data card lists the insight's queries, not the data sources (kept in the IDE). Each card says the tables it
/// reads and how many visuals read it; one is open, with its fields typed. On a model it says how to move to queries.
#[test]
fn the_data_card_lists_each_query_its_tables_and_the_open_one_s_fields() {
    let pane = queries_pane(&request("en", None).to_string()).unwrap();
    no_statement(&pane);
    assert!(pane.contains("<p class=\"empty\">This insight reads a semantic model.") && pane.contains("Convert to Queries…"), "{pane}");
    assert!(!pane.contains("<select") && !pane.contains("data-open-query"), "a query on the model is not changed here: {pane}");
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
    assert!(pane.contains("<h3>Dimensions of Sales (all sources)</h3><span>Data type</span>") && pane.contains("<h3>Measures of Sales (all sources)</h3><span>Data type</span>") && !pane.contains("Dimensions of LEDGER-PG"), "only the open one lists its fields: {pane}");
    // The open one's fields with their kind: revenue a measure with its aggregation, quarter a dimension, month a key.
    assert!(pane.contains("data-kind=\"measure\" draggable=\"true\" aria-pressed=\"false\" title=\"Measure · revenue · decimal\""), "{pane}");
    assert!(pane.contains("<span class=\"fl\">Revenue</span><span class=\"agg\">sum</span><span class=\"ty\">decimal</span>"), "{pane}");
    assert!(pane.contains("data-kind=\"dim\" draggable=\"true\" aria-pressed=\"false\" title=\"Dimension · quarter · text(2)\""), "{pane}");
    assert!(pane.contains("data-kind=\"dim\" draggable=\"true\" aria-pressed=\"false\" title=\"Key · month · text(7)\""), "{pane}");
    assert!(pane.contains("title=\"Dimension · region · text(12)\""), "a joined table's field: {pane}");

    // The one asked for is the open one.
    let ledger = queries_pane(&with(request("en", None), json!({"query": "q-ledger-pg"}))).unwrap();
    assert!(ledger.contains("data-query=\"q-ledger-pg\" aria-pressed=\"true\"") && ledger.contains("data-query=\"q-sales-all-sources\" aria-pressed=\"false\""), "{ledger}");
    assert!(!ledger.contains("title=\"Dimension · region · text(12)\""), "the ledger's own fields only: {ledger}");

    // The fields the selected visual holds are pressed, on its own query, whichever was open; a click takes one out.
    let held = queries_pane(&with(request("en", None), json!({"visual": "v-line", "query": "q-sales-all-sources"}))).unwrap();
    assert!(held.contains("data-query=\"q-ledger-pg\" aria-pressed=\"true\""), "{held}");
    let pressed: Vec<&str> = held.split("class=\"fld ").skip(1).filter(|b| b.contains("aria-pressed=\"true\"")).map(|b| b.split("data-value=\"").nth(1).unwrap().split('"').next().unwrap()).collect();
    assert_eq!(pressed, ["month", "revenue"], "{held}");
    let ro = queries_pane(&request("en", Some("Archived.")).to_string()).unwrap();
    assert!(!ro.contains("draggable=\"true\"") && ro.contains("data-change=\"toggle\""), "seen, not chosen: {ro}");

    // A query that does not check says why, in its card.
    let mut broken = request("en", None);
    broken["opened"]["insight"]["queries"][1]["dataset"] = json!({"tables": [{"table": "ledger", "alias": "l"}], "fields": [{"table": "l", "column": "nps"}]});
    let pane = queries_pane(&broken.to_string()).unwrap();
    let card = &pane[pane.find("<li class=\"qcard bad\">").expect("a bad card")..];
    assert!(card[..card.find("</li>").unwrap()].contains("nps"), "{card}");

    let pt = queries_pane(&request("pt", None).to_string()).unwrap();
    assert!(pt.contains("9 visuais") && pt.contains("<span>Tipo de dado</span>") && pt.contains("title=\"Medida · revenue · decimal\""), "{pt}");
}

/// Spec 118 T27: an insight on no model reads the project's queries. The pane starts a new one in the Queries step, and the
/// open card leads to its own there.
#[test]
fn on_queries_the_pane_leads_to_the_queries_step() {
    let mut base = request("en", None);
    let insight = &mut base["opened"]["insight"];
    insight.as_object_mut().unwrap().remove("model");
    insight["queries"] = json!([
        {"id": "q-sales", "name": "Sales", "source": "sales", "lang": "sql", "dataset": {"tables": [{"table": "sales"}], "all": true}},
        {"id": "q-ledger", "name": "Ledger", "source": "ledger_q", "lang": "sql", "dataset": {"tables": [{"table": "ledger_q"}], "all": true}},
    ]);
    base["catalog"]["model"] = Value::Null;
    let pane = queries_pane(&with(base.clone(), json!({"query": "q-ledger"}))).unwrap();
    assert!(pane.contains("data-mode=\"data\">+ New query</button>"), "{pane}");
    assert!(!pane.contains("semantic model"), "{pane}");
    // Neither query is in this catalog, so neither card opens; its problem is in the card.
    assert_eq!(pane.matches("<li class=\"qcard").count(), 2);
    assert!(pane.contains("bad\">"), "{pane}");
}

/// T52: a stored query the grammar cannot read says why in its card.
#[test]
fn a_query_the_studio_cannot_show_says_why() {
    let mut base = request("en", None);
    base["opened"]["insight"]["queries"][1].as_object_mut().unwrap().remove("dataset");
    base["opened"]["queryProblems"] = json!({"q-ledger-pg": "expected FROM"});
    let pane = queries_pane(&base.to_string()).unwrap();
    assert!(pane.contains("<li class=\"qcard bad\">") && pane.contains("expected FROM"), "{pane}");
}
