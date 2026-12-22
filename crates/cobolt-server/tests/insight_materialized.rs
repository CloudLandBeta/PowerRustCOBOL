// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 118 T19 (R14, AC10): a materialized flow of `examples/PowerInsights`, end to end through the server's exec
//! path, on the interpreter and on the Backend as a module.
//!
//! The example is copied and given `ledger_monthly`, a flow over its SQL ledger refreshed every hour; the generated
//! folder then holds `DS-X-LEDGER-MONTHLY`, the CSV data program of its extract, and INSIGHT-SERVICE dispatches to it.
//! On each engine:
//! - a visual reading the flow is refused (`insight extract not ready`) until the flow is refreshed;
//! - a page may not ask the refresh of a release Backend (`insight refresh refused`);
//! - the Backend's own refresh ([`cobolt_server::refresh::refresh`]) runs the flow over the ledger and writes the
//!   extract, every ledger row of it;
//! - the visual is then answered from the extract, with the numbers the live ledger gives;
//! - and the schedule finds nothing due until the hour is up.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cobolt_insight::extract;
use cobolt_insight::service::{refresh_query, RefreshJob};
use cobolt_server::backend::Backend;
use cobolt_server::engine::{Engine, ExecOptions};
use serde_json::{json, Value};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights");
const ID: &str = "sales-performance-2026";
const FLOW: &str = "ledger_monthly";

const LEDGER_MONTHLY: &str = r#"{
  "format": 1,
  "name": "ledger_monthly",
  "label": "Ledger (monthly)",
  "refresh": { "mode": "materialized", "every_minutes": 60 },
  "nodes": [
    { "id": "ledger", "kind": "source", "source": "LEDGER", "columns": ["month", "channel", "revenue"] },
    { "id": "tagged", "kind": "calculate", "inputs": ["ledger"],
      "columns": [{ "name": "tag", "formula": "IF([channel] = \"Web\", NULL, IF([channel] = \"Retail\", \"\", [channel]))" }] },
    { "id": "out", "kind": "output", "inputs": ["tagged"],
      "fields": [
        { "column": "month", "label": "Month", "role": "dimension" },
        { "column": "channel", "label": "Channel", "role": "dimension" },
        { "column": "revenue", "label": "Revenue", "role": "measure", "agg": "sum", "format": "money" },
        { "column": "tag", "label": "Tag", "role": "dimension" }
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

/// The column visual of the overview, as its page asks for it: no filter.
fn column_visual() -> Value {
    json!({ "IQ-CONTRACT": 3, "IQ-INSIGHT": ID, "IQ-VERSION": "draft", "IQ-PAGE": "overview", "IQ-VISUAL": "v-column", "IQ-FILTERS-LEN": 0, "IQ-FILTERS": "" })
}

/// Rows in an order of their own, to compare two answers whatever order each gave.
fn sorted(a: &Answer) -> Vec<String> {
    let mut rows: Vec<String> = a.json["rows"].as_array().cloned().unwrap_or_default().iter().map(Value::to_string).collect();
    rows.sort();
    rows
}

#[test]
fn a_materialized_flow_is_refreshed_by_the_backend_and_answered_from_its_extract_on_both_engines() {
    let dir: PathBuf = std::env::temp_dir().join(format!("prc-118-t19-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy(Path::new(EXAMPLE), &dir);
    std::fs::create_dir_all(dir.join("insights/flows")).unwrap();
    std::fs::write(dir.join("insights/flows/ledger_monthly.cflow"), LEDGER_MONTHLY).unwrap();
    // The overview's column chart on q-ledger, of its own: the example's page may change.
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

    // The Build's generated folder: the extract's data program, and the service that dispatches to it.
    let written = cobolt_compiler::backend_build::regenerate_insights(&dir).unwrap();
    let names: Vec<String> = written.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert!(names.contains(&"ds-x-ledger-monthly.cbl".to_string()) && names.contains(&"insight-service.cbl".to_string()), "{names:?}");
    let ds = std::fs::read_to_string(dir.join("backend/generated/insights/ds-x-ledger-monthly.cbl")).unwrap();
    assert!(ds.contains("ASSIGN TO \"data/insights/extracts/ledger_monthly.csv\""), "the extract's path, relative to the Backend's folder");
    let service = std::fs::read_to_string(dir.join("backend/generated/insights/insight-service.cbl")).unwrap();
    assert!(service.contains("WHEN \"X-LEDGER-MONTHLY\""), "INSIGHT-SERVICE dispatches to the extract");

    cobolt_forms::assets::set_base(&dir);
    let app = cobolt_compiler::project_manifest_view(&manifest).unwrap().name;
    cobolt_runtime::esql::catalog::install(cobolt_runtime::esql::catalog::SqlCatalog::from_project(&manifest, &app).unwrap());
    let backend = Backend::load(&dir.join("backend")).unwrap_or_else(|e| panic!("{e:#?}"));
    let compiled = cobolt_compiler::backend_module::generate(&backend, &[]).unwrap_or_else(|r| panic!("{r:#?}"));
    let module = cobolt_backend_runner::engine::WasmEngine::start(&compiled.wasm, None, &cobolt_backend_runner::provided()).unwrap();

    // The live answer, from the ledger, before the visual's query reads the flow.
    let live = ask(&cobolt_server::exec::InterpreterEngine, &backend, &column_visual(), true);
    assert_eq!(live.status, "00", "{}", live.message);
    for q in doc["queries"].as_array_mut().unwrap() {
        if q["id"] == "q-ledger" {
            q["text"] = json!("SELECT *\nFROM ledger_monthly");
            q["source"] = json!(FLOW);
        }
    }
    std::fs::write(&cins, serde_json::to_string_pretty(&doc).unwrap()).unwrap();

    let job = RefreshJob { insight: ID.into(), version: "draft".into(), flow: FLOW.into() };
    for (which, engine) in [("interpreter", &cobolt_server::exec::InterpreterEngine as &dyn Engine), ("module", &module as &dyn Engine)] {
        let _ = std::fs::remove_dir_all(dir.join(extract::EXTRACTS_DIR));

        let before = ask(engine, &backend, &column_visual(), true);
        assert_eq!((before.status.as_str(), before.refused.as_slice()), ("90", ["insight extract not ready"].as_slice()), "{which}: {}", before.message);
        assert!(before.message.contains("has not been refreshed yet"), "{which}: {}", before.message);

        // A page's call to a release Backend may not refresh.
        let page = ask(engine, &backend, &refresh_query(ID, "1", FLOW), false);
        assert_eq!((page.status.as_str(), page.refused.as_slice()), ("90", ["insight refresh refused"].as_slice()), "{which}: {}", page.message);
        assert!(!dir.join(extract::csv_path(FLOW)).exists(), "{which}: nothing written");

        // The Backend's own refresh: every ledger row, through LEDGER's data program, into the extract.
        let done = cobolt_server::refresh::refresh(engine, &backend, &job, true, Arc::new(AtomicBool::new(false))).unwrap_or_else(|e| panic!("{which}: {e}"));
        assert_eq!((done.flow.as_str(), done.rows), (FLOW, 36), "{which}");
        let csv = std::fs::read_to_string(dir.join(extract::csv_path(FLOW))).unwrap();
        assert!(csv.starts_with("month,channel,revenue,tag\n"), "{which}: {csv}");
        assert!(csv.contains(",Web,") && csv.lines().any(|l| l.contains(",Web,") && l.ends_with(',')), "{which}: NULL is an empty value: {csv}");
        assert!(csv.lines().any(|l| l.contains(",Retail,") && l.ends_with(",\"\"")), "{which}: an empty text is quoted: {csv}");
        assert_eq!(csv.lines().count(), 37, "{which}");

        // Answered from the extract, by DS-X-LEDGER-MONTHLY: the ledger's numbers.
        let after = ask(engine, &backend, &column_visual(), true);
        assert_eq!(after.status, "00", "{which}: {}", after.message);
        assert_eq!(sorted(&after), sorted(&live), "{which}: the extract answers as the ledger does");

        // NULL and the empty text stay apart through DS-X-LEDGER-MONTHLY: grouped by the tag, Web's rows are NULL's group
        // and Retail's the empty text's.
        let mut by_tag = doc.clone();
        for p in by_tag["pages"].as_array_mut().unwrap() {
            for v in p["visuals"].as_array_mut().unwrap() {
                if v["id"] == "v-column" {
                    v["dim"] = json!("tag");
                }
            }
        }
        std::fs::write(&cins, serde_json::to_string_pretty(&by_tag).unwrap()).unwrap();
        let tagged = ask(engine, &backend, &column_visual(), true);
        std::fs::write(&cins, serde_json::to_string_pretty(&doc).unwrap()).unwrap();
        assert_eq!(tagged.status, "00", "{which}: {}", tagged.message);
        let keys: Vec<Value> = tagged.json["rows"].as_array().unwrap().iter().map(|r| r[0].clone()).collect();
        assert!(keys.contains(&Value::Null) && keys.contains(&json!("")), "{which}: {}", tagged.json);
        assert_eq!(keys.iter().filter(|k| k.is_null()).count(), 1, "{which}: one NULL group: {}", tagged.json);

        // Refreshed just now: nothing is due until the hour is up, though the command may refresh it whenever asked.
        assert!(cobolt_server::refresh::jobs(&dir, true, true).is_empty(), "{which}");
        assert_eq!(cobolt_server::refresh::jobs(&dir, true, false), [job.clone()], "{which}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
