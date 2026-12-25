// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The rows of a paper report page (spec 117 T76): asked by the page, built and secured by the Backend, sent in parts,
//! joined by the page and laid out (A13).

use std::path::PathBuf;

use cobolt_insight::exec::Run;
use cobolt_insight::model::Insight;
use cobolt_insight::paper::{lay_out, Item, Locale};
use cobolt_insight::player::{Answered, Next, PageParts, PlayerDoc};
use cobolt_insight::service::{answer_run, refusal, Answer, Drafts, QUERY_LAYOUT, STATUS_NO_ROWS, STATUS_REFUSED, STATUS_RUN};
use serde_json::{json, Value};

const ID: &str = "listing";
const MODEL: &str = include_str!("fixtures/sales.csem");
const SOURCES: [(&str, &str); 4] = [
    ("LEDGER-PG.cdsrc", include_str!("fixtures/LEDGER-PG.cdsrc")),
    ("CUSTMAST.cdsrc", include_str!("fixtures/CUSTMAST.cdsrc")),
    ("TARGETS.cdsrc", include_str!("fixtures/TARGETS.cdsrc")),
    ("TICKETS.cdsrc", include_str!("fixtures/TICKETS.cdsrc")),
];

fn element(id: &str, x: f64, what: Value) -> Value {
    json!({ "id": id, "x": x, "y": 0.0, "w": 150.0, "h": 20.0, "what": what })
}

/// A listing by region: one row for each ledger line, a subtotal for each region and the report's total.
fn insight() -> Insight {
    let mut v: Value = serde_json::from_str(include_str!("fixtures/sales-performance-2026.cins")).unwrap();
    v["id"] = json!(ID);
    v["queries"] = json!([{ "id": "q", "name": "Lines", "source": "ledger", "lang": "sql",
        "text": "SELECT l.month, l.channel, l.revenue, l.cost, c.region\nFROM ledger AS l\nJOIN customers AS c ON c.cust_id = l.cust_id" }]);
    let sum = |over: &str| json!({ "summary": { "field": "revenue", "agg": "sum", "over": over, "format": "cents" } });
    let who = json!({ "id": "who", "x": 400.0, "y": 0.0, "w": 280.0, "h": 20.0, "what": { "text": { "text": "{user}: {access}" } } });
    v["pages"] = json!([
        { "id": "listing", "name": "Sales listing", "visuals": [], "paper": {
            "rows": { "query": "q" },
            "groups": [{ "field": "region" }],
            "sort": [{ "field": "revenue", "desc": true }],
            "bands": [
                { "kind": { "groupHeader": 0 }, "height": 20.0, "elements": [element("g", 0.0, json!({ "text": { "text": "{region}" } }))] },
                { "kind": "detail", "height": 20.0, "elements": [
                    element("m", 0.0, json!({ "field": { "field": "month" } })), element("r", 200.0, json!({ "field": { "field": "revenue", "format": "cents" } })),
                    element("c", 400.0, json!({ "field": { "field": "cost", "format": "cents" } })) ] },
                { "kind": { "groupFooter": 0 }, "height": 20.0, "elements": [element("s", 200.0, sum("group"))] },
                { "kind": "reportFooter", "height": 20.0, "elements": [element("t", 200.0, sum("report")), who] },
            ]
        } },
        { "id": "terms", "name": "Terms", "visuals": [], "paper": {
            "rows": { "inline": { "fields": ["clause"], "rows": [["Pay on time."]] } },
            "bands": [{ "kind": "detail", "height": 20.0, "elements": [element("p", 0.0, json!({ "text": { "text": "{clause}" } }))] }]
        } },
    ]);
    v["filters"] = json!([]);
    Insight::from_json(&v.to_string()).unwrap()
}

struct Project(PathBuf);
impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn project(name: &str) -> Project {
    let root = std::env::temp_dir().join(format!("cobolt-insight-paper-{name}-{}", std::process::id()));
    let ins = root.join("insights");
    for d in [ID, "models", "datasources"] {
        std::fs::create_dir_all(ins.join(d)).unwrap();
    }
    std::fs::write(ins.join(ID).join("insight.cins"), insight().to_json()).unwrap();
    std::fs::write(ins.join("models/sales.csem"), MODEL).unwrap();
    for (n, t) in SOURCES {
        std::fs::write(ins.join("datasources").join(n), t).unwrap();
    }
    Project(root)
}

fn record(asked: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, width) in QUERY_LAYOUT {
        let text = match &asked[name] {
            Value::Number(n) if name == "IQ-FILTERS-LEN" => format!("{:06}", n.as_u64().unwrap()),
            Value::Number(n) => format!("{:03}", n.as_u64().unwrap()),
            v => v.as_str().unwrap_or_default().to_owned(),
        };
        let mut b = text.into_bytes();
        b.resize(width, b' ');
        out.extend(b);
    }
    out
}

type Claims<'a> = &'a [(&'a str, &'a str)];

fn ask(p: &Project, asked: &Value, claims: Claims, groups: &[String], max_rows: u64) -> (Answer, Option<Run>) {
    let claim = |n: &str| claims.iter().find(|(k, _)| *k == n).map(|(_, v)| (*v).to_owned()).unwrap_or_default();
    answer_run(&p.0, &record(asked), &claim, groups, "", max_rows, Drafts::Served)
}

/// `n` ledger lines over two customers, handed back as the data programs do.
fn feed(run: &mut Run, n: usize, shift: usize) {
    while let Some((handle, _)) = run.next_request("ana") {
        let r = run.plan().unwrap().requests[handle - 1].clone();
        let rows = if r.source == "LEDGER-PG" { n } else { 2 };
        for i in 0..rows {
            let value = |f: &String| match f.as_str() {
                "cust_id" => format!("C{}", i % 2),
                "month" => format!("M{i:05}"),
                "revenue" => (i + shift).to_string(),
                "cost" => "7".into(),
                "region" => ["South", "North"][i % 2].into(),
                other => panic!("{other} is not printed"),
            };
            run.add_row(handle, &r.fields.iter().map(value).collect::<Vec<_>>().join("\t")).unwrap();
        }
    }
}

fn answered(run: &Run, cap: usize) -> Answered {
    let (body, cut) = run.answer(cap).unwrap();
    assert!(body.len() <= cap);
    Answered::read(&json!({ "IA-STATUS": if cut { "10" } else { "00" }, "IA-TRUNCATED": if cut { "Y" } else { "N" }, "IA-MESSAGE": "", "IA-JSON": body })).unwrap()
}

fn doc() -> PlayerDoc {
    let sources: Vec<_> = SOURCES.iter().map(|(_, t)| cobolt_insight::model::DataSource::from_toml(t).unwrap()).collect();
    let model = cobolt_insight::model::SemanticModel::from_toml(MODEL).unwrap();
    let catalog = cobolt_insight::fields::Catalog::new(&sources, Some(&model)).unwrap();
    assert_eq!(cobolt_insight::validate::validate(&insight(), &catalog), []);
    PlayerDoc::freeze(&insight(), &catalog).unwrap()
}

#[test]
fn the_backend_builds_the_rows_statement_and_adds_the_policies() {
    let (p, doc) = (project("statement"), doc());
    let asked = doc.rows_record(&doc.insight.pages[0], "draft", &[], 0).unwrap();
    assert!(!asked.to_string().contains("SELECT") && !doc.to_json().contains("SELECT"), "the page holds and sends no statement");
    let (a, run) = ask(&p, &asked, &[("regions", "South"), ("name", "Bruno Costa")], &[], 100);
    assert_eq!((a.status, a.about.visual.as_str(), a.about.page.as_str()), (STATUS_RUN, "@rows", "listing"), "{}", a.message);
    assert_eq!(
        a.statement,
        "SELECT l.cost, l.month, c.region, l.revenue\nFROM ledger AS l\nJOIN customers AS c ON c.cust_id = l.cust_id\nWHERE c.region IN ('South')\nORDER BY c.region, l.revenue DESC\nLIMIT 101".replace("IN ('South')", "= 'South'")
    );
    let page = run.unwrap().plan().unwrap().page.clone().unwrap();
    assert_eq!((page.user.as_str(), page.access.as_str(), page.at_most), ("Bruno Costa", "region = South", 100));
    // Without the claim the policy asks for, no row.
    let (none, run) = ask(&p, &asked, &[], &[], 100);
    assert!(none.status == STATUS_NO_ROWS && run.is_none());
}

/// A13: the rows, the totals and the count of sheets follow the caller's policies, over parts joined by the page.
#[test]
fn the_parts_join_into_the_report_the_caller_may_see() {
    let (p, doc) = (project("parts"), doc());
    let page = &doc.insight.pages[0];
    let fields = &doc.fields["q"];
    let read = |claims: Claims, cap: usize| {
        let (mut parts, mut from, mut count) = (PageParts::default(), 0, 0);
        loop {
            let (a, run) = ask(&p, &doc.rows_record(page, "draft", &[], from).unwrap(), claims, &[], 0);
            assert_eq!(a.status, STATUS_RUN, "{}", a.message);
            let mut run = run.unwrap();
            feed(&mut run, 400, 0);
            count += 1;
            match parts.add(answered(&run, cap), fields).unwrap() {
                Next::Ask(n) => from = n,
                Next::Done => return (parts, count),
            }
        }
    };
    let all: Claims = &[("regions", "*"), ("sub", "ana")];
    let (whole, one) = read(all, 1 << 20);
    let (joined, several) = read(all, 4096);
    assert!(one == 1 && several >= 3, "{several} parts");
    assert_eq!(whole.data, joined.data);
    let texts = |parts: &PageParts| {
        let run = cobolt_insight::paper::Run { locale: Locale::of("en"), printed: String::new(), user: parts.user.clone(), access: parts.access.clone(), insight: String::new() };
        let d = lay_out(page.paper.as_ref().unwrap(), &parts.data, &run);
        let t: Vec<String> = d.sheets.iter().flatten().filter_map(|i| if let Item::Text { text, .. } = i { Some(text.clone()) } else { None }).collect();
        (d.sheets.len(), t)
    };
    let (sheets, t) = texts(&whole);
    // 0 + 1 + … + 399, half of the rows in each region.
    assert!(t.contains(&"79,800.00".into()) && t.contains(&"40,000.00".into()) && t.contains(&"39,800.00".into()) && t.ends_with(&["79,800.00".into(), "ana: ".into()]));
    let (south, _) = read(&[("regions", "South"), ("email", "b@example.com")], 1 << 20);
    let (fewer, t) = texts(&south);
    assert!(fewer < sheets && !t.contains(&"North".into()) && !t.contains(&"79,800.00".into()));
    assert!(t.ends_with(&["39,800.00".into(), "b@example.com: region = South".into()]), "{:?}", &t[t.len() - 3..]);
}

#[test]
fn a_report_that_would_lack_rows_is_refused() {
    let (p, doc) = (project("limit"), doc());
    let asked = doc.rows_record(&doc.insight.pages[0], "draft", &[], 0).unwrap();
    for (rows, fits) in [(100, true), (101, false)] {
        let mut run = ask(&p, &asked, &[("regions", "*")], &[], 100).1.unwrap();
        feed(&mut run, rows, 0);
        match run.answer(1 << 20) {
            Ok(_) => assert!(fits),
            Err(e) => assert!(!fits && e.starts_with("This page has more than 100 rows"), "{e}"),
        }
    }
}

#[test]
fn rows_that_change_between_parts_start_again() {
    let (p, doc) = (project("change"), doc());
    let part = |from: usize, shift: usize| {
        let mut run = ask(&p, &doc.rows_record(&doc.insight.pages[0], "draft", &[], from).unwrap(), &[("regions", "*")], &[], 0).1.unwrap();
        feed(&mut run, 400, shift);
        answered(&run, 4096)
    };
    let fields = &doc.fields["q"];
    let mut parts = PageParts::default();
    let Next::Ask(from) = parts.add(part(0, 0), fields).unwrap() else { panic!("more than one part") };
    assert_eq!(parts.add(part(from, 1), fields).unwrap(), Next::Ask(0), "the rows changed");
    assert!(parts.data.rows.is_empty());
    let mut from = 0;
    while let Next::Ask(n) = parts.add(part(from, 1), fields).unwrap() {
        from = n;
    }
    assert_eq!(parts.data.rows.len(), 400);
}

#[test]
fn a_page_that_is_not_the_requests_is_refused() {
    let (p, doc) = (project("refused"), doc());
    let asked = doc.rows_record(&doc.insight.pages[0], "draft", &[], 0).unwrap();
    let with = |key: &str, value: &str| {
        let mut a = asked.clone();
        a[key] = json!(value);
        if key == "IQ-FILTERS" {
            a["IQ-FILTERS-LEN"] = json!(value.len());
        }
        let (a, run) = ask(&p, &a, &[("regions", "*")], &[], 0);
        assert!(a.status == STATUS_REFUSED && run.is_none());
        a.refused.unwrap()
    };
    assert_eq!(with("IQ-PAGE", "terms"), refusal::VISUAL);
    assert_eq!(with("IQ-PAGE", "nope"), refusal::VISUAL);
    assert_eq!(with("IQ-FILTERS", r#"{"from":0,"fields":["segment"]}"#), refusal::REQUEST);
    assert_eq!(with("IQ-FILTERS", r#"{"slicers":[{"field":"nope","values":["1"]}]}"#), refusal::FILTERS);
    assert_eq!(doc.rows_record(&doc.insight.pages[1], "draft", &[], 0), None, "the terms are in the insight");
    assert_eq!(doc.inline_rows(&doc.insight.pages[1]).unwrap().rows, [[Some("Pay on time.".to_owned())]]);
}
