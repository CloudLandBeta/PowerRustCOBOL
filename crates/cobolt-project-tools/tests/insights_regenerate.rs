// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T19: Regenerate brings `backend/generated/insights/` in line with the project — INSIGHT-SERVICE, its
//! copybooks and a data program per data source while the project has an insight, nothing once it has none — and
//! never touches `backend/src` or a file it did not write.

use std::path::{Path, PathBuf};

use cobolt_project_tools::{HeadlessHost, ProjectHost, ProjectTools};
use serde_json::{json, Value};

#[path = "../../cobolt-backend-runner/tests/support/insight_custmast.rs"]
#[allow(dead_code)]
mod custmast;

const PROJECT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/check_project");
const INSIGHT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../cobolt-insight/tests/fixtures/");

fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap().flatten() {
        let to = dst.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), to).unwrap();
        }
    }
}

fn call(tools: &mut ProjectTools<impl ProjectHost>, name: &str, args: Value) -> Result<Value, String> {
    tools.call(name, &args)
}

/// The names in the reply's `key`, as project paths.
fn listed(v: &Value, key: &str) -> Vec<String> {
    v[key].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// The folder's files and their text, by name.
fn folder(dir: &Path) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| (e.file_name().to_string_lossy().into_owned(), std::fs::read_to_string(e.path()).unwrap()))
        .collect();
    out.sort();
    out
}

#[test]
fn regenerate_writes_the_insights_folder_from_the_project_and_removes_it_with_the_last_insight() {
    let dir: PathBuf = std::env::temp_dir().join(format!("prc-117-t19-regenerate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy_dir(Path::new(PROJECT), &dir);
    let generated = dir.join("backend/generated/insights");
    let mut tools = ProjectTools::new(HeadlessHost::new(&dir, "test"));

    // No insight: no folder.
    let v = call(&mut tools, "regenerate", json!({})).unwrap();
    assert!(!generated.exists(), "a project with no insights gets no folder: {v}");

    // An insight on three kinds of data source: SQL, an indexed file through its .cidx, and CSV.
    std::fs::create_dir_all(dir.join("insights/datasources")).unwrap();
    std::fs::create_dir_all(dir.join("indexed")).unwrap();
    std::fs::create_dir_all(dir.join("backend/src")).unwrap();
    std::fs::write(dir.join("backend/src/mine.cbl"), "       IDENTIFICATION DIVISION.\n       PROGRAM-ID. MINE.\n").unwrap();
    cobolt_indexed::save_indexed(dir.join("indexed/custmast.cidx"), &custmast::custmast_cidx(&dir)).unwrap();
    for name in ["LEDGER-PG", "CUSTMAST", "TICKETS"] {
        std::fs::copy(format!("{INSIGHT}{name}.cdsrc"), dir.join(format!("insights/datasources/{name}.cdsrc"))).unwrap();
        call(&mut tools, "add_to_project", json!({"path": format!("insights/datasources/{name}.cdsrc")})).unwrap();
    }
    std::fs::create_dir_all(dir.join("insights/sales")).unwrap();
    std::fs::copy(format!("{INSIGHT}sales-performance-2026.cins"), dir.join("insights/sales/insight.cins")).unwrap();
    // Listed in the manifest, the insight turns the folder on; until then the data sources alone do not.
    let v = call(&mut tools, "regenerate", json!({})).unwrap();
    assert!(!generated.exists(), "data sources without an insight: no folder: {v}");
    call(&mut tools, "add_to_project", json!({"path": "insights/sales/insight.cins"})).unwrap();

    let first = call(&mut tools, "regenerate", json!({})).unwrap();
    let names: Vec<String> = folder(&generated).into_iter().map(|(n, _)| n).collect();
    assert_eq!(
        names,
        ["INSIGHT-ANSWER.cpy", "INSIGHT-DELIVERY.cpy", "INSIGHT-PRINT-REQUEST.cpy", "INSIGHT-PRINT-RESULT.cpy", "INSIGHT-QUERY.cpy", "INSIGHT-REQUEST.cpy", "INSIGHT-RESULT.cpy", "ds-custmast.cbl", "ds-ledger-pg.cbl", "ds-tickets.cbl", "exports.toml", "insight-print.cbl", "insight-service.cbl"]
    );
    let written = listed(&first, "written");
    for n in &names {
        assert!(written.contains(&format!("backend/generated/insights/{n}")), "{n} is reported written: {written:?}");
    }
    // What the generator gives for the project, byte for byte, the service naming each source.
    let expected = cobolt_codegen::insights::project_files(&cobolt_codegen::insights::ProjectInsights {
        project_dir: dir.clone(),
        datasources: ["LEDGER-PG", "CUSTMAST", "TICKETS"].iter().map(|n| format!("insights/datasources/{n}.cdsrc")).collect(),
        max_rows: cobolt_compiler::project_kind::DEFAULT_MAX_ROWS_PER_QUERY,
        rest: Vec::new(),
        aws: Vec::new(),
    })
    .unwrap();
    let mut sorted = expected.clone();
    sorted.sort();
    assert_eq!(folder(&generated), sorted);
    let service = std::fs::read_to_string(generated.join("insight-service.cbl")).unwrap();
    for s in ["LEDGER-PG", "CUSTMAST", "TICKETS"] {
        assert!(service.contains(&format!("CALL \"DS-{s}\"")), "{s}");
    }
    assert!(service.contains("\".\" 50000 \" \" IA-STATUS"), "root ., the manifest's row cap, no claim named");

    // Twice: the same bytes, nothing rewritten.
    let before = folder(&generated);
    let again = call(&mut tools, "regenerate", json!({})).unwrap();
    assert_eq!(folder(&generated), before, "two runs give the same bytes");
    assert!(listed(&again, "written").iter().all(|p| !p.starts_with("backend/generated/insights/")), "an unchanged file is not rewritten: {again}");

    // A hand edit to a generated program, banner and all, is overwritten — the banner says so — by regenerating its source.
    let program = generated.join("ds-ledger-pg.cbl");
    let original = std::fs::read_to_string(&program).unwrap();
    assert!(original.contains("DO NOT MODIFY IT DIRECTLY"), "the banner warns");
    std::fs::write(&program, original.replace("MAIN-PARA.", "MAIN-PARA.\n           DISPLAY \"edited\"")).unwrap();
    let v = call(&mut tools, "regenerate", json!({"path": "insights/datasources/LEDGER-PG.cdsrc"})).unwrap();
    assert_eq!(listed(&v, "written"), ["backend/generated/insights/ds-ledger-pg.cbl"]);
    assert_eq!(std::fs::read_to_string(&program).unwrap(), original);

    // A file of the developer's: kept beside the generated ones, and never written over.
    std::fs::write(generated.join("NOTES.txt"), "mine").unwrap();
    std::fs::write(&program, "      *> my own data program\n").unwrap();
    let e = call(&mut tools, "regenerate", json!({})).unwrap_err();
    assert!(e.contains("ds-ledger-pg.cbl is not a generated file"), "{e}");
    assert_eq!(std::fs::read_to_string(&program).unwrap(), "      *> my own data program\n");
    std::fs::remove_file(&program).unwrap();

    // A data source whose file is not named for it is refused by name.
    let tickets = dir.join("insights/datasources/TICKETS.cdsrc");
    let text = std::fs::read_to_string(&tickets).unwrap();
    std::fs::write(&tickets, text.replace("name          = \"TICKETS\"", "name          = \"TICKETS-2026\"")).unwrap();
    let e = call(&mut tools, "regenerate", json!({})).unwrap_err();
    assert!(e.contains("insights/datasources/TICKETS.cdsrc defines the data source TICKETS-2026: name the file TICKETS-2026.cdsrc"), "{e}");
    std::fs::write(&tickets, &text).unwrap();

    // Anywhere but insights/datasources/, the service would not read it.
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::write(dir.join("data/STRAY.cdsrc"), text.replace("\"TICKETS\"", "\"STRAY\"")).unwrap();
    call(&mut tools, "add_to_project", json!({"path": "data/STRAY.cdsrc"})).unwrap();
    let e = call(&mut tools, "regenerate", json!({})).unwrap_err();
    assert!(e.contains("data/STRAY.cdsrc: a data source belongs in insights/datasources/"), "{e}");
    call(&mut tools, "remove_file", json!({"path": "data/STRAY.cdsrc"})).unwrap();

    // A data source taken out of the project: its program goes, and the service no longer calls it.
    call(&mut tools, "remove_file", json!({"path": "insights/datasources/TICKETS.cdsrc"})).unwrap();
    let v = call(&mut tools, "regenerate", json!({})).unwrap();
    assert_eq!(listed(&v, "removed"), ["backend/generated/insights/ds-tickets.cbl"], "{v}");
    assert!(listed(&v, "written").contains(&"backend/generated/insights/insight-service.cbl".to_string()), "{v}");
    assert!(!generated.join("ds-tickets.cbl").exists());
    assert!(!std::fs::read_to_string(generated.join("insight-service.cbl")).unwrap().contains("DS-TICKETS"));

    // The last insight gone: the generated files go, the developer's stay, and backend/src is untouched.
    call(&mut tools, "remove_file", json!({"path": "insights/sales/insight.cins"})).unwrap();
    let v = call(&mut tools, "regenerate", json!({})).unwrap();
    assert_eq!(folder(&generated), [("NOTES.txt".to_string(), "mine".to_string())], "{v}");
    assert!(listed(&v, "removed").contains(&"backend/generated/insights/insight-service.cbl".to_string()), "{v}");
    std::fs::remove_file(generated.join("NOTES.txt")).unwrap();
    call(&mut tools, "regenerate", json!({})).unwrap();
    assert!(!generated.exists(), "the folder goes once nothing of the developer's is left in it");
    assert_eq!(std::fs::read_to_string(dir.join("backend/src/mine.cbl")).unwrap(), "       IDENTIFICATION DIVISION.\n       PROGRAM-ID. MINE.\n");
    let _ = std::fs::remove_dir_all(&dir);
    println!("T19: regenerate writes {} files for 3 data sources (SQL, indexed, CSV), byte-equal to the generator, the same bytes twice; a hand edit is overwritten, a developer's file refused and kept; the folder goes with the last insight", names.len());
}
