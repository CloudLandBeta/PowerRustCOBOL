// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T13: what `COBOL::"INSIGHT-SQL-PARSE"` answers for one `INSIGHT-QUERY` record, over a
//! project folder: the draft or a verified version, the visual's frozen query, the caller's claims
//! and groups. The interpreter and the WebAssembly runner both call [`answer`].
//!
//! ```text
//! cargo test -p cobolt-insight --test serve -- --nocapture
//! ```

use std::path::PathBuf;
use std::time::Instant;

use cobolt_insight::model::Insight;
use cobolt_insight::service::{answer, refusal, InsightQuery, QUERY_LAYOUT, STATUS_NO_ROWS, STATUS_REFUSED, STATUS_RUN};
use cobolt_insight::version::{make_writable, publish_snapshot, VersionInfo};

const SAMPLE: &str = include_str!("fixtures/sales-performance-2026.cins");
const MODEL: &str = include_str!("fixtures/sales.csem");
const SOURCES: [(&str, &str); 4] = [
    ("LEDGER-PG.cdsrc", include_str!("fixtures/LEDGER-PG.cdsrc")),
    ("CUSTMAST.cdsrc", include_str!("fixtures/CUSTMAST.cdsrc")),
    ("TARGETS.cdsrc", include_str!("fixtures/TARGETS.cdsrc")),
    ("TICKETS.cdsrc", include_str!("fixtures/TICKETS.cdsrc")),
];
const ID: &str = "sales-performance-2026";

/// A scratch project with the sample insight as its draft and as version 1, removed at the end.
struct Project(PathBuf);
impl Drop for Project {
    fn drop(&mut self) {
        make_writable(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn project(name: &str) -> Project {
    let root = std::env::temp_dir().join(format!("cobolt-insight-serve-{name}-{}", std::process::id()));
    if root.exists() {
        make_writable(&root);
        std::fs::remove_dir_all(&root).unwrap();
    }
    let ins = root.join("insights");
    std::fs::create_dir_all(ins.join(ID)).unwrap();
    std::fs::create_dir_all(ins.join("models")).unwrap();
    std::fs::create_dir_all(ins.join("datasources")).unwrap();
    std::fs::write(ins.join(ID).join("insight.cins"), SAMPLE).unwrap();
    std::fs::write(ins.join("models/sales.csem"), MODEL).unwrap();
    let mut files = vec![("insight.cins".to_string(), SAMPLE.as_bytes().to_vec()), ("model.csem".to_string(), MODEL.as_bytes().to_vec())];
    for (n, t) in SOURCES {
        std::fs::write(ins.join("datasources").join(n), t).unwrap();
        files.push((format!("datasources/{n}"), t.as_bytes().to_vec()));
    }
    let info = VersionInfo {
        format: 1,
        insight: ID.into(),
        number: 1,
        label: "v1".into(),
        notes: String::new(),
        author: "ana".into(),
        time: "2026-12-09T12:00:00Z".into(),
        draft_hash: "sha256:00".into(),
        player: "2.1.0".into(),
        contract: 2,
    };
    publish_snapshot(&ins.join(ID).join("versions"), &info, &files).unwrap();
    Project(root)
}

/// An `INSIGHT-QUERY` record, each field padded to its width.
fn record(fields: [&str; 7]) -> Vec<u8> {
    let [contract, insight, version, page, visual, lang, text] = fields;
    let len = format!("{:06}", text.len());
    let values = [contract, insight, version, page, visual, lang, len.as_str(), text];
    let mut out = Vec::new();
    for ((_, width), v) in QUERY_LAYOUT.iter().zip(values) {
        let mut b = v.as_bytes().to_vec();
        b.resize(*width, b' ');
        out.extend(b);
    }
    out
}

const DONUT: &str = "SELECT l.channel, SUM(l.revenue) AS revenue\nFROM ledger AS l\nWHERE l.month IN ('Mar', 'Apr', 'May', 'Jun')\nGROUP BY l.channel\nORDER BY revenue DESC";

fn claims(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> String {
    move |name: &str| pairs.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string()).unwrap_or_default()
}

fn ids() -> (String, String, String) {
    let ins = Insight::from_json(SAMPLE).unwrap();
    let page = &ins.pages[0];
    (page.id.clone(), page.visuals[5].id.clone(), page.visuals[9].id.clone())
}

#[test]
fn serve_the_layout_is_the_copybooks() {
    assert_eq!(QUERY_LAYOUT.iter().map(|(_, w)| w).sum::<usize>(), 16225);
    let (page, donut, _) = ids();
    let q = InsightQuery::from_record(&record(["002", ID, "draft", &page, &donut, "partiql", "SELECT 'São'"])).unwrap();
    assert_eq!((q.insight.as_str(), q.version.as_str(), q.text.as_str()), (ID, "draft", "SELECT 'São'"), "IQ-TEXT-LEN counts bytes");
}

/// The draft and version 1 answer the same; the policies come from the caller's claims and groups.
#[test]
fn serve_a_statement_inside_its_query_runs_with_the_callers_policies() {
    let p = project("run");
    let (page, donut, table) = ids();
    let north_east = claims(&[("regions", "North, East"), ("sub", "ana")]);
    let want = "SELECT l.channel, SUM(l.revenue) AS revenue\nFROM ledger AS l\nJOIN customers ON customers.cust_id = l.cust_id\nWHERE customers.region IN ('North', 'East') AND l.month IN ('Mar', 'Apr', 'May', 'Jun')\nGROUP BY l.channel\nORDER BY revenue DESC\nLIMIT 50000";
    let started = Instant::now();
    for version in ["draft", "1", "v1", "0001"] {
        let a = answer(&p.0, &record(["002", ID, version, &page, &donut, "SQL", DONUT]), &north_east, &[], "cognito:groups", 50_000);
        assert_eq!((a.status, a.statement.as_str()), (STATUS_RUN, want), "{version}: {}", a.message);
        assert_eq!(a.message, "added: row-level security (customers.region from claim regions); added: LIMIT 50000 (max_rows_per_query)");
    }
    let per_call = started.elapsed() / 4;

    // Leadership sees every row.
    let all = answer(&p.0, &record(["002", ID, "1", &page, &donut, "SQL", DONUT]), &claims(&[("regions", "*")]), &[], "", 0);
    assert_eq!((all.status, all.statement.as_str(), all.message.as_str()), (STATUS_RUN, DONUT, ""));

    // No claim: no rows, nothing to run.
    let none = answer(&p.0, &record(["002", ID, "1", &page, &donut, "SQL", DONUT]), &claims(&[]), &[], "", 0);
    assert_eq!((none.status, none.statement.as_str()), (STATUS_NO_ROWS, ""));
    assert_eq!(none.message, "The identity has no regions claim, so the row policy on customers.region leaves no rows.");

    // A group the model denies margin to, from the claim the identity settings name.
    let sent = "SELECT l.channel, SUM(l.revenue) AS revenue, SUM(l.margin) AS margin\nFROM ledger AS l\nGROUP BY l.channel";
    let analyst = claims(&[("regions", "North"), ("cognito:groups", "staff,analysts-ne")]);
    let a = answer(&p.0, &record(["002", ID, "1", &page, &table, "SQL", sent]), &analyst, &[], "cognito:groups", 0);
    assert_eq!(a.status, STATUS_RUN, "{}", a.message);
    assert!(a.statement.starts_with("SELECT l.channel, SUM(l.revenue) AS revenue, NULL AS margin\n"), "{}", a.statement);
    assert!(a.message.ends_with("added: column-level security (margin)"), "{}", a.message);
    let not_named = answer(&p.0, &record(["002", ID, "1", &page, &table, "SQL", sent]), &analyst, &[], "", 0);
    assert!(not_named.statement.contains("SUM(l.margin) AS margin"), "groups come only from the named claims");
    // T19: with no claims named, the groups are the roles the Backend resolved, whatever claim held them.
    let resolved = answer(&p.0, &record(["002", ID, "1", &page, &table, "SQL", sent]), &claims(&[("regions", "North")]), &["staff".to_string(), "analysts-ne".to_string()], "", 0);
    assert_eq!(resolved.statement, a.statement, "the resolved roles deny margin as the named claim did");
    let named_wins = answer(&p.0, &record(["002", ID, "1", &page, &table, "SQL", sent]), &claims(&[("regions", "North"), ("groups", "staff")]), &["analysts-ne".to_string()], "groups", 0);
    assert!(named_wins.statement.contains("SUM(l.margin) AS margin"), "named claims replace the resolved roles: {}", named_wins.statement);

    // PartiQL in, canonical SQL out.
    let pq = answer(&p.0, &record(["002", ID, "1", &page, &donut, "PARTIQL", DONUT]), &north_east, &[], "", 0);
    assert_eq!(pq.status, STATUS_RUN, "{}", pq.message);
    println!("T13: draft and version 1 answer the same statement with the region policy; {per_call:?} per call (load, verify, check, policies)");
}

#[test]
fn serve_refuses_what_it_cannot_serve_with_status_90() {
    let p = project("refuse");
    let (page, donut, _) = ids();
    let c = claims(&[("regions", "North")]);
    let ask = |f: [&str; 7]| answer(&p.0, &record(f), &c, &[], "", 0);
    // Each refusal names the step that refused it, in the fixed words the server logs (T16d).
    let cases: Vec<([&str; 7], String, &str)> = vec![
        (["001", ID, "1", &page, &donut, "SQL", DONUT], "IQ-CONTRACT is “001”; this backend reads contract 2.".into(), refusal::REQUEST),
        (["002", ID, "1", &page, &donut, "JSON", DONUT], "IQ-LANG is “JSON”; send SQL or PARTIQL.".into(), refusal::REQUEST),
        (["002", "../../etc", "1", &page, &donut, "SQL", DONUT], "“../../etc” is not an insight id.".into(), refusal::REQUEST),
        (["002", ID, "latest", &page, &donut, "SQL", DONUT], "IQ-VERSION is “latest”; send draft or a version number.".into(), refusal::REQUEST),
        (["002", ID, "1", "nowhere", &donut, "SQL", DONUT], format!("{ID} has no page “nowhere”."), refusal::VISUAL),
        (["002", ID, "1", &page, "v-none", "SQL", DONUT], format!("Page “{page}” has no visual “v-none”."), refusal::VISUAL),
        (["002", ID, "1", &page, &donut, "SQL", "SELECT c.region FROM customers AS c"], "The statement reads customers AS c; its query reads ledger AS l. Send the query's FROM as it is.".into(), refusal::STATEMENT),
        (["002", ID, "1", &page, &donut, "SQL", "SELECT l.channel FROM ledger AS l; DROP TABLE ledger"], "line 1, column 36: A query is one statement. Remove what follows the ;.".into(), refusal::STATEMENT),
    ];
    for (f, why, note) in &cases {
        let a = ask(*f);
        assert_eq!((a.status, a.message.as_str(), a.statement.as_str(), a.refused), (STATUS_REFUSED, why.as_str(), "", Some(*note)), "{f:?}");
    }
    let missing = ask(["002", ID, "7", &page, &donut, "SQL", DONUT]);
    assert_eq!((missing.status, missing.message.as_str()), (STATUS_REFUSED, "sales-performance-2026 has no version 7."), "a version never published is said as such");
    assert_eq!(missing.refused, Some(refusal::VERSION));

    // A version changed after it was published is refused by name (A8, A20).
    let frozen = p.0.join("insights").join(ID).join("versions/v0001/model.csem");
    make_writable(&p.0);
    std::fs::write(&frozen, MODEL.replace("analysts-ne", "nobody")).unwrap();
    let changed = ask(["002", ID, "1", &page, &donut, "SQL", DONUT]);
    assert_eq!(changed.status, STATUS_REFUSED);
    assert!(changed.message.starts_with("Version 1 of sales-performance-2026 is not served:") && changed.message.contains("model.csem"), "{}", changed.message);
    assert_eq!(changed.refused, Some(refusal::VERSION), "a changed version is logged as not served");
    let draft = ask(["002", ID, "draft", &page, &donut, "SQL", DONUT]);
    assert_eq!((draft.status, draft.refused), (STATUS_RUN, None), "the draft is not the version");
    println!("T13: {} records refused with their reason, plus a missing and a changed version", cases.len());
}

