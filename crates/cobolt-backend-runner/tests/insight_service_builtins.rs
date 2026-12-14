// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T16b and T16c (R9, A9, A14): the built-ins INSIGHT-SERVICE drives a call with, in a
//! Backend run with a call's claims by the interpreter (T16b) and by the Backend runner from its
//! module (T16c, ABI A63), each answer the same. T16d: the generated INSIGHT-SERVICE, in
//! `generated/insights/` as the Build writes it, answers the same calls on both engines, and its answer carries no
//! statement (T39b). `SERVICE` below is what T16d generates: it has the built-in build the visual's statement from the
//! page's filters, asks each source in turn (`INSIGHT-NEXT-REQUEST`), calls that source's data
//! program, and answers (`INSIGHT-ANSWER`). The two data programs hand back their rows with
//! `INSIGHT-ROW`, each value in its request's field order, without filtering: the runner applies
//! every predicate again after the join.
//!
//! ```text
//! cargo test -p cobolt-backend-runner --test insight_service_builtins -- --nocapture
//! ```

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cobolt_backend_runner::payload::{self, Package};
use cobolt_program_package::backend::BackendContainer;
use cobolt_insight::version::{make_writable, publish_snapshot, VersionInfo};
use cobolt_server::backend::Backend;
use cobolt_server::engine::{Engine, ExecOptions};
use cobolt_server::exec::InterpreterEngine;
use cobolt_server::testkit::backend_dir;
use serde_json::Value;
use cobolt_wasm::{compile_backend, BackendProgram, Options};

const EXPORTS: &str = r#"
[contract]
version = "1.0.0"

[[export]]
program = "SERVICE"
"#;

/// `INSIGHT-REQUEST` (contract 1) and `INSIGHT-RESULT`, as the copybooks declare them.
const REQUEST_AND_RESULT: &str = r#"
01 INSIGHT-REQUEST.
    05 IR-CONTRACT        PIC 9(3).
    05 IR-SOURCE          PIC X(30).
    05 IR-FIELD-COUNT     PIC 9(3).
    05 IR-FIELD           PIC X(30) OCCURS 64 TIMES.
    05 IR-FILTER-COUNT    PIC 9(3).
    05 IR-FILTER          OCCURS 32 TIMES.
        10 IR-F-FIELD     PIC X(30).
        10 IR-F-OP        PIC X(4).
        10 IR-F-VALUE     PIC X(256).
    05 IR-GROUP-COUNT     PIC 9(3).
    05 IR-GROUP           PIC X(30) OCCURS 16 TIMES.
    05 IR-LIMIT           PIC 9(9).
    05 IR-USER            PIC X(128).
01 INSIGHT-RESULT.
    05 IS-STATUS          PIC X(2).
    05 IS-MESSAGE         PIC X(256).
    05 IS-PUSHED-DOWN     PIC X(1).
    05 IS-BATCH-HANDLE    PIC 9(9).
"#;

fn service(json_width: usize) -> String {
    format!(
        r#"
IDENTIFICATION DIVISION.
PROGRAM-ID. SERVICE.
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
{REQUEST_AND_RESULT}
01 WS-HANDLE   PIC 9(9).
01 WS-STATEMENT PIC X(4000).
LINKAGE SECTION.
01 LK.
    05 ROOT        PIC X(300).
    05 VISUAL-IN   PIC X(64).
    05 FILTERS-IN  PIC X(2000).
    05 STATUS-OUT  PIC X(2).
    05 MESSAGE-OUT PIC X(256).
    05 JSON-OUT    PIC X({json_width}).
    05 JSON-LEN    PIC 9(6).
    05 USER-SEEN   PIC X(20).
    05 SOURCES     PIC 9(2).
PROCEDURE DIVISION USING LK.
MAIN-PARA.
    MOVE 3 TO IQ-CONTRACT
    MOVE "sales-performance-2026" TO IQ-INSIGHT
    MOVE "1" TO IQ-VERSION
    MOVE "overview" TO IQ-PAGE
    MOVE VISUAL-IN TO IQ-VISUAL
    MOVE FILTERS-IN TO IQ-FILTERS
    MOVE FUNCTION LENGTH(FUNCTION TRIM(FILTERS-IN)) TO IQ-FILTERS-LEN
    COBOL::"INSIGHT-SQL-PARSE" ( INSIGHT-QUERY ROOT 50000 "cognito:groups" STATUS-OUT MESSAGE-OUT WS-STATEMENT )
    IF STATUS-OUT NOT = "00"
        GOBACK
    END-IF
    MOVE 0 TO SOURCES
    PERFORM ASK-ONE
    PERFORM UNTIL WS-HANDLE = 0
        ADD 1 TO SOURCES
        MOVE IR-USER TO USER-SEEN
        MOVE WS-HANDLE TO IS-BATCH-HANDLE
        EVALUATE IR-SOURCE
            WHEN "LEDGER-PG"
                CALL "DS-LEDGER-PG" USING INSIGHT-REQUEST INSIGHT-RESULT
            WHEN "CUSTMAST"
                CALL "DS-CUSTMAST" USING INSIGHT-REQUEST INSIGHT-RESULT
        END-EVALUATE
        PERFORM ASK-ONE
    END-PERFORM
    COBOL::"INSIGHT-ANSWER" ( STATUS-OUT MESSAGE-OUT JSON-OUT JSON-LEN )
    GOBACK.
ASK-ONE.
    COBOL::"INSIGHT-NEXT-REQUEST" ( INSIGHT-REQUEST WS-HANDLE ).
"#
    )
}

/// A data program over a table held in WORKING-STORAGE: every row, its values in the order the
/// request names its fields, separated by a tab.
fn data_program(name: &str, columns: &[(&str, &str, usize)], rows: &[&str]) -> String {
    let width: usize = columns.iter().map(|(_, _, w)| w).sum();
    let data: String = rows.iter().map(|r| format!("    05 FILLER PIC X({width}) VALUE \"{r:<width$}\".\n")).collect();
    let fields: String = columns.iter().map(|(_, item, w)| format!("        10 {item} PIC X({w}).\n")).collect();
    let pick: String = columns.iter().map(|(col, item, _)| format!("            WHEN \"{col}\" MOVE {item}(R) TO WS-VALUE\n")).collect();
    format!(
        r#"
IDENTIFICATION DIVISION.
PROGRAM-ID. {name}.
DATA DIVISION.
WORKING-STORAGE SECTION.
01 T-DATA.
{data}01 T-TABLE REDEFINES T-DATA.
    05 T-ROW OCCURS {n} TIMES.
{fields}01 R          PIC 9(4).
01 F          PIC 9(4).
01 P          PIC 9(4).
01 WS-VALUE   PIC X(40).
01 WS-ROW     PIC X(400).
01 WS-STATUS  PIC X(2).
LINKAGE SECTION.
{REQUEST_AND_RESULT}
PROCEDURE DIVISION USING INSIGHT-REQUEST INSIGHT-RESULT.
MAIN-PARA.
    PERFORM VARYING R FROM 1 BY 1 UNTIL R > {n}
        MOVE SPACES TO WS-ROW
        MOVE 1 TO P
        PERFORM VARYING F FROM 1 BY 1 UNTIL F > IR-FIELD-COUNT
            MOVE SPACES TO WS-VALUE
            EVALUATE IR-FIELD(F)
{pick}            END-EVALUATE
            IF F > 1
                STRING X"09" DELIMITED BY SIZE INTO WS-ROW WITH POINTER P
            END-IF
            STRING FUNCTION TRIM(WS-VALUE) DELIMITED BY SIZE INTO WS-ROW WITH POINTER P
        END-PERFORM
        COBOL::"INSIGHT-ROW" ( IS-BATCH-HANDLE WS-ROW WS-STATUS )
    END-PERFORM
    MOVE "00" TO IS-STATUS
    MOVE "N" TO IS-PUSHED-DOWN
    GOBACK.
"#,
        n = rows.len()
    )
}

const ID: &str = "sales-performance-2026";
const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../cobolt-insight/tests/fixtures/");

/// The version's web manifest: the Backend vouches for its SHA-256 (P13).
const BUNDLE_MANIFEST: &str = "{\"format\":1,\"insight\":\"sales-performance-2026\",\"version\":1}";

struct Project(PathBuf);
impl Drop for Project {
    fn drop(&mut self) {
        make_writable(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A project with the sample insight published as version 1, in a folder of the test's own (`tag`): the tests run at
/// the same time.
fn project(tag: &str) -> Project {
    let root = std::env::temp_dir().join(format!("prc-insight-service-{tag}-{}", std::process::id()));
    if root.exists() {
        make_writable(&root);
        std::fs::remove_dir_all(&root).unwrap();
    }
    let read = |n: &str| std::fs::read(format!("{FIX}{n}")).unwrap();
    let mut files = vec![("insight.cins".to_string(), read("sales-performance-2026.cins")), ("model.csem".to_string(), read("sales.csem"))];
    for n in ["LEDGER-PG.cdsrc", "CUSTMAST.cdsrc", "TARGETS.cdsrc", "TICKETS.cdsrc"] {
        files.push((format!("datasources/{n}"), read(n)));
    }
    files.push(("bundle/manifest.json".to_string(), BUNDLE_MANIFEST.as_bytes().to_vec()));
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

fn backend(json_width: usize) -> (PathBuf, Backend) {
    let ledger = data_program(
        "DS-LEDGER-PG",
        &[("cust_id", "L-CUST", 4), ("month", "L-MONTH", 4), ("channel", "L-CHANNEL", 7), ("revenue", "L-REVENUE", 8)],
        &["C1  Mar Web    100.10", "C2  Mar Retail 200.20", "C1  Apr Web    0300.30", "C3  May Web    400.00", "C2  Jan Retail 999.99"],
    );
    let customers = data_program("DS-CUSTMAST", &[("cust_id", "C-CUST", 4), ("region", "C-REGION", 8), ("segment", "C-SEGMENT", 10)], &["C1  North   Enterprise", "C2  East    SMB", "C3  South   SMB"]);
    let service = service(json_width);
    let dir = backend_dir(&format!("insight-service-{json_width}"), EXPORTS, &[("service.cbl", service.as_str()), ("ds-ledger.cbl", ledger.as_str()), ("ds-custmast.cbl", customers.as_str())]);
    let b = Backend::load(&dir).unwrap_or_else(|e| panic!("the Backend does not load: {e:#?}"));
    (dir, b)
}

struct Case {
    name: &'static str,
    visual: &'static str,
    filters: &'static str,
    claims: &'static [(&'static str, &'static str)],
    status: &'static str,
    json: &'static str,
    sources: u32,
}

/// A slicer on month, as the page sends it.
const SPRING: &str = r#"{"slicers":[{"field":"month","values":["Mar","Apr","May","Jun"]}]}"#;

const CASES: &[Case] = &[
    // The region policy joins customers in: two sources, the policy and the months applied after the join.
    Case {
        name: "the donut for North and East",
        visual: "v-donut",
        filters: SPRING,
        claims: &[("regions", "North,East"), ("sub", "ana")],
        status: "00",
        json: r#"{"columns":["channel","revenue"],"rows":[["Web",400.4],["Retail",200.2]]}"#,
        sources: 2,
    },
    // Leadership: no policy, one source.
    Case {
        name: "the donut for every region",
        visual: "v-donut",
        filters: SPRING,
        claims: &[("regions", "*"), ("sub", "lee")],
        status: "00",
        json: r#"{"columns":["channel","revenue"],"rows":[["Web",800.4],["Retail",200.2]]}"#,
        sources: 1,
    },
    // A field no query of the version has: refused by the parse, no data program runs.
    Case { name: "a field no query has", visual: "v-donut", filters: r#"{"slicers":[{"field":"nowhere","values":["x"]}]}"#, claims: &[("regions", "*")], status: "90", json: "", sources: 0 },
];

fn args(root: &str, c: &Case) -> String {
    serde_json::json!({
        "ROOT": root, "VISUAL-IN": c.visual, "FILTERS-IN": c.filters, "STATUS-OUT": "", "MESSAGE-OUT": "", "JSON-OUT": "", "JSON-LEN": 0, "USER-SEEN": "", "SOURCES": 0,
    })
    .to_string()
}

/// Status, JSON (its length checked), the sources asked, and the user the requests carried.
fn ask(engine: &dyn Engine, backend: &Backend, root: &str, c: &Case) -> (String, String, u32, String, String) {
    let prog = backend.program("SERVICE").expect("SERVICE");
    let mut opts = ExecOptions::plain(Arc::new(AtomicBool::new(false)), Duration::from_millis(500));
    opts.claims = c.claims.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<HashMap<_, _>>();
    let r = engine.execute(prog, &[args(root, c)], opts).unwrap_or_else(|e| panic!("{}: {e:?}", c.name));
    let out: serde_json::Value = serde_json::from_str(&r.args[0]).unwrap();
    let text = |k: &str| out[k].as_str().unwrap_or_default().trim_end().to_string();
    let num = |k: &str| out[k].as_u64().or_else(|| out[k].as_str().and_then(|s| s.trim().parse().ok())).unwrap_or(0);
    let json = text("JSON-OUT");
    assert_eq!(num("JSON-LEN") as usize, json.len(), "{}: JSON-LEN is the answer's length", c.name);
    (text("STATUS-OUT"), json, num("SOURCES") as u32, text("USER-SEEN"), text("MESSAGE-OUT"))
}

/// The Backend the runner serves from the module, as a Build puts the programs in a copy of the runner.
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
        name: "insight-service".to_string(),
    };
    let loaded = payload::load(Package { container, code: None }, &cobolt_backend_runner::provided()).unwrap_or_else(|e| panic!("the runner refuses the Backend: {e:?}"));
    (loaded.backend, loaded.engine.expect("the runner's engine"), caps)
}

fn check(engine: &dyn Engine, backend: &Backend, root: &str, which: &str) -> Duration {
    let mut took = Duration::ZERO;
    for c in CASES {
        let t = Instant::now();
        let (status, json, sources, user, message) = ask(engine, backend, root, c);
        took += t.elapsed();
        assert_eq!((status.as_str(), json.as_str(), sources), (c.status, c.json, c.sources), "{which}, {}: {message}", c.name);
        if c.sources > 0 {
            let sub = c.claims.iter().find(|(k, _)| *k == "sub").map_or("", |(_, v)| v);
            assert_eq!(user, sub, "{which}, {}: IR-USER is the caller's sub", c.name);
        }
    }
    took / CASES.len() as u32
}

#[test]
fn insight_service_builtins_answer_a_call_end_to_end_on_the_interpreter_and_on_the_module() {
    let p = project("widths");
    let root = p.0.to_string_lossy().into_owned();
    // 400 bytes: the module's runtime takes the JSON in its answer area. 40,000: wider than that area, the runner
    // writes the JSON into the receiver where it is.
    for width in [400, 40_000] {
        let (dir, backend) = backend(width);
        let on_interpreter = check(&InterpreterEngine, &backend, &root, "interpreter");
        let (on_module, wasm_engine, caps) = module_engine(&backend);
        assert_eq!(wasm_engine.name(), "wasm");
        assert!(caps.iter().any(|c| c == "insights"), "the module requires insights: {caps:?}");
        let module = check(wasm_engine.as_ref(), &on_module, &root, "module");
        let _ = std::fs::remove_dir_all(&dir);
        println!(
            "T16c: JSON-OUT of {width} bytes, {} calls through SERVICE, the interpreter and the module each equal to the expected answer; per call {:?} on the interpreter, {:?} on the module",
            CASES.len(),
            on_interpreter,
            module
        );
    }
}

/// A receiver too narrow for every row: whole rows are left out (10) on both engines, never half a value.
#[test]
fn an_answer_too_wide_for_its_receiver_leaves_whole_rows_out_on_both_engines() {
    let p = project("narrow");
    let root = p.0.to_string_lossy().into_owned();
    let (dir, backend) = backend(60);
    let (on_module, wasm_engine, _) = module_engine(&backend);
    let c = &CASES[0];
    for (which, engine, b) in [("interpreter", &InterpreterEngine as &dyn Engine, &backend), ("module", wasm_engine.as_ref(), &on_module)] {
        let (status, json, _, _, message) = ask(engine, b, &root, c);
        assert_eq!((status.as_str(), json.as_str()), ("10", r#"{"columns":["channel","revenue"],"rows":[["Web",400.4]]}"#), "{which}");
        assert_eq!(message, "Rows were left out to fit the answer's 60 bytes. Filter or aggregate the query.", "{which}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// T16d: the generated INSIGHT-SERVICE and its exports, in `generated/insights/` as the Build writes them, with the same
/// data programs: the same answers on both engines, the JSON in `INSIGHT-ANSWER`, and a data program that fails named.
#[test]
fn the_generated_insight_service_answers_on_both_engines() {
    use cobolt_codegen::insights::{files, ServiceSettings, SERVICE};
    let p = project("generated");
    let root = p.0.to_string_lossy().into_owned();
    let (dir, _) = backend(400);
    // Only the data programs stay in src/; the service is the Build's.
    std::fs::remove_file(dir.join("src").join("service.cbl")).unwrap();
    std::fs::write(dir.join("exports.toml"), "[contract]\nversion = \"1.0.0\"\n").unwrap();
    // The customers' data program, failing: the region policy needs it, so the call must answer 90 and name it.
    let broken = r#"
IDENTIFICATION DIVISION.
PROGRAM-ID. DS-CUSTMAST.
DATA DIVISION.
LINKAGE SECTION.
01 INSIGHT-REQUEST PIC X(11859).
01 INSIGHT-RESULT.
    05 IS-STATUS          PIC X(2).
    05 IS-MESSAGE         PIC X(256).
PROCEDURE DIVISION USING INSIGHT-REQUEST INSIGHT-RESULT.
MAIN-PARA.
    MOVE "90" TO IS-STATUS
    MOVE "the source is offline" TO IS-MESSAGE
    GOBACK.
"#;
    let settings = ServiceSettings { root: root.clone(), sources: vec!["LEDGER-PG".into(), "CUSTMAST".into()], max_rows: 50_000 };
    let folder = dir.join("generated").join("insights");
    std::fs::create_dir_all(&folder).unwrap();
    for (name, text) in files(&settings).unwrap() {
        std::fs::write(folder.join(name), text).unwrap();
    }
    let backend = Backend::load(&dir).unwrap_or_else(|e| panic!("the Backend does not load the generated service: {e:#?}"));
    assert!(backend.program(SERVICE).is_some(), "INSIGHT-SERVICE is exported from generated/insights/exports.toml");

    let ask = |engine: &dyn Engine, b: &Backend, c: &Case| -> Value {
        let prog = b.program(SERVICE).expect("INSIGHT-SERVICE");
        let mut opts = ExecOptions::plain(Arc::new(AtomicBool::new(false)), Duration::from_millis(2000));
        opts.claims = c.claims.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<HashMap<_, _>>();
        let query = serde_json::json!({
            "IQ-CONTRACT": 3, "IQ-INSIGHT": ID, "IQ-VERSION": "1", "IQ-PAGE": "overview", "IQ-VISUAL": c.visual,
            "IQ-FILTERS-LEN": c.filters.len(), "IQ-FILTERS": c.filters,
        });
        let r = engine.execute(prog, &[query.to_string()], opts).unwrap_or_else(|e| panic!("{}: {e:?}", c.name));
        serde_json::from_str(r.returning.as_deref().expect("the answer is RETURNING")).unwrap()
    };
    let (on_module, wasm_engine, _) = module_engine(&backend);
    let mut took = [Duration::ZERO; 2];
    for (k, (which, engine, b)) in [("interpreter", &InterpreterEngine as &dyn Engine, &backend), ("module", wasm_engine.as_ref(), &on_module)].into_iter().enumerate() {
        for c in CASES {
            let t = Instant::now();
            let a = ask(engine, b, c);
            took[k] += t.elapsed();
            let text = |f: &str| a[f].as_str().unwrap_or_default().trim_end().to_string();
            let len = a["IA-JSON-LEN"].as_u64().or_else(|| a["IA-JSON-LEN"].as_str().and_then(|s| s.trim().parse().ok())).unwrap_or(0) as usize;
            assert_eq!((text("IA-STATUS").as_str(), text("IA-JSON").as_str()), (c.status, c.json), "{which}, {}: {}", c.name, text("IA-MESSAGE"));
            assert_eq!(len, c.json.len(), "{which}, {}", c.name);
            assert_eq!(text("IA-TRUNCATED"), "N", "{which}, {}", c.name);
            // T39b: the statement run stays in the service; the page's answer has no place for it.
            assert!(a.get("IA-STATEMENT").is_none(), "{which}, {}: the answer carries the statement: {a}", c.name);
            assert!(!a.to_string().contains("SELECT") && !a.to_string().contains("ledger"), "{which}, {}: the answer names the query: {a}", c.name);
        }
    }

    // P13: the manifest request, through the same service. No data program runs; a match answers the hash, another
    // manifest is refused with the reason.
    let own = cobolt_insight::version::sha256_hex(BUNDLE_MANIFEST.as_bytes());
    let manifest = |engine: &dyn Engine, b: &Backend, sha: &str| -> Value {
        let record = cobolt_insight::service::manifest_record(ID, 1, sha);
        let prog = b.program(SERVICE).expect("INSIGHT-SERVICE");
        let opts = ExecOptions::plain(Arc::new(AtomicBool::new(false)), Duration::from_millis(2000));
        let filters = format!("{{\"sha256\":\"{sha}\"}}");
        let query = serde_json::json!({
            "IQ-CONTRACT": 3, "IQ-INSIGHT": ID, "IQ-VERSION": "1", "IQ-PAGE": "", "IQ-VISUAL": cobolt_insight::service::MANIFEST_VISUAL,
            "IQ-FILTERS-LEN": filters.len(), "IQ-FILTERS": filters,
        });
        assert!(String::from_utf8_lossy(&record).contains(&format!("{{\"sha256\":\"{sha}\"}}")));
        let r = engine.execute(prog, &[query.to_string()], opts).unwrap_or_else(|e| panic!("the manifest: {e:?}"));
        serde_json::from_str(r.returning.as_deref().expect("the answer is RETURNING")).unwrap()
    };
    for (which, engine, b) in [("interpreter", &InterpreterEngine as &dyn Engine, &backend), ("module", wasm_engine.as_ref(), &on_module)] {
        let a = manifest(engine, b, &own);
        let text = |f: &str| a[f].as_str().unwrap_or_default().trim_end().to_string();
        assert_eq!((text("IA-STATUS").as_str(), text("IA-JSON")), ("00", format!("{{\"columns\":[\"manifest\"],\"rows\":[[\"{own}\"]]}}")), "{which}: {}", text("IA-MESSAGE"));
        let a = manifest(engine, b, &"0".repeat(64));
        let text = |f: &str| a[f].as_str().unwrap_or_default().trim_end().to_string();
        assert_eq!((text("IA-STATUS").as_str(), text("IA-JSON").as_str()), ("90", ""), "{which}");
        assert_eq!(text("IA-MESSAGE"), format!("The manifest.json the web server gave for version 1 of {ID} is not the published one."), "{which}");
    }

    // DS-CUSTMAST fails: North and East need it for the region policy, so both engines answer 90 and name it; every
    // region reads the ledger only, and still answers.
    std::fs::write(dir.join("src").join("ds-custmast.cbl"), broken).unwrap();
    let backend = Backend::load(&dir).unwrap_or_else(|e| panic!("{e:#?}"));
    let (on_module, wasm_engine, _) = module_engine(&backend);
    for (which, engine, b) in [("interpreter", &InterpreterEngine as &dyn Engine, &backend), ("module", wasm_engine.as_ref(), &on_module)] {
        let a = ask(engine, b, &CASES[0]);
        let text = |f: &str| a[f].as_str().unwrap_or_default().trim_end().to_string();
        assert_eq!((text("IA-STATUS").as_str(), text("IA-MESSAGE").as_str(), text("IA-JSON").as_str()), ("90", "DS-CUSTMAST answered 90: the source is offline", ""), "{which}");
        let a = ask(engine, b, &CASES[1]);
        assert_eq!(a["IA-STATUS"].as_str(), Some("00"), "{which}: a statement that needs no customers is not touched: {a}");
    }
    let _ = std::fs::remove_dir_all(&dir);
    println!(
        "T16d: the generated INSIGHT-SERVICE in generated/insights/, {} calls on each engine equal to the expected answers; per call {:?} on the interpreter, {:?} on the module",
        CASES.len(),
        took[0] / CASES.len() as u32,
        took[1] / CASES.len() as u32
    );
}
