// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 118 AC1 (R1–R8, R16, R20): from an empty insight on the example, *ledger ⋈ customers → Margin % → region and time
//! zone from the country → Output*, each step the call the Studio makes, and a column chart of Margin % by Region that
//! answers the ledger's own numbers on each engine. Then AC3 (R17): the same query with a formula that is wrong.

#[allow(dead_code)] // the example's other queries are not needed here
mod insight_support;

use std::path::{Path, PathBuf};

use cobolt_insight::state::Actor;
use cobolt_project_tools::insight_draft::{self as draft, History};
use cobolt_project_tools::{insight, insight_flow, HeadlessHost, ProjectRoot};
use cobolt_server::backend::Backend;
use cobolt_server::engine::Engine;
use insight_support::{ask, copy, EXAMPLE};
use serde_json::{json, Value};

/// The average of (revenue - cost) / revenue * 100 over `data/ledger.db`, by the region of each customer's country.
const EXPECTED: [(&str, f64); 3] = [("Americas", 39.5), ("Asia", 41.5), ("Europe", 40.5)];

#[test]
fn margin_by_region_from_two_sources_and_the_country_pack_on_both_engines() {
    let dir: PathBuf = std::env::temp_dir().join(format!("prc-118-ac1-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy(Path::new(EXAMPLE), &dir);
    let root = ProjectRoot::open(&dir).unwrap();
    let mut host = HeadlessHost::new(&dir, "test");
    let ana = Actor { who: "ana", when: "2026-12-22T10:00:00Z" };
    let id = draft::create(&mut host, &root, "Margins", "Page 1").unwrap();
    insight_flow::create(&mut host, &root, "margins", "Margins").unwrap();
    let mut history = History::default();

    // One step at a time, as the Studio adds them. The example's customers have a sales region and no country, so the
    // Calculate step also names one for each region.
    let steps = [
        json!({ "id": "ledger", "kind": "source", "source": "LEDGER" }),
        json!({ "id": "customers", "kind": "source", "source": "CUSTMAST" }),
        json!({ "id": "both", "kind": "join", "inputs": ["ledger", "customers"], "how": "inner", "on": [["cust_id", "cust_id"]] }),
        json!({ "id": "calc", "kind": "calculate", "inputs": ["both"], "columns": [
            { "name": "margin_pct", "formula": "IF([revenue] = 0, NULL, ([revenue] - [cost]) / [revenue] * 100)" },
            { "name": "country", "formula": "SWITCH([region], \"East\", \"Japan\", \"North\", \"BRA\", \"South\", \"de\", \"Portugal\")" }] }),
        json!({ "id": "geo", "kind": "enrich", "inputs": ["calc"], "provider": "geo.country", "map": { "country": "country" }, "add": { "world_region": "region_name", "zone": "time_zone" } }),
        json!({ "id": "out", "kind": "output", "inputs": ["geo"], "fields": [
            { "column": "world_region", "label": "Region", "role": "dimension" },
            { "column": "zone", "label": "Time zone", "role": "dimension" },
            { "column": "margin_pct", "label": "Margin %", "role": "measure", "agg": "avg" }] }),
    ];
    let mut said = Value::Null;
    for step in steps {
        said = insight_flow::apply_patch(&mut host, &root, "margins", &json!([{ "op": "add", "path": "/nodes/-", "value": step }]), &mut history).unwrap();
    }
    assert_eq!(said["analysis"]["problems"], json!([]), "{said}");
    draft::use_query(&mut host, &root, &id, &ana, "margins", true, &mut history).unwrap();
    let chart = |visual: &str, dim: &str| {
        json!([{ "op": "add", "path": "/pages/0/visuals/-", "value": {
            "id": visual, "type": "column", "query": "q-margins", "title": dim, "dim": dim, "measure": "margin_pct",
            "layout": { "desktop": { "x": 0, "y": 0, "w": 6, "h": 4 } } } }])
    };
    for (visual, dim) in [("v-region", "world_region"), ("v-zone", "zone")] {
        draft::apply_patch(&mut host, &root, &id, &ana, draft::Target::Draft, &chart(visual, dim), &mut history).unwrap();
    }
    let checked = insight::validate(&host, &root, &id).unwrap();
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);

    cobolt_compiler::backend_build::regenerate_insights(&dir).unwrap();
    let manifest = dir.join("PowerInsights.project.toml");
    cobolt_forms::assets::set_base(&dir);
    let app = cobolt_compiler::project_manifest_view(&manifest).unwrap().name;
    cobolt_runtime::esql::catalog::install(cobolt_runtime::esql::catalog::SqlCatalog::from_project(&manifest, &app).unwrap());
    let backend = Backend::load(&dir.join("backend")).unwrap_or_else(|e| panic!("{e:#?}"));
    let compiled = cobolt_compiler::backend_module::generate(&backend, &[]).unwrap_or_else(|r| panic!("{r:#?}"));
    let module = cobolt_backend_runner::engine::WasmEngine::start(&compiled.wasm, None, &cobolt_backend_runner::provided()).unwrap();
    for (which, engine) in [("interpreter", &cobolt_server::exec::InterpreterEngine as &dyn Engine), ("module", &module as &dyn Engine)] {
        let rows = |visual: &str| {
            let call = json!({ "IQ-CONTRACT": 3, "IQ-INSIGHT": id, "IQ-VERSION": "draft", "IQ-PAGE": "page-1", "IQ-VISUAL": visual, "IQ-FILTERS-LEN": 0, "IQ-FILTERS": "" });
            let a = ask(engine, &backend, &call, true);
            assert_eq!(a.status, "00", "{which}: {}", a.message);
            let number = |v: &Value| v.as_f64().unwrap_or_else(|| v.as_str().unwrap().parse().unwrap());
            let mut rows: Vec<(String, f64)> = a.json["rows"].as_array().unwrap().iter().map(|r| (r[0].as_str().unwrap_or("none").to_string(), number(&r[1]))).collect();
            rows.sort_by(|a, b| a.0.cmp(&b.0));
            rows
        };
        let got = rows("v-region");
        assert_eq!(got.len(), EXPECTED.len(), "{which}: {got:?}");
        for (g, e) in got.iter().zip(EXPECTED) {
            assert!(g.0 == e.0 && (g.1 - e.1).abs() < 0.0001, "{which}: {got:?}");
        }
        let zones: Vec<String> = rows("v-zone").into_iter().map(|r| r.0).collect();
        assert_eq!(zones, ["Asia/Tokyo", "Europe/Berlin", "Europe/Lisbon", "none"], "{which}: Brazil has several, so none is guessed");
    }

    // AC3 (R17): a formula the Studio refuses is refused by the Backend too, when it is written past the Studio.
    let file = dir.join("insights/flows/margins.cflow");
    let text = std::fs::read_to_string(&file).unwrap();
    let wrong = text.replace("[revenue] - [cost]", "[revenue] - [coast]");
    assert_ne!(wrong, text);
    std::fs::write(&file, wrong).unwrap();
    for (which, engine) in [("interpreter", &cobolt_server::exec::InterpreterEngine as &dyn Engine), ("module", &module as &dyn Engine)] {
        let call = json!({ "IQ-CONTRACT": 3, "IQ-INSIGHT": id, "IQ-VERSION": "draft", "IQ-PAGE": "page-1", "IQ-VISUAL": "v-region", "IQ-FILTERS-LEN": 0, "IQ-FILTERS": "" });
        let a = ask(engine, &backend, &call, true);
        assert_ne!(a.status, "00", "{which}");
        assert!(a.message.contains("margins does not check") && a.message.contains("At character 38: There is no column [coast] here."), "{which}: {}", a.message);
        assert!(a.json["rows"].as_array().is_none_or(|r| r.is_empty()), "{which}: {}", a.json);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
