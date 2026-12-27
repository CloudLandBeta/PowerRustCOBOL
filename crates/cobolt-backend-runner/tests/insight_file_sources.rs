// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T18 (R1, R9, R12): the generated data programs of an indexed source, `DS-CUSTMAST`, and of two CSV sources,
//! `DS-TICKETS` and `DS-TARGETS`, read their files for the generated INSIGHT-SERVICE, with the same answers on the
//! interpreter and on the Backend module.
//!
//! - CUSTMAST is read with `COBOL::"PARTIQL"`; a text filter, the row policy's regions among them, is a parameter of
//!   its SELECT. A backslash in a value reaches the answer as it is (T17a).
//! - TICKETS has a header in its own order and case, a byte-order mark, CRLF line ends, quoted values holding the
//!   delimiter, a doubled quote and a line break, an empty number (NULL), a blank line and a short line.
//! - TARGETS, without a header and separated by `;`, holds a tab inside a value.
//! - A file that is not there, and a header without a field's column, answer 90 in the data source's words, never the
//!   file's path.
//!
//! ```text
//! cargo test -p cobolt-backend-runner --test insight_file_sources -- --nocapture
//! ```

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cobolt_backend_runner::payload::{self, Package};
use cobolt_codegen::insights::{csv_data_program, data_program_file, files, indexed_data_program, ServiceSettings, SERVICE};
use cobolt_indexed::IndexedDefinition;
use cobolt_insight::model::{Column, ColumnType, DataSource};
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
const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../cobolt-insight/tests/fixtures/");

/// The tickets: a byte-order mark, the header's own order and case, an extra column, CRLF, quoted values, an empty
/// number, a blank line and a short line.
const TICKETS: &[u8] = b"\xEF\xBB\xBFmonth,Cust_ID,csat_score,channel,extra\r\n\
Mar,C1,4.5,Web,x\r\n\
Mar,C2,,\"Retail, outlet\",y\r\n\
Apr,C1,3.25,\"Phone \"\"hotline\"\"\",z\r\n\
Apr,C3,5,\"Two\nlines\",w\r\n\
\r\n\
May,C4\r\n";

/// The targets: no header, `;` between values, a tab inside a region.
const TARGETS: &[u8] = b"East;Mar;1000.50\nWe\tst;Apr;2000\nEast;Apr;1500\n";

struct Project(PathBuf);
impl Drop for Project {
    fn drop(&mut self) {
        make_writable(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fixture(name: &str) -> DataSource {
    DataSource::from_toml(&std::fs::read_to_string(format!("{FIX}{name}.cdsrc")).unwrap()).unwrap()
}

/// The data sources as this test's files are: their paths in `dir`, TARGETS without a header and separated by `;`, and
/// the customer master's balance as a column, so a visual over customers alone has a measure.
fn sources(dir: &Path) -> (DataSource, DataSource, DataSource) {
    let mut custmast = fixture("CUSTMAST");
    custmast.table.columns.push(Column { name: "balance".into(), from: Some("CM-BALANCE".into()), kind: ColumnType::Decimal, length: None, declared: None, index: None, hidden: false, sensitivity: None });
    let mut tickets = fixture("TICKETS");
    tickets.path = Some(dir.join("tickets.csv").to_string_lossy().into_owned());
    let mut targets = fixture("TARGETS");
    targets.path = Some(dir.join("targets.csv").to_string_lossy().into_owned());
    targets.header = Some(false);
    targets.delimiter = Some(";".into());
    (custmast, tickets, targets)
}

/// The sample insight, published as version 1 with these data sources.
fn project(custmast: &DataSource, tickets: &DataSource, targets: &DataSource) -> Project {
    let root = std::env::temp_dir().join(format!("prc-insight-files-{}", std::process::id()));
    if root.exists() {
        make_writable(&root);
        std::fs::remove_dir_all(&root).unwrap();
    }
    let read = |n: &str| std::fs::read(format!("{FIX}{n}")).unwrap();
    let mut files = vec![("insight.cins".to_string(), insight()), ("model.csem".to_string(), read("sales.csem"))];
    files.push(("datasources/LEDGER-PG.cdsrc".to_string(), read("LEDGER-PG.cdsrc")));
    for ds in [custmast, tickets, targets] {
        files.push((format!("datasources/{}.cdsrc", ds.name), ds.to_toml().into_bytes()));
    }
    let info = VersionInfo {
        format: 1,
        insight: ID.into(),
        number: 1,
        label: "v1".into(),
        notes: String::new(),
        author: "lee".into(),
        time: "2026-12-10T12:00:00Z".into(),
        draft_hash: "sha256:00".into(),
        player: "2.1.0".into(),
        contract: 3,
    };
    publish_snapshot(&root.join("insights").join(ID).join("versions"), &info, &files).unwrap();
    Project(root)
}

/// A visual of this test: a table over one of its tables alone, as `(id, query, dim, dim2, measure, sort)`.
type Shape = (&'static str, &'static str, &'static str, Option<&'static str>, &'static str, &'static str);

/// The visuals the cases ask for. Since T39b a page names a visual and the Backend builds its statement, so each shape
/// of statement a case needs is a visual of the version.
const VISUALS: &[Shape] = &[
    ("v-customers", "q-customers", "region", Some("segment"), "balance", "natural"),
    ("v-tickets", "q-tickets", "month", Some("channel"), "csat", "natural"),
    ("v-ticket-months", "q-tickets", "month", None, "csat", "natural"),
    ("v-ticket-channels", "q-tickets", "channel", None, "csat", "natural"),
    ("v-targets", "q-targets", "region", None, "target", "asc"),
];

/// The sample insight with [`VISUALS`] and a query over each of this test's tables alone.
fn insight() -> Vec<u8> {
    let mut cins: Value = serde_json::from_str(&std::fs::read_to_string(format!("{FIX}sales-performance-2026.cins")).unwrap()).unwrap();
    let visuals = cins["pages"][0]["visuals"].as_array_mut().unwrap();
    let donut = visuals.iter().find(|v| v["id"] == "v-donut").unwrap().clone();
    for (id, query, dim, dim2, measure, sort) in VISUALS {
        let mut v = donut.clone();
        let o = v.as_object_mut().unwrap();
        for k in ["dim2", "measure2", "measure3"] {
            o.remove(k);
        }
        o.insert("id".into(), (*id).into());
        o.insert("type".into(), "table".into());
        o.insert("query".into(), (*query).into());
        o.insert("dim".into(), (*dim).into());
        if let Some(d) = dim2 {
            o.insert("dim2".into(), (*d).into());
        }
        o.insert("measure".into(), (*measure).into());
        o.insert("sort".into(), (*sort).into());
        visuals.push(v);
    }
    let queries = [
        ("customers", "SELECT c.region, c.segment, c.balance FROM customers AS c"),
        ("tickets", "SELECT t.month, t.channel, t.csat FROM tickets AS t"),
        ("targets", "SELECT g.region, g.month, g.target FROM targets AS g"),
    ];
    let list = cins["queries"].as_array_mut().unwrap();
    for (table, text) in queries {
        list.push(serde_json::json!({ "id": format!("q-{table}"), "lang": "sql", "name": table, "source": table, "text": text }));
    }
    serde_json::to_vec_pretty(&cins).unwrap()
}

/// Write the Build's `generated/insights/` with the three data programs, and load the Backend.
fn load(dir: &Path, root: &str, custmast: (&DataSource, &IndexedDefinition), tickets: &DataSource, targets: &DataSource) -> Backend {
    let settings = ServiceSettings { root: root.into(), sources: vec!["CUSTMAST".into(), "TICKETS".into(), "TARGETS".into()], max_rows: 3 };
    let folder = dir.join("generated").join("insights");
    std::fs::create_dir_all(&folder).unwrap();
    for (name, text) in files(&settings).unwrap() {
        std::fs::write(folder.join(name), text).unwrap();
    }
    std::fs::write(folder.join(data_program_file(&custmast.0.name)), indexed_data_program(custmast.0, custmast.1).unwrap()).unwrap();
    for ds in [tickets, targets] {
        std::fs::write(folder.join(data_program_file(&ds.name)), csv_data_program(ds).unwrap()).unwrap();
    }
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

/// Ask for `visual` with the slicers `filters` (JSON), as `regions`.
fn ask(engine: &dyn Engine, b: &Backend, visual: &str, filters: &str, regions: &str) -> Value {
    let prog = b.program(SERVICE).expect("INSIGHT-SERVICE");
    let mut opts = ExecOptions::plain(Arc::new(AtomicBool::new(false)), Duration::from_millis(5000));
    opts.claims = [("regions", regions), ("sub", "lee")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<HashMap<_, _>>();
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
    regions: &'static str,
    json: &'static str,
}

const CASES: &[Case] = &[
    // The customer master in key order, grouped as it was read; a backslash stays in its value.
    Case {
        name: "every customer",
        visual: "v-customers",
        filters: r#"{"slicers":[{"field":"segment","values":["Retail","Small\\Biz"]}]}"#,
        regions: "*",
        json: r#"{"columns":["region","segment","balance"],"rows":[["East","Retail",12.5],["West","Small\\Biz",12.5],["North","Retail",12.5]]}"#,
    },
    // The row policy's regions are a filter like any other: pushed into the SELECT as a parameter.
    Case {
        name: "the row policy",
        visual: "v-customers",
        filters: "",
        regions: "East",
        json: r#"{"columns":["region","segment","balance"],"rows":[["East","Retail",12.5],["East","Enterprise",12.5]]}"#,
    },
    // Every filter pushed; the service's limit (3 rows) cuts the grouped answer.
    Case {
        name: "the limit after a pushed filter",
        visual: "v-customers",
        filters: r#"{"slicers":[{"field":"region","values":["East","West","North"]}]}"#,
        regions: "*",
        json: r#"{"columns":["region","segment","balance"],"rows":[["East","Retail",12.5],["West","Small\\Biz",12.5],["East","Enterprise",12.5]]}"#,
    },
    // A text filter applied in the CSV program; a doubled quote and a line break inside quotes; a CRLF ends a line.
    Case {
        name: "quoted values",
        visual: "v-tickets",
        filters: r#"{"slicers":[{"field":"month","values":["Apr"]}]}"#,
        regions: "*",
        json: r#"{"columns":["month","channel","csat"],"rows":[["Apr","Phone \"hotline\"",3.25],["Apr","Two\nlines",5]]}"#,
    },
    // An empty number is NULL, and AVG leaves it out; the blank line is skipped.
    Case {
        name: "an empty number",
        visual: "v-ticket-months",
        filters: "",
        regions: "*",
        json: r#"{"columns":["month","csat"],"rows":[["Mar",4.5],["Apr",4.125],["May",null]]}"#,
    },
    // A short line's missing values are NULL, text or not.
    Case {
        name: "a short line",
        visual: "v-tickets",
        filters: r#"{"slicers":[{"field":"month","values":["May"]}]}"#,
        regions: "*",
        json: r#"{"columns":["month","channel","csat"],"rows":[["May",null,null]]}"#,
    },
    // A numeric filter stays with the runner, the value typed by its field.
    Case {
        name: "a numeric filter",
        visual: "v-ticket-months",
        filters: r#"{"slicers":[{"field":"csat","values":["5"]}]}"#,
        regions: "*",
        json: r#"{"columns":["month","csat"],"rows":[["Apr",5]]}"#,
    },
    // A delimiter inside quotes is a value's.
    Case {
        name: "a delimiter in a value",
        visual: "v-ticket-channels",
        filters: r#"{"slicers":[{"field":"channel","values":["Retail, outlet"]}]}"#,
        regions: "*",
        json: r#"{"columns":["channel","csat"],"rows":[["Retail, outlet",null]]}"#,
    },
    // No header: the columns in the .cdsrc's order; a tab in a value is escaped on the way and back in the answer.
    Case {
        name: "no header",
        visual: "v-targets",
        filters: r#"{"slicers":[{"field":"month","values":["Apr"]}]}"#,
        regions: "*",
        json: r#"{"columns":["region","target"],"rows":[["East",1500],["We\tst",2000]]}"#,
    },
];

#[test]
fn generated_indexed_and_csv_data_programs_answer_on_both_engines() {
    let started = Instant::now();
    let data = std::env::temp_dir().join(format!("prc-insight-files-data-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("tickets.csv"), TICKETS).unwrap();
    std::fs::write(data.join("targets.csv"), TARGETS).unwrap();
    let cidx = custmast_cidx(&data);
    let (custmast, tickets, targets) = sources(&data);
    let p = project(&custmast, &tickets, &targets);
    let root = p.0.to_string_lossy().into_owned();
    let setup_text = setup(&cidx, "SETUP");
    let dir = backend_dir("insight-file-sources", "[contract]\nversion = \"1.0.0\"\n\n[[export]]\nprogram = \"SETUP\"\n", &[("setup.cbl", setup_text.as_str())]);

    let backend = load(&dir, &root, (&custmast, &cidx), &tickets, &targets);
    let made = InterpreterEngine
        .execute(backend.program("SETUP").expect("SETUP"), &[], ExecOptions::plain(Arc::new(AtomicBool::new(false)), Duration::from_secs(5)))
        .unwrap_or_else(|e| panic!("the customer master is not made: {e:?}"));
    assert_eq!(made.returning.as_deref().map(|s| s.trim_matches(|c| c == '"' || c == ' ')), Some("00"), "the customer master is made: {made:?}");

    let (on_module, wasm_engine) = module_engine(&backend);
    let mut took = [Duration::ZERO; 2];
    for (k, (which, engine, b)) in [("interpreter", &InterpreterEngine as &dyn Engine, &backend), ("module", wasm_engine.as_ref(), &on_module)].into_iter().enumerate() {
        for c in CASES {
            let t = Instant::now();
            let a = ask(engine, b, c.visual, c.filters, c.regions);
            took[k] += t.elapsed();
            assert_eq!((text(&a, "IA-STATUS").as_str(), text(&a, "IA-JSON").as_str()), ("00", c.json), "{which}, {}: {}", c.name, text(&a, "IA-MESSAGE"));
        }
    }

    // A file that is not there, for each kind, and a header without a field's column: 90 in the data source's words.
    let mut gone_tickets = tickets.clone();
    gone_tickets.path = Some(data.join("gone.csv").to_string_lossy().into_owned());
    let mut gone_cidx = cidx.clone();
    gone_cidx.assign_path = data.join("gone.dat").to_string_lossy().into_owned();
    for (cm, tk, visual, message) in [
        (&cidx, &gone_tickets, "v-ticket-months", "DS-TICKETS answered 90: The data source TICKETS could not be read (file status 35)."),
        (&gone_cidx, &tickets, "v-customers", "DS-CUSTMAST answered 90: The data source CUSTMAST could not be read (file status 35)."),
    ] {
        let backend = load(&dir, &root, (&custmast, cm), tk, &targets);
        let (on_module, wasm_engine) = module_engine(&backend);
        for (which, engine, b) in [("interpreter", &InterpreterEngine as &dyn Engine, &backend), ("module", wasm_engine.as_ref(), &on_module)] {
            let a = ask(engine, b, visual, "", "*");
            let said = text(&a, "IA-MESSAGE");
            assert_eq!(text(&a, "IA-STATUS"), "90", "{which}, {visual}: {said}");
            assert_eq!(said, message, "{which}, {visual}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&data);
    println!(
        "T18: DS-CUSTMAST (PartiQL over its indexed file) and DS-TICKETS and DS-TARGETS (CSV) generated from their .cdsrc: {} calls on each engine equal to the expected answers, per call {:?} on the interpreter and {:?} on the module; a missing file answers 90 in the source's words ({} ms)",
        CASES.len(),
        took[0] / CASES.len() as u32,
        took[1] / CASES.len() as u32,
        started.elapsed().as_millis()
    );
}
