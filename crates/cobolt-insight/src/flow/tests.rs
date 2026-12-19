// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Prep flows (spec 118 T3, T4): the file, each check by a flow that fails it, the columns inferred step by step, and
//! the rows a run gives — the same rows the engine gives for the model the flow replaces.

use std::cell::Cell;

use super::*;
use crate::exec::{plan, Rows};
use crate::fields::Catalog;
use crate::formula::{EvalContext, Value};
use crate::model::{ColumnType, DataSource, SemanticModel};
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
    calls: Cell<usize>,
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
        self.calls.set(self.calls.get() + 1);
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
    let countries = Countries { calls: Cell::new(0) };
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
    assert!(e.message.contains("unknown field `sql`"), "no SQL in a flow (R5): {e}");
    let e = Flow::from_json(r#"{ "format": 1, "name": "t", "nodes": [{ "id": "a", "kind": "pivot", "inputs": [] }] }"#).unwrap_err();
    assert!(e.message.contains("unknown variant `pivot`"), "{e}");
    let e = Flow::from_json(r#"{ "format": 1, "name": "t", "nodes": [], "colour": 1 }"#).unwrap_err();
    assert!(e.message.contains("unknown field `colour`"), "{e}");
}

#[test]
fn the_flow_and_its_graph_are_checked() {
    assert_eq!(problems("[]"), [" / nodes: A flow starts with a source and ends with an Output."]);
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
    let materialized = analyze_with(&Flow { refresh: Refresh { mode: RefreshMode::Materialized, every_minutes: Some(60) }, ..flow(&format!("[{LEDGER}, {}]", output("l", MONTH))) }, &[]);
    assert!(materialized.problems[0].message.contains("not available yet"));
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
    let countries = Countries { calls: Cell::new(0) };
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
    let countries = Countries { calls: Cell::new(0) };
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
    assert_eq!(countries.calls.get(), 3, "PT, BR and XX, each once");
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
    assert!(e.to_string().starts_with("Step out: The flow has a problem to fix first. Step out, fields[0].column: The input has no column colour."), "{e}");
    assert_eq!(run_lines(&broken, &[], Some("l")).unwrap().len(), 6);
    assert_eq!(run_lines(&broken, &[], Some("zz")).unwrap_err().message, "There is no step zz.");
}
