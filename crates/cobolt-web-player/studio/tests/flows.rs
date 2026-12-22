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

/// The product's providers, and an outside service (spec 118 T22).
fn providers() -> &'static [&'static dyn cobolt_insight::flow::Provider] {
    static LIST: std::sync::OnceLock<Vec<&'static dyn cobolt_insight::flow::Provider>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| {
        let ratings = cobolt_insight::enrich::connector::Connector::from_toml(
            "format = 1\nname = \"ratings\"\nsends_to = \"Acme <Data>\"\nlicence = \"CC0-1.0\"\n[request]\nurl = \"https://api.acme.example/{company}\"\nauth = { env = \"ACME_DATA_KEY\" }\n\
             [[inputs]]\nname = \"company\"\n[[outputs]]\nname = \"rating\"\nfrom = \"/rating\"\n",
        )
        .unwrap();
        let mut list = cobolt_insight::enrich::builtin().to_vec();
        list.push(Box::leak(Box::new(ratings)));
        list
    })
}

/// What `api/flow` answers for `doc`, as `cobolt-project-tools` `insight_flow::open` builds it.
fn opened(doc: &Value) -> Value {
    let ds = sources();
    let flow = Flow::from_json(&doc.to_string()).unwrap_or_else(|e| panic!("{e}: {doc}"));
    let a = flow.analyze(&FlowContext { sources: &ds, providers: providers() });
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
        "providers": cobolt_insight::enrich::catalogue(providers()),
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
    assert!(none.contains("No queries yet") && none.contains("data-flowact=\"new\""));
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

    // A palette step needs a step to follow; Enrich needs a provider.
    assert!(flows::add(&json!({"flow": o, "kind": "filter", "after": ""})).is_err());
    let mut none = o.clone();
    none["providers"] = json!([]);
    assert_eq!(flows::add(&json!({"flow": none, "kind": "enrich", "after": "join"})).unwrap_err(), "this project has no enrichment provider");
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
    // T17: a page past the first offers the pager, each header sorts, and the sorted one says which way.
    let paged = flows::preview_grid(&json!({"lang": "en", "preview": {"columns": [{"name": "a", "type": "text"}, {"name": "b", "type": "decimal"}],
        "rows": [["x", "1"], ["y", "2"]], "total": 450, "offset": 200, "limit": 200, "sort": {"column": 1, "desc": true}, "sampleRows": 1000, "ms": 37}}));
    assert!(paged.contains("450 rows, from the first 1000 rows of each source · read in 37 ms"), "{paged}");
    assert!(paged.contains("data-fpage=\"0\">‹ Previous</button><span>Rows 201–202 of 450</span><button type=\"button\" class=\"btn sm\" data-fpage=\"202\">Next ›"), "{paged}");
    assert!(paged.contains("<th aria-sort=\"none\"><button type=\"button\" class=\"fsort\" data-fsort=\"0\" data-fdesc=\"0\""), "{paged}");
    assert!(paged.contains("<th aria-sort=\"descending\"><button type=\"button\" class=\"fsort\" data-fsort=\"1\" data-fdesc=\"0\""), "again: the other way, {paged}");
    let one_page = flows::preview_grid(&json!({"lang": "en", "preview": {"columns": [{"name": "a", "type": "text"}], "rows": [["x"]], "total": 1, "offset": 0, "limit": 200}}));
    assert!(!one_page.contains("fpager"), "no pager for one page");
}

/// Applies one setting of step `id` and answers the flow after it.
fn setting(doc: &Value, id: &str, what: &str, value: &str, extra: Value) -> Value {
    let mut arg = json!({"lang": "en", "flow": opened(doc), "id": id, "what": what, "value": value});
    for (k, v) in extra.as_object().unwrap() {
        arg[k] = v.clone();
    }
    let answer = flows::set_step(&arg).unwrap_or_else(|e| panic!("{what} {value}: {e}"));
    apply(doc, &answer["patch"])
}

fn node<'a>(doc: &'a Value, id: &str) -> &'a Value {
    doc["nodes"].as_array().unwrap().iter().find(|n| n["id"] == id).unwrap_or_else(|| panic!("no step {id}"))
}

fn problems_of(doc: &Value, id: &str) -> Vec<String> {
    opened(doc)["analysis"]["problems"].as_array().unwrap().iter().filter(|p| p["node"] == id).map(|p| p["text"].as_str().unwrap().to_string()).collect()
}

fn add_after(doc: &Value, kind: &str, after: &str) -> Value {
    apply(doc, &flows::add(&json!({"flow": opened(doc), "kind": kind, "after": after})).unwrap()["patch"])
}

fn check(doc: &Value, id: &str, at: Option<usize>, formula: &str) -> (bool, String) {
    let v = flows::check_formula(&json!({"lang": "en", "flow": opened(doc), "id": id, "at": at, "formula": formula}));
    (v["ok"].as_bool().unwrap(), v["text"].as_str().unwrap().to_string())
}

#[test]
fn each_kind_of_step_is_set_in_the_inspector_and_the_engine_agrees() {
    let mut doc: Value = serde_json::from_str(include_str!("../../../cobolt-insight/tests/fixtures/sales.cflow")).unwrap();

    // A filter, its formula checked as it is typed against the columns it reads.
    doc = add_after(&doc, "filter", "with_tickets");
    assert_eq!(check(&doc, "filter", None, ""), (false, "Write a formula.".into()));
    assert_eq!(check(&doc, "filter", None, "[revenue] + 1"), (false, "A filter's formula must give TRUE or FALSE.".into()));
    let (ok, said) = check(&doc, "filter", None, "[revenu] > 1");
    assert!(!ok && said.starts_with("At character"), "{said}");
    assert_eq!(check(&doc, "filter", None, "[revenue] > 1000 AND [channel] <> \"Internal\""), (true, "The formula gives TRUE or FALSE.".into()));
    doc = setting(&doc, "filter", "formula", "[revenue] > 1000 AND [channel] <> \"Internal\"", json!({}));
    assert!(problems_of(&doc, "filter").is_empty(), "{:?}", problems_of(&doc, "filter"));

    // Calculations, each reading the ones above it.
    doc = add_after(&doc, "calculate", "filter");
    doc = setting(&doc, "calculate", "calc-add", "", json!({}));
    doc = setting(&doc, "calculate", "calc-add", "", json!({}));
    let names: Vec<&str> = node(&doc, "calculate")["columns"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["new_column", "new_column_2"]);
    doc = setting(&doc, "calculate", "calc-name", " net ", json!({"at": 0}));
    doc = setting(&doc, "calculate", "calc-formula", "[revenue] - [cost]", json!({"at": 0}));
    doc = setting(&doc, "calculate", "calc-name", "net_share", json!({"at": "1"}));
    assert_eq!(check(&doc, "calculate", Some(1), "DIVIDE([net], [revenue])"), (true, "The formula gives a number.".into()));
    assert!(!check(&doc, "calculate", Some(0), "DIVIDE([net], [revenue])").0, "a column reads only the ones above it");
    doc = setting(&doc, "calculate", "calc-formula", "DIVIDE([net], [revenue])", json!({"at": 1}));
    doc = setting(&doc, "calculate", "calc-type", "decimal", json!({"at": 1}));
    assert_eq!(node(&doc, "calculate")["columns"][1]["type"], "decimal");
    doc = setting(&doc, "calculate", "calc-type", "", json!({"at": 1}));
    assert!(node(&doc, "calculate")["columns"][1].get("type").is_none(), "From the formula: no type written");
    assert!(problems_of(&doc, "calculate").is_empty(), "{:?}", problems_of(&doc, "calculate"));

    // An aggregate: groups in the order the step reads them, values that name a column when they need one.
    doc = add_after(&doc, "aggregate", "calculate");
    doc = setting(&doc, "aggregate", "group", "", json!({"column": "region", "checked": true}));
    doc = setting(&doc, "aggregate", "group", "", json!({"column": "month", "checked": true}));
    assert_eq!(node(&doc, "aggregate")["group"], json!(["month", "region"]));
    doc = setting(&doc, "aggregate", "value-add", "", json!({}));
    assert_eq!(node(&doc, "aggregate")["values"][1], json!({"name": "sum_revenue", "op": "sum", "column": "revenue"}));
    doc = setting(&doc, "aggregate", "value-op", "avg", json!({"at": 0}));
    assert_eq!(node(&doc, "aggregate")["values"][0], json!({"name": "row_count", "op": "avg", "column": "revenue"}), "an average reads a column");
    doc = setting(&doc, "aggregate", "value-op", "count", json!({"at": 0}));
    doc = setting(&doc, "aggregate", "value-column", "", json!({"at": 0}));
    assert_eq!(node(&doc, "aggregate")["values"][0], json!({"name": "row_count", "op": "count"}));
    doc = setting(&doc, "aggregate", "group", "", json!({"column": "region", "checked": false}));
    assert_eq!(node(&doc, "aggregate")["group"], json!(["month"]));
    assert!(problems_of(&doc, "aggregate").is_empty(), "{:?}", problems_of(&doc, "aggregate"));

    // Fields: a change that changes nothing is not kept.
    doc = add_after(&doc, "fields", "aggregate");
    doc = setting(&doc, "fields", "field-rename", "revenue", json!({"column": "sum_revenue"}));
    doc = setting(&doc, "fields", "field-remove", "", json!({"column": "row_count", "checked": true}));
    assert_eq!(node(&doc, "fields")["columns"], json!([{"column": "sum_revenue", "rename": "revenue"}, {"column": "row_count", "remove": true}]));
    doc = setting(&doc, "fields", "field-remove", "", json!({"column": "row_count", "checked": false}));
    assert_eq!(node(&doc, "fields")["columns"], json!([{"column": "sum_revenue", "rename": "revenue"}]));
    let fields_out = opened(&doc)["analysis"]["schemas"]["fields"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(fields_out, ["month", "row_count", "revenue"]);

    // A join: its kind, and its pairs.
    doc = setting(&doc, "with_tickets", "how", "full", json!({}));
    doc = setting(&doc, "with_tickets", "on-remove", "", json!({"at": 1}));
    assert_eq!(node(&doc, "with_tickets")["on"], json!([["cust_id", "cust_id"]]));
    doc = setting(&doc, "with_tickets", "on-add", "", json!({}));
    assert_eq!(node(&doc, "with_tickets")["on"], json!([["cust_id", "cust_id"], ["month", "month"]]), "the next column both sides share");
    doc = setting(&doc, "with_tickets", "how", "left", json!({}));

    // The Output's fields.
    doc = setting(&doc, "out", "out-role", "measure", json!({"at": 0}));
    assert_eq!((node(&doc, "out")["fields"][0]["role"].as_str(), node(&doc, "out")["fields"][0]["agg"].as_str()), (Some("measure"), Some("count")), "text is counted");
    doc = setting(&doc, "out", "out-role", "dimension", json!({"at": 0}));
    assert!(node(&doc, "out")["fields"][0].get("agg").is_none());
    doc = setting(&doc, "out", "out-label", " Satisfaction ", json!({"at": 9}));
    doc = setting(&doc, "out", "out-remove", "", json!({"at": 8}));
    assert_eq!(node(&doc, "out")["fields"].as_array().unwrap().len(), 9);
    doc = setting(&doc, "out", "out-add", "orders", json!({}));
    assert_eq!(node(&doc, "out")["fields"][9], json!({"column": "orders", "label": "Orders", "role": "measure", "agg": "sum"}));
    assert!(problems_of(&doc, "out").is_empty(), "{:?}", problems_of(&doc, "out"));

    // A step renamed: what reads it and its place follow; a bad or taken name is refused, in the developer's language.
    doc = setting(&doc, "filter", "id", "big_sales", json!({}));
    assert_eq!(node(&doc, "calculate")["inputs"], json!(["big_sales"]));
    assert!(doc["layout"]["big_sales"].is_array() && doc["layout"].get("filter").is_none());
    let refuse = |value: &str, lang: &str| flows::set_step(&json!({"lang": lang, "flow": opened(&doc), "id": "big_sales", "what": "id", "value": value})).unwrap_err();
    assert_eq!(refuse("9x", "en"), "A step's name is letters, digits, _ and -, starting with a letter.");
    assert_eq!(refuse("out", "pt"), "Já existe outra etapa chamada out.");
    let foreign = flows::set_step(&json!({"flow": opened(&doc), "id": "big_sales", "what": "how", "value": "inner"})).unwrap_err();
    assert_eq!(foreign, "how is a setting of a join step, and big_sales is a filter step");
    assert!(flows::set_step(&json!({"flow": opened(&doc), "id": "with_tickets", "what": "how", "value": "cross"})).is_err());

    // The inspector draws each kind's editors.
    let o = opened(&doc);
    let draw = |id: &str, lang: &str| flows::stage(&json!({"lang": lang, "flows": {"flows": []}, "flow": o, "selected": id, "edge": ""}));
    assert!(draw("ledger", "en").contains("data-fset=\"source\"") && draw("ledger", "en").contains("<option value=\"LEDGER-PG\" selected>"));
    let join = draw("with_tickets", "en");
    assert!(join.contains("data-fset=\"how\"") && join.contains("data-fset=\"on-left\" data-at=\"1\"") && join.contains("data-fset=\"on-add\""), "{join}");
    let filter = draw("big_sales", "en");
    assert!(filter.contains("<textarea class=\"fcode\" data-fset=\"formula\"") && filter.contains("data-insert=\"[revenue]\"") && filter.contains("data-insert=\"FISCALQUARTER(\""));
    assert!(filter.contains("<p class=\"fcheck ok\" data-check>The formula gives TRUE or FALSE.</p>"), "{filter}");
    let calc = draw("calculate", "pt");
    assert!(calc.contains("data-fset=\"calc-formula\" data-at=\"1\"") && calc.contains("A fórmula dá um número.") && calc.contains("Pela fórmula"), "{calc}");
    let agg = draw("aggregate", "en");
    assert!(agg.contains("data-fset=\"group\" data-column=\"month\" checked") && agg.contains("data-fset=\"value-op\" data-at=\"1\""), "{agg}");
    let fields = draw("fields", "en");
    assert!(fields.contains("data-fset=\"field-rename\" data-column=\"sum_revenue\" value=\"revenue\""), "{fields}");
    let out = draw("out", "en");
    assert!(out.contains("data-fset=\"out-agg\" data-at=\"5\"") && out.contains("Curated fields") && !out.contains("<option value=\"orders\">"), "orders is used: {out}");
    // How a measure is written and which way is good news (spec 118 T27): left out of the file when they are the usual.
    assert!(out.contains("data-fset=\"out-format\" data-at=\"5\"") && out.contains("data-fset=\"out-better\" data-at=\"5\"") && !out.contains("data-fset=\"out-better\" data-at=\"0\""), "{out}");
    let field = |doc: &Value| node(doc, "out")["fields"][5].clone();
    let before = field(&doc);
    let mut set = setting(&doc, "out", "out-format", "money", json!({"at": 5}));
    set = setting(&set, "out", "out-better", "down", json!({"at": 5}));
    assert_eq!((&field(&set)["format"], &field(&set)["better"]), (&json!("money"), &json!("down")));
    assert!(problems_of(&set, "out").is_empty(), "{:?}", problems_of(&set, "out"));
    let shown = flows::stage(&json!({"lang": "en", "flow": opened(&set), "selected": "out"}));
    assert!(shown.contains("<option value=\"money\" selected>Money</option>") && shown.contains("<option value=\"down\" selected>↓ Lower</option>"), "{shown}");
    let mut usual = setting(&set, "out", "out-better", "up", json!({"at": 5}));
    usual = setting(&usual, "out", "out-format", "", json!({"at": 5}));
    assert!(field(&usual).get("better").is_none() && field(&usual).get("format").is_none(), "{before} {}", field(&usual));
    let grouped = setting(&set, "out", "out-role", "dimension", json!({"at": 5}));
    assert!(["agg", "format", "better"].iter().all(|k| field(&grouped).get(k).is_none()), "{}", field(&grouped));
    assert!(flows::set_step(&json!({"flow": opened(&doc), "id": "out", "what": "out-better", "value": "sideways", "at": 5})).is_err());
}

fn adds(doc: &Value, id: &str) -> Vec<(String, String)> {
    node(doc, id)["add"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect()
}

#[test]
fn an_enrich_step_is_added_from_the_palette_and_set_in_the_inspector() {
    let mut doc: Value = serde_json::from_str(include_str!("../../../cobolt-insight/tests/fixtures/sales.cflow")).unwrap();
    doc = add_after(&doc, "calculate", "customers");
    doc = setting(&doc, "calculate", "calc-add", "", json!({}));
    doc = setting(&doc, "calculate", "calc-name", "country", json!({"at": 0}));
    doc = setting(&doc, "calculate", "calc-formula", "IF([region] = \"South\", \"Brasil\", \"PRT\")", json!({"at": 0}));

    // Added after a step, it reads the column named like the provider's value and adds a first column.
    assert!(flows::stage(&json!({"lang": "en", "flow": opened(&doc), "selected": "calculate"})).contains("data-step=\"enrich\""));
    doc = add_after(&doc, "enrich", "calculate");
    let e = node(&doc, "enrich");
    assert_eq!((e["provider"].as_str(), &e["map"]), (Some("geo.country"), &json!({"country": "country"})));
    assert_eq!(adds(&doc, "enrich"), [("country_code".to_string(), "country_code".to_string())]);
    assert!(problems_of(&doc, "enrich").is_empty(), "{:?}", problems_of(&doc, "enrich"));

    // Columns picked, renamed and dropped.
    doc = setting(&doc, "enrich", "add-pick", "", json!({"column": "currency", "checked": true}));
    doc = setting(&doc, "enrich", "add-pick", "", json!({"column": "subregion_name", "checked": true}));
    doc = setting(&doc, "enrich", "add-name", " money ", json!({"column": "currency"}));
    doc = setting(&doc, "enrich", "add-pick", "", json!({"column": "country_code", "checked": false}));
    let mut got = adds(&doc, "enrich");
    got.sort();
    assert_eq!(got, [("money".to_string(), "currency".to_string()), ("subregion_name".to_string(), "subregion_name".to_string())]);
    assert!(problems_of(&doc, "enrich").is_empty(), "{:?}", problems_of(&doc, "enrich"));
    let cols: Vec<String> = opened(&doc)["analysis"]["schemas"]["enrich"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap().to_string()).collect();
    assert!(cols.ends_with(&["money".to_string(), "subregion_name".to_string()]), "{cols:?}");

    // The inspector shows the provider, what it looks up, what it adds, and the data it answers from.
    let html = flows::stage(&json!({"lang": "en", "flow": opened(&doc), "selected": "enrich"}));
    for part in ["data-fset=\"provider\"", "data-fset=\"map\" data-column=\"country\"", "data-fset=\"add-pick\" data-column=\"currency\" checked", "value=\"money\"", "Unicode CLDR 49.0.0 (Unicode-3.0)", "no value leaves it"] {
        assert!(html.contains(part), "{part}");
    }

    // Looking up another column: one the provider cannot read is a problem at the step.
    doc = setting(&doc, "enrich", "map", "", json!({"column": "country"}));
    assert!(problems_of(&doc, "enrich").iter().any(|p| p.contains("geo.country reads country")), "{:?}", problems_of(&doc, "enrich"));
    doc = setting(&doc, "enrich", "map", "country", json!({"column": "country"}));

    // Another provider: its own proposal; a setting of another kind of step is refused.
    doc = setting(&doc, "enrich", "provider", "geo.subdivision", json!({}));
    assert_eq!(node(&doc, "enrich")["provider"], "geo.subdivision");
    assert_eq!(adds(&doc, "enrich"), [("subdivision_code".to_string(), "subdivision_code".to_string())]);
    assert!(problems_of(&doc, "enrich").is_empty(), "{:?}", problems_of(&doc, "enrich"));
    let refused = flows::set_step(&json!({"lang": "en", "flow": opened(&doc), "id": "calculate", "what": "provider", "value": "geo.country"}));
    assert!(refused.unwrap_err().contains("a setting of a enrich step"));

    // An outside service (spec 118 R22): no column is chosen for the developer, the inspector says what leaves and to
    // whom, and the step asks for its purpose; another provider takes neither with it.
    doc = setting(&doc, "enrich", "provider", "web.ratings", json!({}));
    assert_eq!(node(&doc, "enrich")["map"], json!({}));
    let html = |doc: &Value| flows::stage(&json!({"lang": "en", "flow": opened(doc), "selected": "enrich"}));
    assert!(html(&doc).contains("sends the values of nothing yet to Acme &lt;Data&gt;"), "{}", html(&doc));
    assert!(!html(&doc).contains("ACME_DATA_KEY"), "not even the key's name reaches the page");
    doc = setting(&doc, "enrich", "map", "country", json!({"column": "company"}));
    assert!(problems_of(&doc, "enrich").iter().any(|p| p.contains("write its purpose first")), "{:?}", problems_of(&doc, "enrich"));
    doc = setting(&doc, "enrich", "purpose", " Rate our customers ", json!({}));
    doc = setting(&doc, "enrich", "expiry", "90", json!({}));
    assert_eq!((&node(&doc, "enrich")["purpose"], &node(&doc, "enrich")["expiry_days"]), (&json!("Rate our customers"), &json!(90)));
    let h = html(&doc);
    for part in ["sends the values of country to Acme", "data-fset=\"purpose\"", "Rate our customers", "data-fset=\"expiry\"", "value=\"90\"", "Data: Acme &lt;Data&gt; (CC0-1.0)"] {
        assert!(h.contains(part), "{part}: {h}");
    }
    assert!(!h.contains("no value leaves it"));
    assert!(problems_of(&doc, "enrich").iter().all(|p| p.contains("must be materialized")), "{:?}", problems_of(&doc, "enrich"));
    let bad = flows::set_step(&json!({"lang": "en", "flow": opened(&doc), "id": "enrich", "what": "expiry", "value": "soon"}));
    assert!(bad.unwrap_err().contains("not a number of days"));
    doc = setting(&doc, "enrich", "expiry", "", json!({}));
    assert!(node(&doc, "enrich").get("expiry_days").is_none());
    doc = setting(&doc, "enrich", "provider", "geo.country", json!({}));
    assert!(node(&doc, "enrich").get("purpose").is_none());
}

/// Spec 118 T23 (R26): a personal field of the Output asks for its readers, a special one also for its purpose; the
/// inspector writes them as the engine reads them, and the engine's check agrees.
#[test]
fn the_output_names_who_may_see_a_personal_field_and_why_a_special_one() {
    let mut doc: Value = serde_json::from_str(include_str!("../../../cobolt-insight/tests/fixtures/sales.cflow")).unwrap();
    let at = node(&doc, "out")["fields"].as_array().unwrap().iter().position(|f| f["column"] == "segment").unwrap();
    let draw = |doc: &Value| flows::stage(&json!({"lang": "en", "flows": {"flows": []}, "flow": opened(doc), "selected": "out", "edge": ""}));
    assert!(!draw(&doc).contains("data-fset=\"out-readers\""), "no gate on a field that is not personal");

    let i = doc["nodes"].as_array().unwrap().iter().position(|n| n["id"] == "out").unwrap();
    doc["nodes"][i]["fields"][at]["sensitivity"] = json!("personal");
    let html = draw(&doc);
    assert!(html.contains("Personal data: hidden from every reader until you name the groups that may see it."), "{html}");
    assert!(html.contains(&format!("data-fset=\"out-readers\" data-at=\"{at}\" value=\"\"")) && !html.contains("data-fset=\"out-purpose\""), "{html}");
    doc = setting(&doc, "out", "out-readers", " hr, audit ,, hr ", json!({"at": at}));
    assert_eq!(node(&doc, "out")["fields"][at]["readers"], json!(["hr", "audit"]));
    assert!(draw(&doc).contains("value=\"hr, audit\""));
    assert!(problems_of(&doc, "out").is_empty(), "{:?}", problems_of(&doc, "out"));

    // Special: the purpose is asked for, and the engine wants it once readers are named.
    doc["nodes"][i]["fields"][at]["sensitivity"] = json!("special");
    let html = draw(&doc);
    assert!(html.contains("Special personal data") && html.contains("data-fset=\"out-purpose\""), "{html}");
    assert!(problems_of(&doc, "out").iter().any(|p| p.contains("segment is special personal data")), "{:?}", problems_of(&doc, "out"));
    doc = setting(&doc, "out", "out-purpose", "  Payroll audit ", json!({"at": at}));
    assert_eq!(node(&doc, "out")["fields"][at]["purpose"], "Payroll audit");
    assert!(problems_of(&doc, "out").is_empty(), "{:?}", problems_of(&doc, "out"));
    // Emptied, each goes away.
    doc = setting(&doc, "out", "out-readers", " , ", json!({"at": at}));
    doc = setting(&doc, "out", "out-purpose", "", json!({"at": at}));
    assert!(node(&doc, "out")["fields"][at].get("readers").is_none() && node(&doc, "out")["fields"][at].get("purpose").is_none());
}

/// Spec 118 T19 (R14): the Output says when the flow's rows are computed. Live is the default and writes nothing;
/// Materialized asks for the minutes between refreshes (60 to begin with, empty for on command only), and the engine
/// checks them; Live again takes the setting away.
#[test]
fn the_output_sets_when_the_flow_is_refreshed() {
    let mut doc: Value = serde_json::from_str(include_str!("../../../cobolt-insight/tests/fixtures/sales.cflow")).unwrap();
    let draw = |doc: &Value| flows::stage(&json!({"lang": "en", "flows": {"flows": []}, "flow": opened(doc), "selected": "out", "edge": ""}));
    let all_problems = |doc: &Value| -> Vec<String> { opened(doc)["analysis"]["problems"].as_array().unwrap().iter().map(|p| p["text"].as_str().unwrap().to_string()).collect() };
    let html = draw(&doc);
    assert!(html.contains("data-fset=\"out-refresh\"") && html.contains("Computed from the sources each time a visual reads it.") && !html.contains("data-fset=\"out-every\""), "{html}");
    assert_eq!(setting(&doc, "out", "out-refresh", "live", json!({})), doc, "live is the default: nothing written");

    doc = setting(&doc, "out", "out-refresh", "materialized", json!({}));
    assert_eq!(doc["refresh"], json!({"mode": "materialized", "every_minutes": 60}));
    let html = draw(&doc);
    assert!(html.contains("data-fset=\"out-every\"") && html.contains("value=\"60\"") && html.contains("insight refresh"), "{html}");
    assert!(all_problems(&doc).is_empty(), "{:?}", all_problems(&doc));

    doc = setting(&doc, "out", "out-every", "2", json!({}));
    assert!(all_problems(&doc).iter().any(|p| p.contains("every 5 minutes at the most often")), "{:?}", all_problems(&doc));
    doc = setting(&doc, "out", "out-every", "", json!({}));
    assert_eq!(doc["refresh"], json!({"mode": "materialized"}), "on command only");
    assert!(all_problems(&doc).is_empty());
    let arg = json!({"lang": "en", "flow": opened(&doc), "id": "out", "what": "out-every", "value": "often"});
    assert!(flows::set_step(&arg).unwrap_err().contains("not a number of minutes"));

    doc = setting(&doc, "out", "out-refresh", "live", json!({}));
    assert!(doc.get("refresh").is_none(), "{doc}");
}
