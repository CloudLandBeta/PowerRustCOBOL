// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T11: a query's fields over the project's logical tables (R17, A16), the default
//! query of the first available source (R16), rebinding a visual to another query without
//! leaving it in error (A15), and the checks of Open, Check and Publish, named by path (§7.4).
//!
//! The spec's query joins `targets`, which the prototype reads from a REST service (Phase 2).
//! Here it is the CSV source `TARGETS.cdsrc`.
//!
//! ```text
//! cargo test -p cobolt-insight fields
//! ```

use cobolt_insight::fields::{
    default_query, default_query_text, first_available, query_fields, rebind, resolve, Catalog, FieldKind, Slot,
};
use cobolt_insight::model::{Aggregation, ColumnType, DataSource, Insight, SemanticModel};
use cobolt_insight::sql::{parse, Dialect};
use cobolt_insight::validate::validate;

const SAMPLE: &str = include_str!("fixtures/sales-performance-2026.cins");

fn sources() -> Vec<DataSource> {
    [
        include_str!("fixtures/LEDGER-PG.cdsrc"),
        include_str!("fixtures/CUSTMAST.cdsrc"),
        include_str!("fixtures/TARGETS.cdsrc"),
        include_str!("fixtures/TICKETS.cdsrc"),
    ]
    .into_iter()
    .map(|t| DataSource::from_toml(t).unwrap())
    .collect()
}

fn model() -> SemanticModel {
    SemanticModel::from_toml(include_str!("fixtures/sales.csem")).unwrap()
}

fn names(fields: &[cobolt_insight::fields::QueryField]) -> Vec<&str> {
    fields.iter().map(|f| f.name.as_str()).collect()
}

/// A16: the fields of the sample's two queries, exactly, with their kinds and types.
#[test]
fn fields_the_sample_queries_list_exactly_their_fields() {
    let (srcs, m) = (sources(), model());
    let cat = Catalog::new(&srcs, Some(&m)).unwrap();
    let ins = Insight::from_json(SAMPLE).unwrap();

    let all = query_fields(&ins.queries[0], &cat).unwrap();
    assert_eq!(
        names(&all),
        ["month", "quarter", "channel", "revenue", "cost", "margin", "orders", "region", "segment", "target", "csat"]
    );
    let by = |n: &str| all.iter().find(|f| f.name == n).unwrap();
    assert_eq!((by("month").kind, by("month").label.as_str(), by("month").table.as_str()), (FieldKind::Dimension, "Month", "ledger"));
    assert_eq!(by("region").alias, "c");
    assert_eq!(by("revenue").kind, FieldKind::Measure(Aggregation::Sum));
    assert_eq!((by("csat").kind, by("csat").ty), (FieldKind::Measure(Aggregation::Avg), ColumnType::Decimal), "the model's AVG");
    assert_eq!((by("target").kind, by("target").label.as_str()), (FieldKind::Measure(Aggregation::Sum), "target"), "not in the model: a number is a SUM measure");
    assert_eq!(by("orders").ty, ColumnType::Integer);

    let ledger = query_fields(&ins.queries[1], &cat).unwrap();
    assert_eq!(names(&ledger), ["month", "quarter", "channel", "revenue", "cost", "margin", "orders"]);

    // Wildcards leave the hidden keys out and list a name once; AS renames for display only.
    let q = parse("SELECT l.*, k.*, k.cust_id FROM ledger l JOIN tickets k ON k.cust_id = l.cust_id AND k.month = l.month", Dialect::Sql).unwrap();
    let f = resolve(&q, &cat).unwrap();
    assert_eq!(names(&f), ["month", "quarter", "channel", "revenue", "cost", "margin", "orders", "csat", "cust_id"], "month once, cust_id only when named");
    let q = parse("SELECT c.region AS \"Sales area\" FROM customers c", Dialect::Sql).unwrap();
    let f = resolve(&q, &cat).unwrap();
    assert_eq!((f[0].name.as_str(), f[0].label.as_str()), ("region", "Sales area"));

    // Without a model, a column's type decides.
    let bare = Catalog::new(&srcs, None).unwrap();
    let f = query_fields(&ins.queries[1], &bare).unwrap();
    assert_eq!(f.iter().filter(|f| f.is_measure()).count(), 4);
    assert_eq!(f[0].label, "month");
}

#[test]
fn fields_a_query_that_does_not_resolve_says_what_to_write() {
    let (srcs, m) = (sources(), model());
    let cat = Catalog::new(&srcs, Some(&m)).unwrap();
    let err = |text: &str| resolve(&parse(text, Dialect::Sql).unwrap(), &cat).unwrap_err().message;
    assert_eq!(
        err("SELECT month FROM ledger AS l JOIN targets AS t ON t.month = l.month"),
        "month is in ledger and targets. Write l.month or t.month.",
        "spec §7.4's own message"
    );
    assert_eq!(
        err("SELECT month FROM ledger l JOIN targets t ON t.month = l.month JOIN tickets k ON k.month = l.month"),
        "month is in ledger, targets and tickets. Write l.month, t.month or k.month."
    );
    assert_eq!(
        err("SELECT * FROM orders"),
        "orders is not a table of this project's data sources (ledger, customers, targets, tickets). Add the data source, or leave the table out."
    );
    assert_eq!(err("SELECT l.nps FROM ledger l"), "nps is not a column of ledger (columns: month, quarter, channel, revenue, cost, margin, orders).");
    assert_eq!(err("SELECT nps FROM ledger"), "nps is not a column of any table in this query.");
    assert_eq!(err("SELECT x.month FROM ledger l"), "x is not a table or alias of this query (l).");
    assert_eq!(err("SELECT l.month FROM ledger l JOIN customers l ON l.cust_id = l.cust_id"), "l names two tables. Give each table its own alias.");
    assert_eq!(
        err("SELECT l.month FROM ledger l JOIN customers c ON l.cust_id = l.cust_id"),
        "ON joins customers to a table before it: write c.key = other.key (l.cust_id = l.cust_id does not)."
    );
    assert_eq!(err("SELECT l.month, k.month FROM ledger l JOIN tickets k ON k.cust_id = l.cust_id"), "month is listed twice (l.month and k.month). Keep one.");
    assert_eq!(err("SELECT l.month FROM ledger l WHERE l.nps = 'x'"), "nps is not a column of ledger (columns: month, quarter, channel, revenue, cost, margin, orders).");

    let mut twice = sources();
    twice[2].table.name = "ledger".into();
    assert_eq!(Catalog::new(&twice, None).unwrap_err().message, "LEDGER-PG and TARGETS both expose the table ledger. Rename the table of one of them.");
}

/// R16: the first available source's default query, one per source per insight.
#[test]
fn fields_a_new_visual_reads_the_first_available_default_query() {
    let (srcs, m) = (sources(), model());
    let cat = Catalog::new(&srcs, Some(&m)).unwrap();
    let mut ins = Insight::from_json(SAMPLE).unwrap();
    assert_eq!(first_available(&cat, |_| true).unwrap().name, "LEDGER-PG");
    let first = first_available(&cat, |ds| ds.name != "LEDGER-PG").unwrap();
    assert_eq!(first.name, "CUSTMAST", "the first one in project order that is connected");
    assert!(first_available(&cat, |_| false).is_none());

    let tickets = cat.source_of("tickets").unwrap();
    assert_eq!(default_query_text(tickets), "SELECT *\nFROM tickets");
    let before = ins.queries.len();
    let id = default_query(&mut ins, tickets);
    assert_eq!(id, "q-tickets");
    let q = ins.queries.last().unwrap();
    // A dataset, as the Studio adds it (T52), with no text; stored, it is the text.
    assert_eq!((q.name.as_str(), q.source.as_str(), q.text.as_str()), ("TICKETS", "tickets", ""));
    assert!(q.dataset.as_ref().is_some_and(|d| d.all && d.tables.len() == 1));
    assert_eq!(q.lang, tickets.lang(), "a CSV source's query is PartiQL");
    let mut stored = q.clone();
    stored.settle();
    assert_eq!((stored.text.as_str(), stored.dataset.is_none()), ("SELECT *\nFROM tickets", true));
    assert_eq!(default_query(&mut ins, tickets), id, "visuals dropped on one source share its default query");
    let last = ins.queries.last_mut().unwrap();
    last.dataset = None;
    last.text = "select * from \"tickets\" -- the same query".into();
    assert_eq!(default_query(&mut ins, tickets), id, "recognised however it is spelled");
    assert_eq!(ins.queries.len(), before + 1);
    assert_eq!(names(&query_fields(ins.queries.last().unwrap(), &cat).unwrap()), ["month", "channel", "csat"]);
}

/// A15: moving visuals from `ledger` to `tickets` keeps every slot whose field is still there
/// and leaves none in error.
#[test]
fn fields_moving_a_visual_keeps_what_still_exists() {
    let (srcs, m) = (sources(), model());
    let cat = Catalog::new(&srcs, Some(&m)).unwrap();
    let mut ins = Insight::from_json(SAMPLE).unwrap();
    let id = default_query(&mut ins, cat.source_of("tickets").unwrap());
    let tickets = query_fields(ins.queries.last().unwrap(), &cat).unwrap();
    let visual = |p: usize, v: usize| ins.pages[p].visuals[v].clone();

    // The line: month stays, revenue goes, csat takes its place.
    let mut line = visual(0, 4);
    let r = rebind(&mut line, &id, &tickets);
    assert_eq!((line.query.as_str(), line.dim.as_deref(), line.measure.as_deref()), ("q-tickets", Some("month"), Some("csat")));
    assert_eq!(r.kept, [Slot::Dim]);
    assert_eq!(r.filled, [(Slot::Measure, Some("revenue".to_string()), "csat".to_string())]);
    assert_eq!(r.needs, None);

    // The heatmap (CSAT by month and region) keeps the month and CSAT; TICKETS has no region, so another
    // dimension takes its place.
    let mut heat = visual(0, 7);
    let r = rebind(&mut heat, &id, &tickets);
    assert_eq!((r.kept.as_slice(), r.needs.as_deref()), ([Slot::Dim, Slot::Measure].as_slice(), None));
    assert_eq!(r.filled, [(Slot::Dim2, Some("region".to_string()), "channel".to_string())]);

    // The scatter needs two measures and tickets has one: it says so instead of failing.
    let mut scatter = visual(1, 2);
    let r = rebind(&mut scatter, &id, &tickets);
    assert_eq!((scatter.measure.as_deref(), scatter.measure2.as_deref(), scatter.measure3.as_deref()), (Some("csat"), None, None));
    assert_eq!(r.cleared, [(Slot::Measure3, "orders".to_string())]);
    assert_eq!(r.needs.as_deref(), Some("Needs a measure. Add one in Field wells, or choose another query."));

    // Back to the ledger: everything it lost is filled again from its fields.
    let ledger = query_fields(&ins.queries[1], &cat).unwrap();
    let r = rebind(&mut scatter, "q-ledger-pg", &ledger);
    assert_eq!((scatter.measure.as_deref(), scatter.measure2.as_deref(), r.needs), (Some("revenue"), Some("cost"), None));

    // A KPI moved to the ledger query keeps revenue and gives the lost target's slot a measure.
    let mut kpi = visual(0, 0);
    let r = rebind(&mut kpi, "q-ledger-pg", &ledger);
    assert_eq!((kpi.measure.as_deref(), kpi.measure2.as_deref()), (Some("revenue"), Some("cost")));
    assert_eq!(r.kept, [Slot::Measure]);

    // A visual with no fields at all, dropped on a source: its required slots are filled.
    let mut new = visual(0, 6);
    (new.dim, new.dim2, new.measure) = (None, None, None);
    let r = rebind(&mut new, &id, &tickets);
    assert_eq!((new.dim.as_deref(), new.dim2.as_deref(), new.measure.as_deref(), r.needs), (Some("month"), Some("channel"), Some("csat"), None));
}

/// §7.4 validation: the sample is valid, and each problem is named by its path.
#[test]
fn fields_validation_names_each_problem_by_its_path() {
    let (srcs, m) = (sources(), model());
    let cat = Catalog::new(&srcs, Some(&m)).unwrap();
    let ins = Insight::from_json(SAMPLE).unwrap();
    assert_eq!(validate(&ins, &cat), [], "the sample opens, checks and publishes");

    let mut bad = ins.clone();
    bad.pages[1].visuals[0].measure = Some("nps".into());
    bad.pages[0].visuals[5].query = "q-gone".into();
    bad.queries[1].text = "SELECT l.month\nFROM ledger l\nGROUP BY l.month".into();
    bad.queries.push(bad.queries[0].clone());
    let issues: Vec<String> = validate(&bad, &cat).iter().map(ToString::to_string).collect();
    assert_eq!(
        issues,
        [
            "queries[1].text: line 3, column 1: Leave GROUP BY out. The visual groups, sorts and limits the rows itself.",
            "queries[2].id: \"q-sales-all-sources\" is the id of queries[0] too. Give each query its own id.",
            "pages[0].visuals[5].query: \"q-gone\" is not a query of this insight (queries: q-sales-all-sources, q-ledger-pg, q-sales-all-sources).",
            "pages[1].visuals[0].measure: \"nps\" is not a field of its query (fields: month, quarter, channel, revenue, cost, margin, orders, region, segment, target, csat).",
        ]
    );

    // A dimension where the visual adds the value up (T37: the agents' patches reach no picker).
    let mut bad = ins.clone();
    bad.pages[1].visuals[0].measure = Some("month".into());
    let issues: Vec<String> = validate(&bad, &cat).iter().map(ToString::to_string).collect();
    assert_eq!(
        issues,
        ["pages[1].visuals[0].measure: \"month\" is a dimension; this slot is added up, so it takes a measure (measures: revenue, cost, margin, orders, target, csat), or counts the dimension (\"agg\": {\"measure\": \"count\"})."]
    );

    // A query on a table the project does not have, and a source that is not its FROM table.
    let mut bad = ins.clone();
    bad.queries[1].source = "tickets".into();
    let without_targets: Vec<DataSource> = sources().into_iter().filter(|d| d.name != "TARGETS").collect();
    let cat2 = Catalog::new(&without_targets, Some(&m)).unwrap();
    let issues: Vec<String> = validate(&bad, &cat2).iter().map(ToString::to_string).collect();
    assert_eq!(issues, [
        "queries[0].text: targets is not a table of this project's data sources (ledger, customers, tickets). Add the data source, or leave the table out.",
        "queries[1].source: \"tickets\" is not the table this query reads first (ledger).",
    ]);
}

/// T53's leftover: a caption names a slot's field with the visual's own aggregation. It is kept only beside the
/// aggregation (the tidy drops it with it), holds `{}` once, and without one the aggregation's own words name it.
#[test]
fn fields_a_caption_goes_with_its_aggregation() {
    use cobolt_insight::fields::{slot_caption, tidy_aggregations};
    let (srcs, m) = (sources(), model());
    let cat = Catalog::new(&srcs, Some(&m)).unwrap();
    let ins = Insight::from_json(SAMPLE).unwrap();
    let at = (1, 0);
    let mut good = ins.clone();
    let v = &mut good.pages[at.0].visuals[at.1];
    let key = Slot::Measure.key().to_string();
    v.agg.insert(key.clone(), Aggregation::Avg);
    assert_eq!(slot_caption(v, &key, "Revenue"), "Average of Revenue", "no caption: the aggregation's own words");
    v.captions.insert(key.clone(), "Média de {}".into());
    assert_eq!(slot_caption(v, &key, "Revenue"), "Média de Revenue");
    assert_eq!(slot_caption(v, "measure2", "Cost"), "Cost", "a slot that follows the model");
    assert_eq!(validate(&good, &cat), []);

    let mut bad = good.clone();
    bad.pages[at.0].visuals[at.1].captions.insert(key.clone(), "Média".into());
    bad.pages[at.0].visuals[at.1].captions.insert("measure2".into(), "{} total".into());
    let issues: Vec<String> = validate(&bad, &cat).iter().map(ToString::to_string).collect();
    assert_eq!(issues.len(), 2, "{issues:?}");
    assert!(issues[0].starts_with("pages[1].visuals[0].captions.measure: A caption holds {} once"), "{issues:?}");
    assert!(issues[1].starts_with("pages[1].visuals[0].captions.measure2: A caption is kept only beside an aggregation or a calculation"), "{issues:?}");

    // Back to the field's own aggregation: the tidy drops the caption with it.
    let mut back = good.clone();
    let fields = query_fields(&back.queries.iter().find(|q| q.id == back.pages[at.0].visuals[at.1].query).unwrap().clone(), &cat).unwrap();
    let v = &mut back.pages[at.0].visuals[at.1];
    let own = match fields.iter().find(|f| Some(f.name.as_str()) == v.measure.as_deref()).unwrap().kind {
        FieldKind::Measure(a) => a,
        FieldKind::Dimension => panic!("the sample's measure"),
    };
    v.agg.insert(key.clone(), own);
    tidy_aggregations(v, &fields);
    assert!(v.agg.is_empty() && v.captions.is_empty(), "{:?} {:?}", v.agg, v.captions);
}

/// A calculation is said in the slot's name, goes with its field, stays for the kind that has a use for it, and is
/// refused on a slot that holds nothing to calculate with.
#[test]
fn fields_a_calculation_belongs_to_a_filled_measure_slot() {
    use cobolt_insight::fields::{slot_caption, tidy_aggregations, Slot};
    use cobolt_insight::model::{Aggregation, Calculation, VisualKind};
    let ins = Insight::from_json(include_str!("fixtures/sales-performance-2026.cins")).unwrap();
    let mut v = ins.pages[0].visuals.iter().find(|v| v.dim.is_some() && v.measure.is_some()).unwrap().clone();
    v.kind = VisualKind::Column;
    v.calc.insert("measure".into(), Calculation::Running);
    assert_eq!(Slot::Measure.calculation(&v), Some(Calculation::Running));
    assert_eq!(slot_caption(&v, "measure", "Revenue"), "Running total of Revenue");
    v.agg.insert("measure".into(), Aggregation::Avg);
    assert_eq!(slot_caption(&v, "measure", "Revenue"), "Running total of Average of Revenue");
    v.captions.insert("measure".into(), "Média acumulada de {}".into());
    assert_eq!(slot_caption(&v, "measure", "Revenue"), "Média acumulada de Revenue");
    assert_eq!(serde_json::to_value(&v).unwrap()["calc"], serde_json::json!({"measure": "running"}));
    v.kind = VisualKind::Kpi;
    assert_eq!(Slot::Measure.calculation(&v), None, "a KPI has no axis");
    assert_eq!(v.calc.len(), 1, "kept for the next kind");

    let mut bad = ins.clone();
    let b = bad.pages[0].visuals.iter_mut().find(|x| x.id == v.id).unwrap();
    b.measure3 = None;
    b.calc = [("measure3".to_string(), Calculation::Share), ("dim".to_string(), Calculation::Share)].into();
    let text = serde_json::to_string(&bad).unwrap();
    let (srcs, m) = (sources(), model());
    let issues: Vec<String> = validate(&Insight::from_json(&text).unwrap(), &Catalog::new(&srcs, Some(&m)).unwrap()).iter().map(|i| i.to_string()).filter(|i| i.contains(".calc.")).collect();
    assert_eq!(issues.len(), 2, "{issues:?}");
    assert!(issues[0].contains("measure slot") && issues[1].contains("holds no field"), "{issues:?}");

    v.measure = None;
    tidy_aggregations(&mut v, &[]);
    assert!(v.calc.is_empty() && v.captions.is_empty());
}

/// The levels to drill down to are dimensions of the query the visual does not show already, each once.
#[test]
fn fields_a_level_to_drill_down_to_is_another_dimension() {
    let (srcs, m) = (sources(), model());
    let cat = Catalog::new(&srcs, Some(&m)).unwrap();
    let mut ins = Insight::from_json(SAMPLE).unwrap();
    let fields = query_fields(&ins.queries[0], &cat).unwrap();
    let at = ins.pages[0].visuals.iter().position(|v| v.dim.is_some() && v.measure.as_deref() == Some("revenue") && v.dim2.is_none()).unwrap();
    ins.pages[0].visuals[at].query = ins.queries[0].id.clone();
    let axis = ins.pages[0].visuals[at].dim.clone().unwrap();
    let rest: Vec<String> = ["region", "segment", "quarter"].iter().map(|s| s.to_string()).filter(|f| *f != axis).take(2).collect();
    ins.pages[0].visuals[at].drill = rest.clone();
    assert_eq!(validate(&ins, &cat), []);

    ins.pages[0].visuals[at].drill = vec![rest[0].clone(), "revenue".into(), axis.clone(), rest[0].clone(), "nowhere".into()];
    let issues: Vec<String> = validate(&ins, &cat).iter().map(ToString::to_string).collect();
    assert_eq!(issues.len(), 4, "{issues:?}");
    for (issue, says) in issues.iter().zip(["drill[1]: \"revenue\" is a measure", "is in the visual already", "is in the visual already", "\"nowhere\" is not a field"]) {
        assert!(issue.contains(says), "{issue}");
    }
    let v = &mut ins.pages[0].visuals[at];
    cobolt_insight::fields::tidy_aggregations(v, &fields);
    assert_eq!(v.drill, rest[..1], "what a change of the wells leaves");
    v.dim = Some(rest[0].clone());
    cobolt_insight::fields::tidy_aggregations(v, &fields);
    assert!(v.drill.is_empty(), "it is the axis now");
}
