// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Prep flows (spec 118 T3, T4): the file, each check by a flow that fails it, the columns inferred step by step, and
//! the rows a run gives — the same rows the engine gives for the model the flow replaces.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::exec::{plan, Rows};
use crate::fields::Catalog;
use crate::formula::{EvalContext, Value};
use crate::model::{Better, ColumnType, DataSource, SemanticModel};
use crate::sql::{parse_sent, Dialect};

fn sources() -> Vec<DataSource> {
    [
        include_str!("../../tests/fixtures/LEDGER-PG.cdsrc"),
        include_str!("../../tests/fixtures/CUSTMAST.cdsrc"),
        include_str!("../../tests/fixtures/TICKETS.cdsrc"),
        include_str!("../../tests/fixtures/TARGETS.cdsrc"),
    ]
    .iter()
    .map(|t| DataSource::from_toml(t).unwrap())
    .collect()
}

const SALES: &str = include_str!("../../tests/fixtures/sales.cflow");

/// A provider of tier 1's kind: a country's region and time zone, and (to test sensitivity) a contact's email.
struct Countries {
    calls: AtomicUsize,
}

impl Provider for Countries {
    fn name(&self) -> &str {
        "geo.country"
    }
    fn inputs(&self) -> Vec<(String, ColumnType)> {
        vec![("country".into(), ColumnType::Text)]
    }
    fn outputs(&self) -> Vec<ProviderColumn> {
        vec![
            ProviderColumn { name: "region_name".into(), ty: ColumnType::Text, sensitivity: Sensitivity::Unrestricted },
            ProviderColumn { name: "time_zone".into(), ty: ColumnType::Text, sensitivity: Sensitivity::Unrestricted },
            ProviderColumn { name: "contact_email".into(), ty: ColumnType::Text, sensitivity: Sensitivity::Personal },
        ]
    }
    fn lookup(&self, inputs: &[Value]) -> Result<Vec<Value>, String> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let t = |s: &str| Value::Text(s.into());
        Ok(match &inputs[0] {
            Value::Text(c) if c == "BR" => vec![t("South America"), t("America/Sao_Paulo"), t("ops@example.br")],
            Value::Text(c) if c == "PT" => vec![t("Europe"), t("Europe/Lisbon"), t("ops@example.pt")],
            _ => vec![Value::Null, Value::Null, Value::Null],
        })
    }
}

fn analyze_with(flow: &Flow, providers: &[&dyn Provider]) -> Analysis {
    let ds = sources();
    flow.analyze(&FlowContext { sources: &ds, providers })
}

/// A flow named `t` with these steps.
fn flow(nodes: &str) -> Flow {
    Flow::from_json(&format!(r#"{{ "format": 1, "name": "t", "nodes": {nodes} }}"#)).unwrap_or_else(|e| panic!("{e}"))
}

/// The problems of a flow with these steps, as `step / member: message`.
fn problems(nodes: &str) -> Vec<String> {
    let countries = Countries { calls: AtomicUsize::new(0) };
    analyze_with(&flow(nodes), &[&countries]).problems.iter().map(|p| format!("{} / {}: {}", p.node, p.path, p.message)).collect()
}

/// The one problem of a flow, which must contain `wanted`.
fn problem(nodes: &str, wanted: &str) {
    let found = problems(nodes);
    assert!(found.len() == 1 && found[0].contains(wanted), "wanted one problem with “{wanted}”, found {found:#?}");
}

const LEDGER: &str = r#"{ "id": "l", "kind": "source", "source": "LEDGER-PG" }"#;
const CUSTOMERS: &str = r#"{ "id": "c", "kind": "source", "source": "CUSTMAST" }"#;

fn output(input: &str, fields: &str) -> String {
    format!(r#"{{ "id": "out", "kind": "output", "inputs": ["{input}"], "fields": {fields} }}"#)
}

const MONTH: &str = r#"[{ "column": "month", "label": "Month", "role": "dimension" }]"#;

#[test]
fn the_sales_model_as_a_flow_infers_the_models_fields() {
    let f = Flow::from_json(SALES).unwrap();
    let a = analyze_with(&f, &[]);
    assert!(a.is_ok(), "{:#?}", a.problems);
    let model = SemanticModel::from_toml(include_str!("../../tests/fixtures/sales.csem")).unwrap();
    let names: Vec<&str> = a.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["month", "quarter", "channel", "region", "segment", "revenue", "cost", "margin", "orders", "csat"]);
    for d in &model.dimensions {
        let c = a.fields.iter().find(|f| f.name == d.name).unwrap();
        assert_eq!((c.role, c.label.as_str(), &c.synonyms, c.agg), (Role::Dimension, d.label.as_str(), &d.synonyms, None), "{}", d.name);
    }
    for m in &model.measures {
        let c = a.fields.iter().find(|f| f.name == m.name).unwrap();
        assert_eq!((c.role, c.label.as_str(), &c.synonyms, c.agg, c.format, c.better), (Role::Measure, m.label.as_str(), &m.synonyms, Some(m.agg), Some(m.format), m.better), "{}", m.name);
    }
    // The types come from the sources; the tickets' channel, a second one, took a number.
    let ty = |n: &str| a.fields.iter().find(|f| f.name == n).unwrap().ty;
    assert_eq!((ty("orders"), ty("revenue"), ty("csat"), ty("month")), (ColumnType::Integer, ColumnType::Decimal, ColumnType::Decimal, ColumnType::Text));
    let joined: Vec<&str> = a.schema("with_tickets").unwrap().iter().map(|c| c.name.as_str()).collect();
    assert_eq!(joined, ["cust_id", "month", "quarter", "channel", "revenue", "cost", "margin", "orders", "region", "segment", "channel_2", "csat"], "shared keys once, a clash numbered");
    assert!(a.schema("ledger").unwrap()[0].hidden, "the key keeps its source's hidden mark");
    assert_eq!(a.order.len(), 6);
    // The file round-trips, canonically.
    assert_eq!(Flow::from_json(&f.to_json()).unwrap(), f);
    assert_eq!(Flow::from_json(&f.to_json()).unwrap().to_json(), f.to_json());
}

#[test]
fn a_file_that_is_not_a_flow_is_refused_with_its_member() {
    let e = Flow::from_json(r#"{ "format": 2, "name": "t", "nodes": [] }"#).unwrap_err();
    assert!(e.to_string().contains("format 2 is not one this version reads"), "{e}");
    assert!(Flow::from_json(r#"{ "name": "t", "nodes": [] }"#).unwrap_err().to_string().contains("starts with \"format\": 1"));
    let e = Flow::from_json(r#"{ "format": 1, "name": "t", "nodes": [{ "id": "a", "kind": "source", "source": "X", "sql": "SELECT 1" }] }"#).unwrap_err();
    assert!(e.message.contains("unknown field `sql`"), "no SQL in a query (R5): {e}");
    let e = Flow::from_json(r#"{ "format": 1, "name": "t", "nodes": [{ "id": "a", "kind": "pivot", "inputs": [] }] }"#).unwrap_err();
    assert!(e.message.contains("unknown variant `pivot`"), "{e}");
    let e = Flow::from_json(r#"{ "format": 1, "name": "t", "nodes": [], "colour": 1 }"#).unwrap_err();
    assert!(e.message.contains("unknown field `colour`"), "{e}");
}

#[test]
fn the_flow_and_its_graph_are_checked() {
    assert_eq!(problems("[]"), [" / nodes: A query starts with a source and ends with an Output."]);
    problem(&format!("[{LEDGER}]"), "ends with one Output");
    problem(&format!("[{LEDGER}, {}, {}]", output("l", MONTH), output("l", MONTH).replace("\"out\"", "\"out2\"")), "has one Output");
    problem(&format!("[{LEDGER}, {LEDGER}, {}]", output("l", MONTH)), "Two steps are l");
    problem(&format!(r#"[{LEDGER}, {{ "id": "a b", "kind": "source", "source": "LEDGER-PG" }}, {}]"#, output("l", MONTH)), "is not a step id");
    problem(&format!("[{LEDGER}, {}]", output("nope", MONTH)), "There is no step nope.");
    problem(&format!(r#"[{LEDGER}, {{ "id": "j", "kind": "join", "inputs": ["l"], "how": "inner", "on": [["month", "month"]] }}, {}]"#, output("j", MONTH)), "A join reads two steps");
    problem(&format!(r#"[{LEDGER}, {{ "id": "u", "kind": "union", "inputs": ["l"] }}, {}]"#, output("u", MONTH)), "A union reads two steps or more");
    problem(&format!(r#"[{LEDGER}, {{ "id": "f", "kind": "filter", "inputs": ["out"], "formula": "TRUE" }}, {}]"#, output("l", MONTH)), "no step reads it");
    let looped = problems(&format!(
        r#"[{LEDGER}, {{ "id": "a", "kind": "filter", "inputs": ["b"], "formula": "TRUE" }}, {{ "id": "b", "kind": "filter", "inputs": ["a"], "formula": "TRUE" }}, {}]"#,
        output("b", MONTH)
    ));
    assert_eq!(looped.len(), 3, "a, b and the Output that reads them: {looped:#?}");
    assert!(looped.iter().all(|p| p.contains("in a loop")));
    let named = analyze_with(&Flow { name: "ledger".into(), ..flow(&format!("[{LEDGER}, {}]", output("l", MONTH))) }, &[]);
    assert!(named.problems[0].message.contains("already the table of a data source"), "{:?}", named.problems);
    let materialized = |every: Option<u32>| analyze_with(&Flow { refresh: Refresh { mode: RefreshMode::Materialized, every_minutes: every }, ..flow(&format!("[{LEDGER}, {}]", output("l", MONTH))) }, &[]);
    assert!(materialized(Some(60)).is_ok() && materialized(None).is_ok(), "T19: hourly, or on command only");
    assert!(materialized(Some(1)).problems[0].message.contains("every 5 minutes at the most often"));
    let long = analyze_with(&Flow { name: "a_very_long_materialized_flow".into(), refresh: Refresh { mode: RefreshMode::Materialized, every_minutes: None }, ..flow(&format!("[{LEDGER}, {}]", output("l", MONTH))) }, &[]);
    assert!(long.problems[0].message.contains("27 characters at most"), "{:?}", long.problems);
}

#[test]
fn sources_joins_and_unions_are_checked() {
    problem(&format!(r#"[{{ "id": "l", "kind": "source", "source": "LEDGER" }}, {}]"#, output("l", MONTH)), "There is no data source LEDGER. The project's are: LEDGER-PG, CUSTMAST, TICKETS, TARGETS.");
    problem(&format!(r#"[{{ "id": "l", "kind": "source", "source": "LEDGER-PG", "columns": ["month", "colour"] }}, {}]"#, output("l", MONTH)), "LEDGER-PG has no column colour");
    let join = |on: &str| format!(r#"[{LEDGER}, {CUSTOMERS}, {{ "id": "j", "kind": "join", "inputs": ["l", "c"], "how": "left", "on": {on} }}, {}]"#, output("j", MONTH));
    problem(&join("[]"), "Join on at least one pair");
    problem(&join(r#"[["cust_id", "customer"]]"#), "The right input has no column customer.");
    problem(&join(r#"[["revenue", "region"]]"#), "revenue is a decimal and region is text");
    problem(&join(r#"[["cust_id", "cust_id"], ["cust_id", "cust_id"]]"#), "listed twice");
    let union = format!(
        r#"[{LEDGER}, {{ "id": "t", "kind": "source", "source": "TARGETS" }}, {{ "id": "f", "kind": "fields", "inputs": ["t"], "columns": [{{ "column": "target", "rename": "month" }}, {{ "column": "month", "remove": true }}] }}, {{ "id": "u", "kind": "union", "inputs": ["l", "f"] }}, {}]"#,
        output("u", MONTH)
    );
    problem(&union, "month is a decimal here and text in an input before");
}

#[test]
fn formulas_filters_calculations_and_aggregates_are_checked() {
    let step = |s: &str| format!(r#"[{LEDGER}, {s}, {}]"#, output("s", MONTH));
    problem(&step(r#"{ "id": "s", "kind": "filter", "inputs": ["l"], "formula": "[revenue] * 2" }"#), "this formula makes a number");
    problem(&step(r#"{ "id": "s", "kind": "filter", "inputs": ["l"], "formula": "[region] = \"North\"" }"#), "s / formula: At character 1: There is no column [region] here.");
    let calc = |cols: &str| step(&format!(r#"{{ "id": "s", "kind": "calculate", "inputs": ["l"], "columns": {cols} }}"#));
    problem(&calc(r#"[{ "name": "nothing", "formula": "NULL" }]"#), "NULL alone has no type");
    problem(&calc(r#"[{ "name": "label", "formula": "[channel] & \"!\"", "type": "decimal" }]"#), "The formula makes text, not a decimal");
    problem(&calc(r#"[{ "name": "Margin Pct", "formula": "1" }]"#), "is not a column name");
    problem(&calc(r#"[{ "name": "x", "formula": "1" }, { "name": "x", "formula": "2" }]"#), "x is computed twice");
    problem(&calc("[]"), "Add at least one column");
    // A later column reads an earlier one; a whole number may be declared so.
    assert!(problems(&calc(r#"[{ "name": "net", "formula": "[revenue] - [cost]" }, { "name": "half", "formula": "ROUND([net] / 2, 0)", "type": "integer" }]"#)).is_empty());
    let agg = |body: &str| step(&format!(r#"{{ "id": "s", "kind": "aggregate", "inputs": ["l"], {body} }}"#));
    problem(&agg(r#""group": ["month"], "values": [{ "name": "total", "op": "sum", "column": "channel" }]"#), "sum adds numbers; channel is text");
    problem(&agg(r#""group": ["month"], "values": [{ "name": "total", "op": "avg" }]"#), "avg needs a column");
    problem(&agg(r#""group": ["month", "month"], "values": []"#), "month is listed twice");
    problem(&agg(r#""group": ["month"], "values": [{ "name": "month", "op": "count" }]"#), "month is already a column of this step");
    // A grouping of nothing answers no columns, so the Output's field is missing too.
    let found = problems(&agg(r#""values": []"#));
    assert!(found[0].contains("Group by at least one column, or compute at least one value") && found[1].contains("no column month"), "{found:#?}");
    problem(&agg(r#""group": ["month"], "values": [{ "name": "rows", "op": "count" }, { "name": "c", "op": "count_distinct", "column": "colour" }]"#), "The input has no column colour");
}

#[test]
fn fields_enrichment_and_the_output_are_checked() {
    let step = |s: &str, fields: &str| format!(r#"[{LEDGER}, {s}, {}]"#, output("s", fields));
    let fields = |cols: &str| step(&format!(r#"{{ "id": "s", "kind": "fields", "inputs": ["l"], "columns": {cols} }}"#), MONTH);
    problem(&fields(r#"[{ "column": "revenue", "rename": "month" }]"#), "Two columns would be named month");
    problem(&fields(r#"[{ "column": "orders" }]"#), "Nothing changes orders");
    problem(&fields(r#"[{ "column": "orders", "remove": true, "rename": "n" }]"#), "is removed, so it is not renamed");
    problem(&fields(r#"[{ "column": "colour", "remove": true }]"#), "The input has no column colour");
    let enrich = |body: &str| step(&format!(r#"{{ "id": "s", "kind": "enrich", "inputs": ["l"], {body} }}"#), MONTH);
    problem(&enrich(r#""provider": "geo.city", "map": {}, "add": {}"#), "There is no enrichment provider geo.city");
    problem(&enrich(r#""provider": "geo.country", "map": {}, "add": { "tz": "time_zone" }"#), "geo.country reads country: say which column holds it");
    problem(&enrich(r#""provider": "geo.country", "map": { "country": "channel" }, "add": { "tz": "zone" }"#), "geo.country has no column zone");
    problem(&enrich(r#""provider": "geo.country", "map": { "country": "channel" }, "add": { "month": "time_zone" }"#), "month is already a column");
    let out = |fields: &str| format!("[{LEDGER}, {}]", output("l", fields));
    problem(&out(r#"[{ "column": "revenue", "label": "Revenue", "role": "measure" }]"#), "A measure says how a visual adds it up");
    problem(&out(r#"[{ "column": "month", "label": "Month", "role": "dimension", "agg": "sum" }]"#), "A dimension is not added up");
    problem(&out(r#"[{ "column": "channel", "label": "Channel", "role": "measure", "agg": "sum" }]"#), "sum adds numbers; channel is text");
    problem(&out(r#"[{ "column": "month", "label": " ", "role": "dimension" }]"#), "Give the field a label");
    problem(&out(r#"[{ "column": "month", "label": "M", "role": "dimension" }, { "column": "month", "label": "M2", "role": "dimension" }]"#), "month is already a field");
    problem(&out("[]"), "Add at least one field");
    let with_policies = |p: &str| format!(r#"[{LEDGER}, {{ "id": "out", "kind": "output", "inputs": ["l"], "fields": [{{ "column": "month", "label": "Month", "role": "dimension" }}, {{ "column": "revenue", "label": "Revenue", "role": "measure", "agg": "sum" }}], {p} }}]"#);
    problem(&with_policies(r#""row_policies": [{ "field": "revenue", "claim": "regions" }]"#), "revenue is a measure; a row policy compares a dimension");
    problem(&with_policies(r#""row_policies": [{ "field": "region", "claim": "regions" }]"#), "region is not a field of this Output");
    problem(&with_policies(r#""column_policies": [{ "fields": ["cost"], "deny_groups": ["x"] }]"#), "cost is not a field of this Output");
    problem(&with_policies(r#""column_policies": [{ "fields": ["revenue"], "deny_groups": [] }]"#), "Name at least one group");
}

#[test]
fn a_problem_stays_at_its_step_and_the_steps_after_it_still_check() {
    // A source column that is gone is marked at the source, and the formula that read it at the calculation (R4).
    let found = problems(&format!(
        r#"[{{ "id": "l", "kind": "source", "source": "LEDGER-PG", "columns": ["month", "gross"] }}, {{ "id": "k", "kind": "calculate", "inputs": ["l"], "columns": [{{ "name": "net", "formula": "[gross] * 0.9" }}] }}, {}]"#,
        output("k", MONTH)
    ));
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(found[0].starts_with("l / columns[1]: LEDGER-PG has no column gross"));
    assert!(found[1].starts_with("k / columns[0].formula: At character 1: There is no column [gross]"));
    // An unknown source answers no columns: the steps after it add nothing of their own.
    let found = problems(&format!(r#"[{{ "id": "l", "kind": "source", "source": "NOPE" }}, {}]"#, output("l", MONTH)));
    assert_eq!(found.len(), 1, "{found:#?}");
}

#[test]
fn sensitivity_is_raised_through_the_flow_and_never_lowered() {
    let countries = Countries { calls: AtomicUsize::new(0) };
    let nodes = |sensitivity: &str| {
        format!(
            r#"[{LEDGER}, {{ "id": "e", "kind": "enrich", "inputs": ["l"], "provider": "geo.country", "map": {{ "country": "channel" }}, "add": {{ "contact": "contact_email", "tz": "time_zone" }} }},
               {{ "id": "k", "kind": "calculate", "inputs": ["e"], "columns": [{{ "name": "domain", "formula": "SPLIT([contact], \"@\", 2)" }}, {{ "name": "zone", "formula": "UPPER([tz])" }}] }},
               {{ "id": "out", "kind": "output", "inputs": ["k"], "fields": [{{ "column": "domain", "label": "Domain", "role": "dimension" {sensitivity} }}, {{ "column": "zone", "label": "Zone", "role": "dimension", "sensitivity": "internal" }}] }}]"#
        )
    };
    let a = analyze_with(&flow(&nodes("")), &[&countries]);
    assert!(a.is_ok(), "{:#?}", a.problems);
    let s: Vec<(&str, Sensitivity)> = a.fields.iter().map(|f| (f.name.as_str(), f.sensitivity)).collect();
    assert_eq!(s, [("domain", Sensitivity::Personal), ("zone", Sensitivity::Internal)], "computed from a personal value is personal; raised by the developer");
    let a = analyze_with(&flow(&nodes(r#", "sensitivity": "none""#)), &[&countries]);
    assert_eq!(a.problems.len(), 1);
    assert!(a.problems[0].message.contains("domain is personal where it comes from; a field's sensitivity is raised, never lowered."), "{:?}", a.problems);
}

// ---- Running (T4) ----

/// The example's rows, by source, in the sources' column order.
fn table(source: &str) -> (Vec<&'static str>, Vec<Vec<&'static str>>) {
    match source {
        "LEDGER-PG" => (
            vec!["cust_id", "month", "quarter", "channel", "revenue", "cost", "margin", "orders"],
            vec![
                vec!["C1", "2026-01", "Q1", "Web", "1200.50", "800.25", "400.25", "12"],
                vec!["C2", "2026-01", "Q1", "Retail", "300", "200", "100", "3"],
                vec!["C1", "2026-02", "Q1", "Web", "99.99", "50", "49.99", "1"],
                vec!["C3", "2026-02", "Q1", "Internal", "10", "10", "0", "1"],
                vec!["C9", "2026-02", "Q1", "Web", "5", "1", "4", "1"],
                vec![r"\N", "2026-03", "Q1", "Web", "7.5", r"\N", r"\N", "2"],
            ],
        ),
        "CUSTMAST" => (vec!["cust_id", "region", "segment"], vec![vec!["C1", "North", "SMB"], vec!["C2", "South", "Ent"], vec!["C3", "North", "Gov"], vec![r"\N", "East", "SMB"]]),
        "TICKETS" => (vec!["cust_id", "month", "channel", "csat"], vec![vec!["C1", "2026-01", "Web", "4.5"], vec!["C1", "2026-01", "Phone", "3.5"], vec!["C2", "2026-02", "Web", "5"]]),
        "TARGETS" => (vec!["region", "month", "target"], vec![vec!["North", "2026-01", "1000"], vec!["South", "2026-01", "250"], vec!["West", "2026-01", "75"]]),
        other => panic!("no table {other}"),
    }
}

/// A data program's answer: the columns asked for, in that order.
fn read(source: &str, columns: &[String]) -> Result<Rows, String> {
    let (names, rows) = table(source);
    let at: Vec<usize> = columns.iter().map(|c| names.iter().position(|n| n == c).ok_or_else(|| format!("no column {c}"))).collect::<Result<_, _>>()?;
    Ok(rows.iter().map(|r| at.iter().map(|&i| crate::exec::decode_value(r[i])).collect()).collect())
}

const TODAY: EvalContext = EvalContext { today: 20_806 };

/// A step's rows as `a|b|∅` lines.
fn run_lines(f: &Flow, providers: &[&dyn Provider], target: Option<&str>) -> Result<Vec<String>, RunError> {
    let ds = sources();
    let cx = FlowContext { sources: &ds, providers };
    let a = f.analyze(&cx);
    let t = run(f, &a, &cx, target, &mut read, &TODAY)?;
    Ok(t.rows.iter().map(|r| r.iter().map(|v| v.clone().unwrap_or_else(|| "∅".into())).collect::<Vec<_>>().join("|")).collect())
}

#[test]
fn a_flow_gives_the_rows_the_models_query_gives() {
    // What the engine answers for a visual of revenue and cost by month and region, over the model's join…
    let ds = sources();
    let catalog = Catalog::new(&ds, None).unwrap();
    let sent = parse_sent(
        "SELECT l.month, c.region, SUM(l.revenue) AS revenue, SUM(l.cost) AS cost, COUNT(*) AS n FROM ledger AS l JOIN customers AS c ON c.cust_id = l.cust_id GROUP BY l.month, c.region ORDER BY l.month, c.region",
        Dialect::Sql,
    )
    .unwrap();
    let p = plan(&sent, &catalog).unwrap();
    let batches: Vec<Rows> = p.requests.iter().map(|r| read(&r.source, &r.fields).unwrap()).collect();
    let engine = p.combine(&batches).unwrap();
    let engine: Vec<String> = engine.rows.iter().map(|r| r.iter().map(|v| v.clone().unwrap_or_else(|| "∅".into())).collect::<Vec<_>>().join("|")).collect();
    // …and the flow that joins and groups the same way.
    let f = flow(&format!(
        r#"[{LEDGER}, {CUSTOMERS}, {{ "id": "j", "kind": "join", "inputs": ["l", "c"], "how": "inner", "on": [["cust_id", "cust_id"]] }},
           {{ "id": "g", "kind": "aggregate", "inputs": ["j"], "group": ["month", "region"], "values": [{{ "name": "revenue", "op": "sum", "column": "revenue" }}, {{ "name": "cost", "op": "sum", "column": "cost" }}, {{ "name": "n", "op": "count" }}] }},
           {}]"#,
        output("g", r#"[{ "column": "month", "label": "Month", "role": "dimension" }, { "column": "region", "label": "Region", "role": "dimension" }, { "column": "revenue", "label": "Revenue", "role": "measure", "agg": "sum" }, { "column": "cost", "label": "Cost", "role": "measure", "agg": "sum" }, { "column": "n", "label": "Rows", "role": "measure", "agg": "sum" }]"#)
    ));
    let mut flowed = run_lines(&f, &[], None).unwrap();
    flowed.sort();
    assert_eq!(flowed, engine);
    assert_eq!(engine, ["2026-01|North|1200.5|800.25|1", "2026-01|South|300|200|1", "2026-02|North|109.99|60|2"]);
    // The whole sales flow runs too: every ledger row with a customer, the tickets of its month beside it.
    let sales = Flow::from_json(SALES).unwrap();
    let rows = run_lines(&sales, &[], None).unwrap();
    assert_eq!(
        rows,
        [
            "2026-01|Q1|Web|North|SMB|1200.5|800.25|400.25|12|4.5",
            "2026-01|Q1|Web|North|SMB|1200.5|800.25|400.25|12|3.5",
            "2026-01|Q1|Retail|South|Ent|300|200|100|3|∅",
            "2026-02|Q1|Web|North|SMB|99.99|50|49.99|1|∅",
            "2026-02|Q1|Internal|North|Gov|10|10|0|1|∅",
        ]
    );
}

#[test]
fn the_four_joins_and_a_null_key() {
    let j = |how: &str| {
        flow(&format!(
            r#"[{LEDGER}, {CUSTOMERS}, {{ "id": "j", "kind": "join", "inputs": ["l", "c"], "how": "{how}", "on": [["cust_id", "cust_id"]] }}, {}]"#,
            output("j", r#"[{ "column": "cust_id", "label": "C", "role": "dimension" }, { "column": "month", "label": "M", "role": "dimension" }, { "column": "region", "label": "R", "role": "dimension" }]"#)
        ))
    };
    assert_eq!(run_lines(&j("inner"), &[], None).unwrap(), ["C1|2026-01|North", "C2|2026-01|South", "C1|2026-02|North", "C3|2026-02|North"]);
    let left = ["C1|2026-01|North", "C2|2026-01|South", "C1|2026-02|North", "C3|2026-02|North", "C9|2026-02|∅", "∅|2026-03|∅"];
    assert_eq!(run_lines(&j("left"), &[], None).unwrap(), left, "a NULL key matches nothing, not even the customer with a NULL key");
    assert_eq!(run_lines(&j("right"), &[], None).unwrap(), ["C1|2026-01|North", "C2|2026-01|South", "C1|2026-02|North", "C3|2026-02|North", "∅|∅|East"]);
    let mut full = left.to_vec();
    full.push("∅|∅|East");
    assert_eq!(run_lines(&j("full"), &[], None).unwrap(), full, "the shared key is the right's where the left has no row");
}

#[test]
fn union_filter_calculate_fields_and_aggregate_run_as_checked() {
    let f = flow(&format!(
        r#"[{LEDGER},
           {{ "id": "t", "kind": "source", "source": "TARGETS" }},
           {{ "id": "plan", "kind": "fields", "inputs": ["t"], "columns": [{{ "column": "target", "rename": "revenue" }}, {{ "column": "region", "rename": "channel" }}] }},
           {{ "id": "both", "kind": "union", "inputs": ["l", "plan"] }},
           {{ "id": "real", "kind": "filter", "inputs": ["both"], "formula": "[channel] <> \"Internal\" AND NOT ISNULL([revenue])" }},
           {{ "id": "k", "kind": "calculate", "inputs": ["real"], "columns": [
               {{ "name": "kind", "formula": "IF(ISNULL([cust_id]) AND ISNULL([orders]), \"plan\", \"actual\")" }},
               {{ "name": "margin_pct", "formula": "ROUND(DIVIDE([margin], [revenue]) * 100, 1)" }},
               {{ "name": "revenue", "formula": "COALESCE([revenue], 0)" }} ] }},
           {{ "id": "g", "kind": "aggregate", "inputs": ["k"], "group": ["kind"], "values": [
               {{ "name": "revenue", "op": "sum", "column": "revenue" }}, {{ "name": "rows", "op": "count" }}, {{ "name": "customers", "op": "count_distinct", "column": "cust_id" }},
               {{ "name": "avg_margin", "op": "avg", "column": "margin_pct" }}, {{ "name": "low", "op": "min", "column": "channel" }}, {{ "name": "high", "op": "max", "column": "revenue" }},
               {{ "name": "first_month", "op": "first", "column": "month" }}, {{ "name": "last_cost", "op": "last", "column": "cost" }} ] }},
           {}]"#,
        output("g", r#"[{ "column": "kind", "label": "Kind", "role": "dimension" }, { "column": "revenue", "label": "Revenue", "role": "measure", "agg": "sum" }]"#)
    ));
    let a = analyze_with(&f, &[]);
    assert!(a.is_ok(), "{:#?}", a.problems);
    let both: Vec<&str> = a.schema("both").unwrap().iter().map(|c| c.name.as_str()).collect();
    assert_eq!(both, ["cust_id", "month", "quarter", "channel", "revenue", "cost", "margin", "orders"], "matched by name; the targets fill what they have");
    let k: Vec<(&str, ColumnType)> = a.schema("k").unwrap().iter().skip(7).map(|c| (c.name.as_str(), c.ty)).collect();
    assert_eq!(k, [("orders", ColumnType::Integer), ("kind", ColumnType::Text), ("margin_pct", ColumnType::Decimal)], "a replaced column keeps its place");
    // The preview of any step (R8): here the grouping, before the Output keeps two of its columns.
    assert_eq!(
        run_lines(&f, &[], Some("g")).unwrap(),
        ["actual|1612.99|5|3|49.15|Retail|1200.5|2026-01|1", "plan|1325|3|0|∅|North|1000|2026-01|∅"],
        "sums exact; the Internal row filtered out; NULLs left out of every aggregate"
    );
    assert_eq!(run_lines(&f, &[], None).unwrap(), ["actual|1612.99", "plan|1325"]);
}

#[test]
fn enrichment_looks_each_key_up_once_and_retypes_convert() {
    let countries = Countries { calls: AtomicUsize::new(0) };
    let f = flow(&format!(
        r#"[{CUSTOMERS},
           {{ "id": "k", "kind": "calculate", "inputs": ["c"], "columns": [{{ "name": "country", "formula": "IF([region] = \"South\", \"BR\", IF([region] = \"East\", \"XX\", \"PT\"))" }}, {{ "name": "code", "formula": "\"0\" & LEN([segment])" }}] }},
           {{ "id": "e", "kind": "enrich", "inputs": ["k"], "provider": "geo.country", "map": {{ "country": "country" }}, "add": {{ "tz": "time_zone", "where": "region_name" }} }},
           {{ "id": "f", "kind": "fields", "inputs": ["e"], "columns": [{{ "column": "code", "type": "integer" }}, {{ "column": "cust_id", "remove": true }}] }},
           {}]"#,
        output("f", r#"[{ "column": "region", "label": "R", "role": "dimension" }, { "column": "tz", "label": "TZ", "role": "dimension" }, { "column": "where", "label": "W", "role": "dimension" }, { "column": "code", "label": "Code", "role": "measure", "agg": "sum" }]"#)
    ));
    let rows = run_lines(&f, &[&countries], None).unwrap();
    assert_eq!(rows, ["North|Europe/Lisbon|Europe|3", "South|America/Sao_Paulo|South America|3", "North|Europe/Lisbon|Europe|3", "East|∅|∅|3"]);
    assert_eq!(countries.calls.load(Ordering::Relaxed), 3, "PT, BR and XX, each once");
}

#[test]
fn the_products_country_pack_enriches_a_flow_and_a_curated_dataset_checks_with_it() {
    let f = flow(&format!(
        r#"[{CUSTOMERS},
           {{ "id": "k", "kind": "calculate", "inputs": ["c"], "columns": [{{ "name": "country", "formula": "IF([region] = \"South\", \"Brasil\", IF([region] = \"East\", \"Atlantis\", \"PRT\"))" }}] }},
           {{ "id": "e", "kind": "enrich", "inputs": ["k"], "provider": "geo.country", "map": {{ "country": "country" }}, "add": {{ "iso": "country_code", "area": "subregion_name", "money": "currency" }} }},
           {}]"#,
        output("e", r#"[{ "column": "region", "label": "R", "role": "dimension" }, { "column": "iso", "label": "ISO", "role": "dimension" }, { "column": "area", "label": "Area", "role": "dimension" }, { "column": "money", "label": "Currency", "role": "dimension" }]"#)
    ));
    let rows = run_lines(&f, crate::enrich::builtin(), None).unwrap();
    assert_eq!(rows, ["North|PT|Southern Europe|EUR", "South|BR|South America|BRL", "North|PT|Southern Europe|EUR", "East|∅|∅|∅"]);
    let (good, bad) = Curated::all(vec![f], &sources(), &crate::enrich::Providers::product());
    assert!(bad.is_empty(), "{bad:?}");
    assert_eq!(good[0].table.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["region", "iso", "area", "money"]);
}

#[test]
fn a_run_stops_at_the_row_that_fails_and_refuses_a_flow_with_problems() {
    let f = flow(&format!(
        r#"[{LEDGER}, {{ "id": "k", "kind": "calculate", "inputs": ["l"], "columns": [{{ "name": "ratio", "formula": "[margin] / ([revenue] - 10)" }}] }}, {}]"#,
        output("k", MONTH)
    ));
    let e = run_lines(&f, &[], None).unwrap_err();
    assert_eq!(e.node, "k");
    assert_eq!(e.to_string(), "Step k: row 4, ratio: At character 10: Division by zero. DIVIDE(number, divisor) answers NULL instead.");
    let whole = flow(&format!(
        r#"[{LEDGER}, {{ "id": "k", "kind": "calculate", "inputs": ["l"], "columns": [{{ "name": "units", "formula": "[revenue] / 3", "type": "integer" }}] }}, {}]"#,
        output("k", MONTH)
    ));
    assert!(run_lines(&whole, &[], None).unwrap_err().message.contains("400.166666666667 is not a whole number"));
    // A problem at the Output refuses the Output's run, but not the preview of a step before it.
    let broken = flow(&format!("[{LEDGER}, {}]", output("l", r#"[{ "column": "colour", "label": "C", "role": "dimension" }]"#)));
    let e = run_lines(&broken, &[], None).unwrap_err();
    assert!(e.to_string().starts_with("Step out: The query has a problem to fix first. Step out, fields[0].column: The input has no column colour."), "{e}");
    assert_eq!(run_lines(&broken, &[], Some("l")).unwrap().len(), 6);
    assert_eq!(run_lines(&broken, &[], Some("zz")).unwrap_err().message, "There is no step zz.");
}

// ---- The engine (T5, T6) ----

fn curated_sales() -> Curated {
    let ds = sources();
    Curated::new(Flow::from_json(SALES).unwrap(), &ds, &crate::enrich::Providers::product()).unwrap()
}

/// A statement over the catalog with the sales flow, planned, its data programs answered from [`table`], combined.
fn answer(statement: &str, catalog: &Catalog) -> (Vec<String>, String) {
    let sent = parse_sent(statement, Dialect::Sql).unwrap();
    let p = plan(&sent, catalog).unwrap_or_else(|r| panic!("{}", r.message));
    let asked: Vec<String> = p.requests.iter().map(|r| format!("{} {} [{}]", r.source, r.alias, r.fields.join(","))).collect();
    let batches: Vec<Rows> = p.requests.iter().map(|r| read(&r.source, &r.fields).unwrap()).collect();
    (asked, p.combine(&batches).unwrap().to_json())
}

#[test]
fn a_curated_dataset_is_a_table_of_the_catalog_with_its_own_fields() {
    let ds = sources();
    let model = SemanticModel::from_toml(include_str!("../../tests/fixtures/sales.csem")).unwrap();
    let curated = [curated_sales()];
    let catalog = Catalog::new(&ds, Some(&model)).unwrap().with_curated(&curated, TODAY).unwrap();
    assert_eq!(catalog.table_names(), ["ledger", "customers", "tickets", "targets", "sales_prepared"]);
    let q = crate::sql::parse("SELECT * FROM sales_prepared", Dialect::Sql).unwrap();
    let fields = crate::fields::resolve(&q, &catalog).unwrap();
    let shown: Vec<String> = fields.iter().map(|f| format!("{}:{}:{:?}", f.name, f.label, f.kind)).collect();
    assert_eq!(shown[..3], ["month:Month:Dimension", "quarter:Quarter:Dimension", "channel:Channel:Dimension"]);
    assert_eq!(shown[9], "csat:CSAT:Measure(Avg)");
    assert_eq!(fields.iter().find(|f| f.name == "cost").unwrap().better, Better::Down, "the Output's, not a guess");
    // A flow may not take a source's table name, nor another flow's.
    let mut clash = curated_sales();
    clash.table.name = "ledger".into();
    let clashes = [clash];
    assert!(Catalog::new(&ds, None).unwrap().with_curated(&clashes, TODAY).unwrap_err().message.contains("has the name of LEDGER-PG's table"));
    let twice = [curated_sales(), curated_sales()];
    assert!(Catalog::new(&ds, None).unwrap().with_curated(&twice, TODAY).unwrap_err().message.contains("Two queries are named sales_prepared"));
}

#[test]
fn the_engine_answers_a_query_on_a_curated_dataset_and_joins_it_to_a_source() {
    let ds = sources();
    let curated = [curated_sales()];
    let catalog = Catalog::new(&ds, None).unwrap().with_curated(&curated, TODAY).unwrap();
    let (asked, json) = answer("SELECT s.region, SUM(s.revenue) AS revenue FROM sales_prepared AS s WHERE s.channel = 'Web' GROUP BY s.region ORDER BY s.region", &catalog);
    assert_eq!(
        asked,
        [
            "LEDGER-PG sales_prepared.ledger [cust_id,month,channel,revenue]",
            "CUSTMAST sales_prepared.customers [cust_id,region,segment]",
            "TICKETS sales_prepared.tickets [cust_id,month,channel,csat]",
        ],
        "each Source step is one data program's request; the SQL one, added up by its database, asks for what the statement needs"
    );
    assert_eq!(json, r#"{"columns":["region","revenue"],"rows":[["North",2500.99]]}"#, "the C1 January row twice, once per ticket, as the model's left join gives it");
    let (asked, json) = answer(
        "SELECT s.region, SUM(s.revenue) AS revenue, MAX(t.target) AS target FROM sales_prepared AS s JOIN targets AS t ON t.region = s.region AND t.month = s.month GROUP BY s.region ORDER BY s.region",
        &catalog,
    );
    assert_eq!(asked.len(), 4);
    assert!(asked[3].starts_with("TARGETS t ["), "{asked:?}");
    assert_eq!(json, r#"{"columns":["region","revenue","target"],"rows":[["North",2401,1000],["South",300,250]]}"#);
}

#[test]
fn the_outputs_policies_secure_a_curated_dataset_as_a_models_do() {
    use crate::service::{run as secure_run, Identity, Outcome};
    let ds = sources();
    let model = SemanticModel::from_toml(include_str!("../../tests/fixtures/sales.csem")).unwrap();
    let curated = [curated_sales()];
    let catalog = Catalog::new(&ds, Some(&model)).unwrap().with_curated(&curated, TODAY).unwrap();
    assert_eq!(crate::service::row_claims(&catalog), ["regions"], "the model's and the query's claim, once");
    let frozen = crate::sql::parse("SELECT s.month, s.region, s.revenue, s.cost FROM sales_prepared AS s", Dialect::Sql).unwrap();
    let sent = parse_sent("SELECT s.region, SUM(s.revenue) AS revenue, SUM(s.cost) AS cost FROM sales_prepared AS s GROUP BY s.region", Dialect::Sql).unwrap();
    let who = |regions: &str, groups: &[&str]| Identity { claims: [("regions".to_string(), vec![regions.to_string()])].into(), groups: groups.iter().map(|g| g.to_string()).collect() };
    let Outcome::Run { statement, notes, restricted } = secure_run(&sent, &frozen, &catalog, &[], &who("North", &["analysts-ne"]), 0).unwrap() else { panic!("rows") };
    assert_eq!(statement.to_string().replace('\n', " "), "SELECT s.region, SUM(s.revenue) AS revenue, NULL AS cost FROM sales_prepared AS s WHERE s.region = 'North' GROUP BY s.region");
    assert_eq!(notes, ["added: row-level security (s.region from claim regions)", "added: column-level security (cost)"]);
    assert_eq!(restricted.len(), 1);
    let p = plan(&statement, &catalog).unwrap();
    let batches: Vec<Rows> = p.requests.iter().map(|r| read(&r.source, &r.fields).unwrap()).collect();
    assert_eq!(p.combine(&batches).unwrap().to_json(), r#"{"columns":["region","revenue","cost"],"rows":[["North",2510.99,null]]}"#);
    // `*` reads every row; no claim reads none.
    let Outcome::Run { statement, .. } = secure_run(&sent, &frozen, &catalog, &[], &who("*", &[]), 0).unwrap() else { panic!("rows") };
    assert!(!statement.to_string().contains("WHERE"));
    assert!(matches!(secure_run(&sent, &frozen, &catalog, &[], &Identity::default(), 0).unwrap(), Outcome::NoRows { .. }));
}

/// Spec 118 T23 (R26, AC7): a personal field is hidden from every reader until its Output names who may see it, then
/// shown to those groups only; a special field also says why, or the flow does not check.
#[test]
fn the_personal_data_gate_hides_a_personal_field_until_its_readers_are_named() {
    use crate::service::{run as secure_run, Identity, Outcome};
    let ds = sources();
    let gated = |segment: &str| -> Result<Curated, Vec<Problem>> {
        let text = SALES.replace(r#"{ "column": "segment", "label": "Segment", "role": "dimension" }"#, &format!(r#"{{ "column": "segment", "label": "Segment", "role": "dimension"{segment} }}"#));
        assert!(SALES.contains(r#"{ "column": "segment", "label": "Segment", "role": "dimension" }"#));
        Curated::new(Flow::from_json(&text).unwrap(), &ds, &crate::enrich::Providers::product())
    };
    let frozen = crate::sql::parse("SELECT s.segment, s.revenue FROM sales_prepared AS s", Dialect::Sql).unwrap();
    let sent = parse_sent("SELECT s.segment, SUM(s.revenue) AS revenue FROM sales_prepared AS s GROUP BY s.segment", Dialect::Sql).unwrap();
    let who = |groups: &[&str]| Identity { claims: [("regions".to_string(), vec!["*".to_string()])].into(), groups: groups.iter().map(|g| g.to_string()).collect() };
    let shows = |c: &Curated, groups: &[&str]| -> bool {
        let curated = [c.clone()];
        let catalog = Catalog::new(&ds, None).unwrap().with_curated(&curated, TODAY).unwrap();
        let Outcome::Run { statement, restricted, .. } = secure_run(&sent, &frozen, &catalog, &[], &who(groups), 0).unwrap() else { panic!("rows") };
        let text = statement.to_string().replace('\n', " ");
        assert_eq!(restricted.is_empty(), !text.contains("NULL AS segment"), "{text}");
        restricted.is_empty()
    };

    // Not personal: no gate.
    let plain = gated("").unwrap();
    assert!(plain.gated(&[]).is_empty() && shows(&plain, &[]));
    // Personal, no reader named: hidden from everyone, the developer's own identity included.
    let personal = gated(r#", "sensitivity": "personal""#).unwrap();
    assert_eq!(personal.gated(&["hr".into()]), ["segment"]);
    assert!(!shows(&personal, &[]) && !shows(&personal, &["hr"]));
    // Readers named: shown to them, hidden from the rest; a group of a column policy is no reader.
    let read_by_hr = gated(r#", "sensitivity": "personal", "readers": ["hr", "audit"]"#).unwrap();
    assert!(shows(&read_by_hr, &["audit"]) && shows(&read_by_hr, &["sales", "hr"]));
    assert!(!shows(&read_by_hr, &["analysts-ne"]) && !shows(&read_by_hr, &[]));
    // A filter on a gated field is refused, as one on a restricted field is.
    let on_segment = parse_sent("SELECT SUM(s.revenue) AS revenue FROM sales_prepared AS s WHERE s.segment = 'Retail'", Dialect::Sql).unwrap();
    let curated = [read_by_hr.clone()];
    let catalog = Catalog::new(&ds, None).unwrap().with_curated(&curated, TODAY).unwrap();
    let refused = secure_run(&on_segment, &frozen, &catalog, &[], &who(&["sales"]), 0).unwrap_err();
    assert!(refused.message.contains("segment is restricted"), "{}", refused.message);
    assert!(matches!(secure_run(&on_segment, &frozen, &catalog, &[], &who(&["hr"]), 0), Ok(Outcome::Run { .. })));
    // Special: readers need a purpose; with one, they see it.
    let problems = gated(r#", "sensitivity": "special", "readers": ["hr"]"#).unwrap_err();
    assert!(problems.iter().any(|p| p.message.contains("segment is special personal data: write why its readers may see it")), "{problems:?}");
    assert!(gated(r#", "sensitivity": "special""#).is_ok(), "no reader, no purpose needed: it stays hidden");
    let special = gated(r#", "sensitivity": "special", "readers": ["hr"], "purpose": "Payroll audit""#).unwrap();
    assert!(shows(&special, &["hr"]) && !shows(&special, &["sales"]));
    assert!(gated(r#", "sensitivity": "personal", "readers": [" "]"#).unwrap_err().iter().any(|p| p.message.contains("A reader is the name of a group")));
}

/// Spec 118 T24 (R29, AC8): the sales model converts to a flow with its fields, joins and policies, whose rows are the
/// ones the hand-written sales flow gives; a join that can repeat rows is named, and what cannot convert says why.
#[test]
fn a_model_converts_to_a_flow_with_its_fields_joins_and_policies() {
    let ds = sources();
    let model = SemanticModel::from_toml(include_str!("../../tests/fixtures/sales.csem")).unwrap();
    let c = from_model(&model, &ds, "sales_flow", "").unwrap();
    assert!(c.notes.is_empty(), "customers and tickets are joined on their keys: {:?}", c.notes);
    assert_eq!(c.flow.label, "sales (flow)");
    let ids: Vec<&str> = c.flow.nodes.iter().map(|n| n.id()).collect();
    assert_eq!(ids, ["ledger", "customers", "with_customers", "tickets", "with_tickets", "out"]);
    let a = analyze_with(&c.flow, &[]);
    assert!(a.is_ok(), "{:#?}", a.problems);
    let hand = analyze_with(&Flow::from_json(SALES).unwrap(), &[]);
    let fields = |a: &Analysis| a.fields.iter().map(|f| (f.name.clone(), f.label.clone(), f.role, f.agg, f.format, f.better, f.synonyms.clone(), f.ty)).collect::<Vec<_>>();
    assert_eq!(fields(&a), fields(&hand), "the model's fields, as the hand-written flow has them");
    let curated = Curated::new(c.flow.clone(), &ds, &crate::enrich::Providers::product()).unwrap();
    assert_eq!(curated.policies().0, curated_sales().policies().0, "the row policy on region");
    assert_eq!(curated.policies().1, model.column_policies.as_slice());
    let mut converted = run_lines(&c.flow, &[], None).unwrap();
    let mut written = run_lines(&Flow::from_json(SALES).unwrap(), &[], None).unwrap();
    converted.sort();
    written.sort();
    assert_eq!(converted, written);
    // The file it writes reads back as it is.
    assert_eq!(Flow::from_json(&c.flow.to_json()).unwrap(), c.flow);

    // Only the tables its fields read: a model of the ledger alone is one Source and the Output.
    let mut ledger_only = model.clone();
    ledger_only.dimensions.retain(|d| d.table == "ledger");
    ledger_only.measures.retain(|m| m.table == "ledger");
    ledger_only.row_policies.clear();
    let one = from_model(&ledger_only, &ds, "ledger_flow", "Ledger").unwrap();
    assert_eq!(one.flow.nodes.iter().map(|n| n.id()).collect::<Vec<_>>(), ["ledger", "out"]);

    // Tickets joined on the customer alone: a customer's tickets repeat their ledger rows.
    let mut fanned = model.clone();
    fanned.joins[1].on.retain(|(l, _)| l == "cust_id");
    let f = from_model(&fanned, &ds, "fanned", "").unwrap();
    assert_eq!(f.notes.len(), 1, "{:?}", f.notes);
    assert!(f.notes[0].starts_with("The join of ledger, customers and tickets on cust_id may repeat rows: tickets's key is cust_id, month. A sum of revenue, cost, margin, orders may count those rows again."), "{}", f.notes[0]);

    // What cannot convert says why.
    let mut alone = model.clone();
    alone.joins.remove(1);
    assert!(from_model(&alone, &ds, "x", "").unwrap_err().contains("joins tickets to none of the tables on the way to ledger"));
    let mut hidden_policy = model.clone();
    hidden_policy.dimensions.retain(|d| d.name != "region");
    assert!(from_model(&hidden_policy, &ds, "x", "").unwrap_err().contains("The row policy on customers.region reads a column no dimension shows"));
    assert!(from_model(&model, &ds[..1], "x", "").unwrap_err().contains("which no data source of the project has"));
}

/// Spec 118 T27 (R29, AC8): an insight's stored query converts to a flow of its own joins, filter, fields and policies, and
/// what could not answer the same says why.
#[test]
fn a_stored_query_converts_to_a_flow_that_needs_no_model() {
    let ds = sources();
    let model = SemanticModel::from_toml(include_str!("../../tests/fixtures/sales.csem")).unwrap();
    let catalog = crate::fields::Catalog::new(&ds, Some(&model)).unwrap();
    let convert = |text: &str| from_query(&crate::sql::parse(text, crate::sql::Dialect::Sql).unwrap(), &catalog, "q", "A query");
    let formula = |f: &Flow| f.nodes.iter().find_map(|n| match n { Node::Filter { formula, .. } => Some(formula.clone()), _ => None });
    let ids = |f: &Flow| f.nodes.iter().map(|n| n.id().to_string()).collect::<Vec<_>>();

    // The ledger alone: the policy's table is joined, and its field added; nobody's rows are lost.
    let c = convert("SELECT l.month, l.revenue AS Sales FROM ledger AS l").unwrap();
    assert_eq!(ids(&c.flow), ["l", "customers", "with_customers", "out"]);
    assert!(matches!(&c.flow.nodes[2], Node::Join { how: JoinHow::Left, .. }), "a reader of every row keeps the rows with no customer");
    let a = analyze_with(&c.flow, &[]);
    assert!(a.is_ok(), "{:#?}", a.problems);
    let got: Vec<_> = a.fields.iter().map(|f| (f.name.as_str(), f.label.as_str(), f.agg)).collect();
    assert_eq!(got, [("month", "Month", None), ("revenue", "Sales", Some(Aggregation::Sum)), ("region", "Region", None)]);
    assert_eq!(c.notes, ["Region was added to its fields, because its row policy keeps rows by it."]);
    let curated = Curated::new(c.flow.clone(), &ds, &crate::enrich::Providers::product()).unwrap();
    assert_eq!(curated.policies().0, curated_sales().policies().0);
    assert!(curated.policies().1.is_empty(), "it has no cost or margin to deny");
    assert_eq!(Flow::from_json(&c.flow.to_json()).unwrap(), c.flow);

    // Its own joins and fixed filter; a policy keeps the fields the query has.
    let c = convert("SELECT l.month, c.region, l.margin, k.csat FROM ledger AS l JOIN customers AS c ON c.cust_id = l.cust_id LEFT JOIN tickets AS k ON k.cust_id = l.cust_id AND k.month = l.month WHERE l.channel IN ('Web', 'O''Neil') AND c.region = 'East'").unwrap();
    assert_eq!(ids(&c.flow), ["l", "c", "with_c", "k", "with_k", "keep", "out"]);
    assert_eq!(formula(&c.flow).as_deref(), Some("IN([channel], \"Web\", \"O'Neil\") AND [region] = \"East\""));
    assert!(c.notes.is_empty(), "{:?}", c.notes);
    let a = analyze_with(&c.flow, &[]);
    assert!(a.is_ok(), "{:#?}", a.problems);
    let curated = Curated::new(c.flow, &ds, &crate::enrich::Providers::product()).unwrap();
    assert_eq!(curated.policies().1.iter().flat_map(|p| p.fields.clone()).collect::<Vec<_>>(), ["margin"]);

    // What would not answer the same.
    let e = convert("SELECT k.month, l.revenue FROM ledger AS l LEFT JOIN tickets AS k ON k.cust_id = l.cust_id AND k.month = l.month").unwrap_err();
    assert!(e.contains("k.month, a key of the optional side of a LEFT JOIN"), "{e}");
    let e = convert("SELECT l.month FROM ledger AS l WHERE l.revenue = 'much'").unwrap_err();
    assert!(e.contains("compares revenue to much"), "{e}");

    // A personal column is said to be hidden from now on.
    let mut private = ds.clone();
    private.iter_mut().find(|d| d.table.name == "customers").unwrap().table.columns.iter_mut().find(|c| c.name == "segment").unwrap().sensitivity = Some(Sensitivity::Personal);
    let catalog = crate::fields::Catalog::new(&private, Some(&model)).unwrap();
    let c = from_query(&crate::sql::parse("SELECT * FROM customers", crate::sql::Dialect::Sql).unwrap(), &catalog, "q", "").unwrap();
    assert!(c.notes.iter().any(|n| n.starts_with("Segment holds personal data")), "{:?}", c.notes);
}

// ---- Pushdown (T7) ----

/// A data program that keeps only the rows its request's filters let through, as the generated DS-* programs do.
fn serve(r: &crate::exec::SourceRequest) -> Rows {
    let (names, rows) = table(&r.source);
    let at = |f: &str| names.iter().position(|n| *n == f).unwrap_or_else(|| panic!("{} has no {f}", r.source));
    rows.iter()
        .filter(|row| r.filters.iter().all(|f| f.values.iter().any(|v| row[at(&f.field)] == v)))
        .map(|row| r.fields.iter().map(|f| crate::exec::decode_value(row[at(f)])).collect())
        .collect()
}

#[test]
fn a_filter_on_a_curated_field_is_asked_of_the_data_program_that_reads_it() {
    let ds = sources();
    let curated = [curated_sales()];
    let c = &curated[0];
    let pair = |s: &str, col: &str| vec![(s.to_string(), col.to_string())];
    assert_eq!(c.origins("channel"), pair("ledger", "channel"), "the ledger's: the tickets' channel is channel_2");
    assert_eq!(c.origins("region"), pair("customers", "region"), "the right side of an inner join is kept");
    assert_eq!(c.origins("month"), pair("ledger", "month"), "a key of the left join: from its preserved side only");
    assert!(c.origins("csat").is_empty(), "the tickets' side of the left join is filled with NULLs");
    assert!(c.origins("no_such_field").is_empty());

    let catalog = Catalog::new(&ds, None).unwrap().with_curated(&curated, TODAY).unwrap();
    let sent = parse_sent("SELECT s.region, SUM(s.revenue) AS revenue FROM sales_prepared AS s WHERE s.channel = 'Web' AND s.region IN ('North', 'East') AND s.csat = 4.5 GROUP BY s.region", Dialect::Sql).unwrap();
    let p = plan(&sent, &catalog).unwrap();
    let asked: Vec<String> =
        p.requests.iter().map(|r| format!("{}: {}", r.alias, r.filters.iter().map(|f| format!("{} in {}", f.field, f.values.join("/"))).collect::<Vec<_>>().join(", "))).collect();
    assert_eq!(asked, ["sales_prepared.ledger: channel in Web", "sales_prepared.customers: region in North/East", "sales_prepared.tickets: "], "AC4");
    let batches: Vec<Rows> = p.requests.iter().map(serve).collect();
    assert_eq!(p.combine(&batches).unwrap().to_json(), r#"{"columns":["region","revenue"],"rows":[["North",1200.5]]}"#, "the csat filter, not pushed, applies after the query");
    let unpushed: Vec<Rows> = p.requests.iter().map(|r| read(&r.source, &r.fields).unwrap()).collect();
    assert_eq!(p.combine(&batches).unwrap().to_json(), p.combine(&unpushed).unwrap().to_json(), "pushing changes what is read, not the answer");
}

#[test]
fn a_filter_passes_back_through_unions_renames_calculations_and_group_keys_and_stops_where_values_change() {
    let ds = sources();
    let f = flow(&format!(
        r#"[{LEDGER},
            {{ "id": "l2", "kind": "source", "source": "LEDGER-PG", "columns": ["month", "quarter", "channel", "revenue"] }},
            {{ "id": "u", "kind": "union", "inputs": ["l", "l2"] }},
            {{ "id": "f", "kind": "fields", "inputs": ["u"], "columns": [{{ "column": "channel", "rename": "sales_channel" }}, {{ "column": "quarter", "type": "integer" }}] }},
            {{ "id": "k", "kind": "calculate", "inputs": ["f"], "columns": [{{ "name": "double", "formula": "[revenue] * 2", "type": "decimal" }}] }},
            {{ "id": "g", "kind": "aggregate", "inputs": ["k"], "group": ["month", "sales_channel", "quarter", "double"],
               "values": [{{ "name": "revenue", "op": "sum", "column": "revenue" }}] }},
            {}]"#,
        output(
            "g",
            r#"[{ "column": "month", "label": "Month", "role": "dimension" },
                { "column": "sales_channel", "name": "channel", "label": "Channel", "role": "dimension" },
                { "column": "quarter", "label": "Quarter", "role": "dimension" },
                { "column": "double", "label": "Double", "role": "dimension" },
                { "column": "revenue", "label": "Revenue", "role": "measure", "agg": "sum" }]"#
        )
    ));
    let c = Curated::new(f, &ds, &crate::enrich::Providers::product()).unwrap_or_else(|p| panic!("{p:?}"));
    let both = |col: &str| vec![("l".to_string(), col.to_string()), ("l2".to_string(), col.to_string())];
    assert_eq!(c.origins("month"), both("month"), "a group key, through the calculation, into each branch of the union");
    assert_eq!(c.origins("channel"), both("channel"), "the Output's name, then the name before the rename");
    assert!(c.origins("quarter").is_empty(), "retyped: its values are not the source's");
    assert!(c.origins("double").is_empty(), "computed by the query");
    assert!(c.origins("revenue").is_empty(), "an aggregate's value");
}

/// The Studio shows a field's type as its source declares it, and only while that is still true of the field.
#[test]
fn a_field_keeps_its_sources_type_until_a_step_computes_it() {
    let mut ds = sources();
    let mut declare = |source: usize, column: &str, ty: &str| {
        ds[source].table.columns.iter_mut().find(|c| c.name == column).unwrap().declared = Some(ty.into());
    };
    declare(0, "revenue", "numeric(12,2)");
    declare(1, "region", "X(12)");
    let analyzed = |f: &Flow| f.analyze(&FlowContext { sources: &ds, providers: &[] });
    let declared = |a: &Analysis, name: &str| a.fields.iter().find(|f| f.name == name).unwrap().declared.clone();

    // Through two joins and the Output.
    let a = analyzed(&Flow::from_json(SALES).unwrap());
    assert!(a.is_ok(), "{:#?}", a.problems);
    assert_eq!(declared(&a, "revenue").as_deref(), Some("numeric(12,2)"));
    assert_eq!(declared(&a, "region").as_deref(), Some("X(12)"));

    // The highest is one of the column's values; a sum is a new number, and has no declared type.
    let grouped = |op: &str| {
        analyzed(&flow(&format!(
            r#"[{LEDGER}, {{"id": "g", "kind": "aggregate", "inputs": ["l"], "group": ["month"], "values": [{{"name": "top", "op": "{op}", "column": "revenue"}}]}}, {{"id": "o", "kind": "output", "inputs": ["g"], "fields": [{{"column": "top", "label": "Top", "role": "measure", "agg": "max"}}]}}]"#
        )))
    };
    for (op, wanted) in [("max", Some("numeric(12,2)")), ("sum", None)] {
        let a = grouped(op);
        assert!(a.is_ok(), "{op}: {:#?}", a.problems);
        assert_eq!(declared(&a, "top").as_deref(), wanted, "{op}");
    }
}
