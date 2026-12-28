// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! An insight's parameters: what an address gives them, the filter that starts with one, and the query whose formulas
//! read them, from the page's request to the rows the Backend answers.
//!
//! ```text
//! cargo test -p cobolt-insight --test parameters
//! ```

use std::path::PathBuf;

use cobolt_insight::fields::Catalog;
use cobolt_insight::flow::{Curated, Flow};
use cobolt_insight::formula::{check, eval, parse, with_parameters, EvalContext, Type, Value as Cell};
use cobolt_insight::model::{ColumnType, DataSource, FilterKind, Insight};
use cobolt_insight::parameters::{add_patch, from_query, problems, to_query, Given, Parameter};
use cobolt_insight::player::{Answered, PageParts, PlayerDoc};
use cobolt_insight::service::{answer_run, Drafts, QUERY_LAYOUT, STATUS_REFUSED, STATUS_RUN};
use cobolt_insight::validate::validate;
use serde_json::{json, Value};

const ID: &str = "by-address";
const SOURCES: [&str; 3] = [include_str!("fixtures/LEDGER-PG.cdsrc"), include_str!("fixtures/CUSTMAST.cdsrc"), include_str!("fixtures/TICKETS.cdsrc")];

fn p(name: &str, ty: ColumnType, list: bool, default: &[&str]) -> Parameter {
    Parameter { name: name.into(), label: String::new(), ty, list, default: default.iter().map(|d| d.to_string()).collect() }
}

/// The insight's parameters: `regions` is read by the query's filter, `minimum` by its other one, `channel` by the page's
/// filter, `since` by nothing but a text.
fn declared() -> Vec<Parameter> {
    vec![
        p("regions", ColumnType::Text, true, &[]),
        p("minimum", ColumnType::Decimal, false, &["100"]),
        p("channel", ColumnType::Text, true, &[]),
        p("since", ColumnType::Date, false, &[]),
    ]
}

fn flow() -> Value {
    let mut f: Value = serde_json::from_str(include_str!("fixtures/sales.cflow")).unwrap();
    f["parameters"] = json!([{ "name": "regions", "type": "text", "list": true }, { "name": "minimum", "type": "decimal", "default": ["0"] }]);
    let nodes = f["nodes"].as_array_mut().unwrap();
    let mut out = nodes.pop().unwrap();
    out["inputs"] = json!(["enough"]);
    nodes.push(json!({ "id": "here", "kind": "filter", "inputs": ["with_tickets"], "formula": "ISNULL([param:regions]) OR IN([region], [param:regions])" }));
    nodes.push(json!({ "id": "enough", "kind": "filter", "inputs": ["here"], "formula": "[revenue] >= [Param:Minimum]" }));
    nodes.push(out);
    f
}

fn insight(edit: impl FnOnce(&mut Value)) -> Insight {
    let mut v: Value = serde_json::from_str(include_str!("fixtures/sales-performance-2026.cins")).unwrap();
    v["id"] = json!(ID);
    v.as_object_mut().unwrap().remove("model");
    v["queries"] = json!([{ "id": "q", "name": "Lines", "source": "sales_prepared", "lang": "sql",
        "text": "SELECT s.month, s.channel, s.revenue, s.region\nFROM sales_prepared AS s" }]);
    v["pages"] = json!([{ "id": "lines", "name": "Lines", "visuals": [], "paper": {
        "rows": { "query": "q" },
        "bands": [{ "kind": "detail", "height": 20.0, "elements": [
            { "id": "r", "x": 0.0, "y": 0.0, "w": 90.0, "h": 20.0, "what": { "field": { "field": "region" } } },
            { "id": "v", "x": 100.0, "y": 0.0, "w": 90.0, "h": 20.0, "what": { "field": { "field": "revenue" } } }] }]
    } }]);
    v["parameters"] = serde_json::to_value(declared()).unwrap();
    v["filters"] = json!([{ "id": "f", "field": "channel", "label": "Channel", "kind": "values", "default": { "values": ["Web"] }, "param": { "value": "channel" } }]);
    edit(&mut v);
    Insight::from_json(&v.to_string()).unwrap()
}

/// The catalog of a project whose one prepared query is `flow`, handed to `then`.
fn with_catalog<T>(flow: &Value, then: impl FnOnce(&Catalog) -> T) -> T {
    let sources: Vec<DataSource> = SOURCES.iter().map(|t| DataSource::from_toml(t).unwrap()).collect();
    let flow = Flow::from_json(&flow.to_string()).unwrap();
    let (curated, broken) = Curated::all(vec![flow], &sources, &Default::default());
    assert!(broken.is_empty(), "{broken:?}");
    then(&Catalog::new(&sources, None).unwrap().with_curated(&curated, EvalContext { today: 0 }).unwrap())
}

fn doc() -> PlayerDoc {
    with_catalog(&flow(), |c| {
        let i = insight(|_| {});
        assert_eq!(validate(&i, c), []);
        PlayerDoc::freeze(&i, c).unwrap()
    })
}

fn said(edit: impl FnOnce(&mut Value)) -> Vec<String> {
    with_catalog(&flow(), |c| validate(&insight(edit), c).iter().map(ToString::to_string).collect())
}

struct Project(PathBuf);
impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn project(name: &str) -> Project {
    let root = std::env::temp_dir().join(format!("cobolt-insight-parameters-{name}-{}", std::process::id()));
    let ins = root.join("insights");
    for d in [ID, "flows", "datasources"] {
        std::fs::create_dir_all(ins.join(d)).unwrap();
    }
    std::fs::write(ins.join(ID).join("insight.cins"), insight(|_| {}).to_json()).unwrap();
    std::fs::write(ins.join("flows/sales_prepared.cflow"), flow().to_string()).unwrap();
    for (n, t) in SOURCES.iter().enumerate() {
        std::fs::write(ins.join(format!("datasources/S{n}.cdsrc")), t).unwrap();
    }
    Project(root)
}

/// The rows the Backend answers `asked` with, `region revenue` each, or why it refuses.
fn rows(p: &Project, doc: &PlayerDoc, asked: &Value) -> Result<Vec<String>, String> {
    let mut record = Vec::new();
    for (name, width) in QUERY_LAYOUT {
        let mut b = match &asked[name] {
            Value::Number(n) => format!("{n:0>width$}").into_bytes(),
            v => v.as_str().unwrap_or_default().as_bytes().to_vec(),
        };
        b.resize(width, b' ');
        record.extend(b);
    }
    let everything = |claim: &str| if claim == "regions" { "*".to_string() } else { String::new() };
    let (a, run) = answer_run(&p.0, &record, &everything, &[], "", 0, Drafts::Served);
    if a.status == STATUS_REFUSED {
        return Err(a.message);
    }
    assert_eq!(a.status, STATUS_RUN, "{}", a.message);
    let mut run = run.unwrap();
    while let Some((handle, _)) = run.next_request("ana") {
        let r = run.plan().unwrap().requests[handle - 1].clone();
        for i in 0..if r.source == "TICKETS" { 0 } else { 4 } {
            let value = |f: &String| match f.as_str() {
                "cust_id" => format!("C{i}"),
                "region" => ["North", "South", "São Paulo", "West"][i].into(),
                "revenue" => ((i + 1) * 100).to_string(),
                "channel" => ["Web", "Shop"][i % 2].into(),
                "cost" | "orders" => "1".into(),
                other => other.to_string(),
            };
            run.add_row(handle, &r.fields.iter().map(value).collect::<Vec<_>>().join("\t")).unwrap();
        }
    }
    let (body, _) = run.answer(1 << 20).unwrap();
    let answer = Answered::read(&json!({ "IA-STATUS": "00", "IA-TRUNCATED": "N", "IA-MESSAGE": "", "IA-JSON": body })).unwrap();
    let mut parts = PageParts::default();
    parts.add(answer, &doc.fields["q"]).unwrap();
    let at = |name: &str| parts.data.fields.iter().position(|(f, _)| f.eq_ignore_ascii_case(name)).unwrap();
    let text = |v: &Value| v.as_str().map_or_else(|| v.to_string(), str::to_string);
    let (r, v) = (at("region"), at("revenue"));
    let mut out: Vec<String> = parts.data.rows.iter().map(|row| format!("{} {}", text(&serde_json::to_value(&row[r]).unwrap()), text(&serde_json::to_value(&row[v]).unwrap()))).collect();
    out.sort();
    Ok(out)
}

/// What the page asks once its address gives `query`, and the rows of it.
fn shown(p: &Project, query: &str) -> (Vec<String>, Vec<String>) {
    let mut doc = doc();
    let problems = doc.give(&from_query(query));
    let slicers = doc.starting_slicers("2026-12-26");
    let asked = doc.rows_record(&doc.insight.pages[0], "draft", &slicers, 0).unwrap();
    (rows(p, &doc, &asked).unwrap(), problems)
}

#[test]
fn an_address_gives_the_filter_its_values_and_the_query_its_variables() {
    let p = project("address");
    // Nothing given: the filter's own default (Web), and the insight's defaults in the query.
    assert_eq!(shown(&p, "").0, ["North 100", "São Paulo 300"]);
    // The filter linked to `channel`.
    assert_eq!(shown(&p, "?channel=Shop").0, ["South 200", "West 400"]);
    let all = "?channel=Shop&channel=Web";
    assert_eq!(shown(&p, all).0.len(), 4, "a list");
    // The variables of the query's formulas: a list and a number.
    assert_eq!(shown(&p, &format!("{all}&regions=West&regions=S%C3%A3o+Paulo")).0, ["São Paulo 300", "West 400"]);
    assert_eq!(shown(&p, &format!("{all}&MINIMUM=300.00")).0, ["São Paulo 300", "West 400"]);
    assert_eq!(shown(&p, &format!("{all}&regions=West&minimum=1000")).0, [""; 0]);
    // What does not fit is said, and that parameter keeps its default; what nobody declared is not the insight's.
    let (rows, problems) = shown(&p, &format!("{all}&minimum=lots&utm_source=mail"));
    assert_eq!(rows.len(), 4);
    assert_eq!(problems, ["The parameter minimum takes a number, and “lots” is not one."]);
}

#[test]
fn the_backend_types_what_a_page_sends_again() {
    let (p, doc) = (project("typed"), doc());
    let mut asked = doc.rows_record(&doc.insight.pages[0], "draft", &[], 0).unwrap();
    let mut send = |params: Value| {
        let text = json!({ "slicers": [], "from": 0, "params": params }).to_string();
        asked["IQ-FILTERS-LEN"] = json!(text.len());
        asked["IQ-FILTERS"] = json!(text);
        rows(&p, &doc, &asked)
    };
    assert_eq!(send(json!({ "regions": ["North"] })).unwrap(), ["North 100"]);
    // A value is a value: it never becomes a part of a formula or a statement.
    assert_eq!(send(json!({ "regions": ["North') OR ('1'='1"] })).unwrap(), [""; 0]);
    assert!(send(json!({ "minimum": ["1", "2"] })).unwrap_err().contains("takes one value"));
    assert!(send(json!({ "minimum": ["x"] })).unwrap_err().contains("takes a number"));
    assert!(send(json!({ "salary": ["1"] })).unwrap_err().contains("has no parameter salary"));
}

#[test]
fn an_insight_says_what_is_wrong_with_its_parameters() {
    let one = |edit: fn(&mut Value), at: &str, says: &str| {
        let got = said(edit);
        assert!(got.len() == 1 && got[0].starts_with(at) && got[0].contains(says), "{at}: {got:?}");
    };
    one(|v| v["parameters"][3]["name"] = json!("page"), "parameters[3].name", "every insight has");
    one(|v| v["parameters"][3]["name"] = json!("Since When"), "parameters[3].name", "lower-case");
    one(|v| v["parameters"][3]["name"] = json!("minimum"), "parameters[3].name", "Two parameters");
    one(|v| v["parameters"][3]["default"] = json!(["yesterday"]), "parameters[3].default", "takes a date");
    one(|v| v["parameters"][1]["type"] = json!("text"), "parameters[1].type", "in the query sales_prepared");
    one(|v| v["parameters"][0]["list"] = json!(false), "parameters[0].type", "Make them the same");
    one(|v| v["filters"][0]["param"]["value"] = json!("canal"), "filters[0].param.value", "is not a parameter of the insight");
    one(|v| v["filters"][0]["param"] = json!({ "from": "since" }), "filters[0].param.from", "takes \"value\"");
    // An insight without one is written as before.
    let plain = insight(|v| {
        v["parameters"] = json!([]);
        v["filters"][0].as_object_mut().unwrap().remove("param");
    });
    assert!(!plain.to_json().contains("param"));
    assert_eq!(insight(|_| {}).parameters, declared());
}

#[test]
fn a_query_says_what_is_wrong_with_its_parameters() {
    let sources: Vec<DataSource> = SOURCES.iter().map(|t| DataSource::from_toml(t).unwrap()).collect();
    let broken = |edit: fn(&mut Value)| {
        let mut f = flow();
        edit(&mut f);
        let (_, broken) = Curated::all(vec![Flow::from_json(&f.to_string()).unwrap()], &sources, &Default::default());
        broken.iter().flat_map(|(_, p)| p.iter().map(ToString::to_string)).collect::<Vec<_>>().join("\n")
    };
    assert_eq!(broken(|_| {}), "");
    let filter = |f: &mut Value, text: &str| f["nodes"][5]["formula"] = json!(text);
    assert!(broken(|f| f["parameters"] = json!([])).contains("There is no parameter [param:regions] in this query."));
    assert!(broken(|f| f["parameters"][0]["list"] = json!(false)).is_empty(), "IN takes one value too");
    assert!(broken(|f| f["parameters"][1]["default"] = json!(["x"])).contains("takes a number"));
    assert!(broken(|f| f["refresh"] = json!({ "mode": "materialized" })).contains("takes no parameters"));
    let mut f = flow();
    filter(&mut f, "[region] = [param:regions]");
    let (_, b) = Curated::all(vec![Flow::from_json(&f.to_string()).unwrap()], &sources, &Default::default());
    assert!(b[0].1.iter().any(|p| p.to_string().contains("holds a list")), "{b:?}");
}

#[test]
fn a_formula_reads_a_parameter_as_a_value_of_its_type() {
    let list = [p("names", ColumnType::Text, true, &["a", "b"]), p("none", ColumnType::Text, true, &[]), p("day", ColumnType::Date, false, &["2026-12-26"]), p("blank", ColumnType::Integer, false, &[])];
    let run = |text: &str| {
        let e = with_parameters(parse(text).unwrap(), &list);
        check(&e, &|_| Some(Type::Text)).map(|_| eval(&e, &|_| Cell::from_text(Some("b"), Type::Text), &EvalContext { today: 0 }).unwrap().to_text().unwrap_or("NULL".into())).map_err(|e| e.to_string())
    };
    for (text, want) in [
        ("IN([c], [param:names])", "true"),
        ("IN([c], \"x\", [param:names])", "true"),
        ("IN([c], [param:none])", "false"),
        ("ISNULL([param:none])", "true"),
        ("ISNULL([param:names])", "false"),
        ("YEAR([param:day])", "2026"),
        ("ISNULL([param:blank])", "true"),
        ("[param:blank] + 1", "NULL"),
    ] {
        assert_eq!(run(text).as_deref(), Ok(want), "{text}");
    }
    assert!(run("IN([c], [param:day])").is_err(), "a date is not a text");
    assert!(run("[param:names]").unwrap_err().contains("holds a list"));
    assert!(run("IN([param:names], \"a\")").unwrap_err().contains("holds a list"));
    assert!(run("[param:other]").unwrap_err().contains("There is no parameter"));
    assert!(parse("[param:]").is_err());
}

#[test]
fn values_are_read_by_type_and_an_address_reads_back() {
    let read = |ty, list, given: &[&str]| p("x", ty, list, &[]).read(&given.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    assert_eq!(read(ColumnType::Integer, false, &[" 7 "]).unwrap(), ["7"]);
    assert!(read(ColumnType::Integer, false, &["7.5"]).is_err());
    assert_eq!(read(ColumnType::Boolean, false, &["Yes"]).unwrap(), ["true"]);
    assert!(read(ColumnType::Date, false, &["2026-02-30"]).is_err());
    assert_eq!(read(ColumnType::Text, true, &["a", "", "b", "a"]).unwrap(), ["a", "b"]);
    assert_eq!(read(ColumnType::Text, false, &["", " "]).unwrap(), [""; 0], "an empty value is none");
    assert!(read(ColumnType::Text, true, &vec!["z"; 1].iter().map(|_| "x".repeat(300)).collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>()).is_err());
    let g: Given = [("a".to_string(), vec!["1 & 2".to_string(), "é=%".to_string()]), ("b".to_string(), vec!["x+y".to_string()])].into();
    assert_eq!(from_query(&to_query(&g)), g);
    assert!(from_query("?%zz=1&=2&&pr-form=X").is_empty());
    assert_eq!(problems(&(0..33).map(|i| p(&format!("p{i}"), ColumnType::Text, false, &[])).collect::<Vec<_>>()).len(), 1);
}

#[test]
fn a_number_and_a_period_start_with_two_ends_or_one_value() {
    let mut doc = doc();
    let mut start = |kind: &str, field: &str, param: Value, query: &str| {
        doc.insight.filters = serde_json::from_value(json!([{ "id": "f", "field": field, "label": "F", "kind": kind, "param": param }])).unwrap();
        doc.insight.parameters = vec![p("least", ColumnType::Decimal, false, &[]), p("most", ColumnType::Decimal, false, &["900"])];
        doc.give(&from_query(query));
        doc.starting_slicers("2026-12-26").iter().map(|s| s.kept()).collect::<Vec<_>>()
    };
    let both = start("range", "revenue", json!({ "from": "least", "to": "most" }), "least=10");
    assert!(both.len() == 1 && both[0].contains("10") && both[0].contains("900"), "{both:?}");
    let one = start("range", "revenue", json!({ "value": "least" }), "least=10");
    assert!(one.len() == 1 && one[0].contains("10") && !one[0].contains("900"), "{one:?}");
    assert!(start("range", "revenue", json!({ "value": "least" }), "").is_empty(), "nothing given and no default");
    assert!(cobolt_insight::parameters::misfit(FilterKind::Period, &p("x", ColumnType::Date, false, &[])).is_none());
    assert!(cobolt_insight::parameters::misfit(FilterKind::Period, &p("x", ColumnType::Date, true, &[])).is_some());
}

#[test]
fn a_patch_adds_a_parameter() {
    let new = p("year", ColumnType::Integer, false, &["2026"]);
    assert_eq!(add_patch(&insight(|_| {}), &new)[0]["path"], "/parameters/-");
    assert_eq!(add_patch(&insight(|v| v["parameters"] = json!([])), &new)[0]["path"], "/parameters");
}

#[test]
fn a_reader_sees_dates_and_amounts_as_they_write_them() {
    let list = [p("since", ColumnType::Date, false, &[]), p("least", ColumnType::Decimal, false, &["1234567.5"]), p("year", ColumnType::Integer, true, &["2026"]), p("none", ColumnType::Text, false, &[])];
    let given = from_query("since=2026-01-31");
    let told = |l: &str| cobolt_insight::parameters::told(&list, &given, l).into_values().flatten().collect::<Vec<_>>();
    assert_eq!(told("en-US"), ["1,234,567.5", "01/31/2026", "2026"]);
    assert_eq!(told("pt-BR"), ["1.234.567,5", "31/01/2026", "2026"]);
}
