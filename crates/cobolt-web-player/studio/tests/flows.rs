// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 118 T15: the Data mode's canvas. Each gesture's patch is applied as the IDE applies it, and the flow it leaves
//! is checked by the engine itself.
//!
//! ```text
//! cd crates/cobolt-web-player/studio && cargo test --test flows
//! ```

use cobolt_insight::flow::{Flow, FlowContext};
use cobolt_insight::model::DataSource;
use cobolt_insight_studio::flows;
use serde_json::{json, Value};

fn sources() -> Vec<DataSource> {
    [
        include_str!("../../../cobolt-insight/tests/fixtures/LEDGER-PG.cdsrc"),
        include_str!("../../../cobolt-insight/tests/fixtures/CUSTMAST.cdsrc"),
        include_str!("../../../cobolt-insight/tests/fixtures/TICKETS.cdsrc"),
        include_str!("../../../cobolt-insight/tests/fixtures/TARGETS.cdsrc"),
    ]
    .iter()
    .map(|t| DataSource::from_toml(t).unwrap())
    .collect()
}

/// What `api/flow` answers for `doc`, as `cobolt-project-tools` `insight_flow::open` builds it.
fn opened(doc: &Value) -> Value {
    let ds = sources();
    let flow = Flow::from_json(&doc.to_string()).unwrap_or_else(|e| panic!("{e}: {doc}"));
    let a = flow.analyze(&FlowContext { sources: &ds, providers: &[] });
    let schemas: serde_json::Map<String, Value> = flow
        .nodes
        .iter()
        .filter_map(|n| {
            let s = a.schema(n.id())?;
            Some((n.id().to_string(), s.iter().map(|c| json!({"name": c.name, "type": c.ty, "sensitivity": c.sensitivity, "hidden": c.hidden})).collect()))
        })
        .collect();
    json!({
        "name": flow.name,
        "flow": serde_json::from_str::<Value>(&flow.to_json()).unwrap(),
        "analysis": {
            "schemas": schemas,
            "fields": a.fields.iter().map(|f| json!({"name": f.name, "label": f.label, "role": f.role, "type": f.ty})).collect::<Vec<_>>(),
            "problems": a.problems.iter().map(|p| json!({"node": p.node, "path": p.path, "message": p.message, "text": p.to_string()})).collect::<Vec<_>>(),
        },
        "sources": ds.iter().map(|d| json!({"name": d.name, "table": d.table.name})).collect::<Vec<_>>(),
    })
}

/// RFC 6902's add, replace and remove, enough for the canvas's patches.
fn apply(doc: &Value, patch: &Value) -> Value {
    let mut out = doc.clone();
    for op in patch.as_array().unwrap() {
        let path = op["path"].as_str().unwrap();
        let (parent, last) = path.rsplit_once('/').unwrap();
        let target = if parent.is_empty() { &mut out } else { out.pointer_mut(parent).unwrap_or_else(|| panic!("no {parent}")) };
        match (op["op"].as_str().unwrap(), target) {
            ("add", Value::Array(a)) if last == "-" => a.push(op["value"].clone()),
            ("add", Value::Array(a)) => a.insert(last.parse().unwrap(), op["value"].clone()),
            ("add" | "replace", Value::Object(o)) => {
                o.insert(last.to_string(), op["value"].clone());
            }
            ("replace", Value::Array(a)) => a[last.parse::<usize>().unwrap()] = op["value"].clone(),
            ("remove", Value::Array(a)) => {
                a.remove(last.parse().unwrap());
            }
            ("remove", Value::Object(o)) => {
                o.remove(last);
            }
            other => panic!("{other:?}"),
        }
    }
    out
}

fn ids(doc: &Value) -> Vec<String> {
    doc["nodes"].as_array().unwrap().iter().map(|n| n["id"].as_str().unwrap().to_string()).collect()
}

fn problems(o: &Value) -> Vec<String> {
    o["analysis"]["problems"].as_array().unwrap().iter().map(|p| p["text"].as_str().unwrap().to_string()).collect()
}

#[test]
fn the_canvas_draws_every_step_and_connection_with_its_problems() {
    let doc: Value = serde_json::from_str(include_str!("../../../cobolt-insight/tests/fixtures/sales.cflow")).unwrap();
    let o = opened(&doc);
    let list = json!({"flows": [{"name": "sales_prepared", "label": "Sales (prepared)", "problems": 0}, {"name": "other", "label": "", "problems": 2}]});
    let m = flows::stage(&json!({"lang": "en", "flows": list, "flow": o, "selected": "with_customers", "edge": ""}));
    for id in ids(&doc) {
        assert!(m.contains(&format!("data-node=\"{id}\"")), "{id}");
    }
    assert_eq!(m.matches("class=\"fedge-hit\"").count(), 5, "ledger, customers → with_customers; it and tickets → with_tickets; → out");
    assert!(m.contains("data-edge=\"ledger&gt;with_customers\""));
    assert!(m.contains("class=\"fnode k-join sel\""), "the selected step");
    assert!(m.contains("inner: cust_id=cust_id"), "a join shows its keys");
    assert!(m.contains("<span class=\"fbad\">2</span>"), "a flow with problems says how many");
    assert!(!m.contains("data-in=\"ledger\"") && !m.contains("data-out=\"out\""), "a source reads nothing; an Output feeds nothing");
    assert!(m.contains("<h4>11 columns</h4>") || m.contains("columns</h4>"), "the selected step's columns");
    assert!(m.contains("data-preview-of=\"with_customers\""));
    // Six languages, and the palette waits for a step to follow.
    let pt = flows::stage(&json!({"lang": "pt", "flows": list, "flow": o, "selected": "", "edge": ""}));
    assert!(pt.contains("Juntar") && pt.contains("data-step=\"join\" title=\"Combinar") && pt.contains(" disabled>"), "{pt}");

    // A source the project lacks: the step says why, in its tooltip and the inspector.
    let broken = apply(&doc, &json!([{"op": "replace", "path": "/nodes/2/source", "value": "NOPE"}]));
    let b = opened(&broken);
    let m = flows::stage(&json!({"lang": "en", "flows": list, "flow": b, "selected": "tickets", "edge": ""}));
    assert!(m.contains("class=\"fnode k-source sel bad\""), "{m}");
    assert!(m.contains("There is no data source NOPE"), "{m}");
    // No flow yet: what a flow is for.
    let none = flows::stage(&json!({"lang": "en", "flows": {"flows": []}, "flow": null, "selected": "", "edge": ""}));
    assert!(none.contains("No flows yet") && none.contains("data-flowact=\"new\""));
}

#[test]
fn a_flow_is_built_on_the_canvas_one_gesture_at_a_time() {
    let mut doc = json!({"format": 1, "name": "sales_quick", "label": "Sales, quick", "nodes": []});
    let step = |doc: &Value, answer: Value| -> Value { apply(doc, &answer["patch"]) };

    // Two sources from the palette: named after their tables, placed one under the other.
    let a = flows::add(&json!({"flow": opened(&doc), "kind": "source", "source": "LEDGER-PG", "after": ""})).unwrap();
    assert_eq!(a["id"], "ledger");
    doc = step(&doc, a);
    doc = step(&doc, flows::add(&json!({"flow": opened(&doc), "kind": "source", "source": "CUSTMAST", "after": ""})).unwrap());
    assert_eq!(ids(&doc), ["ledger", "customers"]);
    assert_eq!((doc["layout"]["ledger"].clone(), doc["layout"]["customers"].clone()), (json!([32, 32]), json!([32, 128])));
    let again = flows::add(&json!({"flow": opened(&doc), "kind": "source", "source": "LEDGER-PG", "after": ""})).unwrap();
    assert_eq!(again["id"], "ledger_2", "a fresh id");

    // A join after the ledger, then the customers connected to it: the keys it proposes are the shared id only.
    let j = flows::add(&json!({"flow": opened(&doc), "kind": "join", "after": "ledger"})).unwrap();
    assert_eq!(j["id"], "join");
    doc = step(&doc, j);
    assert_eq!(doc["layout"]["join"], json!([288, 32]), "right of the step it follows");
    let c = flows::connect(&json!({"lang": "en", "flow": opened(&doc), "from": "customers", "to": "join"})).unwrap();
    doc = step(&doc, c);
    assert_eq!(doc["nodes"][2]["inputs"], json!(["ledger", "customers"]));
    assert_eq!(doc["nodes"][2]["on"], json!([["cust_id", "cust_id"]]));

    // A filter, and an Output that proposes its fields: numbers as measures, the rest dimensions, hidden keys left out.
    doc = step(&doc, flows::add(&json!({"flow": opened(&doc), "kind": "filter", "after": "join"})).unwrap());
    doc = apply(&doc, &json!([{"op": "replace", "path": "/nodes/3/formula", "value": "[channel] <> \"Internal\""}]));
    let out = flows::add(&json!({"flow": opened(&doc), "kind": "output", "after": "filter"})).unwrap();
    assert_eq!(out["id"], "out");
    doc = step(&doc, out);
    let fields = doc["nodes"][4]["fields"].as_array().unwrap().clone();
    let revenue = fields.iter().find(|f| f["column"] == "revenue").unwrap();
    assert_eq!((revenue["role"].as_str(), revenue["agg"].as_str(), revenue["label"].as_str()), (Some("measure"), Some("sum"), Some("Revenue")));
    let month = fields.iter().find(|f| f["column"] == "month").unwrap();
    assert_eq!(month["role"], "dimension");
    let o = opened(&doc);
    assert!(problems(&o).is_empty(), "the flow the gestures made is a good one: {:?}", problems(&o));
    assert!(o["analysis"]["fields"].as_array().unwrap().len() >= 8);

    // Refused: a loop, a step reading itself, a source reading anything; a second connection replaces a filter's input.
    let en = |from: &str, to: &str| flows::connect(&json!({"lang": "en", "flow": o, "from": from, "to": to}));
    assert_eq!(en("filter", "join").unwrap_err(), "That connection would make a loop.");
    assert_eq!(en("join", "join").unwrap_err(), "A step cannot read itself.");
    assert_eq!(en("join", "ledger").unwrap_err(), "A data source step reads no other step.");
    assert_eq!(flows::connect(&json!({"lang": "fr", "flow": o, "from": "filter", "to": "join"})).unwrap_err(), "Cette liaison formerait une boucle.");
    let re = apply(&doc, &en("customers", "filter").unwrap()["patch"]);
    assert_eq!(re["nodes"][3]["inputs"], json!(["customers"]));
    assert_eq!(en("join", "filter").unwrap()["patch"], json!([]), "already connected: nothing to do");

    // Moved, then the connection to the join cut, then the join deleted with every connection to it and its place.
    let moved = apply(&doc, &flows::move_to(&json!({"flow": o, "id": "out", "x": 900.4, "y": 40.6})).unwrap()["patch"]);
    assert_eq!(moved["layout"]["out"], json!([900, 41]));
    let cut = apply(&doc, &flows::unlink(&json!({"flow": o, "edge": "customers>join"})).unwrap()["patch"]);
    assert_eq!(cut["nodes"][2]["inputs"], json!(["ledger"]));
    let gone = apply(&doc, &flows::remove(&json!({"flow": o, "id": "join"})).unwrap()["patch"]);
    assert_eq!(ids(&gone), ["ledger", "customers", "filter", "out"]);
    assert_eq!(gone["nodes"][2]["inputs"], json!([]));
    assert!(gone["layout"].get("join").is_none());
    Flow::from_json(&gone.to_string()).expect("still a flow file, with a problem to fix");

    // A palette step needs a step to follow; Enrich waits for the providers.
    assert!(flows::add(&json!({"flow": o, "kind": "filter", "after": ""})).is_err());
    assert!(flows::add(&json!({"flow": o, "kind": "enrich", "after": "join"})).is_err());
}

#[test]
fn a_flow_without_a_layout_is_laid_out_by_depth() {
    let mut doc: Value = serde_json::from_str(include_str!("../../../cobolt-insight/tests/fixtures/sales.cflow")).unwrap();
    assert_eq!(flows::positions(&doc)["ledger"], (40, 60), "its own layout first");
    doc.as_object_mut().unwrap().remove("layout");
    let at = flows::positions(&doc);
    assert_eq!(at["ledger"], (32, 32));
    assert_eq!(at["customers"], (32, 128));
    assert_eq!(at["with_customers"].0, 288, "one column right of what it reads");
    assert_eq!(at["with_tickets"].0, 544);
    assert_eq!(at["out"].0, 800);
    // A grid row for a step's rows, NULL marked.
    let g = flows::preview_grid(&json!({"lang": "en", "preview": {"columns": [{"name": "a", "type": "text"}, {"name": "b", "type": "decimal"}], "rows": [["x<y", null]], "total": 1, "sampleRows": 1000}}));
    assert!(g.contains("<td>x&lt;y</td><td class=\"null\">NULL</td>") && g.contains("1 rows, from the first 1000 rows of each source"), "{g}");
}
