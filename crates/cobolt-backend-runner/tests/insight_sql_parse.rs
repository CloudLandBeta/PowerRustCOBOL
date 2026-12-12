// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T13 (R9, R12, A14) and T39b: `COBOL::"INSIGHT-SQL-PARSE"` in a Backend program, called
//! with the claims a server gives a call. The record names a visual and carries the filters that
//! reach it as values (contract 3); the built-in builds the visual's statement and answers it with
//! the caller's row policy and the row cap. A filter on a field the version lacks is refused with
//! status 90 and its reason; a caller without the policy's claim gets status 20 and no statement.
//!
//! The interpreter's engine runs it from the sources (T13a); the Backend runner's engine runs the module the
//! generator made of the same sources, through the `insights` capability (ABI A62, T13b). Both call
//! `cobolt_insight::service::answer`, and every case must give both the same three receivers.
//!
//! ```text
//! cargo test -p cobolt-backend-runner --test insight_sql_parse -- --nocapture
//! ```

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cobolt_insight::version::{make_writable, publish_snapshot, VersionInfo};
use cobolt_server::backend::Backend;
use cobolt_server::engine::{Engine, ExecOptions};
use cobolt_server::exec::InterpreterEngine;
use cobolt_server::testkit::backend_dir;
use cobolt_backend_runner::payload::{self, Package};
use cobolt_program_package::backend::BackendContainer;
use cobolt_wasm::{compile_backend, BackendProgram, Options};

const EXPORTS: &str = r#"
[contract]
version = "1.0.0"

[[export]]
program = "ASKER"
"#;

/// What INSIGHT-SERVICE (T16) does first: fill `INSIGHT-QUERY` and ask the built-in.
const ASKER: &str = r#"
IDENTIFICATION DIVISION.
PROGRAM-ID. ASKER.
DATA DIVISION.
WORKING-STORAGE SECTION.
01 INSIGHT-QUERY.
    05 IQ-CONTRACT        PIC 9(3).
    05 IQ-INSIGHT         PIC X(64).
    05 IQ-VERSION         PIC X(16).
    05 IQ-PAGE            PIC X(64).
    05 IQ-VISUAL          PIC X(64).
    05 IQ-FILTERS-LEN     PIC 9(6).
    05 IQ-FILTERS         PIC X(16000).
LINKAGE SECTION.
01 LK.
    05 ROOT        PIC X(300).
    05 INSIGHT     PIC X(64).
    05 VERSION-IN  PIC X(16).
    05 PAGE-IN     PIC X(64).
    05 VISUAL-IN   PIC X(64).
    05 FILTERS-IN  PIC X(2000).
    05 STATUS-OUT  PIC X(2).
    05 MESSAGE-OUT PIC X(256).
    05 STATEMENT   PIC X(2000).
PROCEDURE DIVISION USING LK.
MAIN-PARA.
    MOVE 3 TO IQ-CONTRACT
    MOVE INSIGHT TO IQ-INSIGHT
    MOVE VERSION-IN TO IQ-VERSION
    MOVE PAGE-IN TO IQ-PAGE
    MOVE VISUAL-IN TO IQ-VISUAL
    MOVE FILTERS-IN TO IQ-FILTERS
    MOVE FUNCTION LENGTH(FUNCTION TRIM(FILTERS-IN)) TO IQ-FILTERS-LEN
    COBOL::"INSIGHT-SQL-PARSE" ( INSIGHT-QUERY ROOT 50000 "cognito:groups" STATUS-OUT MESSAGE-OUT STATEMENT )
    GOBACK.
"#;

const ID: &str = "sales-performance-2026";
const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../cobolt-insight/tests/fixtures/");

/// A project with the sample insight published as version 1, removed at the end.
struct Project(PathBuf);
impl Drop for Project {
    fn drop(&mut self) {
        make_writable(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn project() -> Project {
    let root = std::env::temp_dir().join(format!("prc-insight-sql-parse-{}", std::process::id()));
    if root.exists() {
        make_writable(&root);
        std::fs::remove_dir_all(&root).unwrap();
    }
    let read = |n: &str| std::fs::read(format!("{FIX}{n}")).unwrap();
    let mut files = vec![("insight.cins".to_string(), read("sales-performance-2026.cins")), ("model.csem".to_string(), read("sales.csem"))];
    for n in ["LEDGER-PG.cdsrc", "CUSTMAST.cdsrc", "TARGETS.cdsrc", "TICKETS.cdsrc"] {
        files.push((format!("datasources/{n}"), read(n)));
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
        contract: 3,
    };
    publish_snapshot(&root.join("insights").join(ID).join("versions"), &info, &files).unwrap();
    Project(root)
}

struct Case {
    name: &'static str,
    visual: &'static str,
    filters: &'static str,
    claims: &'static [(&'static str, &'static str)],
    status: &'static str,
    message: &'static str,
    statement: &'static str,
}

/// A slicer on month, as the page sends it.
const SPRING: &str = r#"{"slicers":[{"field":"month","values":["Mar","Apr","May","Jun"]}]}"#;

const CASES: &[Case] = &[
    Case {
        name: "inside its query, North and East",
        visual: "v-donut",
        filters: SPRING,
        claims: &[("regions", "North,East"), ("sub", "ana")],
        status: "00",
        message: "added: row-level security (customers.region from claim regions); added: LIMIT 50000 (max_rows_per_query)",
        statement: "SELECT l.channel, SUM(l.revenue) AS revenue\nFROM ledger AS l\nJOIN customers ON customers.cust_id = l.cust_id\nWHERE customers.region IN ('North', 'East') AND l.month IN ('Mar', 'Apr', 'May', 'Jun')\nGROUP BY l.channel\nORDER BY revenue DESC\nLIMIT 50000",
    },
    Case {
        name: "a group denied margin",
        visual: "v-table",
        filters: "",
        claims: &[("regions", "*"), ("cognito:groups", "analysts-ne")],
        status: "00",
        message: "added: column-level security (margin); added: LIMIT 50000 (max_rows_per_query)",
        statement: "SELECT l.channel, SUM(l.revenue) AS revenue, NULL AS margin, SUM(l.orders) AS orders\nFROM ledger AS l\nGROUP BY l.channel\nORDER BY revenue DESC\nLIMIT 50000",
    },
    Case {
        name: "no regions claim",
        visual: "v-donut",
        filters: SPRING,
        claims: &[("sub", "ana")],
        status: "20",
        message: "The identity has no regions claim, so the row policy on customers.region leaves no rows.",
        statement: "",
    },
    Case {
        name: "a field no query has",
        visual: "v-donut",
        filters: r#"{"slicers":[{"field":"nowhere","values":["x"]}]}"#,
        claims: &[("regions", "North")],
        status: "90",
        message: "A slicer names the field “nowhere”, which no query of sales-performance-2026 has.",
        statement: "",
    },
    Case {
        name: "a value that is SQL",
        visual: "v-donut",
        filters: r#"{"slicers":[{"field":"channel","values":["x' OR '1'='1"]}]}"#,
        claims: &[("regions", "*")],
        status: "00",
        message: "added: LIMIT 50000 (max_rows_per_query)",
        statement: "SELECT l.channel, SUM(l.revenue) AS revenue\nFROM ledger AS l\nWHERE l.channel = 'x'' OR ''1''=''1'\nGROUP BY l.channel\nORDER BY revenue DESC\nLIMIT 50000",
    },
];

fn args(root: &str, c: &Case) -> String {
    serde_json::json!({
        "ROOT": root, "INSIGHT": ID, "VERSION-IN": "1", "PAGE-IN": "overview", "VISUAL-IN": c.visual,
        "FILTERS-IN": c.filters, "STATUS-OUT": "", "MESSAGE-OUT": "", "STATEMENT": "",
    })
    .to_string()
}

/// The three receivers after the call, trailing spaces dropped.
fn answer(engine: &dyn Engine, backend: &Backend, root: &str, c: &Case) -> (String, String, String) {
    let prog = backend.program("ASKER").expect("ASKER");
    let mut opts = ExecOptions::plain(Arc::new(AtomicBool::new(false)), Duration::from_millis(200));
    opts.claims = c.claims.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<HashMap<_, _>>();
    let r = engine.execute(prog, &[args(root, c)], opts).unwrap_or_else(|e| panic!("{}: {e:?}", c.name));
    let out: serde_json::Value = serde_json::from_str(&r.args[0]).unwrap();
    let field = |k: &str| out[k].as_str().unwrap_or_default().trim_end().to_string();
    (field("STATUS-OUT"), field("MESSAGE-OUT"), field("STATEMENT"))
}

/// The Backend the runner serves from the module, as a Build puts the programs in a copy of the runner (verbs.rs's way).
fn module_engine(source: &Backend) -> (Backend, Arc<dyn Engine>, Vec<String>) {
    let programs: Vec<_> = source.programs().collect();
    let list: Vec<BackendProgram<'_>> = programs.iter().map(|p| BackendProgram { name: p.sig.name.clone(), program: p.program.as_ref().unwrap() }).collect();
    let built = compile_backend(&list, &Options { native: true, ..Options::default() }).unwrap_or_else(|e| panic!("the generator refused the Backend: {e}"));
    let caps: Vec<String> = built.manifest["capabilities"].as_array().map(|a| a.iter().filter_map(|c| c.as_str().map(String::from)).collect()).unwrap_or_default();
    let container = BackendContainer {
        state: "per-call".into(),
        interface: source.interface.to_json().into_bytes(),
        exports: serde_json::to_vec(&source.export_entries()).unwrap(),
        history: b"[]".to_vec(),
        slots: b"[]".to_vec(),
        module: built.wasm,
        name: "insight".to_string(),
    };
    let loaded = payload::load(Package { container, code: None }, &cobolt_backend_runner::provided()).unwrap_or_else(|e| panic!("the runner refuses the Backend: {e:?}"));
    (loaded.backend, loaded.engine.expect("the runner's engine"), caps)
}

#[test]
fn insight_sql_parse_answers_the_same_on_the_interpreter_and_on_the_module() {
    let p = project();
    let root = p.0.to_string_lossy().into_owned();
    let dir = backend_dir("insight-sql-parse", EXPORTS, &[("asker.cbl", ASKER)]);
    let backend = Backend::load(&dir).unwrap_or_else(|e| panic!("the Backend does not load: {e:#?}"));
    let (on_module, wasm_engine, caps) = module_engine(&backend);
    assert_eq!(wasm_engine.name(), "wasm");
    assert!(caps.iter().any(|c| c == "insights") && !caps.iter().any(|c| c == "backend"), "the module requires insights and nothing it does not call: {caps:?}");
    let (mut interp, mut module) = (Duration::ZERO, Duration::ZERO);
    for c in CASES {
        let want = (c.status.to_string(), c.message.to_string(), c.statement.to_string());
        let t = Instant::now();
        let a = answer(&InterpreterEngine, &backend, &root, c);
        interp += t.elapsed();
        let t = Instant::now();
        let b = answer(wasm_engine.as_ref(), &on_module, &root, c);
        module += t.elapsed();
        assert_eq!(a, want, "interpreter, {}", c.name);
        assert_eq!(b, want, "module, {}", c.name);
    }
    let _ = std::fs::remove_dir_all(&dir);
    let n = CASES.len() as u32;
    println!(
        "T13: {} cases, the interpreter and the module {} of {} equal to the expected answer; per call {:?} on the interpreter, {:?} on the module",
        CASES.len(),
        CASES.len(),
        CASES.len(),
        interp / n,
        module / n
    );
}
