// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 124 T7 (R10–R12, R16, AC2): the insight's *Region* filter, on a query that joins the ledger and the customers. On each
//! engine the filter lists the regions its reader may see, and choosing one narrows the chart on that query and leaves
//! the chart on another query as it was.

mod insight_support;

use std::path::{Path, PathBuf};

use cobolt_server::backend::Backend;
use cobolt_server::engine::Engine;
use insight_support::*;
use serde_json::{json, Value};

/// The ledger with its customers' regions, each reader's own by the `regions` claim.
const SALES_Q: &str = r#"{
  "format": 1,
  "name": "sales_q",
  "label": "Sales by region",
  "nodes": [
    { "id": "ledger", "kind": "source", "source": "LEDGER" },
    { "id": "customers", "kind": "source", "source": "CUSTMAST" },
    { "id": "both", "kind": "join", "inputs": ["ledger", "customers"], "how": "inner", "on": [["cust_id", "cust_id"]] },
    { "id": "out", "kind": "output", "inputs": ["both"],
      "fields": [
        { "column": "month", "label": "Month", "role": "dimension" },
        { "column": "region", "label": "Region", "role": "dimension" },
        { "column": "revenue", "label": "Revenue", "role": "measure", "agg": "sum", "format": "money" }
      ],
      "row_policies": [{ "field": "region", "claim": "regions", "all_rows": "*" }] }
  ]
}
"#;

#[test]
fn a_region_filter_narrows_the_charts_on_its_query_only_on_both_engines() {
    use cobolt_insight::flow::{Curated, Flow};
    use cobolt_insight::formula::EvalContext;
    use cobolt_insight::model::{DataSource, Insight};
    use cobolt_insight::player::PlayerDoc;

    let dir: PathBuf = std::env::temp_dir().join(format!("prc-124-t7-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy(Path::new(EXAMPLE), &dir);
    std::fs::create_dir_all(dir.join("insights/flows")).unwrap();
    std::fs::write(dir.join("insights/flows/ledger_q.cflow"), LEDGER_Q).unwrap();
    std::fs::write(dir.join("insights/flows/sales_q.cflow"), SALES_Q).unwrap();
    let place = json!({ "desktop": { "x": 0, "y": 0, "w": 6, "h": 4 } });
    let chart = |id: &str, query: &str| json!({ "id": id, "type": "column", "query": query, "title": id, "dim": "month", "measure": "revenue", "layout": place });
    let doc = json!({ "format": 1, "id": ID, "name": "Sales",
        "pages": [{ "id": "overview", "name": "Overview", "visuals": [chart("v-sales", "q-sales"), chart("v-ledger", "q-ledger")] }],
        "queries": [
            { "id": "q-sales", "name": "Sales", "source": "sales_q", "lang": "sql", "text": "SELECT *\nFROM sales_q" },
            { "id": "q-ledger", "name": "Ledger", "source": "ledger_q", "lang": "sql", "text": "SELECT *\nFROM ledger_q" }],
        "filters": [{ "id": "f-region", "field": "region", "label": "Region", "kind": "values" }, { "id": "f-rev", "field": "revenue", "label": "Revenue", "kind": "range" }] });
    std::fs::write(dir.join(format!("insights/{ID}/insight.cins")), serde_json::to_string_pretty(&doc).unwrap()).unwrap();
    cobolt_compiler::backend_build::regenerate_insights(&dir).unwrap();

    // The page's document, as Publish freezes it: what each visual sends is the player's own.
    let sources: Vec<DataSource> = ["LEDGER", "CUSTMAST"].iter().map(|n| DataSource::from_toml(&std::fs::read_to_string(dir.join(format!("insights/datasources/{n}.cdsrc"))).unwrap()).unwrap()).collect();
    let (curated, broken) = Curated::all([LEDGER_Q, SALES_Q].iter().map(|t| Flow::from_json(t).unwrap()).collect(), &sources, &cobolt_insight::enrich::Providers::with_tables(Vec::new()));
    assert!(broken.is_empty(), "{broken:?}");
    let catalog = cobolt_insight::fields::Catalog::new(&sources, None).unwrap().with_curated(&curated, EvalContext::now()).unwrap();
    let insight = Insight::from_json(&doc.to_string()).unwrap();
    let issues = cobolt_insight::validate::validate(&insight, &catalog);
    assert!(issues.is_empty(), "{issues:?}");
    let player = PlayerDoc::freeze(&insight, &catalog).unwrap();
    let page = player.page("overview").unwrap().clone();
    let [region, revenue] = [&player.insight.filters[0], &player.insight.filters[1]];
    let record = |visual: usize, slicers: &[cobolt_insight::cross::Slicer]| {
        let v = &page.visuals[visual];
        player.query_record(&page, v, "draft", &player.filters(v, slicers, &[]).0)
    };
    let choose = |r: &str| player.slicer(region, &[r.to_string()], None, None).into_iter().collect::<Vec<_>>();

    let manifest = dir.join("PowerInsights.project.toml");
    cobolt_forms::assets::set_base(&dir);
    let app = cobolt_compiler::project_manifest_view(&manifest).unwrap().name;
    cobolt_runtime::esql::catalog::install(cobolt_runtime::esql::catalog::SqlCatalog::from_project(&manifest, &app).unwrap());
    let backend = Backend::load(&dir.join("backend")).unwrap_or_else(|e| panic!("{e:#?}"));
    let compiled = cobolt_compiler::backend_module::generate(&backend, &[]).unwrap_or_else(|r| panic!("{r:#?}"));
    let module = cobolt_backend_runner::engine::WasmEngine::start(&compiled.wasm, None, &cobolt_backend_runner::provided()).unwrap();
    let total = |a: &Answer| -> f64 { a.json["rows"].as_array().unwrap().iter().map(|r| r[1].as_f64().unwrap_or_else(|| r[1].as_str().unwrap().parse().unwrap())).sum() };

    for (which, engine) in [("interpreter", &cobolt_server::exec::InterpreterEngine as &dyn Engine), ("module", &module as &dyn Engine)] {
        let ok = |record: &Value, regions: &str| {
            let a = ask_as(engine, &backend, record, true, regions);
            assert_eq!(a.status, "00", "{which}: {}", a.message);
            a
        };
        // What the filter lists: every region for who reads them all, and one for the reader of one.
        let lists = player.values_records(region, "draft");
        assert_eq!(lists.len(), 1, "one query has a region");
        let regions: Vec<String> = ok(&lists[0], "*").json["rows"].as_array().unwrap().iter().map(|r| r[0].as_str().unwrap().trim_end().to_string()).collect();
        assert!(regions.len() > 1, "{which}: {regions:?}");
        assert_eq!(ok(&lists[0], &regions[0]).json["rows"].as_array().unwrap().len(), 1, "{which}: under the reader's policy");

        // What a range offers: the lowest and the highest, in one row, under the reader's policy too.
        let ends = |regions: &str| -> Vec<f64> {
            let a = ok(&player.values_records(revenue, "draft")[0], regions);
            let rows = a.json["rows"].as_array().unwrap();
            assert_eq!(rows.len(), 1, "{which}: {rows:?}");
            rows[0].as_array().unwrap().iter().map(|v| v.as_f64().unwrap_or_else(|| v.as_str().unwrap().trim().parse().unwrap())).collect()
        };
        let (all, one) = (ends("*"), ends(&regions[0]));
        assert!(all.len() == 2 && all[0] < all[1] && one[0] >= all[0] && one[1] <= all[1], "{which}: {all:?} {one:?}");

        // Choosing each region in turn narrows the first chart; together they are the whole. The second is unchanged.
        let (sales, ledger) = (ok(&record(0, &[]), "*"), ok(&record(1, &[]), "*"));
        let mut parts = 0.0;
        for r in &regions {
            let chosen = choose(r);
            let narrowed = ok(&record(0, &chosen), "*");
            assert!(total(&narrowed) < total(&sales), "{which}: {r}");
            parts += total(&narrowed);
            assert_eq!(record(1, &chosen), record(1, &[]), "the page sends the second chart nothing of the region");
            assert_eq!(sorted(&ok(&record(1, &chosen), "*")), sorted(&ledger), "{which}");
        }
        assert!((parts - total(&sales)).abs() < 0.01, "{which}: {parts} of {}", total(&sales));

        // A range on the ledger's amounts reaches both charts, since both queries have it.
        let high: Vec<_> = player.slicer(revenue, &[], Some("1"), None).into_iter().collect();
        assert!(total(&ok(&record(0, &high), "*")) <= total(&sales), "{which}");
        assert_ne!(record(1, &high), record(1, &[]));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
