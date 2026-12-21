// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 118 T14 (R5, R8): a prep flow as the Studio's Data mode makes and changes it, on a copy of
//! `examples/PowerInsights`: created and listed, patched step by step with what the engine infers after each change,
//! undone and redone, and a step's rows previewed from the project's own CSV source.
//!
//! ```text
//! cargo test -p cobolt-project-tools --test insight_flows -- --nocapture
//! ```

use std::path::{Path, PathBuf};

use cobolt_insight::version;
use cobolt_project_tools::insight::InsightError;
use cobolt_project_tools::insight_draft::History;
use cobolt_project_tools::insight_flow as flow;
use cobolt_project_tools::{HeadlessHost, ProjectRoot};
use serde_json::json;

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights");

fn project(name: &str) -> (PathBuf, ProjectRoot, HeadlessHost) {
    fn copy(src: &Path, dst: &Path) {
        std::fs::create_dir_all(dst).unwrap();
        for e in std::fs::read_dir(src).unwrap().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if ["dist", "bin", "debug", "temp", "Knowledge Base", "versions", "state.toml"].contains(&n.as_str()) {
                continue;
            }
            let to = dst.join(&n);
            if e.path().is_dir() {
                copy(&e.path(), &to);
            } else {
                std::fs::copy(e.path(), to).unwrap();
            }
        }
    }
    let dir = std::env::temp_dir().join(format!("prc-118-t14-{name}-{}", std::process::id()));
    if dir.exists() {
        version::make_writable(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
    }
    copy(Path::new(EXAMPLE), &dir);
    let root = ProjectRoot::open(&dir).unwrap();
    let host = HeadlessHost::new(&dir, "test");
    (dir, root, host)
}

fn problems(v: &serde_json::Value) -> Vec<String> {
    v["analysis"]["problems"].as_array().unwrap().iter().map(|p| p["text"].as_str().unwrap().to_string()).collect()
}

#[test]
fn a_flow_is_made_step_by_step_undone_and_previewed() {
    let (dir, root, mut host) = project("steps");
    let mut history = History::default();

    // New flow: a blank file under insights/flows/, listed in the manifest. A source's table name is not a flow's.
    let made = flow::create(&mut host, &root, "east_targets", "East targets").unwrap();
    assert_eq!(made["rel"], "insights/flows/east_targets.cflow");
    assert_eq!(made["flow"]["nodes"], json!([]));
    assert!(std::fs::read_to_string(root.manifest()).unwrap().contains("insights/flows/east_targets.cflow"));
    assert!(made["sources"].as_array().unwrap().iter().any(|s| s["name"] == "TARGETS" && s["table"] == "targets"), "the palette lists the sources");
    assert!(flow::create(&mut host, &root, "targets", "").is_err(), "the TARGETS source's table");
    assert!(flow::create(&mut host, &root, "east_targets", "").is_err(), "made already");
    assert!(flow::create(&mut host, &root, "../x", "").is_err());
    let listed = flow::list(&root).unwrap();
    assert_eq!(listed["flows"], json!([{"name": "east_targets", "label": "East targets", "rel": "insights/flows/east_targets.cflow", "problems": 1}]));

    // A source, a filter, a calculation and an Output, one patch each; the engine's view comes back with each.
    let add = |node: serde_json::Value| json!([{"op": "add", "path": "/nodes/-", "value": node}]);
    let v = flow::apply_patch(&mut host, &root, "east_targets", &add(json!({"id": "t", "kind": "source", "source": "TARGETS"})), &mut history).unwrap();
    assert_eq!(v["changed"], true);
    assert_eq!(v["analysis"]["schemas"]["t"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect::<Vec<_>>(), ["region", "month", "target"]);
    flow::apply_patch(&mut host, &root, "east_targets", &add(json!({"id": "east", "kind": "filter", "inputs": ["t"], "formula": "[region] = \"East\" AND [target] > 2500"})), &mut history).unwrap();
    let v = flow::apply_patch(
        &mut host,
        &root,
        "east_targets",
        &add(json!({"id": "k", "kind": "calculate", "inputs": ["east"], "columns": [{"name": "stretch", "formula": "ROUND([target] * 1.1, 2)", "type": "decimal"}]})),
        &mut history,
    )
    .unwrap();
    assert!(problems(&v).iter().any(|p| p.contains("Output")), "only the missing Output is wrong: {:?}", problems(&v));
    let out = json!({"id": "out", "kind": "output", "inputs": ["k"], "fields": [
        {"column": "month", "label": "Month", "role": "dimension"},
        {"column": "target", "label": "Target", "role": "measure", "agg": "sum"},
        {"column": "stretch", "label": "Stretch target", "role": "measure", "agg": "sum"}]});
    let v = flow::apply_patch(&mut host, &root, "east_targets", &add(out), &mut history).unwrap();
    assert!(problems(&v).is_empty(), "{:?}", problems(&v));
    assert_eq!(v["analysis"]["fields"].as_array().unwrap().iter().map(|f| f["label"].as_str().unwrap()).collect::<Vec<_>>(), ["Month", "Target", "Stretch target"]);
    assert_eq!((v["undo"].as_u64(), v["redo"].as_u64()), (Some(4), Some(0)));

    // The same patch again changes nothing; a patch that breaks the file, or renames the flow, is refused whole.
    let same = flow::apply_patch(&mut host, &root, "east_targets", &json!([{"op": "replace", "path": "/label", "value": "East targets"}]), &mut history).unwrap();
    assert_eq!(same["changed"], false);
    let renamed = flow::apply_patch(&mut host, &root, "east_targets", &json!([{"op": "replace", "path": "/name", "value": "west"}]), &mut history);
    assert!(matches!(renamed, Err(InsightError::Invalid(_))), "{renamed:?}");
    let broken = flow::apply_patch(&mut host, &root, "east_targets", &json!([{"op": "add", "path": "/nodes/-", "value": {"id": "x", "kind": "pivot"}}]), &mut history);
    assert!(matches!(broken, Err(InsightError::Invalid(_))), "{broken:?}");

    // The rows of a step, from the CSV's first rows: East above 2,500, and the calculation on each.
    let p = flow::preview(&host, &root, "east_targets", "k").unwrap();
    assert_eq!(p["columns"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect::<Vec<_>>(), ["region", "month", "target", "stretch"]);
    let rows = p["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 4, "{rows:?}");
    assert!(rows.iter().all(|r| r[0] == "East"));
    let first = &rows[0];
    let target: f64 = first[2].as_str().unwrap().parse().unwrap();
    let stretch: f64 = first[3].as_str().unwrap().parse().unwrap();
    assert!((stretch - (target * 1.1 * 100.0).round() / 100.0).abs() < 1e-9, "{first:?}");
    assert_eq!(flow::preview(&host, &root, "east_targets", "t").unwrap()["total"], 24, "the whole sample at the source");
    // T17: every row kept is sorted by a column (numbers by value), then paged; a sort or another page reuses the
    // rows the last read kept, and an offset past the end answers none.
    let page = |offset, sort, desc| flow::preview_page(&host, &root, "east_targets", "t", flow::Page { offset, sort, desc }).unwrap();
    let targets = |p: &serde_json::Value| -> Vec<f64> { p["rows"].as_array().unwrap().iter().map(|r| r[2].as_str().unwrap().parse().unwrap()).collect() };
    let down = page(0, Some(2), true);
    assert_eq!((down["sort"].clone(), down["kept"].clone(), down["offset"].clone()), (json!({"column": 2, "desc": true}), json!(true), json!(0)));
    let all = targets(&down);
    assert_eq!(all.len(), 24);
    assert!(all.windows(2).all(|w| w[0] >= w[1]), "{all:?}");
    let up = targets(&page(0, Some(2), false));
    assert_eq!(up.iter().rev().cloned().collect::<Vec<_>>(), all, "the other way");
    let tail = page(20, Some(2), true);
    assert_eq!((targets(&tail), tail["offset"].clone(), tail["total"].clone()), (all[20..].to_vec(), json!(20), json!(24)));
    let past = page(500, None, false);
    assert_eq!((past["rows"].as_array().unwrap().len(), past["offset"].clone()), (0, json!(24)));
    assert!(down["ms"].is_u64(), "the run's time is answered (AC2)");
    assert!(flow::preview(&host, &root, "east_targets", "nope").is_err());

    // Undo takes the Output away, redo puts it back; a change made elsewhere ends the history and is kept.
    let u = flow::undo(&mut host, &root, "east_targets", &mut history).unwrap();
    assert!(u["flow"]["nodes"].as_array().unwrap().iter().all(|n| n["id"] != "out"));
    assert_eq!((u["undo"].as_u64(), u["redo"].as_u64()), (Some(3), Some(1)));
    let r = flow::redo(&mut host, &root, "east_targets", &mut history).unwrap();
    assert!(r["flow"]["nodes"].as_array().unwrap().iter().any(|n| n["id"] == "out"));
    let file = dir.join("insights/flows/east_targets.cflow");
    let elsewhere = std::fs::read_to_string(&file).unwrap().replace("East targets", "East (edited)");
    std::fs::write(&file, &elsewhere).unwrap();
    assert!(flow::undo(&mut host, &root, "east_targets", &mut history).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), elsewhere, "the other change is kept");
    assert!(flow::undo(&mut host, &root, "east_targets", &mut history).is_err(), "the history is gone");

    version::make_writable(&dir);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_flow_is_enriched_from_the_products_reference_data_and_previewed() {
    let (_dir, root, mut host) = project("enriched");
    let mut history = History::default();
    let made = flow::create(&mut host, &root, "target_markets", "").unwrap();
    let catalogue = made["providers"].as_array().unwrap();
    assert!(catalogue.iter().any(|p| p["name"] == "geo.country" && p["tier"] == 1), "the palette lists the providers");
    let add = |node: serde_json::Value| json!([{"op": "add", "path": "/nodes/-", "value": node}]);
    for node in [
        json!({"id": "t", "kind": "source", "source": "TARGETS"}),
        json!({"id": "k", "kind": "calculate", "inputs": ["t"], "columns": [{"name": "country", "formula": "IF([region] = \"East\", \"Japan\", \"BRA\")"}]}),
        json!({"id": "geo", "kind": "enrich", "inputs": ["k"], "provider": "geo.country", "map": {"country": "country"}, "add": {"iso": "country_code", "money": "currency"}}),
        json!({"id": "out", "kind": "output", "inputs": ["geo"], "fields": [{"column": "region", "label": "Region", "role": "dimension"}, {"column": "money", "label": "Currency", "role": "dimension"}]}),
    ] {
        flow::apply_patch(&mut host, &root, "target_markets", &add(node), &mut history).unwrap();
    }
    let opened = flow::open(&root, "target_markets").unwrap();
    assert!(problems(&opened).is_empty(), "{:?}", problems(&opened));
    let p = flow::preview(&host, &root, "target_markets", "geo").unwrap();
    let cols: Vec<&str> = p["columns"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(cols, ["region", "month", "target", "country", "iso", "money"]);
    for r in p["rows"].as_array().unwrap() {
        let want = if r[0] == "East" { ["JP", "JPY"] } else { ["BR", "BRL"] };
        assert_eq!((r[4].as_str().unwrap(), r[5].as_str().unwrap()), (want[0], want[1]), "{r:?}");
    }
}
