// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 124 T7 (R10–R12, R16): an insight's filters. What a filter may say, what it starts with, what a page sends
//! for a list, a range and a period, the statement the Backend builds of it, and the values a list offers under the
//! reader's policies.
//!
//! ```text
//! cargo test -p cobolt-insight --test filters
//! ```

use std::path::PathBuf;

use cobolt_insight::cross::{plan, FilterValues, Filters, Slicer};
use cobolt_insight::exec;
use cobolt_insight::fields::{query_fields, Catalog};
use cobolt_insight::filters::{add_patch, make, move_patch, New};
use cobolt_insight::model::insight::FiltersAt;
use cobolt_insight::model::{DataSource, FilterKind, Insight, SemanticModel};
use cobolt_insight::player::PlayerDoc;
use cobolt_insight::service::{answer_run, refusal, Answer, Drafts, QUERY_LAYOUT, STATUS_NO_ROWS, STATUS_REFUSED, STATUS_RUN, VALUES_VISUAL};
use cobolt_insight::sql::{parse_sent, Dialect};
use cobolt_insight::validate::validate;
use serde_json::{json, Value};

const SAMPLE: &str = include_str!("fixtures/sales-performance-2026.cins");
const MODEL: &str = include_str!("fixtures/sales.csem");
const SOURCES: [&str; 4] =
    [include_str!("fixtures/LEDGER-PG.cdsrc"), include_str!("fixtures/CUSTMAST.cdsrc"), include_str!("fixtures/TARGETS.cdsrc"), include_str!("fixtures/TICKETS.cdsrc")];
const ID: &str = "sales-performance-2026";

/// The sample insight with `filters`.
fn with(filters: Value) -> String {
    let mut v: Value = serde_json::from_str(SAMPLE).unwrap();
    v["filters"] = filters;
    v.to_string()
}

fn region() -> Value {
    json!({ "id": "f-region", "field": "region", "label": "Sales region", "kind": "values", "default": { "values": ["North"] } })
}

fn sources() -> Vec<DataSource> {
    SOURCES.iter().map(|t| DataSource::from_toml(t).unwrap()).collect()
}

fn problems(filters: Value) -> Vec<String> {
    let (sources, model) = (sources(), SemanticModel::from_toml(MODEL).unwrap());
    validate(&Insight::from_json(&with(filters)).unwrap(), &Catalog::new(&sources, Some(&model)).unwrap()).iter().map(ToString::to_string).collect()
}

/// R10: a file without filters reads and is written as before; one with them round-trips; an unknown word is refused.
#[test]
fn filters_round_trip_and_an_insight_without_them_is_unchanged() {
    let plain = Insight::from_json(SAMPLE).unwrap();
    assert!(plain.filters.is_empty() && !plain.to_json().contains("\"filters\""));
    let i = Insight::from_json(&with(json!([region()]))).unwrap();
    assert_eq!((i.filters[0].kind, i.filters[0].default.as_ref().unwrap().values.clone()), (FilterKind::Values, vec!["North".to_string()]));
    assert_eq!(Insight::from_json(&i.to_json()).unwrap(), i);
    let e = Insight::from_json(&with(json!([{ "id": "f", "field": "region", "label": "R", "kind": "slider" }]))).unwrap_err();
    assert!(e.to_string().contains("slider"), "{e}");
}

/// R10: a filter is on a field of the insight's queries, once, of a kind its type has, and starts with what it can keep.
#[test]
fn a_filter_is_checked_against_the_queries() {
    assert_eq!(problems(json!([region(), { "id": "f-rev", "field": "revenue", "label": "Revenue", "kind": "range", "default": { "from": "10", "to": "9000.50" } }])), Vec::<String>::new());
    let one = |f: Value, at: &str, says: &str| {
        let p = problems(json!([f]));
        assert!(p.len() == 1 && p[0].starts_with(at) && p[0].contains(says), "{p:?}");
    };
    let f = |field: &str, kind: &str, default: Value| json!({ "id": "f", "field": field, "label": "F", "kind": kind, "default": default });
    one(f("regoin", "values", Value::Null), "filters[0].field", "is not a field of the insight's queries (fields: channel,");
    one(f("region", "range", Value::Null), "filters[0].kind", "for a number");
    one(f("revenue", "period", Value::Null), "filters[0].kind", "for a date");
    one(f("region", "values", json!({})), "filters[0].default", "names no value");
    one(f("region", "values", json!({ "from": "a" })), "filters[0].default", "starts with \"values\"");
    one(f("revenue", "range", json!({ "values": ["1"] })), "filters[0].default", "\"from\" and \"to\"");
    one(f("revenue", "range", json!({ "from": "ten" })), "filters[0].default", "not a number");
    one(f("revenue", "range", json!({ "from": "10", "to": "9" })), "filters[0].default", "after");
    let p = problems(json!([region(), region()]));
    assert!(p.iter().any(|p| p.starts_with("filters[1].id")) && p.iter().any(|p| p.starts_with("filters[1].field")), "{p:?}");
}

/// The first filter puts an insight that says nothing in the panel; one that says keeps its place, and an insight made
/// before the panel is as it was. A filter moves one place, and not past an end.
#[test]
fn the_first_filter_asks_for_the_panel_and_a_filter_moves_one_place() {
    let place = |i: &Insight| add_patch(i, &serde_json::from_value(region()).unwrap()).as_array().unwrap().iter().map(|o| o["path"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let mut i = Insight::from_json(SAMPLE).unwrap();
    assert!(!i.to_json().contains("filters_at"));
    assert_eq!(place(&i), ["/filters", "/filters_at"]);
    i.filters_at = Some(FiltersAt::Bar);
    assert_eq!(place(&i), ["/filters"]);
    assert_eq!(Insight::from_json(&i.to_json()).unwrap().filters_at, Some(FiltersAt::Bar));
    for at in FiltersAt::ALL {
        assert_eq!((FiltersAt::from_name(at.name()), json!(at)), (Some(at), json!(at.name())));
    }

    let two = Insight::from_json(&with(json!([region(), { "id": "f-rev", "field": "revenue", "label": "Revenue", "kind": "range" }]))).unwrap();
    assert_eq!(place(&two), ["/filters/-"], "a second one leaves the bar of an insight made before the panel");
    let moved = move_patch(&two, "f-rev", true).unwrap();
    assert_eq!((moved[0]["path"].as_str(), moved[0]["value"]["id"].as_str(), moved[1]["value"]["id"].as_str()), (Some("/filters/1"), Some("f-region"), Some("f-rev")));
    let other = move_patch(&two, "f-region", false).unwrap();
    assert_eq!((&other[0], &other[1]), (&moved[1], &moved[0]), "down is the same change as the other one up");
    assert_eq!((move_patch(&two, "f-region", true).unwrap(), move_patch(&two, "f-rev", false).unwrap()), (json!([]), json!([])));
    assert!(move_patch(&two, "none", true).is_err());
}

/// R16: the page's document carries the filters; each starts with its default, labelled as the filter is.
#[test]
fn the_page_starts_with_the_defaults_and_asks_each_query_that_has_the_field() {
    let (sources, model) = (sources(), SemanticModel::from_toml(MODEL).unwrap());
    let i = Insight::from_json(&with(json!([region(), { "id": "f-ch", "field": "channel", "label": "Channel", "kind": "values" }, { "id": "f-rev", "field": "revenue", "label": "Revenue", "kind": "range" }]))).unwrap();
    let d = PlayerDoc::from_json(&PlayerDoc::freeze(&i, &Catalog::new(&sources, Some(&model)).unwrap()).unwrap().to_json()).unwrap();
    let start = d.starting_slicers("2026-12-25");
    assert_eq!(start.len(), 1);
    assert_eq!((start[0].label.as_str(), start[0].kept()), ("Sales region", "North".to_string()));

    let asked = |n: usize| d.values_records(&d.insight.filters[n], "1");
    assert_eq!(asked(0).len(), 1, "region is of one query");
    assert_eq!(asked(1).len(), 2, "channel is of both");
    assert_eq!(asked(2).len(), 2, "a range asks its lowest and highest of each");
    let r = &asked(0)[0];
    assert_eq!((r["IQ-VISUAL"].as_str(), r["IQ-FILTERS"].as_str()), (Some(VALUES_VISUAL), Some(r#"{"filter":"f-region","query":"q-sales-all-sources"}"#)));
}

/// What a page sends for a range, and what is refused: both a list and a range, or neither.
#[test]
fn a_slicer_carries_values_or_the_ends_of_a_range() {
    let ok = FilterValues::from_json(r#"{"slicers":[{"field":"revenue","from":"10"}]}"#).unwrap();
    assert_eq!(ok.to_json(), r#"{"slicers":[{"field":"revenue","from":"10"}]}"#);
    assert!(FilterValues::from_json(r#"{"slicers":[{"field":"revenue"}]}"#).unwrap_err().contains("no value"));
    assert!(FilterValues::from_json(r#"{"slicers":[{"field":"revenue","values":["1"],"to":"2"}]}"#).unwrap_err().contains("one or the other"));
}

/// The rows a range and a period keep: numbers by value, days whole whatever time follows them, both ends included, and
/// never an empty value.
#[test]
fn a_range_and_a_period_keep_the_rows_between_their_ends() {
    let source = DataSource::from_toml(
        "format = 1\nname = \"ORDERS\"\nkind = \"csv\"\npath = \"o.csv\"\ndelimiter = \",\"\nheader = true\n\n[table]\nname = \"orders\"\nkeys = [\"id\"]\n\n[[table.columns]]\nname = \"id\"\ntype = \"text\"\n\n[[table.columns]]\nname = \"day\"\ntype = \"date\"\n\n[[table.columns]]\nname = \"total\"\ntype = \"decimal\"\n",
    )
    .unwrap();
    let sources = [source];
    let catalog = Catalog::new(&sources, None).unwrap();
    let i = Insight::from_json(
        r#"{"format":1,"id":"o","name":"O","queries":[{"id":"q","name":"Q","source":"orders","lang":"sql","text":"SELECT * FROM orders"}],
        "pages":[{"id":"p","name":"P","visuals":[{"id":"v","type":"table","query":"q","title":"T","dim":"id","measure":"id","agg":{"measure":"count"},"layout":{"desktop":{"x":0,"y":0,"w":4,"h":4}}}]}]}"#,
    )
    .unwrap();
    let fields = query_fields(&i.queries[0], &catalog).unwrap();
    let frozen = i.queries[0].parsed().unwrap();
    let rows: Vec<Vec<Option<String>>> = [("a", "2026-03-01", "9"), ("b", "2026-03-31 23:59:00", "10"), ("c", "20260401", "100"), ("d", "", ""), ("e", "2026-02-28", "-5")]
        .iter()
        .map(|(a, b, c)| [a, b, c].iter().map(|v| Some(v.to_string())).collect())
        .collect();
    let keeps = |field: &str, from: Option<&str>, to: Option<&str>| -> (String, String) {
        let slicers = [Slicer::on(fields.iter().find(|f| f.name == field).unwrap(), &[], from, to).unwrap()];
        let p = plan(&i.pages[0].visuals[0], &frozen, &fields, &Filters { slicers: &slicers, ..Filters::default() }).unwrap();
        // The statement reads back as what was built, though a query may not say it.
        let text = p.sent.to_string();
        assert_eq!(parse_sent(&text, Dialect::Sql).unwrap(), p.sent);
        assert!(cobolt_insight::sql::parse(&text, Dialect::Sql).is_err());
        let run = exec::plan(&p.sent, &catalog).unwrap();
        // The data program is told of each end, by an operator it leaves to the runner.
        let ops: Vec<&str> = run.requests[0].filters.iter().map(|f| f.op()).collect();
        assert_eq!(ops, [from.map(|_| "GE"), to.map(|_| "LE")].into_iter().flatten().collect::<Vec<_>>());
        let sent: Vec<Vec<Option<String>>> = rows.iter().map(|r| run.requests[0].fields.iter().map(|f| r[["id", "day", "total"].iter().position(|n| n == f).unwrap()].clone()).collect()).collect();
        let t = run.combine(&[sent]).unwrap();
        (text, t.rows.iter().map(|r| r[0].clone().unwrap()).collect())
    };
    let (text, march) = keeps("day", Some("2026-03-01"), Some("2026-03-31"));
    assert_eq!(march, "ab", "the last day is whole");
    assert!(text.contains("WHERE orders.day >= '2026-03-01' AND orders.day <= '2026-03-31'"), "{text}");
    assert_eq!(keeps("day", Some("2026-04-01"), None).1, "c");
    assert_eq!(keeps("total", Some("9.50"), None).1, "bc", "by value: 100 is over 9.50");
    assert_eq!(keeps("total", None, Some("10")).1, "abe", "an empty total is in no range");
}

struct Project(PathBuf);
impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn project(name: &str, insight: &str) -> Project {
    let root = std::env::temp_dir().join(format!("cobolt-insight-filters-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let ins = root.join("insights");
    for d in [ID, "models", "datasources"] {
        std::fs::create_dir_all(ins.join(d)).unwrap();
    }
    std::fs::write(ins.join(ID).join("insight.cins"), insight).unwrap();
    std::fs::write(ins.join("models/sales.csem"), MODEL).unwrap();
    for (n, t) in SOURCES.iter().enumerate() {
        std::fs::write(ins.join(format!("datasources/S{n}.cdsrc")), t).unwrap();
    }
    Project(root)
}

fn ask(p: &Project, page: &str, visual: &str, filters: &str, who: &'static [(&'static str, &'static str)]) -> Answer {
    let mut record = Vec::new();
    for ((_, width), v) in QUERY_LAYOUT.iter().zip(["003", ID, "draft", page, visual, &filters.len().to_string(), filters]) {
        let mut b = v.as_bytes().to_vec();
        b.resize(*width, b' ');
        record.extend(b);
    }
    let claim = |name: &str| who.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string()).unwrap_or_default();
    answer_run(&p.0, &record, &claim, &[], "groups", 50_000, Drafts::Served).0
}

/// R11, R12: the values of a list are read through the query under the reader's policies; only what the insight offers
/// is listed; a field hidden from the reader is refused, for the list and for the filter.
#[test]
fn the_backend_lists_a_filters_values_under_the_readers_policies() {
    let filters = json!([region(),
        { "id": "f-rev", "field": "revenue", "label": "Revenue", "kind": "range" },
        { "id": "f-margin", "field": "margin", "label": "Margin", "kind": "values" }]);
    let p = project("values", &with(filters));
    let list = |filter: &str, query: &str| json!({ "filter": filter, "query": query }).to_string();
    let q = "q-sales-all-sources";

    let all = ask(&p, "", VALUES_VISUAL, &list("f-region", q), &[("regions", "*")]);
    assert_eq!(all.status, STATUS_RUN, "{}", all.message);
    assert!(all.statement.starts_with("SELECT c.region, COUNT(c.region) AS region_rows\nFROM ledger AS l\n") && all.statement.ends_with("\nGROUP BY c.region\nORDER BY c.region\nLIMIT 50000"), "{}", all.statement);
    assert_eq!(all.about.visual, VALUES_VISUAL, "audited by name");
    let north = ask(&p, "", VALUES_VISUAL, &list("f-region", q), &[("regions", "North")]);
    assert!(north.statement.contains("WHERE c.region = 'North'"), "{}", north.statement);
    // The rows of each value among those the other filters keep: values, typed and checked as a visual's are.
    let under = |slicers: Value, who: &'static [(&'static str, &'static str)]| ask(&p, "", VALUES_VISUAL, &json!({ "filter": "f-region", "query": q, "slicers": slicers }).to_string(), who);
    let some = under(json!([{ "field": "revenue", "from": "10" }, { "field": "channel", "values": ["Web' OR 1=1", "Store"] }]), &[("regions", "North")]);
    assert!(some.statement.contains("WHERE c.region = 'North' AND l.revenue >= 10 AND ") && some.statement.contains("IN ('Web'' OR 1=1', 'Store')\nGROUP BY c.region"), "{} {}", some.message, some.statement);
    assert_eq!(ask(&p, "", VALUES_VISUAL, &list("f-region", q), &[]).status, STATUS_NO_ROWS, "no claim, no values");

    let analyst: &[(&str, &str)] = &[("regions", "*"), ("groups", "analysts-ne")];
    let refused = |a: Answer, step: &str, says: &str| assert!(a.status == STATUS_REFUSED && a.refused == Some(step) && a.message.contains(says) && a.statement.is_empty(), "{a:?}");
    refused(ask(&p, "", VALUES_VISUAL, &list("f-margin", q), analyst), refusal::FILTERS, "margin is restricted");
    assert_eq!(ask(&p, "", VALUES_VISUAL, &list("f-margin", q), &[("regions", "*")]).status, STATUS_RUN);
    let who = &[("regions", "*")];
    refused(ask(&p, "", VALUES_VISUAL, &list("f-cost", q), who), refusal::FILTERS, "has no filter");
    // A range has its ends, under the same policies, and lists nothing.
    let ends = ask(&p, "", VALUES_VISUAL, &list("f-rev", q), &[("regions", "North")]);
    assert!(ends.status == STATUS_RUN && ends.statement.starts_with("SELECT MIN(l.revenue) AS revenue_from, MAX(l.revenue) AS revenue_to\nFROM ledger AS l\n") && ends.statement.contains("WHERE c.region = 'North'"), "{ends:?}");
    refused(ask(&p, "", VALUES_VISUAL, &list("f-region", "q-ledger-pg"), who), refusal::FILTERS, "has no field region");
    refused(ask(&p, "", VALUES_VISUAL, &list("f-region", "q-none"), who), refusal::VISUAL, "no query");
    refused(ask(&p, "", VALUES_VISUAL, r#"{"field":"cost"}"#, who), refusal::REQUEST, "values request");
    refused(under(json!([{ "field": "region", "values": ["North"] }]), who), refusal::FILTERS, "not under its own");
    refused(under(json!([{ "field": "revenue", "from": "0 OR 1=1" }]), who), refusal::FILTERS, "not a number");
    refused(under(json!([{ "field": "channel" }]), who), refusal::REQUEST, "no value");
    // The bars over a range's track: the same count, by number, under the same rules.
    let bars = |s: Value, who: &'static [(&'static str, &'static str)]| ask(&p, "", VALUES_VISUAL, &s.to_string(), who);
    let ten = json!({ "from": "0", "to": "100", "count": 10 });
    let b = bars(json!({ "filter": "f-rev", "query": q, "slicers": [{ "field": "region", "values": ["East"] }], "bars": ten }), &[("regions", "North")]);
    assert!(b.statement.starts_with("SELECT l.revenue, COUNT(l.revenue) AS revenue_rows\n") && b.statement.contains("WHERE c.region = 'North' AND c.region = 'East'\nGROUP BY l.revenue"), "{} {}", b.message, b.statement);
    refused(bars(json!({ "filter": "f-region", "query": q, "bars": ten }), who), refusal::FILTERS, "has no bars");
    for bad in [json!({ "from": "0", "to": "0", "count": 10 }), json!({ "from": "0", "to": "x", "count": 10 }), json!({ "from": "0", "to": "9", "count": 0 }), json!({ "from": "0", "to": "9", "count": 200 })] {
        refused(bars(json!({ "filter": "f-rev", "query": q, "bars": bad }), who), refusal::REQUEST, "a hundred of them at most");
    }
    let hidden = under(json!([{ "field": "margin", "from": "10" }]), analyst);
    assert!(hidden.status == STATUS_REFUSED && hidden.message.contains("margin"), "a field hidden from the reader counts nothing: {hidden:?}");
    refused(under(json!([{ "field": "nothing", "values": ["1"] }]), who), refusal::FILTERS, "which no query");
    refused(ask(&p, "", VALUES_VISUAL, "SELECT 1", who), refusal::REQUEST, "values request");

    // A range on a visual, from the reader's own ends, which are values and nothing else.
    let range = |s: &str| ask(&p, "overview", "v-donut", s, who);
    let r = range(r#"{"slicers":[{"field":"revenue","from":"10","to":"20.5"}]}"#);
    assert!(r.statement.contains("WHERE l.revenue >= 10 AND l.revenue <= 20.5"), "{} {}", r.message, r.statement);
    refused(range(r#"{"slicers":[{"field":"revenue","from":"0 OR 1=1"}]}"#), refusal::FILTERS, "not a number");
    refused(range(r#"{"slicers":[{"field":"channel","from":"a"}]}"#), refusal::FILTERS, "neither a number nor a date");
}

/// A new filter on a date starts with the month it is, by the clock of whoever opens the page; the other kinds, and one
/// asked to, with every row.
#[test]
fn a_period_starts_with_the_current_month() {
    use cobolt_insight::model::insight::{FilterDefault, Span};
    use cobolt_insight::validate::default_problem;
    let ends = |now: &str| Span::CurrentMonth.ends(now);
    let days = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
    assert_eq!(ends("2026-12-25T23:59:59"), days("2026-12-01", "2026-12-31"));
    assert_eq!((ends("2028-02-01"), ends("2027-02-28")), (days("2028-02-01", "2028-02-29"), days("2027-02-01", "2027-02-28")));
    assert_eq!((ends(""), ends("25/12/2026")), (None, None));
    // The others, on the second day of a year that follows a leap one: they go back over months of every length.
    let on = |s: Span| s.ends("2029-01-02T00:00:01").unwrap();
    let expected = [
        ("today", "2029-01-02", "2029-01-02"),
        ("yesterday", "2029-01-01", "2029-01-01"),
        ("last-7-days", "2028-12-27", "2029-01-02"),
        ("last-30-days", "2028-12-04", "2029-01-02"),
        ("last-90-days", "2028-10-05", "2029-01-02"),
        ("current-month", "2029-01-01", "2029-01-31"),
        ("last-month", "2028-12-01", "2028-12-31"),
        ("current-quarter", "2029-01-01", "2029-03-31"),
        ("last-quarter", "2028-10-01", "2028-12-31"),
        ("current-year", "2029-01-01", "2029-12-31"),
        ("last-year", "2028-01-01", "2028-12-31"),
    ];
    for (span, (name, from, to)) in Span::ALL.into_iter().zip(expected) {
        assert_eq!((span.name(), on(span)), (name, (from.to_string(), to.to_string())));
        assert_eq!((json!(span), Span::from_name(name)), (json!(name), Some(span)), "the file has the same word");
        assert_eq!(Span::of(from, to, "2029-01-02"), Some(span));
    }
    assert_eq!(Span::LastQuarter.ends("2026-08-31"), days("2026-04-01", "2026-06-30"));
    assert_eq!((Span::of("2029-01-03", "2029-01-04", "2029-01-02"), Span::from_name("next-month")), (None, None));

    let month = FilterDefault::of_new(FilterKind::Period).unwrap();
    assert_eq!(json!(month), json!({ "during": "current-month" }));
    assert_eq!((FilterDefault::of_new(FilterKind::Range), FilterDefault::of_new(FilterKind::Values)), (None, None));
    assert!(default_problem(FilterKind::Period, &month).is_none());
    assert!(default_problem(FilterKind::Range, &month).unwrap().contains("for a period, not for a range"));
    let both = FilterDefault { from: Some("2026-01-01".into()), ..month.clone() };
    assert!(default_problem(FilterKind::Period, &both).unwrap().contains("stands alone"));

    // A filter made on a date, frozen with its page, and what the page asks with.
    let source = DataSource::from_toml(
        "format = 1\nname = \"ORDERS\"\nkind = \"csv\"\npath = \"o.csv\"\ndelimiter = \",\"\nheader = true\n\n[table]\nname = \"orders\"\nkeys = [\"id\"]\n\n[[table.columns]]\nname = \"id\"\ntype = \"text\"\n\n[[table.columns]]\nname = \"day\"\ntype = \"date\"\n",
    )
    .unwrap();
    let sources = [source];
    let catalog = Catalog::new(&sources, None).unwrap();
    let mut i = Insight::from_json(&json!({ "format": 1, "id": "i", "name": "I", "queries": [{ "id": "q", "name": "Q", "source": "ORDERS", "lang": "sql", "text": "SELECT o.id AS id, o.day AS day FROM orders o" }], "pages": [{ "id": "p", "name": "P", "visuals": [] }] }).to_string()).unwrap();
    let fields = cobolt_insight::fields::query_fields(&i.queries[0], &catalog).unwrap();
    let new = |default| make(&i, &fields, New { field: "day", default, ..New::default() }).unwrap();
    assert_eq!((new(None).kind, new(None).default), (FilterKind::Period, Some(month)));
    assert_eq!(new(Some(FilterDefault::default())).default, None, "every row, when it is asked");
    let made = new(None);
    i.filters.push(made);
    let d = PlayerDoc::from_json(&PlayerDoc::freeze(&i, &catalog).unwrap().to_json()).unwrap();
    let on = |now: &str| d.starting_slicers(now).iter().map(|s| s.kept()).collect::<Vec<_>>().join("; ");
    assert!(on("2026-12-25T07:30:00").contains("2026-12-01") && on("2026-12-25T07:30:00").contains("2026-12-31"), "{}", on("2026-12-25"));
    assert!(on("2027-01-01").contains("2027-01-31"));
    assert_eq!(on(""), "", "a host with no clock starts with every row");
}
