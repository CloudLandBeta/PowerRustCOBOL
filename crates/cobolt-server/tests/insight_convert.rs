// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 118 AC8 (R29, T27): the example's insight, made on its semantic model, moved to queries: every visual of every
//! page answers the numbers it answered on the model, for a reader of every region, a reader of one, a reader without the
//! claim and a group that may not see cost, on each engine.

#[allow(dead_code)] // the example's other queries are not needed here
mod insight_support;

use std::path::{Path, PathBuf};

use cobolt_insight::model::Insight;
use cobolt_insight::state::Actor;
use cobolt_project_tools::insight_draft::{self as draft, History};
use cobolt_project_tools::{insight, insight_convert, HeadlessHost, ProjectRoot};
use cobolt_server::backend::Backend;
use cobolt_server::engine::Engine;
use insight_support::{ask_as_group, copy, sorted, EXAMPLE, ID};
use serde_json::{json, Value};

/// What each visual answers each reader: the status, the restricted fields and the rows, whatever their order.
fn answers(dir: &Path) -> Vec<(String, String, Value, Vec<String>)> {
    let draft = Insight::from_json(&std::fs::read_to_string(dir.join(format!("insights/{ID}/insight.cins"))).unwrap()).unwrap();
    cobolt_compiler::backend_build::regenerate_insights(dir).unwrap();
    let backend = Backend::load(&dir.join("backend")).unwrap_or_else(|e| panic!("{e:#?}"));
    let compiled = cobolt_compiler::backend_module::generate(&backend, &[]).unwrap_or_else(|r| panic!("{r:#?}"));
    let module = cobolt_backend_runner::engine::WasmEngine::start(&compiled.wasm, None, &cobolt_backend_runner::provided()).unwrap();
    let mut out = Vec::new();
    for (which, engine) in [("interpreter", &cobolt_server::exec::InterpreterEngine as &dyn Engine), ("module", &module as &dyn Engine)] {
        for (regions, group) in [("*", "staff"), ("East", "staff"), ("", "staff"), ("*", "analysts-ne")] {
            for page in &draft.pages {
                for v in &page.visuals {
                    let call = json!({ "IQ-CONTRACT": 3, "IQ-INSIGHT": ID, "IQ-VERSION": "draft", "IQ-PAGE": page.id, "IQ-VISUAL": v.id, "IQ-FILTERS-LEN": 0, "IQ-FILTERS": "" });
                    let a = ask_as_group(engine, &backend, &call, true, regions, group);
                    out.push((format!("{which}, {regions}/{group}, {}: {}", v.id, a.message), a.status.clone(), a.json["restricted"].clone(), sorted(&a)));
                }
            }
        }
    }
    out
}

#[test]
fn the_examples_insight_answers_the_same_on_queries_as_on_its_model() {
    let dir: PathBuf = std::env::temp_dir().join(format!("prc-118-ac8-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy(Path::new(EXAMPLE), &dir);
    let manifest = dir.join("PowerInsights.project.toml");
    cobolt_forms::assets::set_base(&dir);
    let app = cobolt_compiler::project_manifest_view(&manifest).unwrap().name;
    cobolt_runtime::esql::catalog::install(cobolt_runtime::esql::catalog::SqlCatalog::from_project(&manifest, &app).unwrap());
    let root = ProjectRoot::open(&dir).unwrap();
    let mut host = HeadlessHost::new(&dir, "test");
    let ana = Actor { who: "ana", when: "2026-12-22T10:00:00Z" };
    let file = dir.join(format!("insights/{ID}/insight.cins"));
    let text = std::fs::read_to_string(&file).unwrap();

    let on_the_model = answers(&dir);
    assert!(on_the_model.iter().any(|a| a.1 == "00" && a.3.len() > 1), "the example answers: {on_the_model:#?}");

    // What cannot convert refuses the whole insight, and writes nothing.
    let flows = dir.join("insights/flows");
    let bad = text.replacen("LEDGER-PG", "Odd", 1).replacen("l.margin, l.orders\\nFROM   ledger AS l\"", "l.margin, l.orders\\nFROM   ledger AS l WHERE l.revenue = 'much'\"", 1);
    assert_ne!(bad, text);
    std::fs::write(&file, &bad).unwrap();
    let mut history = History::default();
    let e = insight_convert::to_queries(&mut host, &root, ID, &ana, &mut history).err().expect("refused").to_string();
    assert!(e.contains("The insight stays on its model") && e.contains("Odd: Its filter compares revenue to much"), "{e}");
    assert!(std::fs::read_to_string(&file).unwrap() == bad && !flows.exists(), "nothing was written");
    std::fs::write(&file, &text).unwrap();

    let done = insight_convert::to_queries(&mut host, &root, ID, &ana, &mut history).unwrap();
    assert!(!done.made.is_empty());
    assert_eq!(std::fs::read_to_string(dir.join(format!("insights/{ID}/{}", insight_convert::BACKUP))).unwrap(), text, "the draft as it was is kept");
    let now: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert!(now.get("model").is_none());
    let before: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(now["pages"], before["pages"], "its visuals stay as they are");
    let checked = insight::validate(&host, &root, ID).unwrap();
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);
    assert!(dir.join("insights/models/sales.csem").exists(), "the model stays");

    let on_queries = answers(&dir);
    assert_eq!(on_queries.len(), on_the_model.len());
    for (m, q) in on_the_model.iter().zip(&on_queries) {
        assert_eq!((&m.1, &m.2, &m.3), (&q.1, &q.2, &q.3), "\non the model: {}\non queries: {}", m.0, q.0);
    }

    // Once only; undo brings the model back.
    let e = insight_convert::to_queries(&mut host, &root, ID, &ana, &mut history).err().expect("nothing left").to_string();
    assert!(e.contains("reads queries already"), "{e}");
    let back = draft::undo(&mut host, &root, ID, &ana, &mut history).unwrap();
    assert_eq!(back.opened.insight["model"], before["model"]);
    let _ = std::fs::remove_dir_all(&dir);
}
