// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T20: `examples/PowerInsights` answered end to end through the server's exec path.
//!
//! The example is copied, regenerated as a Build regenerates it (`backend/generated/insights/`), anchored at its folder
//! as `rcrun backend run` anchors it (plan P5), and its SQL connection installed as `rcrun` installs it. Then every visual
//! of the sample insight asks as its page asks (`INSIGHT-QUERY` contract 3: the visual and the filters that reach it, as
//! values; the Backend builds the statement, T39b), one visual is cross-filtered by another's selection, the model's row
//! and column policies are applied to callers who differ, and each refused form answers 90 with a `refused` record — on
//! the interpreter and on the Backend as a module, which must agree. No answer carries a statement.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cobolt_insight::cross::{CrossFilter, FilterValues, Selection, SlicerValues};
use cobolt_insight::fields::{query_fields, Catalog};
use cobolt_insight::model::{DataSource, Insight, SemanticModel, Visual};
use cobolt_insight::player::PlayerDoc;
use cobolt_insight::sql::Literal;
use cobolt_server::backend::Backend;
use cobolt_server::engine::{Engine, ExecOptions};
use serde_json::{json, Value};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights");
const ID: &str = "sales-performance-2026";
const SERVICE: &str = "INSIGHT-SERVICE";

/// The example, copied without what a run leaves behind.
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

/// Who asks: their `regions` claim and the roles the server resolved for them.
struct Caller {
    regions: &'static str,
    roles: &'static [&'static str],
}

const EVERYONE: Caller = Caller { regions: "*", roles: &["staff"] };

/// What one call answered, and the refusals the runtime reported for it.
struct Answer {
    status: String,
    message: String,
    json: Value,
    refused: Vec<(u32, &'static str)>,
    /// The whole `RETURNING` group, as the page receives it.
    whole: String,
}

/// Call `INSIGHT-SERVICE` with `record`, an `INSIGHT-QUERY`, as `who`, on a development run's Backend (which serves the
/// draft, as `rcrun backend run` does).
fn ask(engine: &dyn Engine, backend: &Backend, record: &Value, who: &Caller) -> Answer {
    ask_as(engine, backend, record, who, true)
}

/// [`ask`], on a development run's Backend (`drafts`) or a release one.
fn ask_as(engine: &dyn Engine, backend: &Backend, record: &Value, who: &Caller, drafts: bool) -> Answer {
    let visual = record["IQ-VISUAL"].as_str().unwrap_or_default();
    let prog = backend.program(SERVICE).expect("INSIGHT-SERVICE is exported");
    let mut opts = ExecOptions::plain(Arc::new(AtomicBool::new(false)), Duration::from_secs(5));
    opts.drafts = drafts;
    opts.claims = [("regions", who.regions), ("sub", "lee")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<HashMap<_, _>>();
    opts.roles = who.roles.iter().map(|r| r.to_string()).collect();
    let refused = Arc::new(Mutex::new(Vec::new()));
    let seen = refused.clone();
    opts.refused = Some(Box::new(move |code, note, _about| seen.lock().unwrap().push((code, note))));
    let r = engine.execute(prog, &[record.to_string()], opts).unwrap_or_else(|e| panic!("{visual}: {e:?}"));
    let a: Value = serde_json::from_str(r.returning.as_deref().expect("the answer is RETURNING")).unwrap();
    let text = |f: &str| a[f].as_str().unwrap_or_default().trim_end().to_string();
    let json = if text("IA-JSON").is_empty() { Value::Null } else { serde_json::from_str(&text("IA-JSON")).unwrap_or_else(|e| panic!("{visual}: {e}: {}", text("IA-JSON"))) };
    let refused = refused.lock().unwrap().clone();
    let whole = r.returning.clone().unwrap_or_default();
    Answer { status: text("IA-STATUS"), message: text("IA-MESSAGE"), json, refused, whole }
}

fn rows(a: &Answer) -> Vec<Value> {
    a.json["rows"].as_array().cloned().unwrap_or_default()
}

/// The column `name` of every row.
fn column(a: &Answer, name: &str) -> Vec<Value> {
    let i = a.json["columns"].as_array().unwrap().iter().position(|c| c == name).unwrap_or_else(|| panic!("no column {name}: {}", a.json));
    rows(a).iter().map(|r| r[i].clone()).collect()
}

#[test]
fn the_power_insights_example_is_answered_end_to_end_on_both_engines() {
    let started = Instant::now();
    let dir: PathBuf = std::env::temp_dir().join(format!("prc-117-t20-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy(Path::new(EXAMPLE), &dir);
    let manifest = dir.join("PowerInsights.project.toml");

    // As a Build and `rcrun backend run` prepare it: the generated folder, the anchor, the SQL connection.
    let written = cobolt_compiler::backend_build::regenerate_insights(&dir).unwrap();
    assert!(written.is_empty(), "the example's generated folder is current: {written:?}");
    cobolt_forms::assets::set_base(&dir);
    let app = cobolt_compiler::project_manifest_view(&manifest).unwrap().name;
    cobolt_runtime::esql::catalog::install(cobolt_runtime::esql::catalog::SqlCatalog::from_project(&manifest, &app).unwrap());
    let backend = Backend::load(&dir.join("backend")).unwrap_or_else(|e| panic!("the example's Backend does not load: {e:#?}"));
    let compiled = cobolt_compiler::backend_module::generate(&backend, &[]).unwrap_or_else(|r| panic!("the generator refuses the example's Backend: {r:#?}"));
    let module = cobolt_backend_runner::engine::WasmEngine::start(&compiled.wasm, None, &cobolt_backend_runner::provided()).unwrap_or_else(|e| panic!("the runner refuses the module: {e}"));

    // What the page sends, built from the draft by the player's document, as the insight part builds it (T21).
    let read = |rel: &str| std::fs::read_to_string(dir.join(rel)).unwrap();
    let insight = Insight::from_json(&read(&format!("insights/{ID}/insight.cins"))).unwrap();
    let model = SemanticModel::from_toml(&read("insights/models/sales.csem")).unwrap();
    let sources: Vec<DataSource> = ["LEDGER", "CUSTMAST", "TICKETS", "TARGETS"].iter().map(|n| DataSource::from_toml(&read(&format!("insights/datasources/{n}.cdsrc"))).unwrap()).collect();
    let catalog = Catalog::new(&sources, Some(&model)).unwrap();
    let doc = PlayerDoc::freeze(&insight, &catalog).unwrap();
    let query = |id: &str| insight.queries.iter().find(|q| q.id == id).unwrap();
    let page_of = |v: &Visual| doc.insight.pages.iter().find(|p| p.visuals.iter().any(|w| w.id == v.id)).unwrap();
    // What a visual sends of the session's selection: the filters that reach it, as values.
    let sent = |v: &Visual, cross: &[CrossFilter]| -> FilterValues { doc.filters(v, &[], cross).0 };
    let visuals: Vec<&Visual> = doc.insight.pages.iter().flat_map(|p| p.visuals.iter()).collect();
    let visual = |id: &str| *visuals.iter().find(|v| v.id == id).unwrap();
    // The record the part sends; a visual the insight has not is sent as the donut's page would name it.
    let record = |id: &str, version: &str, filters: &FilterValues| -> Value {
        match visuals.iter().find(|v| v.id == id) {
            Some(v) => doc.query_record(page_of(v), v, version, filters),
            None => {
                let mut r = doc.query_record(page_of(visual("v-donut")), visual("v-donut"), version, filters);
                r["IQ-VISUAL"] = json!(id);
                r
            }
        }
    };

    let mut report: Vec<String> = Vec::new();
    let mut answers: Vec<Vec<Value>> = Vec::new();
    let mut took = [Duration::ZERO; 2];
    let mut calls = 0u32;
    for (k, (which, engine)) in [("interpreter", &cobolt_server::exec::InterpreterEngine as &dyn Engine), ("module", &module as &dyn Engine)].into_iter().enumerate() {
        let mut ours: Vec<Value> = Vec::new();
        let mut timed_record = |visual: &str, record: &Value, who: &Caller| -> Answer {
            let t = Instant::now();
            let a = ask(engine, &backend, record, who);
            // T39b: nothing with a statement reaches the page, answered or refused.
            assert!(!a.whole.contains("STATEMENT") && !a.whole.contains("SELECT ") && !a.whole.contains("FROM "), "{which}, {visual}: the answer carries a statement: {}", a.whole);
            took[k] += t.elapsed();
            if k == 0 {
                calls += 1;
            }
            ours.push(json!([visual, a.status, a.json]));
            a
        };
        let mut timed = |visual: &str, version: &str, filters: &FilterValues, who: &Caller| -> Answer { timed_record(visual, &record(visual, version, filters), who) };
        let none = FilterValues::default();

        // Every visual of the draft, as its page asks for it.
        for v in &visuals {
            let a = timed(&v.id, "draft", &none, &EVERYONE);
            assert_eq!(a.status, "00", "{which}, {}: {}", v.id, a.message);
            assert!(!rows(&a).is_empty(), "{which}, {}: rows", v.id);
            assert!(a.refused.is_empty(), "{which}, {}: nothing refused", v.id);
            if k == 0 {
                report.push(format!("  {:<10} {:<8} {:>3} rows", v.id, format!("{:?}", v.kind).to_lowercase(), rows(&a).len()));
            }
        }
        // The four sources joined: revenue against target, over the 36 ledger rows.
        let kpi = timed("v-kpi-rev", "draft", &none, &EVERYONE);
        assert_eq!(column(&kpi, "revenue"), [json!(72225)], "{which}: {}", kpi.json);

        // Cross-filter: Web selected in the donut narrows the bar on the same query, never the donut itself.
        let donut = visual("v-donut");
        let channel = query_fields(query(&donut.query), &catalog).unwrap().into_iter().find(|f| f.name == "channel").unwrap();
        let cross = [CrossFilter { visual: donut.id.clone(), title: donut.title.clone(), query: donut.query.clone(), selection: Selection::point(&channel, Literal::Text("Web".into())) }];
        let table = timed("v-table", "draft", &sent(visual("v-table"), &cross), &EVERYONE);
        assert_eq!(table.status, "00", "{which}: {}", table.message);
        assert_eq!(column(&table, "channel"), [json!("Web")], "{which}: only Web: {}", table.json);
        assert!(sent(donut, &cross).is_empty(), "the selecting visual sends no selection of its own");
        let whole = timed("v-donut", "draft", &sent(donut, &cross), &EVERYONE);
        assert_eq!(rows(&whole).len(), 3, "{which}: the selecting visual keeps its data");

        // The row policy: East sees its two customers only; the column policy: analysts-ne sees no margin.
        let east = timed("v-col", "draft", &none, &Caller { regions: "East", roles: &["staff"] });
        assert_eq!(east.status, "00", "{which}: {}", east.message);
        assert!(column(&east, "region").iter().all(|r| r == "East"), "{which}: {}", east.json);
        let analysts = timed("v-table", "draft", &none, &Caller { regions: "*", roles: &["staff", "analysts-ne"] });
        assert!(column(&analysts, "margin").iter().all(Value::is_null), "{which}: no margin for analysts-ne: {}", analysts.json);
        let nobody = timed("v-col", "draft", &none, &Caller { regions: "", roles: &[] });
        assert_eq!(nobody.status, "20", "{which}: no regions claim, no rows: {}", nobody.message);

        // Refused: each answers 90 and the runtime reports it.
        let slicer = |field: &str| FilterValues { slicers: vec![SlicerValues { field: field.into(), values: vec!["x".into()], ..Default::default() }], ..FilterValues::default() };
        let raw = |contract: u32, filters: &str| -> Value {
            let mut r = record("v-donut", "draft", &none);
            r["IQ-CONTRACT"] = json!(contract);
            r["IQ-FILTERS"] = json!(filters);
            r["IQ-FILTERS-LEN"] = json!(filters.len());
            r
        };
        for (name, visual, r) in [
            ("a field no query has", "v-donut", record("v-donut", "draft", &slicer("nowhere"))),
            ("a selection in a visual the page has not", "v-donut", raw(3, r#"{"selections":[{"visual":"v-gone","field":"channel","values":["Web"]}]}"#)),
            ("a statement in place of the filters", "v-donut", raw(3, r#"{"statement":"SELECT c.region FROM customers AS c"}"#)),
            ("a contract-2 statement", "v-donut", raw(2, "SELECT c.region FROM customers AS c")),
            ("a visual the page has not", "v-gone", record("v-gone", "draft", &none)),
            ("a version never published", "v-donut", record("v-donut", "7", &none)),
        ] {
            let version = r["IQ-VERSION"].as_str().unwrap_or_default().to_string();
            let a = timed_record(visual, &r, &EVERYONE);
            assert_eq!(a.status, "90", "{which}, {name}: {}", a.message);
            assert!(a.json.is_null(), "{which}, {name}: no rows");
            assert_eq!(a.refused.len(), 1, "{which}, {name}: one refused record");
            assert_eq!(a.refused[0].0, 90, "{which}, {name}");
            if version == "7" {
                assert_eq!(a.message, format!("{ID} has no version 7."), "{which}");
            }
            if k == 0 {
                report.push(format!("  refused ({name}): 90, \"{}\" [{}]", a.message, a.refused[0].1));
            }
        }
        // A release Backend serves published versions only (spec 117 §8.3, T58): the draft is refused, and reported.
        let released = ask_as(engine, &backend, &record("v-donut", "draft", &none), &EVERYONE, false);
        assert_eq!((released.status.as_str(), released.json.is_null()), ("90", true), "{which}: {}", released.message);
        assert_eq!(released.message, format!("{ID} is asked for its draft; this Backend serves published versions only."), "{which}");

        // Shared with a group (§13), it is that group's: whoever is not in it is told so and nothing else, not even that
        // there is no such version. A development run has no list.
        let list = cobolt_insight::sharing::file_of(&dir, ID);
        cobolt_insight::sharing::update(&list, |s| Ok((s.add(cobolt_insight::sharing::Member::group("board")?)?, ()))).unwrap();
        let board = Caller { regions: "*", roles: &["board"] };
        let page = json!({ "sha256": "0".repeat(64) }).to_string();
        let mut manifest = record("v-donut", "7", &none);
        manifest["IQ-PAGE"] = json!("");
        manifest["IQ-VISUAL"] = json!(cobolt_insight::service::MANIFEST_VISUAL);
        manifest["IQ-FILTERS"] = json!(page);
        manifest["IQ-FILTERS-LEN"] = json!(page.len());
        for asked in [record("v-donut", "7", &none), manifest] {
            let others = ask_as(engine, &backend, &asked, &EVERYONE, false);
            assert_eq!((others.status.as_str(), others.message.as_str(), &others.refused), ("90", format!("{ID} is not shared with you.").as_str(), &vec![(90, cobolt_insight::service::refusal::SHARING)]), "{which}");
            assert_eq!(ask_as(engine, &backend, &asked, &board, false).refused, vec![(90, cobolt_insight::service::refusal::VERSION)], "{which}: past the list");
        }
        assert_eq!(ask(engine, &backend, &record("v-donut", "draft", &none), &EVERYONE).status, "00", "{which}");
        std::fs::remove_file(&list).unwrap();
        assert_eq!(released.refused, vec![(90, cobolt_insight::service::refusal::VERSION)], "{which}");
        if k == 0 {
            report.push(format!("  refused (the draft, asked of a release Backend): 90, \"{}\" [{}]", released.message, released.refused[0].1));
        }
        answers.push(ours);
    }
    assert_eq!(answers[0], answers[1], "the interpreter and the module answer alike");
    let _ = std::fs::remove_dir_all(&dir);
    println!(
        "T20: examples/PowerInsights through cobolt-server's exec path, {calls} calls on each engine, the same answers on both\n{}\n  per call: {:?} on the interpreter, {:?} on the module ({} ms in all)",
        report.join("\n"),
        took[0] / calls,
        took[1] / calls,
        started.elapsed().as_millis()
    );
}
