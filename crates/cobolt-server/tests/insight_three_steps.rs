// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 124 AC1 (R2, R8, R14, R17): an insight in three steps, in a new project with one CSV file and no model. Each
//! step is the call the Studio makes; the chart then answers the CSV's numbers on each engine, and no model exists.

#[allow(dead_code)] // the example's own helpers are not needed here
mod insight_support;

use std::path::PathBuf;

use cobolt_insight::state::Actor;
use cobolt_project_tools::insight_draft::{self as draft, History};
use cobolt_project_tools::insight_source::{add_source, sources_of, Place, Ticked};
use cobolt_project_tools::{insight, insight_flow, HeadlessHost, ProjectRoot};
use cobolt_server::backend::Backend;
use cobolt_server::engine::Engine;
use insight_support::ask;
use serde_json::json;

const STOCK: &str = "month,warehouse,quantity\nFeb,North,7\nJan,North,5\nJan,South,10\nFeb,South,1\n";

#[test]
fn three_steps_from_a_csv_to_a_chart_with_no_model_on_both_engines() {
    let dir: PathBuf = std::env::temp_dir().join(format!("prc-124-ac1-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    cobolt_project_tools::create::create_project(&dir, "Stock").unwrap();
    let root = ProjectRoot::open(&dir).unwrap();
    let mut host = HeadlessHost::new(&dir, "test");
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::write(dir.join("data/stock.csv"), STOCK).unwrap();

    // 1. Data: the CSV, read as it is.
    let csv = "data/stock.csv".to_string();
    let found = sources_of(&root, &Place::Csv(csv.clone()), vec![Ticked { table: csv, ..Ticked::default() }], (',', true), &|_| None, &[]).unwrap();
    add_source(&mut host, &root, &found[0]).unwrap();

    // 2. Queries: one of the data source, used by a new insight.
    let ana = Actor { who: "ana", when: "2026-12-22T10:00:00Z" };
    let id = draft::create(&mut host, &root, "Stock", "Page 1").unwrap();
    assert!(dir.join("backend/exports.toml").exists(), "the first insight gives a Desktop project its Backend");
    let query = insight_flow::create_from_source(&mut host, &root, "stock_q", "Stock", &found[0].name).unwrap();
    assert_eq!(query["analysis"]["problems"], json!([]), "{query}");
    let mut history = History::default();
    draft::use_query(&mut host, &root, &id, &ana, "stock_q", true, &mut history).unwrap();

    // 3. Visuals: a column chart on that query, as a drop writes it.
    let chart = json!([{ "op": "add", "path": "/pages/0/visuals/-", "value": {
        "id": "v-column", "type": "column", "query": "q-stock-q", "title": "Quantity by Month", "dim": "month", "measure": "quantity",
        "layout": { "desktop": { "x": 0, "y": 0, "w": 6, "h": 4 } } } }]);
    draft::apply_patch(&mut host, &root, &id, &ana, draft::Target::Draft, &chart, &mut history).unwrap();
    let checked = insight::validate(&host, &root, &id).unwrap();
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);
    let models = dir.join("insights/models");
    assert!(!models.exists() || std::fs::read_dir(&models).unwrap().next().is_none(), "no model was made");

    cobolt_compiler::backend_build::regenerate_insights(&dir).unwrap();
    cobolt_forms::assets::set_base(&dir);
    let backend = Backend::load(&dir.join("backend")).unwrap_or_else(|e| panic!("{e:#?}"));
    let compiled = cobolt_compiler::backend_module::generate(&backend, &[]).unwrap_or_else(|r| panic!("{r:#?}"));
    let module = cobolt_backend_runner::engine::WasmEngine::start(&compiled.wasm, None, &cobolt_backend_runner::provided()).unwrap();
    let call = json!({ "IQ-CONTRACT": 3, "IQ-INSIGHT": id, "IQ-VERSION": "draft", "IQ-PAGE": "page-1", "IQ-VISUAL": "v-column", "IQ-FILTERS-LEN": 0, "IQ-FILTERS": "" });
    for (which, engine) in [("interpreter", &cobolt_server::exec::InterpreterEngine as &dyn Engine), ("module", &module as &dyn Engine)] {
        let a = ask(engine, &backend, &call, true);
        assert_eq!(a.status, "00", "{which}: {}", a.message);
        assert_eq!(a.json, json!({ "columns": ["month", "quantity"], "rows": [["Jan", 15], ["Feb", 8]] }), "{which}: the CSV's numbers, its months in order");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
