// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 124 T1 (R17–R19, AC4, AC5): an insight on no semantic model, end to end through the server's exec path, on
//! the interpreter and on the Backend as a module.
//!
//! The example is copied and given `ledger_q`, a live query (prep flow) over its SQL ledger. Its insight loses its
//! model, and its `q-ledger` reads `ledger_q`. On each engine:
//! - the column chart on `q-ledger` answers what it answered on the model, the flow's Output giving the roles;
//! - the line chart, whose query still reads the raw ledger, is refused (`insight statement refused`), and says to
//!   read the table through a query.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cobolt_server::backend::Backend;
use cobolt_server::engine::{Engine, ExecOptions};
use serde_json::{json, Value};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights");
const ID: &str = "sales-performance-2026";

const LEDGER_Q: &str = r#"{
  "format": 1,
  "name": "ledger_q",
  "label": "Ledger",
  "nodes": [
    { "id": "ledger", "kind": "source", "source": "LEDGER", "columns": ["month", "channel", "revenue"] },
    { "id": "out", "kind": "output", "inputs": ["ledger"],
      "fields": [
        { "column": "month", "label": "Month", "role": "dimension" },
        { "column": "channel", "label": "Channel", "role": "dimension" },
        { "column": "revenue", "label": "Revenue", "role": "measure", "agg": "sum", "format": "money" }
      ] }
  ]
}
"#;

fn copy(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if ["bin", "debug", "temp", "dist"].contains(&name.as_str()) || name.ends_with(".lck") {
            continue;
        }
        if e.path().is_dir() {
            copy(&e.path(), &dst.join(&name));
        } else {
            std::fs::copy(e.path(), dst.join(&name)).unwrap();
        }
    }
}

/// What one call answered, and the notes of the refusals the runtime reported.
struct Answer {
    status: String,
    message: String,
    json: Value,
    refused: Vec<&'static str>,
}

/// `record` sent to INSIGHT-SERVICE as a page's call: a development run's (`drafts`) or a release one's.
fn ask(engine: &dyn Engine, backend: &Backend, record: &Value, drafts: bool) -> Answer {
    let prog = backend.program("INSIGHT-SERVICE").expect("INSIGHT-SERVICE is exported");
    let mut opts = ExecOptions::plain(Arc::new(AtomicBool::new(false)), Duration::from_secs(5));
    opts.drafts = drafts;
    opts.claims = [("regions", "*"), ("sub", "lee")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    opts.roles = vec!["staff".into()];
    let refused = Arc::new(Mutex::new(Vec::new()));
    let seen = refused.clone();
    opts.refused = Some(Box::new(move |_code, note, _about| seen.lock().unwrap().push(note)));
    let r = engine.execute(prog, &[record.to_string()], opts).unwrap_or_else(|e| panic!("{e:?}"));
    let a: Value = serde_json::from_str(r.returning.as_deref().unwrap()).unwrap();
    let text = |f: &str| a[f].as_str().unwrap_or_default().trim_end().to_string();
    let json = if text("IA-JSON").is_empty() { Value::Null } else { serde_json::from_str(&text("IA-JSON")).unwrap() };
    let refused = refused.lock().unwrap().clone();
    Answer { status: text("IA-STATUS"), message: text("IA-MESSAGE"), json, refused }
}

/// A visual of the overview, as its page asks for it: no filter.
fn visual(id: &str) -> Value {
    json!({ "IQ-CONTRACT": 3, "IQ-INSIGHT": ID, "IQ-VERSION": "draft", "IQ-PAGE": "overview", "IQ-VISUAL": id, "IQ-FILTERS-LEN": 0, "IQ-FILTERS": "" })
}

/// Rows in an order of their own, to compare two answers whatever order each gave.
fn sorted(a: &Answer) -> Vec<String> {
    let mut rows: Vec<String> = a.json["rows"].as_array().cloned().unwrap_or_default().iter().map(Value::to_string).collect();
    rows.sort();
    rows
}

#[test]
fn an_insight_without_a_model_reads_queries_and_refuses_raw_tables_on_both_engines() {
    let dir: PathBuf = std::env::temp_dir().join(format!("prc-124-t1-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy(Path::new(EXAMPLE), &dir);
    std::fs::create_dir_all(dir.join("insights/flows")).unwrap();
    std::fs::write(dir.join("insights/flows/ledger_q.cflow"), LEDGER_Q).unwrap();
    let manifest = dir.join("PowerInsights.project.toml");
    cobolt_compiler::backend_build::regenerate_insights(&dir).unwrap();

    cobolt_forms::assets::set_base(&dir);
    let app = cobolt_compiler::project_manifest_view(&manifest).unwrap().name;
    cobolt_runtime::esql::catalog::install(cobolt_runtime::esql::catalog::SqlCatalog::from_project(&manifest, &app).unwrap());
    let backend = Backend::load(&dir.join("backend")).unwrap_or_else(|e| panic!("{e:#?}"));
    let compiled = cobolt_compiler::backend_module::generate(&backend, &[]).unwrap_or_else(|r| panic!("{r:#?}"));
    let module = cobolt_backend_runner::engine::WasmEngine::start(&compiled.wasm, None, &cobolt_backend_runner::provided()).unwrap();

    // On the model, as the example ships.
    let on_model = ask(&cobolt_server::exec::InterpreterEngine, &backend, &visual("v-column"), true);
    assert_eq!(on_model.status, "00", "{}", on_model.message);

    // No model; q-ledger reads the query.
    let cins = dir.join(format!("insights/{ID}/insight.cins"));
    let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(&cins).unwrap()).unwrap();
    doc.as_object_mut().unwrap().remove("model");
    for q in doc["queries"].as_array_mut().unwrap() {
        if q["id"] == "q-ledger" {
            q["text"] = json!("SELECT *\nFROM ledger_q");
            q["source"] = json!("ledger_q");
        }
    }
    std::fs::write(&cins, serde_json::to_string_pretty(&doc).unwrap()).unwrap();

    for (which, engine) in [("interpreter", &cobolt_server::exec::InterpreterEngine as &dyn Engine), ("module", &module as &dyn Engine)] {
        let column = ask(engine, &backend, &visual("v-column"), true);
        assert_eq!(column.status, "00", "{which}: {}", column.message);
        assert_eq!(sorted(&column), sorted(&on_model), "{which}: the query answers what the model did");

        let line = ask(engine, &backend, &visual("v-line"), true);
        assert_ne!(line.status, "00", "{which}: a raw table is refused");
        assert!(line.message.contains("reads the table") && line.message.contains("through a query"), "{which}: {}", line.message);
        assert_eq!(line.refused, vec![cobolt_insight::service::refusal::STATEMENT], "{which}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
