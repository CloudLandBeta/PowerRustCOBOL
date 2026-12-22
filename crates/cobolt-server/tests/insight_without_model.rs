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
mod insight_support;

use std::path::{Path, PathBuf};

use cobolt_server::backend::Backend;
use cobolt_server::engine::Engine;
use insight_support::*;
use serde_json::{json, Value};

/// A visual of the overview, as its page asks for it: no filter.
fn visual(id: &str) -> Value {
    json!({ "IQ-CONTRACT": 3, "IQ-INSIGHT": ID, "IQ-VERSION": "draft", "IQ-PAGE": "overview", "IQ-VISUAL": id, "IQ-FILTERS-LEN": 0, "IQ-FILTERS": "" })
}

#[test]
fn an_insight_without_a_model_reads_queries_and_refuses_raw_tables_on_both_engines() {
    let dir: PathBuf = std::env::temp_dir().join(format!("prc-124-t1-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy(Path::new(EXAMPLE), &dir);
    std::fs::create_dir_all(dir.join("insights/flows")).unwrap();
    std::fs::write(dir.join("insights/flows/ledger_q.cflow"), LEDGER_Q).unwrap();
    // A column chart of its own on the ledger, whatever visuals the example has.
    let cins = dir.join(format!("insights/{ID}/insight.cins"));
    let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(&cins).unwrap()).unwrap();
    let queries = doc["queries"].as_array_mut().unwrap();
    queries.retain(|q| q["id"] != "q-ledger");
    queries.push(json!({ "id": "q-ledger", "name": "Ledger", "source": "LEDGER", "lang": "sql", "text": "SELECT *\nFROM ledger" }));
    let visuals = doc["pages"][0]["visuals"].as_array_mut().unwrap();
    visuals.retain(|v| v["query"] != "q-ledger");
    visuals.push(json!({ "id": "v-column", "type": "column", "query": "q-ledger", "title": "Revenue by Month", "dim": "month", "measure": "revenue",
        "layout": { "desktop": { "x": 0, "y": 40, "w": 6, "h": 4 } } }));
    std::fs::write(&cins, serde_json::to_string_pretty(&doc).unwrap()).unwrap();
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
