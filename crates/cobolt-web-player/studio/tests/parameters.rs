// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The parameters' editor in the Design step: each change's patch is applied as the IDE applies it, and the insight it leaves
//! is checked by the engine.

use cobolt_insight::model::DataSource;
use cobolt_insight_studio::doc::Doc;
use cobolt_insight_studio::filters::{self, FilterTexts, Shown};
use cobolt_insight_studio::parameters::{self, ParamTexts, LANGS};
use cobolt_insight_studio::{flow_formula, flow_set};
use serde_json::{json, Value};

fn source() -> DataSource {
    DataSource::from_toml(include_str!("../../../cobolt-insight/tests/fixtures/LEDGER-PG.cdsrc")).unwrap()
}

fn request(insight: &Value) -> Doc {
    Doc::from_value(&json!({ "opened": { "insight": insight }, "catalog": { "model": null, "sources": [{ "source": source() }] } })).unwrap()
}

/// An insight with a filter that is a list and one that is a range.
fn insight() -> Value {
    json!({ "format": 1, "id": "i", "name": "I", "pages": [{ "id": "p", "name": "P", "visuals": [] }],
        "filters": [{ "id": "f-month", "field": "month", "label": "Month", "kind": "values" }, { "id": "f-revenue", "field": "revenue", "label": "Revenue", "kind": "range" }],
        "queries": [{ "id": "q", "name": "Ledger", "source": "LEDGER", "lang": "sql", "text": format!("SELECT *\nFROM {}", source().table.name) }] })
}

/// `doc` with the operations of `made`'s patch done.
fn patched(doc: &Value, made: &Value) -> Value {
    let mut out = doc.clone();
    for op in made["patch"].as_array().unwrap() {
        let (above, last) = op["path"].as_str().unwrap().rsplit_once('/').unwrap();
        match (op["op"].as_str().unwrap(), out.pointer_mut(above).unwrap()) {
            ("add", Value::Array(a)) if last == "-" => a.push(op["value"].clone()),
            ("replace", Value::Array(a)) => a[last.parse::<usize>().unwrap()] = op["value"].clone(),
            ("remove", Value::Array(a)) => drop(a.remove(last.parse().unwrap())),
            ("remove", Value::Object(o)) => drop(o.remove(last).expect("what is removed is there")),
            (_, Value::Object(o)) => drop(o.insert(last.to_string(), op["value"].clone())),
            other => panic!("{other:?}"),
        }
    }
    out
}

fn apply(insight: &Value, made: &Value) -> Value {
    let out = patched(insight, made);
    let d = request(&out);
    let issues = cobolt_insight::validate::validate(&d.insight, &d.catalog().unwrap());
    assert!(issues.is_empty(), "{issues:?}");
    out
}

fn pane(v: &Value, open: Value) -> String {
    filters::pane(&request(v), &serde_json::from_value::<Shown>(json!({ "open": open })).unwrap(), FilterTexts::of("en"))
}

#[test]
fn a_parameter_is_added_changed_and_removed() {
    let t = ParamTexts::of("en");
    let set = |v: &Value, name: &str, what: &str, value: &str| parameters::set(&request(v), name, what, value, t);
    let made = parameters::add(&request(&insight()), t);
    let mut v = apply(&insight(), &made);
    assert_eq!((made["param"].as_str(), v["parameters"].as_array().unwrap().len()), (Some("parameter"), 1));
    assert_eq!(parameters::add(&request(&v), t)["param"], "parameter_2", "each has a name of its own");
    let html = pane(&v, json!(["param:parameter"]));
    assert!(html.contains("data-parambox=\"parameter\"><details open>") && html.contains("<code>?parameter=value</code>"), "{html}");

    // Its name, its type and what it holds when the address gives nothing: one value, then a list of them.
    v = apply(&v, &set(&v, "parameter", "name", "Year").unwrap());
    v = apply(&v, &set(&v, "year", "type", "int").unwrap());
    v = apply(&v, &set(&v, "year", "default", "2026").unwrap());
    assert!(set(&v, "year", "default", "soon").is_err() && set(&v, "year", "default", "2026\n2027").is_err() && set(&v, "year", "name", "a b").is_err());
    v = apply(&v, &set(&v, "year", "list", "true").unwrap());
    v = apply(&v, &set(&v, "year", "default", "2026\n\n2027").unwrap());
    assert_eq!(v["parameters"][0]["default"], json!(["2026", "2027"]));
    let html = pane(&v, json!([]));
    assert!(html.contains("<code>?year=2026&amp;year=2027</code>") && html.contains(">2026\n2027</textarea>"), "{html}");
    assert_eq!(set(&v, "year", "type", "int").unwrap()["patch"], json!([]), "nothing changed, nothing written");
    // What it holds goes with the type it was of; one value keeps the first of the list.
    assert_eq!(apply(&v, &set(&v, "year", "list", "false").unwrap())["parameters"][0]["default"], json!(["2026"]));
    assert!(apply(&v, &set(&v, "year", "type", "date").unwrap())["parameters"][0].get("default").is_none_or(|d| *d == json!([])));

    let gone = apply(&v, &set(&v, "year", "remove", "").unwrap());
    assert!(gone["parameters"].as_array().unwrap().is_empty());
    assert!(set(&gone, "year", "remove", "").is_err());
}

#[test]
fn a_filter_is_set_by_a_parameter_and_follows_it() {
    let t = ParamTexts::of("en");
    let link = |v: &Value, id: &str, part: &str, value: &str| {
        let d = request(v);
        parameters::set_link(&d, &filters::fields(&d), id, part, value, t)
    };
    let set = |v: &Value, name: &str, what: &str, value: &str| parameters::set(&request(v), name, what, value, t).unwrap();
    // A new one is named after the field, is of its type, and is a list where the filter is.
    let mut v = apply(&insight(), &link(&insight(), "f-month", "value", "+").unwrap());
    assert_eq!((&v["parameters"][0]["name"], &v["parameters"][0]["list"], &v["filters"][0]["param"]), (&json!("month"), &json!(true), &json!({ "value": "month" })));
    v = apply(&v, &link(&v, "f-revenue", "from", "+").unwrap());
    v = apply(&v, &link(&v, "f-revenue", "to", "+").unwrap());
    assert_eq!(v["filters"][1]["param"], json!({ "from": "revenue_from", "to": "revenue_to" }));
    // An end of a range is offered what may be one: not the list.
    let html = pane(&v, json!(["f-revenue"]));
    let from = html.split("data-paramlink=\"from\"").nth(1).unwrap().split("</select>").next().unwrap();
    assert!(from.contains("value=\"revenue_from\" selected") && from.contains("value=\"revenue_to\"") && !from.contains("value=\"month\""), "{from}");

    // Renamed, the filter follows; made a list, or removed, it no longer sets the range.
    v = apply(&v, &set(&v, "revenue_from", "name", "least"));
    assert_eq!(v["filters"][1]["param"], json!({ "from": "least", "to": "revenue_to" }));
    v = apply(&v, &set(&v, "least", "list", "true"));
    assert_eq!(v["filters"][1]["param"], json!({ "to": "revenue_to" }));
    v = apply(&v, &set(&v, "revenue_to", "remove", ""));
    assert!(v["filters"][1].get("param").is_none(), "{v}");
    v = apply(&v, &link(&v, "f-month", "value", "").unwrap());
    assert!(v["filters"][0].get("param").is_none(), "{v}");
    assert_eq!(link(&v, "f-month", "value", "").unwrap()["patch"], json!([]));
}

/// A query's own list of parameters is kept with what its formulas read, from the insight it is opened from.
#[test]
fn a_query_declares_the_parameters_its_formulas_read() {
    let flow = json!({ "format": 1, "name": "q", "nodes": [
        { "id": "ledger", "kind": "source", "source": "LEDGER" },
        { "id": "few", "kind": "filter", "inputs": ["ledger"], "formula": "[revenue] > 1" },
        { "id": "more", "kind": "calculate", "inputs": ["few"], "columns": [{ "name": "x", "formula": "[revenue]" }] },
    ] });
    let columns = json!({ "ledger": [{ "name": "month", "type": "text" }, { "name": "revenue", "type": "decimal" }], "few": [{ "name": "month", "type": "text" }, { "name": "revenue", "type": "decimal" }] });
    let list = json!([{ "name": "months", "type": "text", "list": true }, { "name": "least", "type": "decimal" }]);
    let arg = |flow: &Value, more: Value| {
        let mut v = json!({ "lang": "en", "parameters": list, "flow": { "flow": flow, "analysis": { "schemas": columns } } });
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        v.to_string()
    };
    let said = |formula: &str| -> Value { serde_json::from_str(&flow_formula(&arg(&flow, json!({ "id": "few", "formula": formula }))).unwrap()).unwrap() };
    assert_eq!(said("IN([month], [param:months]) AND [revenue] >= [param:least]")["ok"], true, "{}", said("IN([month], [param:months])"));
    assert_eq!(said("[revenue] >= [param:most]")["ok"], false);
    assert_eq!(said("[revenue] >= [param:months]")["ok"], false, "a list is not one value");

    let set = |flow: &Value, id: &str, what: &str, value: &str| -> Value {
        let at = if what == "calc-formula" { json!(0) } else { Value::Null };
        let made: Value = serde_json::from_str(&flow_set(&arg(flow, json!({ "id": id, "what": what, "value": value, "at": at }))).unwrap()).unwrap();
        patched(flow, &made)
    };
    let names = |flow: &Value| flow["parameters"].as_array().map(|a| a.iter().map(|p| p["name"].as_str().unwrap().to_string()).collect::<Vec<_>>()).unwrap_or_default();
    let one = set(&flow, "few", "formula", "IN([month], [param:months])");
    assert_eq!((names(&one), &one["parameters"][0]["list"]), (vec!["months".to_string()], &json!(true)));
    let two = set(&one, "more", "calc-formula", "[revenue] - [param:least]");
    assert_eq!(names(&two), ["months", "least"]);
    let back = set(&two, "few", "formula", "[revenue] > 1");
    assert_eq!(names(&back), ["least"]);
    assert!(set(&back, "more", "calc-formula", "[revenue]").get("parameters").is_none());
}

#[test]
fn every_language_has_its_words() {
    let en = ParamTexts::of("en").all_words();
    for t in LANGS {
        let words = t.all_words();
        assert!(words.iter().all(|s| !s.trim().is_empty()), "{}", t.code);
        assert!([t.added, t.removed].iter().all(|w| w.matches("{}").count() == 1) && t.in_query.contains("{q}") && t.in_query.contains("{p}"), "{}", t.code);
        assert!(t.code == "en" || words.iter().zip(&en).all(|(a, b)| a != b), "{}: {:?}", t.code, words.iter().zip(&en).filter(|(a, b)| a == b).collect::<Vec<_>>());
    }
}
