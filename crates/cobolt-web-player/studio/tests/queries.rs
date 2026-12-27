// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 124: the Studio on an insight that reads queries (prep flows) and no model.
//!
//! T2: the catalog `api/catalog` answers carries the project's queries, each a flow with its curated fields as the IDE
//! checked them, so a visual that reads one resolves on the canvas, its roles taken from the query's Output.

use std::path::{Path, PathBuf};

use cobolt_insight::enrich::Providers;
use cobolt_insight::flow::{Flow, FlowContext};
use cobolt_insight::model::datasource::DataSource;
use cobolt_insight::player::PlayerDoc;
use cobolt_insight_studio::{canvas_doc, queries_pane};
use serde_json::{json, Value};

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/PowerInsights")
}

fn sources() -> Vec<DataSource> {
    ["LEDGER", "CUSTMAST", "TICKETS", "TARGETS"]
        .iter()
        .map(|n| DataSource::from_toml(&std::fs::read_to_string(example().join(format!("insights/datasources/{n}.cdsrc"))).unwrap()).unwrap())
        .collect()
}

const LEDGER_Q: &str = r#"{ "format": 1, "name": "ledger_q", "label": "Ledger", "nodes": [
  { "id": "ledger", "kind": "source", "source": "LEDGER", "columns": ["month", "channel", "revenue"] },
  { "id": "out", "kind": "output", "inputs": ["ledger"], "fields": [
    { "column": "month", "label": "Month", "role": "dimension" },
    { "column": "channel", "label": "Channel", "role": "dimension" },
    { "column": "revenue", "label": "Revenue", "role": "measure", "agg": "sum" } ] } ] }"#;

/// The catalog's entry for `ledger_q`, as the IDE answers it: the flow and the fields its check gave.
fn query_entry(sources: &[DataSource]) -> Value {
    let flow = Flow::from_json(LEDGER_Q).unwrap();
    let providers = Providers::product();
    let refs = providers.refs();
    let a = flow.analyze(&FlowContext { sources, providers: &refs });
    assert!(a.is_ok(), "{:?}", a.problems);
    json!({"flow": flow, "fields": a.fields})
}

/// An insight on no model: one page, a column chart of revenue by month on `q-ledger`, which reads `ledger_q`.
fn insight() -> Value {
    json!({
        "format": 1, "id": "on-queries", "name": "On queries",
        "queries": [{ "id": "q-ledger", "name": "Ledger", "source": "ledger_q", "lang": "sql", "text": "SELECT *\nFROM ledger_q" }],
        "pages": [{ "id": "page-1", "name": "Page 1", "visuals": [{
            "id": "v-col", "type": "column", "query": "q-ledger", "title": "Revenue by Month", "dim": "month", "measure": "revenue",
            "layout": { "desktop": { "x": 0, "y": 0, "w": 6, "h": 4 } } }] }]
    })
}

fn request(queries: Vec<Value>) -> String {
    let sources = sources();
    let entries: Vec<Value> = sources.iter().map(|s| json!({"rel": "", "source": s})).collect();
    json!({
        "lang": "en",
        "opened": {"id": "on-queries", "insight": insight(), "state": "created", "readOnly": null, "errors": [], "warnings": []},
        "catalog": {"model": null, "sources": entries, "queries": queries, "problems": [], "maxRows": 50000},
    })
    .to_string()
}

#[test]
fn a_visual_that_reads_a_query_resolves_on_the_canvas_from_the_catalog_s_queries() {
    let entry = query_entry(&sources());
    let canvas: Value = serde_json::from_str(&canvas_doc(&request(vec![entry])).unwrap()).unwrap();
    assert!(canvas["broken"].as_object().unwrap().is_empty(), "{}", canvas["broken"]);
    let doc = PlayerDoc::from_json(canvas["doc"].as_str().unwrap()).expect("the part reads it");
    let text = serde_json::to_string(&doc).unwrap();
    assert!(text.contains("\"Revenue\"") && text.contains("\"Month\""), "the query's labels: {text}");

    // Without the queries in the catalog (an IDE before 2.1.234), the same visual cannot resolve, and says why.
    let canvas: Value = serde_json::from_str(&canvas_doc(&request(Vec::new())).unwrap()).unwrap();
    let broken = canvas["broken"].as_object().unwrap();
    assert!(broken.contains_key("v-col"), "{broken:?}");
}

/// T4 (R14, AC3): a dropped visual reads the query chosen, not the first data source; with none chosen, the insight's
/// first query; and an insight on no model with no query says to make one.
#[test]
fn a_dropped_visual_reads_the_chosen_query() {
    use cobolt_insight_studio::drop_visual;
    let entry = query_entry(&sources());
    let mut req: Value = serde_json::from_str(&request(vec![entry])).unwrap();
    // A second query of the same flow, so the choice shows.
    req["opened"]["insight"]["queries"].as_array_mut().unwrap().push(json!({ "id": "q-two", "name": "Two", "source": "ledger_q", "lang": "sql", "text": "SELECT *\nFROM ledger_q" }));
    let drop = |req: &Value, query: Option<&str>| -> Result<Value, String> {
        let mut r = req.clone();
        r["page"] = json!("page-1");
        r["kind"] = json!("bar");
        if let Some(q) = query {
            r["query"] = json!(q);
        }
        drop_visual(&r.to_string()).map(|t| serde_json::from_str(&t).unwrap())
    };
    let added = |d: &Value| d["patch"].as_array().unwrap().iter().find(|op| op["path"].as_str().unwrap().contains("/visuals")).unwrap()["value"].clone();

    let chosen = drop(&req, Some("q-two")).unwrap();
    assert_eq!(added(&chosen)["query"], "q-two");
    assert_eq!((added(&chosen)["dim"].as_str(), added(&chosen)["measure"].as_str()), (Some("month"), Some("revenue")), "slots from the query's fields");
    assert!(!chosen["patch"].to_string().contains("\"/queries"), "no query of a data source is added: {}", chosen["patch"]);

    let first = drop(&req, None).unwrap();
    assert_eq!(added(&first)["query"], "q-ledger");

    req["opened"]["insight"]["queries"] = json!([]);
    req["opened"]["insight"]["pages"][0]["visuals"] = json!([]);
    let e = drop(&req, None).unwrap_err();
    assert!(e.contains("reads queries"), "{e}");
}

/// T5 (R1, R2, R4): the step bar in every language, the step an insight opens on, and the Sources step's stage.
#[test]
fn the_three_steps_their_words_the_opening_step_and_the_sources_step() {
    use cobolt_insight_studio::steps::{self, StepTexts, LANGS};
    use cobolt_insight_studio::{opening_step, sources_stage};
    for t in LANGS {
        assert!(t.all().iter().all(|s| !s.trim().is_empty()), "{}: a step's word is missing", t.code);
        let bar = steps::bar(t, "Preview", "data");
        let order: Vec<&str> = bar.match_indices("data-mode=\"").map(|(i, _)| &bar[i + 11..i + 11 + bar[i + 11..].find('"').unwrap()]).collect();
        assert_eq!(order, ["sources", "data", "design", "preview"], "{}", t.code);
        assert!(bar.contains(&format!("<i aria-hidden=\"true\">2</i>{}", t.queries)), "{}: {bar}", t.code);
        assert_eq!(bar.matches("aria-pressed=\"true\"").count(), 1);
    }

    // A query used and visuals: Design. No query and no model: Queries. No data source: Sources.
    let entry = query_entry(&sources());
    let full = request(vec![entry.clone()]);
    assert_eq!(opening_step(&full).unwrap(), "design");
    let mut v: Value = serde_json::from_str(&full).unwrap();
    v["opened"]["insight"]["queries"] = json!([]);
    v["opened"]["insight"]["pages"][0]["visuals"] = json!([]);
    assert_eq!(opening_step(&v.to_string()).unwrap(), "data");
    v["catalog"]["sources"] = json!([]);
    assert_eq!(opening_step(&v.to_string()).unwrap(), "sources");
    let empty = sources_stage(&v.to_string()).unwrap();
    assert!(empty.contains(StepTexts::of("en").needs_source) && empty.contains(StepTexts::of("en").add_in_ide), "{empty}");

    // The Sources step: every source listed; the one chosen with its columns and its first rows.
    let mut asked: Value = serde_json::from_str(&full).unwrap();
    asked["table"] = json!("ledger");
    asked["sample"] = json!({"table": "ledger", "columns": ["month", "revenue"], "rows": [["Jan", 1000], ["Feb", null]]});
    let stage = sources_stage(&asked.to_string()).unwrap();
    for s in sources() {
        assert!(stage.contains(&format!("data-source-table=\"{}\"", s.table.name)), "{}", s.name);
    }
    assert!(stage.contains("<td>revenue</td>") && stage.contains("<td>1000</td>") && stage.contains("<td>Jan</td>"), "{stage}");
    asked["sample"] = json!({"error": "LEDGER cannot be read"});
    assert!(sources_stage(&asked.to_string()).unwrap().contains("LEDGER cannot be read"));
}

/// T5 (R7–R9): the Queries step marks the queries the insight uses, offers to use the open one or stop using it,
/// and makes a new query of a data source.
#[test]
fn the_queries_step_marks_the_used_queries_and_offers_to_use_the_open_one() {
    use cobolt_insight_studio::flow_stage;
    use cobolt_insight_studio::steps::StepTexts;
    let t = StepTexts::of("en");
    let flow = serde_json::to_value(Flow::from_json(LEDGER_Q).unwrap()).unwrap();
    let arg = |used: Value| {
        json!({
            "lang": "en",
            "flows": {"flows": [{"name": "ledger_q", "label": "Ledger", "problems": 0}, {"name": "other", "label": "Other", "problems": 0}]},
            "flow": {"name": "ledger_q", "flow": flow, "analysis": {}, "sources": [], "providers": []},
            "selected": "", "edge": "",
            "used": used, "sources": [{"name": "LEDGER", "table": "ledger"}], "hint": t.hint_queries,
        })
        .to_string()
    };
    let used = flow_stage(&arg(json!(["ledger_q"]))).unwrap();
    assert_eq!(used.matches("class=\"fused\"").count(), 1, "only the used one is marked");
    assert!(used.contains("data-flowact=\"use\" data-used=\"true\"") && used.contains(t.stop_using), "{used}");
    assert!(used.contains("name=\"source\"") && used.contains("<option value=\"LEDGER\">"), "a new query of a data source");
    assert!(used.contains(t.hint_queries));
    let not = flow_stage(&arg(json!([]))).unwrap();
    assert!(not.contains("data-used=\"false\"") && not.contains(t.use_it));
    // Opened on a flow alone (no insight): no marks and no button.
    let alone = flow_stage(&arg(Value::Null)).unwrap();
    assert!(!alone.contains("data-flowact=\"use\"") && !alone.contains("fused"));
}

/// T5: on an insight with no model, the Data card's queries come from step 2: no new dataset over a raw table.
#[test]
fn an_insight_on_no_model_makes_its_queries_in_step_2() {
    use cobolt_insight_studio::queries_pane;
    let mut v: Value = serde_json::from_str(&request(vec![query_entry(&sources())])).unwrap();
    v["opened"]["insight"].as_object_mut().unwrap().remove("model");
    let pane = queries_pane(&v.to_string()).unwrap();
    assert!(!pane.contains("data-role=\"new-dataset\""), "{pane}");
    assert!(pane.contains("data-mode=\"data\""), "{pane}");
}

/// T6 (R5, R6): *Add data source* in the Sources step: the places, the tables ticked, a look, and Add, in every language.
#[test]
fn the_sources_step_adds_a_data_source() {
    use cobolt_insight_studio::sources_stage;
    use cobolt_insight_studio::steps::{StepTexts, LANGS};
    let mut v: Value = serde_json::from_str(&request(vec![])).unwrap();
    let places = json!({"connections": ["LEDGER"], "indexed": [], "csv": ["data/targets.csv"], "files": ["data/orders.xlsx", "data/rates.json"], "rest": ["Shop API"], "s3": ["Store"], "programs": ["RECEIVABLES"], "unread": ["broken.cbl:3: a <b>"]});
    v["adding"] = json!({"places": places, "kind": "", "name": "", "tables": [], "ticked": []});
    for t in LANGS {
        v["lang"] = json!(t.code);
        let s = sources_stage(&v.to_string()).unwrap().replace("&#39;", "'");
        assert!(s.contains("data-place-kind=\"sql\" data-place=\"LEDGER\"") && s.contains("data-place=\"data/targets.csv\""), "{}: {s}", t.code);
        assert!(s.contains("data-place-kind=\"program\" data-place=\"RECEIVABLES\"") && s.contains(t.programs), "{}: {s}", t.code);
        assert!(s.contains("data-place-kind=\"file\" data-place=\"data/orders.xlsx\"") && s.contains(t.documents), "{}: {s}", t.code);
        assert!(s.contains("data-place-kind=\"rest\" data-place=\"Shop API\"") && s.contains(t.services), "{}: {s}", t.code);
        assert!(s.contains("data-place-kind=\"s3\" data-place=\"Store\"") && s.contains(t.stores), "{}: {s}", t.code);
        assert!(s.contains("broken.cbl:3: a &lt;b&gt;"), "a program that does not parse says why: {s}");
        assert!(s.contains(t.choose_place) && s.contains(t.no_indexed) && s.contains(&format!("+ {}", t.add_source)), "{}", t.code);
        assert!(s.contains("data-sourceact=\"add\" disabled"), "nothing ticked, nothing to add");
        for (name, text) in [("tables_in", t.tables_in), ("read_by", t.read_by), ("add_many", t.add_many)] {
            assert_eq!(text.matches("{}").count(), 1, "{}: {name}", t.code);
        }
    }
    v["lang"] = json!("en");
    let t = StepTexts::of("en");
    v["adding"] = json!({
        "places": places, "kind": "sql", "name": "LEDGER",
        "tables": [{"name": "ledger", "readBy": "LEDGER"}, {"name": "orders", "readBy": null}, {"name": "a<b", "readBy": null}],
        "ticked": ["orders", "a<b"], "table": "orders",
        "look": {"table": "orders", "columns": [{"name": "order_id", "type": "integer", "key": true, "sensitivity": null, "why": null}, {"name": "email", "type": "text", "key": false, "sensitivity": "personal", "why": "its name says email"}], "rows": [["10", "ana@example.com"]]},
        "problems": ["ORDERS: taken"],
    });
    let s = sources_stage(&v.to_string()).unwrap();
    assert!(s.contains("already read by LEDGER") && s.contains("data-tick=\"orders\" aria-label=\"orders\" checked"), "{s}");
    assert!(s.contains("a&lt;b") && !s.contains("a<b"), "a table's name is text");
    assert!(s.contains("Add 2 tables") && !s.contains("data-sourceact=\"add\" disabled"), "{s}");
    assert!(s.contains("<td>Integer</td><td>✓</td>") && s.contains("title=\"its name says email\">Personal"), "{s}");
    assert!(s.contains("ana@example.com") && s.contains("ORDERS: taken") && !s.contains("data-csv"), "{s}");
    // While it reads, Add waits; a CSV file asks its separator and header.
    v["adding"]["busy"] = json!(true);
    let busy = sources_stage(&v.to_string()).unwrap();
    assert!(busy.contains("data-sourceact=\"add\" disabled") && busy.contains(t.reading));
    v["adding"]["kind"] = json!("csv");
    assert!(sources_stage(&v.to_string()).unwrap().contains("data-csv=\"delimiter\""));
    // A sheet's first row may not name its columns; a JSON file's members always do.
    v["adding"]["kind"] = json!("file");
    for (name, header) in [("data/orders.xlsx", true), ("data/rates.json", false)] {
        v["adding"]["name"] = json!(name);
        let s = sources_stage(&v.to_string()).unwrap();
        assert!(s.contains("data-csv=\"header\"") == header && !s.contains("data-csv=\"delimiter\""), "{name}: {s}");
    }
    // A file on S3: its path is asked, and what a CSV file or a sheet asks once it was read.
    for (path, tables, header, delimiter) in [("s3://sales-2026/a.csv", json!([]), false, false), ("s3://sales-2026/a.csv", json!([{"name": "s3://sales-2026/a.csv"}]), true, true), ("s3://sales-2026/a.xlsx", json!([{"name": "Sales"}]), true, false), ("s3://sales-2026/a.json", json!([{"name": "$"}]), false, false)] {
        v["adding"] = json!({"places": places, "kind": "s3", "name": "Store", "path": path, "tables": tables, "ticked": []});
        let s = sources_stage(&v.to_string()).unwrap();
        assert!(s.contains("data-service") && s.contains("placeholder=\"s3://bucket/folder/file.csv\"") && s.contains(&t.store_note.replace('\'', "&#39;")), "{s}");
        assert_eq!((s.contains("data-csv=\"header\""), s.contains("data-csv=\"delimiter\"")), (header, delimiter), "{path}: {s}");
    }
    // A service: its path is asked before anything is read.
    v["adding"] = json!({"places": places, "kind": "rest", "name": "Shop API", "path": "/orders?a=\"1\"", "tables": [], "ticked": []});
    let s = sources_stage(&v.to_string()).unwrap();
    assert!(s.contains("<form class=\"scsv\" data-service>") && s.contains("value=\"/orders?a=&quot;1&quot;\"") && s.contains(t.read_service), "{s}");
}

/// Spec 118 T27: the Data card opens a query's card with the fields its Output gives, and leads to it in the Queries
/// step, where it is changed.
#[test]
fn an_open_query_lists_its_fields_and_leads_to_the_queries_step() {
    // As the IDE answers an insight: what a query reads, in place of its text.
    let mut asked: Value = serde_json::from_str(&request(vec![query_entry(&sources())])).unwrap();
    let q = asked["opened"]["insight"]["queries"][0].as_object_mut().unwrap();
    q.remove("text");
    q.insert("dataset".into(), json!({"tables": [{"table": "ledger_q"}], "all": true}));
    let pane = queries_pane(&asked.to_string()).unwrap();
    assert!(pane.contains("title=\"Measure · revenue · decimal\"") && pane.contains("title=\"Dimension · month · text(7)\""), "{pane}");
    assert!(pane.contains("data-open-query=\"ledger_q\">Open this query in step 2</button>"), "{pane}");
}
