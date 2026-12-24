// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 M9 (T68): a COBOL program as a data source, in a new project. The program is the Developer's Guide's own
//! (chapter 27), written before the project has an insight. It is listed, previewed and added as the IDE's window does,
//! and a chart then answers its rows on each engine.

#[allow(dead_code)] // the example's own helpers are not needed here
mod insight_support;

use std::path::PathBuf;

use cobolt_insight::model::{ColumnType, DataSource, SourceKind};
use cobolt_insight::state::Actor;
use cobolt_project_tools::insight_draft::{self as draft, History};
use cobolt_project_tools::insight_source::{self as src, Place, Ticked};
use cobolt_project_tools::{insight, insight_flow, HeadlessHost, ProjectRoot};
use cobolt_server::backend::Backend;
use cobolt_server::engine::Engine;
use insight_support::ask;
use serde_json::json;

const INVOICES: &str = "ACME      000012550 000\nACME      000100000 045\nBOLTS     000020025 012\nCOGS      000000500 000\n";

/// The Guide's program, as it prints it.
fn guide_program() -> String {
    let guide = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/developers-guide-en.md")).unwrap();
    let from = guide.find("**A COBOL program as a data source.**").expect("the Guide's section");
    let body = &guide[from..][guide[from..].find("```cobol\n").unwrap() + 9..];
    body[..body.find("```").unwrap()].to_string()
}

fn none(_: &str) -> Option<String> {
    None
}

#[test]
fn a_cobol_program_is_a_data_source_on_both_engines() {
    let dir: PathBuf = std::env::temp_dir().join(format!("prc-117-m9-program-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    cobolt_project_tools::create::create_project(&dir, "Receivables").unwrap();
    let root = ProjectRoot::open(&dir).unwrap();
    let mut host = HeadlessHost::new(&dir, "test");
    let programs = dir.join("backend/src");
    std::fs::create_dir_all(&programs).unwrap();
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::write(dir.join("data/invoices.txt"), INVOICES).unwrap();
    assert_eq!(src::program_names(&dir), (vec![], vec![]), "a project with no data program lists none");

    // The program copies the contract before the project has an insight: the copybooks are written for it. A program
    // that is not a data program is not offered.
    std::fs::write(programs.join("receivables.cbl"), guide_program()).unwrap();
    std::fs::write(programs.join("plain.cbl"), "       IDENTIFICATION DIVISION.\n       PROGRAM-ID. PLAIN.\n      *> Says INSIGHT, takes nothing.\n       PROCEDURE DIVISION.\n       MAIN-PARA.\n           GOBACK.\n").unwrap();
    assert_eq!(src::program_names(&dir), (vec!["RECEIVABLES".to_string()], vec![]));
    let folder = dir.join("backend/generated/insights");
    let mut made: Vec<String> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    made.sort();
    assert_eq!(made, ["INSIGHT-REQUEST.cpy", "INSIGHT-RESULT.cpy"]);

    // Its records are its tables; the one that describes a row, with its first rows.
    let place = Place::Program("RECEIVABLES".into());
    assert_eq!(place.tables(&root, &none).unwrap(), ["INVOICE-LINE", "RECEIVABLE"]);
    let look = src::read_table(&root, &place, "RECEIVABLE", (',', true), &none).unwrap();
    let columns: Vec<_> = look.picks.iter().map(|p| (p.found.name.as_str(), p.found.from.as_str(), p.found.kind, p.found.length)).collect();
    assert_eq!(
        columns,
        [("customer", "RECEIVABLE-CUSTOMER", ColumnType::Text, Some(10)), ("age", "RECEIVABLE-AGE", ColumnType::Text, Some(12)), ("amount", "RECEIVABLE-AMOUNT", ColumnType::Decimal, None)]
    );
    assert_eq!(look.preview.rows, [["ACME", "Not due", "125.50"], ["ACME", "Over 30 days", "1000.00"], ["BOLTS", "1 to 30 days", "200.25"], ["COGS", "Not due", "5.00"]]);
    let two = src::program_rows(&root, "RECEIVABLES", &look.picks.iter().map(|p| p.found.clone()).collect::<Vec<_>>(), 2, &none).unwrap();
    assert_eq!(two.rows.len(), 2, "stopped once it has the rows it was asked for");

    // A record the program never hands back in the asked order says so, and so does its own refusal.
    let wrong = src::read_table(&root, &place, "INVOICE-LINE", (',', true), &none).unwrap();
    assert!(wrong.preview.rows.iter().flatten().all(String::is_empty), "fields the program does not know are left empty: {:?}", wrong.preview);
    std::fs::rename(dir.join("data/invoices.txt"), dir.join("data/away.txt")).unwrap();
    let refused = src::read_table(&root, &place, "RECEIVABLE", (',', true), &none).unwrap_err();
    assert_eq!(refused, "the program RECEIVABLES: it answered 90: The invoices cannot be read.");
    std::fs::rename(dir.join("data/away.txt"), dir.join("data/invoices.txt")).unwrap();

    // Added, a renamed field included: the program is not touched.
    let mut picks = look.picks;
    picks[1].found.name = "lateness".into();
    let found = src::sources_of(&root, &place, vec![Ticked { table: "RECEIVABLE".into(), picks: Some(picks), logical: None }], (',', true), &none, &[]).unwrap();
    assert_eq!((found[0].name.as_str(), found[0].table.name.as_str(), found[0].kind), ("RECEIVABLES", "receivables", SourceKind::Program));
    assert!(place.read_by(&found[0], "RECEIVABLE") && !place.read_by(&found[0], "INVOICE-LINE"));
    let added = src::add_source(&mut host, &root, &found[0]).unwrap();
    assert_eq!(DataSource::from_toml(&std::fs::read_to_string(dir.join(&added.rel)).unwrap()).unwrap(), found[0]);

    // A chart on a query of it, as the Studio makes them.
    let ana = Actor { who: "ana", when: "2026-12-24T10:00:00Z" };
    let id = draft::create(&mut host, &root, "Receivables", "Page 1").unwrap();
    let query = insight_flow::create_from_source(&mut host, &root, "receivables_q", "Receivables", "RECEIVABLES").unwrap();
    assert_eq!(query["analysis"]["problems"], json!([]), "{query}");
    let mut history = History::default();
    draft::use_query(&mut host, &root, &id, &ana, "receivables_q", true, &mut history).unwrap();
    let chart = json!([{ "op": "add", "path": "/pages/0/visuals/-", "value": {
        "id": "v-column", "type": "column", "query": "q-receivables-q", "title": "Amount by Lateness", "dim": "lateness", "measure": "amount",
        "layout": { "desktop": { "x": 0, "y": 0, "w": 6, "h": 4 } } } }]);
    draft::apply_patch(&mut host, &root, &id, &ana, draft::Target::Draft, &chart, &mut history).unwrap();
    let checked = insight::validate(&host, &root, &id).unwrap();
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);

    cobolt_compiler::backend_build::regenerate_insights(&dir).unwrap();
    cobolt_forms::assets::set_base(&dir);
    let backend = Backend::load(&dir.join("backend")).unwrap_or_else(|e| panic!("{e:#?}"));
    let compiled = cobolt_compiler::backend_module::generate(&backend, &[]).unwrap_or_else(|r| panic!("{r:#?}"));
    let module = cobolt_backend_runner::engine::WasmEngine::start(&compiled.wasm, None, &cobolt_backend_runner::provided()).unwrap();
    let call = |filters: &str| json!({ "IQ-CONTRACT": 3, "IQ-INSIGHT": id, "IQ-VERSION": "draft", "IQ-PAGE": "page-1", "IQ-VISUAL": "v-column", "IQ-FILTERS-LEN": filters.len(), "IQ-FILTERS": filters });
    let engines = [("interpreter", &cobolt_server::exec::InterpreterEngine as &dyn Engine), ("module", &module as &dyn Engine)];
    for (which, engine) in engines {
        let a = ask(engine, &backend, &call(""), true);
        assert_eq!(a.status, "00", "{which}: {}", a.message);
        let mut rows: Vec<String> = a.json["rows"].as_array().unwrap().iter().map(|r| r.to_string()).collect();
        rows.sort();
        assert_eq!(rows, [r#"["1 to 30 days",200.25]"#, r#"["Not due",130.5]"#, r#"["Over 30 days",1000]"#], "{which}");
        // A filter the program ignores is applied by the Backend.
        let a = ask(engine, &backend, &call(r#"{"slicers":[{"field":"lateness","values":["Not due"]}]}"#), true);
        assert_eq!((a.status.as_str(), &a.json["rows"]), ("00", &json!([["Not due", 130.5]])), "{which}: {}", a.message);
    }

    // A row with a value too few is refused, never read into the next column.
    let short = guide_program().replace("                   STRING X\"09\" INTO ROW-TEXT WITH POINTER ROW-POINTER\n", "                   CONTINUE\n");
    assert_ne!(short, guide_program());
    std::fs::write(programs.join("receivables.cbl"), short).unwrap();
    let refused = src::read_table(&root, &place, "RECEIVABLE", (',', true), &none).unwrap_err();
    assert!(refused.contains("a row of 1 values for the 3 fields"), "{refused}");

    // The program gone: the Build says which source needs it.
    std::fs::remove_file(programs.join("receivables.cbl")).unwrap();
    let gone = cobolt_compiler::backend_build::regenerate_insights(&dir).unwrap_err().to_string();
    assert!(gone.contains("the data source RECEIVABLES reads the program RECEIVABLES, and backend/src has no program"), "{gone}");
    let _ = std::fs::remove_dir_all(&dir);
}
