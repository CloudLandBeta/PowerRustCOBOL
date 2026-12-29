// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Rows added up by the database (spec 117 §7.3): whatever a statement asks, the groups a database hands give the
//! answer its rows give. The database here is a few lines: it groups the request's rows as a data program's SELECT does.

use std::collections::HashMap;

use cobolt_insight::decimal::Dec;
use cobolt_insight::enrich::Providers;
use cobolt_insight::exec::{plan, Plan, Rows, SourceRequest, MAX_GROUPS, REQUEST_LEN};
use cobolt_insight::fields::Catalog;
use cobolt_insight::flow::{Curated, Flow};
use cobolt_insight::formula::EvalContext;
use cobolt_insight::model::DataSource;
use cobolt_insight::sql::{parse_sent, Dialect};

const TODAY: EvalContext = EvalContext { today: 20_000 };

fn sources() -> Vec<DataSource> {
    [include_str!("fixtures/LEDGER-PG.cdsrc"), include_str!("fixtures/CUSTMAST.cdsrc"), include_str!("fixtures/TICKETS.cdsrc"), include_str!("fixtures/TARGETS.cdsrc")]
        .iter()
        .map(|t| DataSource::from_toml(t).unwrap())
        .collect()
}

/// The rows of each source, by column: the same ones on every run.
fn table(source: &str) -> Vec<HashMap<&'static str, Option<String>>> {
    let mut seed = 7u64;
    let mut next = |n: u64| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) % n
    };
    let text = |v: &str| Some(v.to_string());
    match source {
        "LEDGER-PG" => (0..600)
            .map(|_| {
                let month = ["Jan", "Feb", "Mar", "Apr"][next(4) as usize];
                let revenue = match next(12) {
                    0 => None,
                    1 => text(" "),
                    n => Some(format!("{}.{:02}", next(900) as i64 - 200, n * 7)),
                };
                HashMap::from([
                    ("cust_id", Some(format!("C{}", next(9)))),
                    ("month", text(month)),
                    ("quarter", text(if month == "Apr" { "Q2" } else { "Q1" })),
                    ("channel", [text("Web"), text("web"), text("Retail"), None, text("")][next(5) as usize].clone()),
                    ("cost", Some(next(300).to_string())),
                    ("margin", revenue.clone()),
                    ("revenue", revenue),
                    ("orders", Some(next(5).to_string())),
                ])
            })
            .collect(),
        "CUSTMAST" => (0..7).map(|i| HashMap::from([("cust_id", Some(format!("C{i}  "))), ("region", text(["North", "South", "East"][i % 3])), ("segment", text(["SMB", "Ent"][i % 2]))])).collect(),
        "TICKETS" => (0..12)
            .map(|i| HashMap::from([("cust_id", Some(format!("C{}", i % 5))), ("month", text(["Jan", "Mar"][i % 2])), ("channel", text("Phone")), ("csat", Some(format!("{}.5", i % 4)))]))
            .collect(),
        _ => ["North", "South"].iter().map(|r| HashMap::from([("region", text(r)), ("month", text("Jan")), ("target", text("1000"))])).collect(),
    }
}

/// The request's rows, as its data program hands them.
fn as_rows(r: &SourceRequest) -> Rows {
    table(&r.source).iter().map(|row| r.fields.iter().map(|f| row.get(f.as_str()).unwrap_or_else(|| panic!("{} has no {f}", r.source)).clone()).collect()).collect()
}

/// The request's groups, as its data program's SELECT … GROUP BY gives them.
fn as_groups(r: &SourceRequest) -> Rows {
    let Some(g) = &r.groups else { return as_rows(r) };
    let mut order: Vec<Vec<Option<String>>> = Vec::new();
    let mut groups: HashMap<Vec<Option<String>>, Rows> = HashMap::new();
    let blank = |v: &Option<String>| v.as_deref().is_none_or(|t| t.trim().is_empty());
    // A text in a column of numbers makes a group of its own, as in SQLite.
    let key = |row: &Vec<Option<String>>| -> Vec<Option<String>> {
        let own = r.fields.iter().zip(row).filter(|(f, _)| g.by.contains(f)).map(|(_, v)| v.clone());
        let odd = r.fields.iter().zip(&g.numbers).zip(row).filter(|((f, number), _)| **number && !g.by.contains(f));
        own.chain(odd.map(|(_, v)| v.clone().filter(|t| !g.by.is_empty() && Dec::parse(t).is_none()))).collect()
    };
    for row in as_rows(r) {
        let k = key(&row);
        groups.entry(k.clone()).or_insert_with(|| {
            order.push(k.clone());
            Vec::new()
        });
        groups.get_mut(&k).unwrap().push(row);
    }
    order
        .iter()
        .map(|k| {
            let rows = &groups[k];
            let mut out = Vec::new();
            for (i, f) in r.fields.iter().enumerate() {
                let values: Vec<&String> = rows.iter().filter_map(|row| row[i].as_ref()).collect();
                if g.by.contains(f) {
                    out.push(rows[0][i].clone());
                } else if g.numbers[i] {
                    let numbers: Vec<Dec> = values.iter().filter_map(|v| Dec::parse(v)).collect();
                    let odd = !g.by.is_empty() && numbers.len() < values.len();
                    let kept = if odd { values.len() } else { numbers.len() };
                    let sum = numbers.iter().fold(Dec::ZERO, |a, b| a.checked_add(*b).unwrap());
                    out.push(Some(kept.to_string()));
                    out.push((kept > 0).then(|| sum.to_string()));
                    out.push(if odd { Some(values[0].clone()) } else { numbers.iter().min().map(Dec::to_string) });
                    out.push(numbers.iter().max().map(Dec::to_string));
                    out.push(Some(if odd { "T" } else { "0" }.to_string()));
                } else {
                    out.push(Some(rows.iter().filter(|row| !blank(&row[i])).count().to_string()));
                }
            }
            out.push(Some(rows.len().to_string()));
            out
        })
        .collect()
}

fn planned(statement: &str, catalog: &Catalog) -> Plan {
    plan(&parse_sent(statement, Dialect::Sql).unwrap(), catalog).unwrap_or_else(|r| panic!("{statement}: {}", r.message))
}

/// The request asked for groups, as `SOURCE by a, b: fields`.
fn asked(p: &Plan) -> Option<String> {
    let mut all = p.requests.iter().filter_map(|r| r.groups.as_ref().map(|g| format!("{} by {}: {}", r.source, g.by.join(", "), r.fields.join(", "))));
    let one = all.next();
    assert!(all.next().is_none(), "one source at most");
    one
}

/// The same answer from the rows and from the groups; and what was asked.
fn same(statement: &str, catalog: &Catalog) -> Option<String> {
    let p = planned(statement, catalog);
    let from = |read: fn(&SourceRequest) -> Rows| p.combine(&p.requests.iter().map(read).collect::<Vec<_>>()).unwrap_or_else(|e| panic!("{statement}: {e}")).to_json();
    let (rows, groups) = (from(as_rows), from(as_groups));
    assert_eq!(groups, rows, "{statement}");
    assert!(rows.contains("],["), "{statement} has more than one line to compare: {rows}");
    assert!(p.requests.iter().all(|r| r.to_record("ana").len() == REQUEST_LEN));
    asked(&p)
}

#[test]
fn groups_give_the_answer_their_rows_give() {
    let ds = sources();
    let catalog = Catalog::new(&ds, None).unwrap();
    let all = "COUNT(*) AS n, COUNT(l.revenue) AS filled, SUM(l.revenue) AS revenue, AVG(l.revenue) AS mean, MIN(l.revenue) AS low, MAX(l.revenue) AS high, SUM(l.orders) AS orders";
    for (statement, wanted) in [
        (format!("SELECT l.month, {all} FROM ledger AS l GROUP BY l.month"), Some("LEDGER-PG by month: month, revenue, orders")),
        (format!("SELECT l.channel, l.month, {all} FROM ledger AS l WHERE l.quarter = 'Q1' GROUP BY l.channel, l.month ORDER BY revenue DESC LIMIT 5"), Some("LEDGER-PG by channel, month, quarter: channel, month, revenue, orders, quarter")),
        // A filter on a number, and one on what is added up: the column is read, a group standing for its rows.
        ("SELECT l.month, SUM(l.orders) AS orders, SUM(l.cost) AS cost FROM ledger AS l WHERE l.orders >= 2 GROUP BY l.month".into(), Some("LEDGER-PG by orders: month, orders, cost")),
        // The lowest text is the runner's to find, and a text only counted is.
        ("SELECT l.month, MIN(l.channel) AS first, COUNT(l.cust_id) AS sales FROM ledger AS l GROUP BY l.month".into(), Some("LEDGER-PG by month, channel: month, channel, cust_id")),
        ("SELECT l.channel, COUNT(l.quarter) AS n FROM ledger AS l GROUP BY l.channel ORDER BY l.channel".into(), Some("LEDGER-PG by channel: channel, quarter")),
        // Joined to an indexed file, on either side: the file hands its rows.
        (format!("SELECT c.region, {all} FROM ledger AS l JOIN customers AS c ON c.cust_id = l.cust_id GROUP BY c.region ORDER BY c.region"), Some("LEDGER-PG by cust_id: revenue, orders, cust_id")),
        (format!("SELECT c.segment, {all} FROM ledger AS l LEFT JOIN customers AS c ON c.cust_id = l.cust_id GROUP BY c.segment"), Some("LEDGER-PG by cust_id: revenue, orders, cust_id")),
        ("SELECT c.region, COUNT(*) AS n, SUM(l.revenue) AS revenue FROM customers AS c LEFT JOIN ledger AS l ON c.cust_id = l.cust_id GROUP BY c.region".into(), Some("LEDGER-PG by cust_id: revenue, cust_id")),
        // Each row counted, and each value once per row it meets.
        ("SELECT c.region, COUNT(*) AS n FROM ledger AS l JOIN customers AS c ON c.cust_id = l.cust_id GROUP BY c.region".into(), Some("LEDGER-PG by cust_id: cust_id")),
        ("SELECT l.month, SUM(l.orders) AS orders, SUM(t.csat) AS csat, AVG(t.csat) AS mean, COUNT(t.csat) AS n FROM ledger AS l JOIN tickets AS t ON t.cust_id = l.cust_id AND t.month = l.month GROUP BY l.month".into(), Some("LEDGER-PG by month, cust_id: month, orders, cust_id")),
        // Rows are handed as rows.
        ("SELECT l.month, l.revenue FROM ledger AS l".into(), None),
        ("SELECT c.region, COUNT(*) AS n FROM customers AS c GROUP BY c.region".into(), None),
    ] {
        let wanted = wanted.map(|w| if statement.contains("l.orders >= 2") { w.replace("by orders", "by month, orders") } else { w.to_string() });
        assert_eq!(same(&statement, &catalog), wanted, "{statement}");
    }
}

/// One line over every row, over no row, and a record that says so.
#[test]
fn a_total_is_one_group_and_nothing_is_none() {
    let ds = sources();
    let catalog = Catalog::new(&ds, None).unwrap();
    let p = planned("SELECT COUNT(*) AS n, SUM(l.cost) AS cost, MAX(l.orders) AS most FROM ledger AS l", &catalog);
    assert_eq!(asked(&p).as_deref(), Some("LEDGER-PG by : cost, orders"));
    let at = REQUEST_LEN - 128 - 9 - MAX_GROUPS * 30 - 3;
    let record = String::from_utf8(p.requests[0].to_record("ana")).unwrap();
    assert_eq!((&record[at..at + 3], record[at + 3..at + 33].trim_end()), ("001", "*"), "IR-GROUP-COUNT and IR-GROUP (1)");
    let (rows, groups) = (as_rows(&p.requests[0]), as_groups(&p.requests[0]));
    assert_eq!(groups.len(), 1);
    assert_eq!(p.combine(&[groups]).unwrap().to_json(), p.combine(&[rows]).unwrap().to_json());
    let nothing = r#"{"columns":["n","cost","most"],"rows":[[0,null,null]]}"#;
    let row = |v: &[&str]| v.iter().map(|t| (!t.is_empty()).then(|| t.to_string())).collect::<Vec<_>>();
    assert_eq!(p.combine(&[Vec::new()]).unwrap().to_json(), nothing);
    assert_eq!(p.combine(&[vec![row(&["0", "", "", "", "0", "0", "", "", "", "0", "0"])]]).unwrap().to_json(), nothing, "SQL's one line for no rows");
    // A row that is neither is the program's mistake; a text among the numbers is said as it always was.
    assert_eq!(p.combine(&[vec![row(&["1", "2", "3"])]]).unwrap_err(), "DS-LEDGER-PG handed back a row of 3 values for 2 fields.");
    assert_eq!(p.combine(&[vec![row(&["2", "0", "n/a", "n/a", "T", "2", "5", "2", "3", "0", "2"])]]).unwrap_err(), "cost holds “n/a”, which is not a number.");
}

/// A query's steps read the groups as they read the rows: a filter, a join, a column computed, renamed or left out.
#[test]
fn a_querys_steps_take_groups_for_rows() {
    let ds = sources();
    let flow = |text: String| Curated::new(Flow::from_json(&text).unwrap_or_else(|e| panic!("{e}")), &ds, &Providers::product()).unwrap_or_else(|p| panic!("{p:#?}"));
    let steps = r#"
        { "id": "l", "kind": "source", "source": "LEDGER-PG" },
        { "id": "c", "kind": "source", "source": "CUSTMAST" },
        { "id": "some", "kind": "filter", "inputs": ["l"], "formula": "[orders] > 0" },
        { "id": "made", "kind": "calculate", "inputs": ["some"], "columns": [
            { "name": "part", "formula": "IF([quarter] = \"Q1\", \"First\", \"Second\")" },
            { "name": "net", "formula": "[revenue] - [cost]" },
            { "name": "half", "formula": "UPPER([part])" }] },
        { "id": "named", "kind": "fields", "inputs": ["made"], "columns": [{ "column": "revenue", "rename": "sales" }, { "column": "margin", "remove": true }] },
        { "id": "met", "kind": "join", "inputs": ["named", "c"], "how": "HOW", "on": [["cust_id", "cust_id"]] },
        { "id": "out", "kind": "output", "inputs": ["met"], "fields": [
            { "column": "half", "label": "Half", "role": "dimension" },
            { "column": "month", "label": "Month", "role": "dimension" },
            { "column": "region", "label": "Region", "role": "dimension" },
            { "column": "sales", "label": "Sales", "role": "measure", "agg": "sum" },
            { "column": "cost", "label": "Cost", "role": "measure", "agg": "sum" },
            { "column": "net", "label": "Net", "role": "measure", "agg": "sum" }] }"#;
    let sales = include_str!("fixtures/sales.cflow").to_string();
    for how in ["inner", "left", "right", "full"] {
        let curated = [flow(format!(r#"{{ "format": 1, "name": "prepared", "nodes": [{}] }}"#, steps.replace("HOW", how))), flow(sales.clone())];
        let catalog = Catalog::new(&ds, None).unwrap().with_curated(&curated, TODAY).unwrap();
        let all = "COUNT(*) AS n, SUM(p.sales) AS sales, AVG(p.sales) AS mean, MIN(p.sales) AS low, MAX(p.cost) AS most, COUNT(p.region) AS placed";
        for (statement, wanted) in [
            (format!("SELECT p.half, {all} FROM prepared AS p GROUP BY p.half"), Some("LEDGER-PG by cust_id, quarter, orders: cust_id, quarter, revenue, cost, orders")),
            (format!("SELECT p.region, {all} FROM prepared AS p WHERE p.month IN ('Jan', 'Apr') GROUP BY p.region"), Some("LEDGER-PG by cust_id, month, orders: cust_id, month, revenue, cost, orders")),
            // Added up, but computed from two columns: the groups would be the rows.
            ("SELECT p.month, SUM(p.net) AS net FROM prepared AS p GROUP BY p.month".into(), None),
            // Joined again by the statement, and a query of the project's as it is.
            ("SELECT t.region, SUM(p.sales) AS sales, MAX(t.target) AS target FROM prepared AS p JOIN targets AS t ON t.region = p.region GROUP BY t.region".into(), Some("LEDGER-PG by cust_id, orders: cust_id, revenue, orders")),
            ("SELECT s.region, SUM(s.revenue) AS revenue, AVG(s.csat) AS csat, COUNT(*) AS n FROM sales_prepared AS s GROUP BY s.region".into(), Some("LEDGER-PG by cust_id, month: cust_id, month, revenue")),
        ] {
            assert_eq!(same(&statement, &catalog).as_deref(), wanted, "{how}: {statement}");
        }
    }
    // A step that puts rows together, or a source read twice, reads rows.
    let output = r#"{ "id": "out", "kind": "output", "inputs": ["x"], "fields": [{ "column": "month", "label": "Month", "role": "dimension" }, { "column": "revenue", "label": "Sales", "role": "measure", "agg": "sum" }] }"#;
    for step in [
        r#"{ "id": "x", "kind": "union", "inputs": ["l", "l"] }"#,
        r#"{ "id": "x", "kind": "aggregate", "inputs": ["l"], "group": ["month"], "values": [{ "name": "revenue", "op": "max", "column": "revenue" }] }"#,
    ] {
        let curated = [flow(format!(r#"{{ "format": 1, "name": "prepared", "nodes": [{{ "id": "l", "kind": "source", "source": "LEDGER-PG" }}, {step}, {output}] }}"#))];
        let catalog = Catalog::new(&ds, None).unwrap().with_curated(&curated, TODAY).unwrap();
        let p = planned("SELECT p.month, SUM(p.revenue) AS revenue FROM prepared AS p GROUP BY p.month", &catalog);
        assert_eq!(asked(&p), None, "{step}");
    }
}
