// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T16a: how INSIGHT-SERVICE runs a statement it may run. The secured statement becomes
//! one `INSIGHT-REQUEST` per logical table (fields, and `=` / `IN` filters with their values as
//! values), and the rows the data programs hand back are joined, filtered, grouped, sorted and
//! limited into the answer the page draws.
//!
//! ```text
//! cargo test -p cobolt-insight --test exec -- --nocapture
//! ```

use std::path::PathBuf;
use std::time::Instant;

use cobolt_insight::exec::{self, Filter, Plan, Rows, SourceRequest, Test, REQUEST_LEN};
use cobolt_insight::fields::Catalog;
use cobolt_insight::model::{DataSource, Insight, SemanticModel};
use cobolt_insight::service::{answer_planned, run, Drafts, Identity, Outcome, QUERY_LAYOUT, STATUS_RUN};
use cobolt_insight::sql;

const SAMPLE: &str = include_str!("fixtures/sales-performance-2026.cins");
const MODEL: &str = include_str!("fixtures/sales.csem");
const SOURCES: [(&str, &str); 4] = [
    ("LEDGER-PG.cdsrc", include_str!("fixtures/LEDGER-PG.cdsrc")),
    ("CUSTMAST.cdsrc", include_str!("fixtures/CUSTMAST.cdsrc")),
    ("TARGETS.cdsrc", include_str!("fixtures/TARGETS.cdsrc")),
    ("TICKETS.cdsrc", include_str!("fixtures/TICKETS.cdsrc")),
];
const ID: &str = "sales-performance-2026";

struct Project(PathBuf);
impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A scratch project with the sample insight as its draft.
fn project(name: &str) -> Project {
    let root = std::env::temp_dir().join(format!("cobolt-insight-exec-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let ins = root.join("insights");
    for d in [ins.join(ID), ins.join("models"), ins.join("datasources")] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(ins.join(ID).join("insight.cins"), SAMPLE).unwrap();
    std::fs::write(ins.join("models/sales.csem"), MODEL).unwrap();
    for (n, t) in SOURCES {
        std::fs::write(ins.join("datasources").join(n), t).unwrap();
    }
    Project(root)
}

/// An `INSIGHT-QUERY` (contract 3) for `visual` with the filters `filters`.
fn record(page: &str, visual: &str, filters: &str) -> Vec<u8> {
    let len = format!("{:06}", filters.len());
    let values = ["003", ID, "draft", page, visual, len.as_str(), filters];
    let mut out = Vec::new();
    for ((_, width), v) in QUERY_LAYOUT.iter().zip(values) {
        let mut b = v.as_bytes().to_vec();
        b.resize(*width, b' ');
        out.extend(b);
    }
    out
}

/// A statement checked against `visual`'s query and secured for `identity`, and how it runs: the shapes no visual
/// of the sample asks for (a plain row list, a LIMIT, a filter of 60 values) reach the runner only this way since
/// the Backend builds every statement it runs (T39b).
fn secured(visual: &str, sent: &str, identity: &Identity) -> Result<(String, Plan), String> {
    let ins = Insight::from_json(SAMPLE).unwrap();
    let v = ins.pages.iter().flat_map(|p| &p.visuals).find(|v| v.id == visual).unwrap();
    let q = ins.queries.iter().find(|q| q.id == v.query).unwrap();
    let sources: Vec<DataSource> = SOURCES.iter().map(|(_, t)| DataSource::from_toml(t).unwrap()).collect();
    let model = SemanticModel::from_toml(MODEL).unwrap();
    let catalog = Catalog::new(&sources, Some(&model)).unwrap();
    let frozen = sql::parse(&q.text, q.lang.into()).unwrap();
    let sent = sql::parse_sent(sent, sql::Dialect::Sql).map_err(|e| e.to_string())?;
    match run(&sent, &frozen, &catalog, &[], identity, 0).map_err(|r| r.message)? {
        Outcome::Run { statement, .. } => exec::plan(&statement, &catalog).map(|p| (statement.to_string(), p)).map_err(|r| r.message),
        Outcome::NoRows { reason } => Err(reason),
    }
}

fn identity(regions: &str, groups: &[&str]) -> Identity {
    Identity { claims: [("regions".to_string(), vec![regions.to_string()])].into(), groups: groups.iter().map(|g| g.to_string()).collect() }
}

fn claims(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> String {
    move |name: &str| pairs.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string()).unwrap_or_default()
}

/// A data program over a fixed table: the rows that pass its filters, its fields in order, as a
/// COBOL program hands them back (text padded, numbers as edited).
fn data_program(request: &SourceRequest, table: &[(&str, &str)], rows: &[&[&str]]) -> Rows {
    let at = |f: &str| table.iter().position(|(n, _)| *n == f).unwrap_or_else(|| panic!("{} has no {f}", request.table));
    rows.iter()
        .filter(|r| request.filters.iter().all(|Filter { field, values, .. }| values.iter().any(|v| r[at(field)].trim_end() == v)))
        .map(|r| request.fields.iter().map(|f| Some(r[at(f)].to_string())).collect())
        .collect()
}

const LEDGER: [(&str, &str); 6] = [("cust_id", "text"), ("month", "text"), ("channel", "text"), ("revenue", "decimal"), ("margin", "decimal"), ("orders", "integer")];
const LEDGER_ROWS: [&[&str]; 7] = [
    &["C1        ", "Mar", "Web   ", "100.10", "10", "1"],
    &["C2        ", "Mar", "Retail", "200.20", "20", "2"],
    &["C1        ", "Apr", "Web   ", "0300.30", "30", "3"],
    &["C3        ", "May", "Web   ", "400.00", "40", "4"],
    &["C2        ", "Jan", "Retail", "999.99", "99", "9"],
    &["C4        ", "Jun", "Retail", "50.05-", "5", "1"],
    &["C9        ", "Mar", "Web   ", "7.00", "7", "7"],
];
const CUSTOMERS: [(&str, &str); 3] = [("cust_id", "text"), ("region", "text"), ("segment", "text")];
const CUSTOMER_ROWS: [&[&str]; 4] = [
    &["C1        ", "North       ", "Enterprise  "],
    &["C2        ", "East        ", "SMB         "],
    &["C3        ", "South       ", "SMB         "],
    &["C4        ", "North       ", "SMB         "],
];

fn ids() -> (String, String, String) {
    let ins = Insight::from_json(SAMPLE).unwrap();
    let page = &ins.pages[0];
    (page.id.clone(), page.visuals[5].id.clone(), page.visuals[9].id.clone())
}

/// The donut with the North/East row policy: two sources, the policy's table joined in, the
/// month filter and the policy pushed to their tables, the answer grouped and sorted.
#[test]
fn exec_a_joined_statement_is_one_request_per_table_and_combines_into_the_answer() {
    let p = project("join");
    let (page, donut, _) = ids();
    // The page sends a slicer on month; the Backend builds the statement.
    let spring = r#"{"slicers":[{"field":"month","values":["Mar","Apr","May","Jun"]}]}"#;
    let started = Instant::now();
    let (a, plan) = answer_planned(&p.0, &record(&page, &donut, spring), &claims(&[("regions", "North, East")]), &[], "", 50_000, Drafts::Served);
    let planned = started.elapsed();
    assert_eq!(a.status, STATUS_RUN, "{}", a.message);
    let plan = plan.expect("a statement to run has a plan");

    let [ledger, customers] = plan.requests.as_slice() else { panic!("{:?}", plan.requests) };
    assert_eq!((ledger.source.as_str(), ledger.table.as_str(), ledger.alias.as_str()), ("LEDGER-PG", "ledger", "l"));
    assert_eq!(ledger.fields, ["channel", "revenue", "cust_id", "month"]);
    assert_eq!(ledger.filters, [Filter { field: "month".into(), values: vec!["Mar".into(), "Apr".into(), "May".into(), "Jun".into()], test: Test::Is }]);
    assert_eq!((customers.source.as_str(), customers.alias.as_str()), ("CUSTMAST", "customers"));
    assert_eq!(customers.fields, ["cust_id", "region"]);
    assert_eq!(customers.filters, [Filter { field: "region".into(), values: vec!["North".into(), "East".into()], test: Test::Is }]);
    assert_eq!((ledger.limit, customers.limit), (None, None), "a joined or grouped statement is limited by the runner");

    // The record a data program reads: the copybook's width, the values as values.
    let rec = ledger.to_record("ana");
    assert_eq!(rec.len(), REQUEST_LEN);
    let text = String::from_utf8(rec).unwrap();
    assert!(text.starts_with("001LEDGER-PG                     004channel"), "{}", &text[..60]);
    assert!(text.contains(&format!("{:<30}IN  Mar\tApr\tMay\tJun", "month")), "IN values separated by a tab, never quoted SQL");
    assert!(!text.contains('\''), "no SQL literal reaches a data program");

    let started = Instant::now();
    let batches = vec![data_program(ledger, &LEDGER, &LEDGER_ROWS), data_program(customers, &CUSTOMERS, &CUSTOMER_ROWS)];
    let table = plan.combine(&batches).unwrap();
    let combined = started.elapsed();
    // Web: C1 Mar 100.10 + C1 Apr 300.30 (C3 is South, C9 has no customer); Retail: C2 Mar 200.20 + C4 Jun -50.05.
    assert_eq!(table.to_json(), r#"{"columns":["channel","revenue"],"rows":[["Web",400.4],["Retail",150.15]]}"#);
    println!(
        "T16a: donut over 2 sources -> {} rows; ledger asked for {} fields and 1 filter, customers for {} fields and the region policy; plan {planned:?}, combine {combined:?}",
        table.rows.len(),
        ledger.fields.len(),
        customers.fields.len()
    );
}

/// A single table, not aggregated: the LIMIT goes to the data program; a masked field is NULL;
/// COUNT, AVG, MIN and MAX; and a data program that answers the wrong shape is named.
#[test]
fn exec_limits_masks_aggregates_and_names_a_wrong_data_program() {
    let (_, _, table_visual) = ids();
    let all = identity("*", &[]);

    let rows = "SELECT l.month, l.channel, l.revenue\nFROM ledger AS l\nWHERE l.channel = 'Web'\nORDER BY l.revenue DESC\nLIMIT 2";
    let (_, plan) = secured(&table_visual, rows, &all).unwrap();
    assert_eq!(plan.requests.len(), 1);
    assert_eq!(plan.requests[0].limit, None, "sorted after it: the data program reads everything");
    let t = plan.combine(&[data_program(&plan.requests[0], &LEDGER, &LEDGER_ROWS)]).unwrap();
    assert_eq!(t.to_json(), r#"{"columns":["month","channel","revenue"],"rows":[["May","Web",400],["Apr","Web",300.3]]}"#);
    let unsorted = rows.replace("ORDER BY l.revenue DESC\n", "");
    let (_, plan) = secured(&table_visual, &unsorted, &all).unwrap();
    assert_eq!(plan.requests[0].limit, Some(2), "one table, nothing grouped or sorted: the data program may stop early");

    // The table visual as the Backend builds it, for an identity denied margin.
    let p = project("shapes");
    let (page, ..) = ids();
    let analyst = claims(&[("regions", "*"), ("cognito:groups", "analysts-ne")]);
    let (a, plan) = answer_planned(&p.0, &record(&page, &table_visual, ""), &analyst, &[], "cognito:groups", 0, Drafts::Served);
    assert_eq!(a.status, STATUS_RUN, "{}", a.message);
    assert!(a.statement.contains("NULL AS margin"), "{}", a.statement);
    let plan = plan.unwrap();
    assert!(!plan.requests[0].fields.contains(&"margin".to_string()), "a masked field is never read: {:?}", plan.requests[0].fields);
    let t = plan.combine(&[data_program(&plan.requests[0], &LEDGER, &LEDGER_ROWS)]).unwrap();
    assert_eq!(
        t.to_json(),
        r#"{"columns":["channel","revenue","margin","orders"],"rows":[["Retail",1150.14,null,12],["Web",807.4,null,15]]}"#
    );

    // A data program that hands back the wrong shape, or text for a number, is named, not trusted.
    assert_eq!(plan.requests[0].fields, ["channel", "revenue", "orders"]);
    let short: Rows = vec![vec![Some("Web".into()), Some("1".into())]];
    assert_eq!(plan.combine(&[short]).unwrap_err(), "DS-LEDGER-PG handed back a row of 2 values for 3 fields.");
    let not_a_number: Rows = vec![vec![Some("Web".into()), Some("1".into()), Some("x".into())]];
    assert_eq!(plan.combine(&[not_a_number]).unwrap_err(), "orders holds “x”, which is not a number.");

    // A filter with more values than IR-F-VALUE holds is refused before any data program runs.
    let many: Vec<String> = (0..60).map(|i| format!("'month-{i:02}'")).collect();
    let big = format!("SELECT l.channel, SUM(l.revenue) AS revenue\nFROM ledger AS l\nWHERE l.month IN ({})\nGROUP BY l.channel", many.join(", "));
    assert_eq!(secured(&table_visual, &big, &all).unwrap_err(), "The filter on l.month has more values than a data program takes (256 bytes, no tabs). Filter on fewer values.");
    // And so it is when a page's slicer carries them.
    let values: Vec<String> = (0..60).map(|i| format!("\"month-{i:02}\"")).collect();
    let slicer = format!(r#"{{"slicers":[{{"field":"month","values":[{}]}}]}}"#, values.join(","));
    let (a, plan) = answer_planned(&p.0, &record(&page, &table_visual, &slicer), &analyst, &[], "", 0, Drafts::Served);
    assert_eq!((a.status, plan.is_none()), ("90", true), "{}", a.message);
    println!("T16a: limit pushed to one unsorted table; SUM over 7 rows with margin masked and never read; a wrong-shaped data program named; an oversized filter refused");
}

/// The sample's widest query: four sources, each asked for its own fields, the WHERE on
/// customers pushed to CUSTMAST alone.
#[test]
fn exec_every_table_of_a_four_source_statement_has_its_request() {
    let all = identity("*", &[]);
    let ins = Insight::from_json(SAMPLE).unwrap();
    // The revenue KPI reads the widest query; its FROM and JOINs are sent as they are.
    let kpi = &ins.pages[0].visuals[0];
    let query = ins.queries.iter().find(|q| q.id == kpi.query).unwrap();
    assert!(query.text.contains("JOIN   tickets AS k"), "{}", query.text);
    let sent = "SELECT c.region, SUM(l.revenue) AS revenue, AVG(k.csat) AS csat\nFROM ledger AS l\nJOIN customers AS c ON c.cust_id = l.cust_id\nJOIN targets AS t ON t.region = c.region AND t.month = l.month\nJOIN tickets AS k ON k.cust_id = l.cust_id AND k.month = l.month\nWHERE c.segment = 'SMB'\nGROUP BY c.region";
    let (_, plan) = secured(&kpi.id, sent, &all).unwrap();
    assert_eq!(plan.requests.iter().map(|r| r.source.as_str()).collect::<Vec<_>>(), ["LEDGER-PG", "CUSTMAST", "TARGETS", "TICKETS"]);
    assert_eq!(plan.requests[1].filters, [Filter { field: "segment".into(), values: vec!["SMB".into()], test: Test::Is }]);
    assert!(plan.requests.iter().skip(2).all(|r| r.filters.is_empty()));
    assert_eq!(plan.requests[2].fields, ["region", "month"], "targets: only its join keys");
    assert_eq!(plan.requests[3].fields, ["csat", "cust_id", "month"]);
    println!("T16a: a four-source statement plans one request per source, the WHERE on customers pushed to CUSTMAST");
}

/// The Backend calculates what a visual shows of its totals: a share of everything, also of the rows *Show first* cuts, a
/// running total in the order shown, a difference along the axis's own order whatever the visual is sorted by, and
/// nothing of a masked field.
#[test]
fn exec_a_visuals_calculations_replace_its_totals() {
    let p = project("calc");
    let (page, donut, _) = ids();
    let shown = |who: &'static [(&'static str, &'static str)], change: serde_json::Value| {
        let mut ins: serde_json::Value = serde_json::from_str(SAMPLE).unwrap();
        let v = ins["pages"][0]["visuals"].as_array_mut().unwrap().iter_mut().find(|v| v["id"] == donut.as_str()).unwrap();
        for (k, x) in change.as_object().unwrap() {
            v[k] = x.clone();
        }
        std::fs::write(p.0.join("insights").join(ID).join("insight.cins"), ins.to_string()).unwrap();
        let (a, plan) = answer_planned(&p.0, &record(&page, &donut, ""), &claims(who), &[], "cognito:groups", 0, Drafts::Served);
        assert_eq!(a.status, STATUS_RUN, "{}", a.message);
        let plan = plan.unwrap();
        let t = plan.combine(&[data_program(&plan.requests[0], &LEDGER, &LEDGER_ROWS)]).unwrap();
        serde_json::from_str::<serde_json::Value>(&t.to_json()).unwrap()["rows"].to_string()
    };
    let all: &'static [(&'static str, &'static str)] = &[("regions", "*")];
    let line = |more: serde_json::Value| {
        let mut v = serde_json::json!({"type": "line", "dim": "month", "measure": "revenue", "sort": "natural", "limit": 0});
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        v
    };
    // Jan 999.99, Mar 307.30, Apr 300.30, May 400, Jun -50.05: 1957.54 in all.
    assert_eq!(shown(all, line(serde_json::json!({}))), r#"[["Jan",999.99],["Mar",307.3],["Apr",300.3],["May",400],["Jun",-50.05]]"#);
    assert_eq!(shown(all, line(serde_json::json!({"calc": {"measure": "running"}}))), r#"[["Jan",999.99],["Mar",1307.29],["Apr",1607.59],["May",2007.59],["Jun",1957.54]]"#);
    assert_eq!(
        shown(all, line(serde_json::json!({"calc": {"measure": "running"}, "sort": "desc", "limit": 2}))),
        r#"[["Jan",999.99],["May",1399.99]]"#,
        "the largest first"
    );
    assert_eq!(shown(all, line(serde_json::json!({"calc": {"measure": "share"}, "sort": "desc", "limit": 2}))), r#"[["Jan",51.084],["May",20.4338]]"#, "of all five months");
    assert_eq!(
        shown(all, line(serde_json::json!({"calc": {"measure": "change"}, "sort": "desc"}))),
        r#"[["May",99.7],["Apr",-7],["Jun",-450.05],["Mar",-692.69],["Jan",null]]"#,
        "each from the month before, the largest rise first"
    );
    // A kind with no use for it draws the totals, and a masked field stays masked.
    assert_eq!(shown(all, serde_json::json!({"type": "donut", "calc": {"measure": "running"}, "sort": "desc"})), r#"[["Retail",1150.14],["Web",807.4]]"#);
    let hidden = shown(&[("regions", "*"), ("cognito:groups", "analysts-ne")], line(serde_json::json!({"measure": "margin", "calc": {"measure": "running"}})));
    assert_eq!(hidden, r#"[["Jan",null],["Mar",null],["Apr",null],["May",null],["Jun",null]]"#);
}

/// A reader who picked a value gets the level below it, of that value only: the Backend finds the level in the version's
/// visual, so a page cannot name another field, and refuses a way the visual does not have.
#[test]
fn exec_a_level_below_is_of_the_value_picked() {
    let p = project("drill");
    let (page, donut, _) = ids();
    let mut ins: serde_json::Value = serde_json::from_str(SAMPLE).unwrap();
    let v = ins["pages"][0]["visuals"].as_array_mut().unwrap().iter_mut().find(|v| v["id"] == donut.as_str()).unwrap();
    v["type"] = "column".into();
    v["drill"] = serde_json::json!(["month"]);
    v["calc"] = serde_json::json!({"measure": "share"});
    std::fs::write(p.0.join("insights").join(ID).join("insight.cins"), ins.to_string()).unwrap();
    let asked = |filters: &str| answer_planned(&p.0, &record(&page, &donut, filters), &claims(&[("regions", "*")]), &[], "", 0, Drafts::Served);

    let (a, plan) = asked(r#"{"path":["Web"]}"#);
    assert_eq!(a.status, STATUS_RUN, "{}", a.message);
    let plan = plan.unwrap();
    assert_eq!(plan.requests[0].filters, [Filter { field: "channel".into(), values: vec!["Web".into()], test: Test::Is }]);
    let t = plan.combine(&[data_program(&plan.requests[0], &LEDGER, &LEDGER_ROWS)]).unwrap();
    let t: serde_json::Value = serde_json::from_str(&t.to_json()).unwrap();
    assert_eq!(t["columns"], serde_json::json!(["month", "revenue"]));
    // Of the Web: Mar 107.10, Apr 300.30 and May 400.00, 807.40 in all.
    let mut rows: Vec<String> = t["rows"].as_array().unwrap().iter().map(|r| r.to_string()).collect();
    rows.sort();
    assert_eq!(rows, [r#"["Apr",37.1935]"#, r#"["Mar",13.2648]"#, r#"["May",49.5417]"#], "shares of the level shown");

    let (quoted, _) = asked(r#"{"path":["x' OR '1'='1"]}"#);
    assert!(quoted.statement.contains("'x'' OR ''1''=''1'"), "{}", quoted.statement);
    let (deeper, plan) = asked(r#"{"path":["Web","Mar"]}"#);
    assert!(deeper.status == "90" && plan.is_none() && deeper.message.contains("has one level below its axis"), "{}", deeper.message);
}

/// A pivot table's cells and its totals, each from the rows behind it: an average of a region is of its rows, not of the
/// averages of its months. *Show first* keeps regions, and a share is of everything.
#[test]
fn exec_a_pivot_tables_totals_are_of_the_rows_behind_them() {
    let p = project("pivot");
    let (page, donut, _) = ids();
    let shown = |who: &'static [(&'static str, &'static str)], change: serde_json::Value| -> serde_json::Value {
        let mut ins: serde_json::Value = serde_json::from_str(SAMPLE).unwrap();
        let v = ins["pages"][0]["visuals"].as_array_mut().unwrap().iter_mut().find(|v| v["id"] == donut.as_str()).unwrap();
        for (k, x) in serde_json::json!({"type": "pivot", "dim": "channel", "measure": "revenue", "sort": "natural", "limit": 0}).as_object().unwrap().iter().chain(change.as_object().unwrap()) {
            v[k] = x.clone();
        }
        std::fs::write(p.0.join("insights").join(ID).join("insight.cins"), ins.to_string()).unwrap();
        let (a, plan) = answer_planned(&p.0, &record(&page, &donut, ""), &claims(who), &[], "cognito:groups", 0, Drafts::Served);
        assert_eq!(a.status, STATUS_RUN, "{}", a.message);
        let plan = plan.unwrap();
        let t = plan.combine(&[data_program(&plan.requests[0], &LEDGER, &LEDGER_ROWS)]).unwrap();
        serde_json::from_str(&t.to_json()).unwrap()
    };
    let all: &'static [(&'static str, &'static str)] = &[("regions", "*")];
    let said = |v: &serde_json::Value| (v["rows"].to_string(), v["totals"].to_string());

    let (cells, totals) = said(&shown(all, serde_json::json!({"dim2": "month"})));
    assert_eq!(cells, r#"[["Retail","Jan",999.99],["Web","Mar",107.1],["Retail","Mar",200.2],["Web","Apr",300.3],["Web","May",400],["Retail","Jun",-50.05]]"#);
    assert_eq!(
        totals,
        r#"[{"by":[],"rows":[[null,null,1957.54]]},{"by":[1],"rows":[[null,"Jan",999.99],[null,"Mar",307.3],[null,"Apr",300.3],[null,"May",400],[null,"Jun",-50.05]]},{"by":[0],"rows":[["Web",null,807.4],["Retail",null,1150.14]]}]"#,
        "the months in the year's order"
    );
    // The Web's four rows average 201.85; its three months' averages would average 251.28.
    let (cells, totals) = said(&shown(all, serde_json::json!({"drill": ["month"], "agg": {"measure": "avg"}, "sort": "desc"})));
    assert_eq!(cells, r#"[["Retail","Jan",999.99],["Web","May",400],["Web","Apr",300.3],["Retail","Mar",200.2],["Web","Mar",53.55],["Retail","Jun",-50.05]]"#);
    assert_eq!(totals, r#"[{"by":[],"rows":[[null,null,279.64857143]]},{"by":[0],"rows":[["Retail",null,383.38],["Web",null,201.85]]}]"#);
    // The smallest channel alone, and what it is of the two.
    let (cells, totals) = said(&shown(all, serde_json::json!({"dim2": "month", "calc": {"measure": "share"}, "limit": 1, "sort": "asc"})));
    assert_eq!(cells, r#"[["Web","Mar",5.4712],["Web","Apr",15.3407],["Web","May",20.4338]]"#);
    assert!(totals.starts_with(r#"[{"by":[],"rows":[[null,null,41.2456]]}"#) && totals.ends_with(r#"{"by":[0],"rows":[["Web",null,41.2456]]}]"#), "{totals}");
    // A masked measure is masked in the totals too.
    let hidden = shown(&[("regions", "*"), ("cognito:groups", "analysts-ne")], serde_json::json!({"dim2": "month", "measure": "margin"}));
    let last = |rows: &serde_json::Value| rows.as_array().unwrap().iter().all(|r| r[2].is_null());
    assert!(last(&hidden["rows"]) && hidden["totals"].as_array().unwrap().iter().all(|t| last(&t["rows"])), "{hidden}");
}
