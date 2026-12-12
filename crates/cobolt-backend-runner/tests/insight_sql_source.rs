// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T17b (R1, R9): the generated data program of a SQL source, `DS-LEDGER-PG`, reads a SQLite ledger through the
//! project's SQL Connection `LEDGER-PG` for the generated INSIGHT-SERVICE, with the same answers on the interpreter and
//! on the Backend module.
//!
//! - The ledger holds a NULL revenue, a tab inside a channel's name and a backslash inside another: they reach the
//!   answer as SQL and JSON say (T17a).
//! - A text filter is pushed to the database as a parameter; a numeric filter stays with the runner, and then the LIMIT
//!   stays there too: pushed alone, it would drop rows that match.
//! - A field the data program does not know, and a table the database does not have, answer 90 in the data source's
//!   words, never the database's table or column.
//! - T18: the ledger joined to the customer master, an indexed file read by `DS-CUSTMAST`, with the model's row policy on
//!   the customers' region: a caller sees the regions their claim names.
//!
//! In its own test binary: the SQL Connections are installed for the whole process.
//!
//! ```text
//! cargo test -p cobolt-backend-runner --test insight_sql_source -- --nocapture
//! ```
#![cfg(feature = "sql")]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cobolt_backend_runner::payload::{self, Package};
use cobolt_codegen::insights::{data_program_file, files, indexed_data_program, sql_data_program, ServiceSettings, SERVICE};
use cobolt_insight::model::DataSource;
use cobolt_insight::version::{make_writable, publish_snapshot, VersionInfo};
use cobolt_program_package::backend::BackendContainer;
use cobolt_server::backend::Backend;
use cobolt_server::engine::{Engine, ExecOptions};
use cobolt_server::exec::InterpreterEngine;
use cobolt_server::testkit::backend_dir;
use cobolt_wasm::{compile_backend, BackendProgram, Options};
use serde_json::Value;

#[path = "support/insight_custmast.rs"]
mod custmast;
use custmast::{custmast_cidx, setup};

const ID: &str = "sales-performance-2026";
/// The query and the visual over the ledger joined to the customers (T18).
const JOIN_QUERY: &str = "SELECT l.revenue, c.region FROM ledger AS l JOIN customers AS c ON c.cust_id = l.cust_id";
const JOIN_VISUAL: &str = "v-ledger-customers";
const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../cobolt-insight/tests/fixtures/");

/// The ledger's rows: `public.ledger` in the fixture, `ledger` in SQLite.
const SETUP: &str = r#"
IDENTIFICATION DIVISION.
PROGRAM-ID. SETUP.
DATA DIVISION.
WORKING-STORAGE SECTION.
    EXEC SQL INCLUDE SQLCA END-EXEC.
01 WS-TABBED PIC X(12).
LINKAGE SECTION.
01 WS-STATE PIC X(5).
PROCEDURE DIVISION RETURNING WS-STATE.
MAIN-PARA.
    STRING "Re" X"09" "tail" DELIMITED BY SIZE INTO WS-TABBED
    EXEC SQL CONNECT TO 'LEDGER-PG' AS SETUP END-EXEC
    EXEC SQL CREATE TABLE ledger (cust_id TEXT, period_month TEXT, period_quarter TEXT, channel TEXT,
        revenue NUMERIC, cost NUMERIC, order_count INTEGER) END-EXEC
    EXEC SQL INSERT INTO ledger VALUES ('C1', 'Mar', 'Q1', 'Web', 100.10, 50, 3) END-EXEC
    EXEC SQL INSERT INTO ledger VALUES ('C2', 'Mar', 'Q1', :WS-TABBED, 200.20, 80, 5) END-EXEC
    EXEC SQL INSERT INTO ledger VALUES ('C1', 'Apr', 'Q2', 'Web', 300.30, 100, 7) END-EXEC
    EXEC SQL INSERT INTO ledger VALUES ('C3', 'May', 'Q2', 'Web', NULL, 10, 1) END-EXEC
    EXEC SQL INSERT INTO ledger VALUES ('C2', 'Jan', 'Q1', 'Retail', 999.99, 400, 9) END-EXEC
    EXEC SQL INSERT INTO ledger VALUES ('C4', 'Jun', 'Q2', 'Back\slash', 5, 1, 2) END-EXEC
    EXEC SQL COMMIT END-EXEC
    MOVE SQLSTATE TO WS-STATE
    EXEC SQL DISCONNECT SETUP END-EXEC
    GOBACK.
"#;

struct Project(PathBuf);
impl Drop for Project {
    fn drop(&mut self) {
        make_writable(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The ledger's data source as the SQLite stand-in reads it: the fixture's, its table `ledger` (SQLite has no schema
/// `public`).
fn ledger_source() -> DataSource {
    let mut ds = DataSource::from_toml(&std::fs::read_to_string(format!("{FIX}LEDGER-PG.cdsrc")).unwrap()).unwrap();
    ds.table.from = Some("ledger".into());
    ds
}

/// The sample insight, published as version 1 with that data source.
fn project() -> Project {
    let root = std::env::temp_dir().join(format!("prc-insight-sql-{}", std::process::id()));
    if root.exists() {
        make_writable(&root);
        std::fs::remove_dir_all(&root).unwrap();
    }
    let read = |n: &str| std::fs::read(format!("{FIX}{n}")).unwrap();
    let mut cins: Value = serde_json::from_slice(&read("sales-performance-2026.cins")).unwrap();
    let pages = cins["pages"][0]["visuals"].as_array_mut().unwrap();
    let donut = pages.iter().find(|v| v["id"] == "v-donut").unwrap().clone();
    // Since T39b a page names a visual and the Backend builds its statement: each shape a case needs is a visual.
    for (id, query, dim, dim2, measure, measure2) in [
        (JOIN_VISUAL, "q-ledger-customers", "region", None, "revenue", None),
        ("v-month-orders", "q-ledger-pg", "month", None, "orders", None),
        ("v-month-channel", "q-ledger-pg", "month", Some("channel"), "orders", None),
        ("v-month-money", "q-ledger-pg", "month", None, "revenue", Some("margin")),
    ] {
        let mut v = donut.clone();
        let o = v.as_object_mut().unwrap();
        for k in ["dim2", "measure2", "measure3"] {
            o.remove(k);
        }
        o.insert("id".into(), id.into());
        o.insert("type".into(), "table".into());
        o.insert("query".into(), query.into());
        o.insert("dim".into(), dim.into());
        o.insert("measure".into(), measure.into());
        o.insert("sort".into(), "natural".into());
        if let Some(d) = dim2 {
            o.insert("dim2".into(), d.into());
        }
        if let Some(m) = measure2 {
            o.insert("measure2".into(), m.into());
        }
        pages.push(v);
    }
    cins["queries"].as_array_mut().unwrap().push(serde_json::json!({ "id": "q-ledger-customers", "lang": "sql", "name": "Ledger by region", "source": "ledger", "text": JOIN_QUERY }));
    let mut files = vec![("insight.cins".to_string(), serde_json::to_vec_pretty(&cins).unwrap()), ("model.csem".to_string(), read("sales.csem"))];
    files.push(("datasources/LEDGER-PG.cdsrc".to_string(), ledger_source().to_toml().into_bytes()));
    for n in ["CUSTMAST.cdsrc", "TARGETS.cdsrc", "TICKETS.cdsrc"] {
        files.push((format!("datasources/{n}"), read(n)));
    }
    let info = VersionInfo {
        format: 1,
        insight: ID.into(),
        number: 1,
        label: "v1".into(),
        notes: String::new(),
        author: "lee".into(),
        time: "2026-12-09T12:00:00Z".into(),
        draft_hash: "sha256:00".into(),
        player: "2.1.0".into(),
        contract: 3,
    };
    publish_snapshot(&root.join("insights").join(ID).join("versions"), &info, &files).unwrap();
    Project(root)
}

/// Write the Build's `generated/insights/` with the data program generated from `ds` and the customer master's, and
/// load the Backend.
fn load(dir: &Path, root: &str, ds: &DataSource) -> Backend {
    let settings = ServiceSettings { root: root.into(), sources: vec!["LEDGER-PG".into(), "CUSTMAST".into()], max_rows: 3 };
    let folder = dir.join("generated").join("insights");
    std::fs::create_dir_all(&folder).unwrap();
    for (name, text) in files(&settings).unwrap() {
        std::fs::write(folder.join(name), text).unwrap();
    }
    std::fs::write(folder.join(data_program_file(&ds.name)), sql_data_program(ds).unwrap()).unwrap();
    let customers = DataSource::from_toml(&std::fs::read_to_string(format!("{FIX}CUSTMAST.cdsrc")).unwrap()).unwrap();
    std::fs::write(folder.join(data_program_file(&customers.name)), indexed_data_program(&customers, &custmast_cidx(dir)).unwrap()).unwrap();
    Backend::load(dir).unwrap_or_else(|e| panic!("the Backend does not load: {e:#?}"))
}

/// The Backend the runner serves from the module, as a Build puts the programs in a copy of the runner.
fn module_engine(source: &Backend) -> (Backend, Arc<dyn Engine>) {
    let programs: Vec<_> = source.programs().collect();
    let list: Vec<BackendProgram<'_>> = programs.iter().map(|p| BackendProgram { name: p.sig.name.clone(), program: p.program.as_ref().unwrap() }).collect();
    let built = compile_backend(&list, &Options { native: true, ..Options::default() }).unwrap_or_else(|e| panic!("the generator refused the Backend: {e}"));
    let container = BackendContainer {
        state: "per-call".into(),
        interface: source.interface.to_json().into_bytes(),
        exports: serde_json::to_vec(&source.export_entries()).unwrap(),
        history: b"[]".to_vec(),
        slots: b"[]".to_vec(),
        module: built.wasm,
        name: "PowerTest".to_string(),
    };
    let loaded = payload::load(Package { container, code: None }, &cobolt_backend_runner::provided()).unwrap_or_else(|e| panic!("the runner refuses the Backend: {e:?}"));
    (loaded.backend, loaded.engine.expect("the runner's engine"))
}

/// Ask for `visual` with the slicers `filters` (JSON), as leadership.
fn ask(engine: &dyn Engine, b: &Backend, visual: &str, filters: &str) -> Value {
    ask_as(engine, b, visual, filters, "*", &[])
}

/// `visual` with the slicers `filters`, by a caller whose claim `regions` is `regions` and whose roles, as the server
/// resolved them, are `roles`.
fn ask_as(engine: &dyn Engine, b: &Backend, visual: &str, filters: &str, regions: &str, roles: &[&str]) -> Value {
    let prog = b.program(SERVICE).expect("INSIGHT-SERVICE");
    let mut opts = ExecOptions::plain(Arc::new(AtomicBool::new(false)), Duration::from_millis(5000));
    opts.claims = [("regions", regions), ("sub", "lee")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<HashMap<_, _>>();
    opts.roles = roles.iter().map(|r| r.to_string()).collect();
    let query = serde_json::json!({
        "IQ-CONTRACT": 3, "IQ-INSIGHT": ID, "IQ-VERSION": "1", "IQ-PAGE": "overview", "IQ-VISUAL": visual,
        "IQ-FILTERS-LEN": filters.len(), "IQ-FILTERS": filters,
    });
    let r = engine.execute(prog, &[query.to_string()], opts).unwrap_or_else(|e| panic!("{visual} {filters}: {e:?}"));
    serde_json::from_str(r.returning.as_deref().expect("the answer is RETURNING")).unwrap()
}

fn text(a: &Value, f: &str) -> String {
    a[f].as_str().unwrap_or_default().trim_end().to_string()
}

struct Case {
    name: &'static str,
    visual: &'static str,
    filters: &'static str,
    json: &'static str,
}

const CASES: &[Case] = &[
    // Pushed down: the months, as parameters. A NULL revenue is left out of SUM; a tab and a backslash stay in their
    // channels' names.
    Case {
        name: "the donut",
        visual: "v-donut",
        filters: r#"{"slicers":[{"field":"month","values":["Mar","Apr","May","Jun"]}]}"#,
        json: r#"{"columns":["channel","revenue"],"rows":[["Web",400.4],["Re\ttail",200.2],["Back\\slash",5]]}"#,
    },
    // A numeric filter stays with the runner, and so does the LIMIT the service adds (max_rows 3).
    Case {
        name: "a numeric filter and the limit",
        visual: "v-month-orders",
        filters: r#"{"slicers":[{"field":"orders","values":["5","9"]}]}"#,
        json: r#"{"columns":["month","orders"],"rows":[["Mar",5],["Jan",9]]}"#,
    },
    // A text filter pushed; the limit cuts the grouped answer at three.
    Case {
        name: "a text filter and the limit",
        visual: "v-month-channel",
        filters: r#"{"slicers":[{"field":"channel","values":["Web"]}]}"#,
        json: r#"{"columns":["month","channel","orders"],"rows":[["Mar","Web",3],["Apr","Web",7],["May","Web",1]]}"#,
    },
    // NULL answers null; an expression column (`revenue - cost`) is read as the source says.
    Case {
        name: "a NULL and an expression",
        visual: "v-month-money",
        filters: r#"{"slicers":[{"field":"month","values":["May"]}]}"#,
        json: r#"{"columns":["month","revenue","margin"],"rows":[["May",null,null]]}"#,
    },
];

#[test]
fn a_generated_sql_data_program_answers_from_sqlite_on_both_engines() {
    let started = Instant::now();
    let p = project();
    let root = p.0.to_string_lossy().into_owned();
    let dir = backend_dir(
        "insight-sql-source",
        "[contract]\nversion = \"1.0.0\"\n\n[[export]]\nprogram = \"SETUP\"\n\n[[export]]\nprogram = \"SETCUST\"\n",
        &[("setup.cbl", SETUP), ("setcust.cbl", "")],
    );
    // The customer master's program names its file in the Backend's own folder, known once the folder is.
    std::fs::write(dir.join("src").join("setcust.cbl"), setup(&custmast_cidx(&dir), "SETCUST")).unwrap();
    let db = dir.join("ledger.db");
    std::fs::write(dir.join("sql-connections.toml"), format!("[[connection]]\nname = \"LEDGER-PG\"\nbackend = \"sqlite\"\npath = \"{}\"\ncreate-if-missing = true\n", db.display())).unwrap();
    cobolt_runner::install_sql_connections_in(&dir, "PowerTest");

    let backend = load(&dir, &root, &ledger_source());
    let setup = InterpreterEngine
        .execute(backend.program("SETUP").expect("SETUP"), &[], ExecOptions::plain(Arc::new(AtomicBool::new(false)), Duration::from_secs(5)))
        .unwrap_or_else(|e| panic!("the ledger is not made: {e:?}"));
    assert_eq!(setup.returning.as_deref().map(|s| s.trim_matches(|c| c == '"' || c == ' ')), Some("00000"), "the ledger is made: {setup:?}");
    let made = InterpreterEngine
        .execute(backend.program("SETCUST").expect("SETCUST"), &[], ExecOptions::plain(Arc::new(AtomicBool::new(false)), Duration::from_secs(5)))
        .unwrap_or_else(|e| panic!("the customer master is not made: {e:?}"));
    assert_eq!(made.returning.as_deref().map(|s| s.trim_matches(|c| c == '"' || c == ' ')), Some("00"), "the customer master is made: {made:?}");

    let (on_module, wasm_engine) = module_engine(&backend);
    let mut took = [Duration::ZERO; 2];
    for (k, (which, engine, b)) in [("interpreter", &InterpreterEngine as &dyn Engine, &backend), ("module", wasm_engine.as_ref(), &on_module)].into_iter().enumerate() {
        for c in CASES {
            let t = Instant::now();
            let a = ask(engine, b, c.visual, c.filters);
            took[k] += t.elapsed();
            assert_eq!((text(&a, "IA-STATUS").as_str(), text(&a, "IA-JSON").as_str()), ("00", c.json), "{which}, {}: {}", c.name, text(&a, "IA-MESSAGE"));
        }
        // T18: the ledger joined to the customer master, an indexed file; the row policy keeps a caller to the regions
        // their claim names. A NULL revenue is left out of SUM.
        for (regions, json) in [
            ("*", r#"{"columns":["region","revenue"],"rows":[["East",400.4],["West",1200.19],["North",5]]}"#),
            ("East", r#"{"columns":["region","revenue"],"rows":[["East",400.4]]}"#),
        ] {
            let a = ask_as(engine, b, JOIN_VISUAL, "", regions, &[]);
            assert_eq!((text(&a, "IA-STATUS").as_str(), text(&a, "IA-JSON").as_str()), ("00", json), "{which}, the join for regions {regions}: {}", text(&a, "IA-MESSAGE"));
        }
        // T19: the model denies margin to the group analysts-ne. The generated service names no claim: the groups are the
        // roles the server resolved from its identity settings, whichever claim held them.
        let web = r#"{"slicers":[{"field":"channel","values":["Web"]}]}"#;
        let margins = |roles: &[&str]| -> Vec<Value> {
            let a = ask_as(engine, b, "v-month-money", web, "*", roles);
            assert_eq!(text(&a, "IA-STATUS"), "00", "{which}, margin for {roles:?}: {}", text(&a, "IA-MESSAGE"));
            let json: Value = serde_json::from_str(&text(&a, "IA-JSON")).unwrap();
            json["rows"].as_array().unwrap().iter().map(|r| r[2].clone()).collect()
        };
        assert!(margins(&["staff"]).iter().any(|m| !m.is_null()), "{which}: a caller outside analysts-ne sees margin");
        assert!(margins(&["staff", "analysts-ne"]).iter().all(Value::is_null), "{which}: analysts-ne sees no margin");
    }

    // A field the data program does not know (its .cdsrc has no `orders`), and a table the database does not have: 90,
    // in the data source's words; neither the table nor the column of the database is named.
    let mut no_orders = ledger_source();
    no_orders.table.columns.retain(|c| c.name != "orders");
    let mut no_table = ledger_source();
    no_table.table.from = Some("ledger_gone".into());
    for (ds, visual, message) in [
        (no_orders, "v-month-orders", "DS-LEDGER-PG answered 90: The data source LEDGER-PG has no field orders."),
        (no_table, "v-month-orders", "DS-LEDGER-PG answered 90: The data source LEDGER-PG could not be read (SQLSTATE "),
    ] {
        let backend = load(&dir, &root, &ds);
        let (on_module, wasm_engine) = module_engine(&backend);
        for (which, engine, b) in [("interpreter", &InterpreterEngine as &dyn Engine, &backend), ("module", wasm_engine.as_ref(), &on_module)] {
            let a = ask(engine, b, visual, "");
            let said = text(&a, "IA-MESSAGE");
            assert_eq!(text(&a, "IA-STATUS"), "90", "{which}, {visual}: {said}");
            assert!(said.starts_with(message), "{which}, {visual}: {said}");
            assert!(!said.contains("ledger_gone") && !said.contains("order_count"), "{which}: no physical name in {said}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    println!(
        "T17b: DS-LEDGER-PG generated from its .cdsrc, over SQLite through the connection LEDGER-PG: {} calls on each engine equal to the expected answers (NULL, a tab and a backslash in values, a pushed text filter, a numeric filter and the LIMIT kept with the runner), per call {:?} on the interpreter and {:?} on the module; a field it does not know and a missing table answer 90 in the source's words ({} ms)",
        CASES.len(),
        took[0] / CASES.len() as u32,
        took[1] / CASES.len() as u32,
        started.elapsed().as_millis()
    );
}
