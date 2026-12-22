// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! What the tests of an insight on queries share: the example copied, a call to INSIGHT-SERVICE and its answer. The
//! project folder and the SQL catalog are the process's own, so each such test is a test binary of its own.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cobolt_server::backend::Backend;
use cobolt_server::engine::{Engine, ExecOptions};
use serde_json::Value;

pub const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights");
pub const ID: &str = "sales-performance-2026";

pub const LEDGER_Q: &str = r#"{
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

pub fn copy(src: &Path, dst: &Path) {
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
pub struct Answer {
    pub status: String,
    pub message: String,
    pub json: Value,
    pub refused: Vec<&'static str>,
}

/// `record` sent to INSIGHT-SERVICE as a page's call: a development run's (`drafts`) or a release one's.
pub fn ask(engine: &dyn Engine, backend: &Backend, record: &Value, drafts: bool) -> Answer {
    ask_as(engine, backend, record, drafts, "*")
}

/// [`ask`], by a reader whose `regions` claim is `regions`.
pub fn ask_as(engine: &dyn Engine, backend: &Backend, record: &Value, drafts: bool, regions: &str) -> Answer {
    ask_as_group(engine, backend, record, drafts, regions, "staff")
}

/// [`ask_as`], by a reader in `group`.
pub fn ask_as_group(engine: &dyn Engine, backend: &Backend, record: &Value, drafts: bool, regions: &str, group: &str) -> Answer {
    let prog = backend.program("INSIGHT-SERVICE").expect("INSIGHT-SERVICE is exported");
    let mut opts = ExecOptions::plain(Arc::new(AtomicBool::new(false)), Duration::from_secs(5));
    opts.drafts = drafts;
    opts.claims = [("regions", regions), ("sub", "lee")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    opts.roles = vec![group.into()];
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

/// Rows in an order of their own, to compare two answers whatever order each gave.
pub fn sorted(a: &Answer) -> Vec<String> {
    let mut rows: Vec<String> = a.json["rows"].as_array().cloned().unwrap_or_default().iter().map(Value::to_string).collect();
    rows.sort();
    rows
}
