// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T37: the Visual Insights tools, called as an agent calls them (`ProjectTools::call`) on a copy
//! of the PowerInsights example: each answers its documented shape, and each is held by the IDE's rules.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cobolt_project_tools::host::FileList;
use cobolt_project_tools::insight_studio::{DataCall, DataCaller};
use cobolt_project_tools::{HeadlessHost, NoProject, ProjectHost, ProjectRoot, ProjectTools};
use serde_json::{json, Value};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights");
const ID: &str = "sales-performance-2026";

fn copy(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if ["dist", "bin", "debug", "temp", "Knowledge Base", "versions", "state.toml"].contains(&n.as_str()) || n.ends_with(".lck") {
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

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("prc-117-t37-{name}-{}", std::process::id()));
    if dir.exists() {
        cobolt_insight::version::make_writable(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
    }
    copy(Path::new(EXAMPLE), &dir);
    dir
}

/// A Backend data program over the project's own database: a row of what the ledger holds.
const LEDGER_TOTAL: &str = r#"       IDENTIFICATION DIVISION.
       PROGRAM-ID. LEDGER-TOTAL.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
           EXEC SQL INCLUDE SQLCA END-EXEC.
       01 TOTAL-RECORD.
          05 TOTAL-MONTHS PIC 9(5).
          05 TOTAL-LINES PIC 9(9).
       01 ROW-TEXT PIC X(100).
       01 ROW-POINTER PIC 9(3).
       01 ROW-STATUS PIC X(2).
       01 FIELD-NUMBER PIC 9(3).
       LINKAGE SECTION.
       COPY "backend/generated/insights/INSIGHT-REQUEST.cpy".
       COPY "backend/generated/insights/INSIGHT-RESULT.cpy".
       PROCEDURE DIVISION USING INSIGHT-REQUEST INSIGHT-RESULT.
       MAIN-PARA.
           DISPLAY "never seen"
           EXEC SQL CONNECT TO 'LEDGER' END-EXEC
           EXEC SQL
               SELECT COUNT(DISTINCT period_month), COUNT(*) INTO :TOTAL-MONTHS, :TOTAL-LINES FROM ledger
           END-EXEC

           IF SQLSTATE NOT = "00000"
               MOVE    "90"                      TO    IS-STATUS
               MOVE    "The ledger cannot be read." TO IS-MESSAGE

               GOBACK
           END-IF

           MOVE    SPACES                    TO    ROW-TEXT
           MOVE    1                         TO    ROW-POINTER

           PERFORM VARYING FIELD-NUMBER FROM 1 BY 1 UNTIL FIELD-NUMBER > IR-FIELD-COUNT
               IF FIELD-NUMBER > 1
                   STRING X"09" INTO ROW-TEXT WITH POINTER ROW-POINTER
               END-IF

               IF IR-FIELD (FIELD-NUMBER) = "TOTAL-MONTHS"
                   STRING TOTAL-MONTHS INTO ROW-TEXT WITH POINTER ROW-POINTER
               ELSE
                   STRING TOTAL-LINES INTO ROW-TEXT WITH POINTER ROW-POINTER
               END-IF
           END-PERFORM

           COBOL::"INSIGHT-ROW" ( IS-BATCH-HANDLE ROW-TEXT ROW-STATUS )
           EXEC SQL DISCONNECT CURRENT END-EXEC

           GOBACK.
"#;

fn clean(dir: &Path) {
    cobolt_insight::version::make_writable(dir);
    let _ = std::fs::remove_dir_all(dir);
}

/// A headless host with a data caller, as the IDE gives `insight_render` its development Backend.
struct DataHost {
    inner: HeadlessHost,
    caller: Option<DataCaller>,
}

impl ProjectHost for DataHost {
    fn project(&self) -> Result<ProjectRoot, NoProject> {
        self.inner.project()
    }
    fn record(&mut self, rel: &str, list: FileList) -> Result<(), String> {
        self.inner.record(rel, list)
    }
    fn external_crates(&self) -> Vec<String> {
        self.inner.external_crates()
    }
    fn version(&self) -> String {
        self.inner.version()
    }
    fn insight_data(&self) -> Option<DataCaller> {
        self.caller.clone()
    }
}

fn tools(dir: &Path) -> ProjectTools<HeadlessHost> {
    ProjectTools::new(HeadlessHost::new(dir, "test"))
}

fn ok(t: &mut ProjectTools<impl ProjectHost>, name: &str, args: Value) -> Value {
    t.call(name, &args).unwrap_or_else(|e| panic!("{name} {args}: {e}"))
}

fn refused(t: &mut ProjectTools<impl ProjectHost>, name: &str, args: Value, says: &str) {
    match t.call(name, &args) {
        Ok(v) => panic!("{name} {args} was not refused: {v}"),
        Err(e) => assert!(e.contains(says), "{name}: “{e}” does not say “{says}”"),
    }
}

#[test]
fn the_tool_list_has_the_phase_1_insight_tools_with_their_schemas() {
    let listed = ProjectTools::<HeadlessHost>::tool_list_with_project();
    for name in cobolt_project_tools::tools::insight::NAMES {
        let t = listed.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("{name} is not listed"));
        let d = t.description.as_deref().unwrap_or_default();
        assert!(d.len() > 80, "{name} says what it does: {d}");
        assert!(t.input_schema["properties"]["project"].is_object(), "{name} takes the project, as every project tool");
    }
    for name in ["insight_publish", "insight_restore", "insight_promote", "reference_install", "connector_add"] {
        let d = listed.iter().find(|t| t.name == name).unwrap().description.clone().unwrap();
        assert!(d.contains("explicit go-ahead"), "{name} states the go-ahead rule: {d}");
    }
}

#[test]
fn describe_validate_and_change_an_insight_as_the_studio_does() {
    let dir = project("describe");
    let mut t = tools(&dir);

    // By its display name or its id; the model's fields and policies come with it.
    let d = ok(&mut t, "insight_describe", json!({"name": "Sales performance 2026"}));
    assert_eq!(d["id"], ID);
    assert_eq!(d["state"], "created");
    assert_eq!(d["readOnly"], Value::Null);
    assert!(d["insight"]["pages"].as_array().unwrap().len() >= 2, "pages, visuals, layouts: {}", d["insight"]);
    assert_eq!(d["model"]["file"], "insights/models/sales.csem");
    assert!(d["model"]["measures"].as_array().unwrap().iter().any(|m| m["name"] == "revenue"));
    assert_eq!(d["model"]["row_policies"][0]["claim"], "regions");
    assert_eq!(d["versions"], json!([]));
    assert_eq!(d["project"], "PowerInsights.project.toml", "every answer names its project");
    refused(&mut t, "insight_describe", json!({"name": "nothing-here"}), "the project's insights are: sales-performance-2026");

    // What a visual runs, for the agent only: the statement sent, the one run with the policies, the data programs' plan.
    assert!(d.get("statements").is_none(), "only when asked");
    let one = ok(&mut t, "insight_describe", json!({"name": ID, "visual": "v-donut"}));
    let s = &one["statements"];
    assert_eq!(s.as_array().unwrap().len(), 1, "{s}");
    assert_eq!(s[0]["visual"], "v-donut");
    assert!(s[0]["sent"].as_str().unwrap().starts_with("SELECT l.channel, SUM(l.revenue) AS revenue\nFROM ledger AS l"), "{s}");
    assert!(s[0]["run"].as_str().unwrap().contains("LIMIT"), "the Backend's cap: {s}");
    assert!(s[0]["plan"][0]["program"].as_str().unwrap().starts_with("DS-"), "{s}");
    let all = ok(&mut t, "insight_describe", json!({"name": ID, "statements": true}));
    let visuals: usize = all["insight"]["pages"].as_array().unwrap().iter().map(|p| p["visuals"].as_array().unwrap().len()).sum();
    assert_eq!(all["statements"].as_array().unwrap().len(), visuals);
    refused(&mut t, "insight_describe", json!({"name": ID, "visual": "v-nothing"}), "has no visual v-nothing");
    // T76: a paper report page runs one statement, for its rows; a picture is said by its size, never sent whole.
    let query = all["insight"]["queries"][0]["id"].clone();
    let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    let paper = json!({"id": "listing", "name": "Listing", "visuals": [], "paper": {"rows": {"query": query}, "bands": [{"kind": "detail", "height": 20.0,
        "elements": [{"id": "r", "x": 0.0, "y": 0.0, "w": 90.0, "h": 20.0, "what": {"field": {"field": "revenue"}}}]}]}});
    let patch = json!([{"op": "add", "path": "/pages/-", "value": paper}, {"op": "add", "path": "/pictures", "value": {"logo": png}}]);
    let p = ok(&mut t, "insight_apply_patch", json!({"name": ID, "patch": patch}));
    assert_eq!(p["insight"]["pictures"]["logo"], "PNG picture, 70 bytes", "{p}");
    let rows = ok(&mut t, "insight_describe", json!({"name": ID, "visual": "@rows"}));
    let s = &rows["statements"];
    assert_eq!((s.as_array().unwrap().len(), s[0]["page"].as_str(), rows["insight"]["pictures"]["logo"].as_str()), (1, Some("listing"), Some("PNG picture, 70 bytes")));
    assert!(s[0]["sent"].as_str().unwrap().starts_with("SELECT l.revenue"), "{s}");
    assert!(!s[0]["sent"].as_str().unwrap().contains("SUM("), "a row for each of the query's: {s}");
    ok(&mut t, "insight_apply_patch", json!({"name": ID, "patch": [{"op": "remove", "path": format!("/pages/{}", all["insight"]["pages"].as_array().unwrap().len())}, {"op": "remove", "path": "/pictures"}]}));
    // T53: an aggregation the visual chose is what it sends, and what the Backend runs.
    let page = all["insight"]["pages"].as_array().unwrap().iter().position(|p| p["visuals"].as_array().unwrap().iter().any(|v| v["id"] == "v-donut")).unwrap();
    let at = all["insight"]["pages"][page]["visuals"].as_array().unwrap().iter().position(|v| v["id"] == "v-donut").unwrap();
    ok(&mut t, "insight_apply_patch", json!({"name": ID, "patch": [{"op": "add", "path": format!("/pages/{page}/visuals/{at}/agg"), "value": {"measure": "avg"}}]}));
    let avg = ok(&mut t, "insight_describe", json!({"name": ID, "visual": "v-donut"}));
    assert!(avg["statements"][0]["sent"].as_str().unwrap().contains("AVG(l.revenue) AS revenue"), "{avg}");
    assert!(avg["statements"][0]["run"].as_str().unwrap().contains("AVG(l.revenue) AS revenue"), "{avg}");
    let before_avg = std::fs::read_to_string(dir.join("insights").join(ID).join("insight.cins")).unwrap();
    assert!(before_avg.contains("\"agg\""), "stored on the visual");
    ok(&mut t, "insight_apply_patch", json!({"name": ID, "patch": [{"op": "remove", "path": format!("/pages/{page}/visuals/{at}/agg")}]}));

    // A patch on the draft; the whole result must be an insight, or nothing is written.
    let before = std::fs::read_to_string(dir.join("insights").join(ID).join("insight.cins")).unwrap();
    refused(&mut t, "insight_apply_patch", json!({"name": ID, "patch": [{"op": "replace", "path": "/pages/0/visuals/0/type", "value": "radar"}]}), "Nothing was written");
    assert_eq!(std::fs::read_to_string(dir.join("insights").join(ID).join("insight.cins")).unwrap(), before, "nothing written");
    refused(&mut t, "insight_apply_patch", json!({"name": ID, "patch": [{"op": "replace", "path": "/id", "value": "other"}]}), "cannot be changed");
    let p = ok(&mut t, "insight_apply_patch", json!({"name": ID, "patch": [{"op": "replace", "path": "/name", "value": "Sales 2026"}]}));
    assert_eq!((p["changed"].as_bool(), p["insight"]["name"].as_str(), p["state"].as_str()), (Some(true), Some("Sales 2026"), Some("edited")), "a saved change: Created becomes Edited");
    assert!(p["written"].as_array().unwrap().iter().any(|w| w.as_str() == Some("insights/sales-performance-2026/insight.cins")));

    // What Publish checks first.
    let v = ok(&mut t, "insight_validate", json!({"name": ID}));
    assert_eq!(v["ok"], true, "{v}");
    let broken = ok(&mut t, "insight_apply_patch", json!({"name": ID, "patch": [{"op": "replace", "path": "/pages/0/visuals/0/measure", "value": "month"}]}));
    assert!(!broken["errors"].as_array().unwrap().is_empty(), "the answer says what validation finds: {broken}");
    let v = ok(&mut t, "insight_validate", json!({"name": ID}));
    assert_eq!(v["ok"], false);
    assert!(v["errors"].to_string().contains("month"), "{v}");
    clean(&dir);
}

#[test]
fn create_publish_list_and_restore_under_the_lifecycle_rules() {
    let dir = project("lifecycle");
    let mut t = tools(&dir);

    let c = ok(&mut t, "insight_create", json!({"name": "Board pack", "model": "sales"}));
    assert_eq!((c["id"].as_str(), c["state"].as_str(), c["file"].as_str()), (Some("board-pack"), Some("created"), Some("insights/board-pack/insight.cins")));
    assert_eq!(c["insight"]["pages"][0]["name"], "Overview");
    let manifest = std::fs::read_to_string(dir.join("PowerInsights.project.toml")).unwrap();
    assert!(manifest.contains("insights/board-pack/insight.cins"), "listed with the project's insights");
    refused(&mut t, "insight_create", json!({"name": "Other", "model": "costs"}), "the project's models are: insights/models/sales.csem");

    // Publish: version 1, served by Development; listed and verified.
    let p = ok(&mut t, "insight_publish", json!({"name": ID, "label": "First", "notes": "For the board"}));
    assert_eq!((p["version"].as_u64(), p["state"].as_str(), p["live"]["development"].as_u64()), (Some(1), Some("Published"), Some(1)), "{p}");
    let steps: Vec<&str> = p["steps"].as_array().unwrap().iter().map(|s| s["step"].as_str().unwrap()).collect();
    assert_eq!(steps, ["validate", "regenerate", "bundle", "snapshot", "live pointer"]);
    refused(&mut t, "insight_publish", json!({"name": ID}), "no changes");
    ok(&mut t, "insight_apply_patch", json!({"name": ID, "patch": [{"op": "replace", "path": "/name", "value": "Sales 2026"}]}));
    assert_eq!(ok(&mut t, "insight_publish", json!({"name": ID}))["version"], 2);

    let v = ok(&mut t, "insight_versions", json!({"name": ID}));
    assert_eq!(v["live"]["development"], 2);
    let listed: Vec<(u64, bool, &str)> =
        v["versions"].as_array().unwrap().iter().map(|x| (x["version"].as_u64().unwrap(), x["verified"].as_bool().unwrap(), x["label"].as_str().unwrap())).collect();
    assert_eq!(listed, [(2, true, "v2"), (1, true, "First")], "newest first, each checked against its hashes");

    // What differs between two versions, and between one and the draft.
    let c = ok(&mut t, "insight_compare", json!({"name": ID, "from": 1, "to": 2}));
    assert_eq!((c["from"].as_u64(), c["to"].as_u64(), c["same"].as_bool()), (Some(1), Some(2), Some(false)));
    assert_eq!(c["differences"], json!([{"what": "insight", "change": "changed", "fields": [{"field": "name", "from": "Sales performance 2026", "to": "Sales 2026"}]}]));
    let c = ok(&mut t, "insight_compare", json!({"name": ID, "from": 2}));
    assert_eq!((c["to"].as_str(), c["same"].as_bool()), (Some("draft"), Some(true)), "{c}");
    refused(&mut t, "insight_compare", json!({"name": ID, "from": 2, "to": 2}), "two versions that differ");
    refused(&mut t, "insight_compare", json!({"name": ID, "from": 7}), "has no version 7");
    refused(&mut t, "insight_compare", json!({"name": ID, "from": "1"}), "a version number");

    // A version is read-only, and is served again only as it was published.
    let d = ok(&mut t, "insight_describe", json!({"name": ID, "version": 1}));
    assert_eq!(d["version"], 1);
    assert!(d["readOnly"].as_str().unwrap().contains("read-only"));
    let r = ok(&mut t, "insight_restore", json!({"name": ID, "version": 1, "reason": "the board asked"}));
    assert_eq!((r["live"]["development"].as_u64(), r["version"].as_u64()), (Some(1), Some(1)), "{r}");
    refused(&mut t, "insight_restore", json!({"name": ID, "version": 9}), "never published");

    // Promote (M8, T57): what Development serves goes to Test, what Test serves to Production, one step at a time.
    refused(&mut t, "insight_promote", json!({"name": ID, "target": "production", "version": 1}), "promoted from the target before it");
    refused(&mut t, "insight_promote", json!({"name": ID, "target": "test", "version": 2}), "promoted from the target before it");
    refused(&mut t, "insight_promote", json!({"name": ID, "target": "staging", "version": 1}), "Test or to Production");
    let p = ok(&mut t, "insight_promote", json!({"name": ID, "target": "test", "version": 1}));
    assert_eq!((p["live"]["development"].as_u64(), p["live"]["test"].as_u64()), (Some(1), Some(1)), "{p}");
    let p = ok(&mut t, "insight_promote", json!({"name": ID, "target": "production", "version": 1, "reason": "go live"}));
    assert_eq!(p["live"]["production"].as_u64(), Some(1), "{p}");
    let v = ok(&mut t, "insight_versions", json!({"name": ID}));
    assert_eq!((v["live"]["development"].as_u64(), v["live"]["test"].as_u64(), v["live"]["production"].as_u64()), (Some(1), Some(1), Some(1)), "{v}");
    clean(&dir);
}

#[test]
fn data_sources_are_read_and_added_as_the_wizard_does() {
    let dir = project("sources");
    let mut t = tools(&dir);

    for (name, kind) in [("LEDGER", "sql"), ("TICKETS", "csv"), ("CUSTMAST", "indexed")] {
        let r = ok(&mut t, "datasource_test", json!({"name": name}));
        assert_eq!((r["ok"].as_bool(), r["kind"].as_str()), (Some(true), Some(kind)), "{r}");
        assert!(r["rows"].as_u64().unwrap() > 0, "{name} has rows: {r}");
    }
    let s = ok(&mut t, "datasource_sample", json!({"name": "tickets", "rows": 3}));
    assert_eq!(s["table"], "tickets");
    assert_eq!(s["rows"].as_array().unwrap().len(), 3);
    assert_eq!(s["columns"].as_array().unwrap().len(), s["rows"][0].as_array().unwrap().len(), "one value per logical column");
    let ledger = ok(&mut t, "datasource_sample", json!({"name": "LEDGER", "rows": 50}));
    assert!(ledger["rows"].as_array().unwrap().len() <= 20, "at most the wizard's 20 rows");
    refused(&mut t, "datasource_sample", json!({"name": "PAYROLL"}), "the project's data sources are:");

    // Added: read from the file, named for queries, listed and regenerated.
    let a = ok(&mut t, "datasource_add", json!({"kind": "csv", "path": "data/targets-2026.csv", "name": "TARGETS-B", "columns": ["region", "target"]}));
    assert_eq!((a["source"].as_str(), a["file"].as_str(), a["table"].as_str()), (Some("TARGETS-B"), Some("insights/datasources/TARGETS-B.cdsrc"), Some("targets_2026")));
    let cols: Vec<&str> = a["columns"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(cols, ["region", "target"]);
    assert!(a["written"].as_array().unwrap().len() > 1, "the insight programs regenerated: {a}");
    assert!(std::fs::read_to_string(dir.join("PowerInsights.project.toml")).unwrap().contains("insights/datasources/TARGETS-B.cdsrc"));
    assert_eq!(ok(&mut t, "datasource_test", json!({"name": "TARGETS-B"}))["ok"], true);
    refused(&mut t, "datasource_add", json!({"kind": "csv", "path": "data/targets-2026.csv", "name": "TARGETS-B"}), "already exists");
    refused(&mut t, "datasource_add", json!({"kind": "csv", "path": "data/targets-2026.csv", "columns": ["salary"]}), "has no column “salary”");
    refused(&mut t, "datasource_add", json!({"kind": "csv", "path": "../outside.csv"}), "");
    let sql = ok(&mut t, "datasource_add", json!({"kind": "sql", "connection": "LEDGER", "from_table": "ledger", "name": "LEDGER-B"}));
    assert_eq!(sql["table"], "ledger");
    let text = std::fs::read_to_string(dir.join("insights/datasources/LEDGER-B.cdsrc")).unwrap();
    assert!(text.contains("connection = \"LEDGER\"") && !text.to_ascii_lowercase().contains("password"), "no credential: {text}");
    // The key the database declares, as the IDE's window and the Studio take it (spec 124 T6); a caller's word stands over it.
    {
        let target = cobolt_runtime::esql::catalog::Target::Sqlite { path: dir.join("data/ledger.db"), create: false };
        let mut db = cobolt_runtime::esql::backend::open_target(&target).unwrap();
        db.execute("CREATE TABLE orders (line INTEGER, order_id INTEGER, amount NUMERIC, PRIMARY KEY (order_id, line))", &[]).unwrap();
    }
    let keyed = ok(&mut t, "datasource_add", json!({"kind": "sql", "connection": "LEDGER", "from_table": "orders"}));
    assert_eq!(keyed["keys"], json!(["line", "order_id"]));
    let told = ok(&mut t, "datasource_add", json!({"kind": "sql", "connection": "LEDGER", "from_table": "orders", "name": "ORDERS-B", "table": "orders_b", "keys": ["order_id"]}));
    assert_eq!(told["keys"], json!(["order_id"]));
    clean(&dir);
}

/// Spec 117 M9 (T68): a COBOL program of the Backend added, tested and sampled; it reaches the project's SQL connection as
/// it does in the Backend. A program that does not parse, or is not a data program, is refused in words that say so.
#[test]
fn a_cobol_program_is_added_as_a_data_source() {
    let dir = project("program");
    let mut t = tools(&dir);
    let src = dir.join("backend/src/ledger-total.cbl");
    std::fs::write(&src, LEDGER_TOTAL).unwrap();
    refused(&mut t, "datasource_add", json!({"kind": "program", "program": "HEALTH"}), "it has LEDGER-TOTAL");
    refused(&mut t, "datasource_add", json!({"kind": "program", "program": "LEDGER-TOTAL", "record": "NOPE"}), "has no record NOPE");
    let a = ok(&mut t, "datasource_add", json!({"kind": "program", "program": "ledger-total", "name": "TOTALS"}));
    assert_eq!((a["source"].as_str(), a["table"].as_str()), (Some("TOTALS"), Some("ledger_total")), "its one record needs no naming: {a}");
    let columns: Vec<_> = a["columns"].as_array().unwrap().iter().map(|c| (c["name"].as_str().unwrap(), c["type"].as_str().unwrap())).collect();
    assert_eq!(columns, [("months", "integer"), ("lines", "integer")]);
    assert!(a["written"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().ends_with("ds-totals.cbl")), "{a}");
    let text = std::fs::read_to_string(dir.join("insights/datasources/TOTALS.cdsrc")).unwrap();
    assert!(text.contains("kind = \"program\"") && text.contains("program = \"LEDGER-TOTAL\""), "{text}");

    let target = cobolt_runtime::esql::catalog::Target::Sqlite { path: dir.join("data/ledger.db"), create: false };
    let mut db = cobolt_runtime::esql::backend::open_target(&target).unwrap();
    let want: Vec<i64> = db.query("SELECT COUNT(DISTINCT period_month), COUNT(*) FROM ledger", &[]).unwrap().rows[0].iter().map(|v| v.display().parse().unwrap()).collect();
    let tested = ok(&mut t, "datasource_test", json!({"name": "TOTALS"}));
    assert_eq!((tested["ok"].as_bool(), tested["kind"].as_str(), tested["rows"].as_u64()), (Some(true), Some("program"), Some(1)), "{tested}");
    let sample = ok(&mut t, "datasource_sample", json!({"name": "TOTALS"}));
    let got: Vec<i64> = sample["rows"][0].as_array().unwrap().iter().map(|v| v.as_str().unwrap().parse().unwrap()).collect();
    assert_eq!(got, want, "{sample}");

    std::fs::write(&src, LEDGER_TOTAL.replace("PROGRAM-ID. LEDGER-TOTAL.", "PROGRAM-ID. OTHER.")).unwrap();
    refused(&mut t, "datasource_add", json!({"kind": "program", "program": "LEDGER-TOTAL", "name": "TOTALS-B"}), "ledger-total.cbl:");
    clean(&dir);
}

/// Spec 117 M9 (T69): a JSON file and a workbook added, tested and sampled, each by its table.
#[test]
fn json_and_excel_files_are_added_as_data_sources() {
    let dir = project("documents");
    let mut t = tools(&dir);
    std::fs::write(dir.join("data/orders.xlsx"), include_bytes!("../../cobolt-insight-files/tests/fixtures/orders.xlsx")).unwrap();
    std::fs::write(dir.join("data/rates.json"), r#"{"rates": [{"code": "USD", "rate": 5.4}, {"code": "EUR", "rate": 6.25}]}"#).unwrap();
    refused(&mut t, "datasource_add", json!({"kind": "excel", "path": "data/orders.xlsx"}), "say which 'from_table' of data/orders.xlsx to read: Orders, Sheet2");
    refused(&mut t, "datasource_add", json!({"kind": "json", "path": "data/orders.xlsx"}), "is not a JSON file by its name's ending");
    refused(&mut t, "datasource_add", json!({"kind": "excel", "path": "data/orders.xlsx", "from_table": "Nope"}), "orders.xlsx: it has no sheet Nope");
    refused(&mut t, "datasource_add", json!({"kind": "json", "path": "../rates.json"}), "rates.json");
    let part = ok(&mut t, "datasource_add", json!({"kind": "excel", "path": "data/orders.xlsx", "from_table": "Orders!A3:C5", "name": "FIRST-ORDERS"}));
    assert_eq!(part["columns"].as_array().unwrap().len(), 3, "{part}");
    let sample = ok(&mut t, "datasource_sample", json!({"name": "FIRST-ORDERS"}));
    assert_eq!(sample["rows"], json!([["00017", "2026-01-05", "South"], ["00018", "2026-01-06", "North"]]), "{sample}");
    let rates = ok(&mut t, "datasource_add", json!({"kind": "json", "path": "data/rates.json"}));
    assert_eq!((rates["source"].as_str(), rates["table"].as_str()), (Some("RATES"), Some("rates")), "its one list needs no naming: {rates}");
    let tested = ok(&mut t, "datasource_test", json!({"name": "RATES"}));
    assert_eq!((tested["ok"].as_bool(), tested["kind"].as_str(), tested["rows"].as_u64()), (Some(true), Some("json"), Some(2)), "{tested}");
    // A Parquet file (T72): one table, with the types the file says, though a code looks like a number.
    std::fs::write(dir.join("data/sales.parquet"), include_bytes!("../../cobolt-insight-files/tests/fixtures/orders-zstd-2.parquet")).unwrap();
    refused(&mut t, "datasource_add", json!({"kind": "excel", "path": "data/sales.parquet"}), "is not an Excel workbook by its name's ending");
    let sales = ok(&mut t, "datasource_add", json!({"kind": "parquet", "path": "data/sales.parquet", "columns": ["code", "day", "total", "few", "customer_address_city"]}));
    assert_eq!((sales["source"].as_str(), sales["table"].as_str()), (Some("SALES"), Some("sales")), "{sales}");
    let kinds: Vec<_> = sales["columns"].as_array().unwrap().iter().map(|c| c["type"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["text", "date", "decimal", "integer", "text"], "{sales}");
    let sample = ok(&mut t, "datasource_sample", json!({"name": "SALES"}));
    assert_eq!(sample["rows"][1], json!(["00001", "2026-01-02", "-3.99", "1", "São Paulo"]), "{sample}");
    clean(&dir);
}

/// A web service of the test's own: answers each request with what `reply` makes of its text, and counts them.
fn service(reply: impl Fn(&str) -> (u16, String) + Send + 'static) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = count.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut text = String::new();
            let mut lines = BufReader::new(stream.try_clone().unwrap());
            while lines.read_line(&mut text).unwrap_or(0) > 2 {}
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let (code, body) = reply(&text);
            let _ = write!(stream, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    (at, count)
}

/// Spec 117 M9 (T70): a web service added, tested and sampled by its connection's name; an error shows no address.
#[test]
fn a_rest_service_is_added_as_a_data_source() {
    let dir = project("service");
    let (at, _) = service(|text| match text.split(' ').nth(1) {
        Some("/v1/rates") => (200, r#"[{"code": "USD", "rate": 5.4}, {"code": "EUR", "rate": 6.25}]"#.into()),
        Some("/v1/page") => (200, "<html>".into()),
        _ => (404, String::new()),
    });
    let manifest = ProjectRoot::open(&dir).unwrap().manifest().to_path_buf();
    let text = std::fs::read_to_string(&manifest).unwrap().replace("rest_connections = []\n", "");
    std::fs::write(&manifest, format!("{text}\n[[integrations.rest_connections]]\nid = \"rates\"\nname = \"Rates\"\nbase_url = \"{at}/v1\"\n")).unwrap();
    let mut t = tools(&dir);
    // A file on S3 is a file source with an AWS connection.
    refused(&mut t, "datasource_add", json!({"kind": "csv", "path": "s3://sales-2026/a.csv"}), "connection");
    refused(&mut t, "datasource_add", json!({"kind": "csv", "connection": "Store", "path": "s3://sales-2026/a.csv"}), "no AWS connection “Store”");
    refused(&mut t, "datasource_add", json!({"kind": "csv", "connection": "Store", "path": "s3://sales-2026/a.json"}), "not a CSV file");
    refused(&mut t, "datasource_add", json!({"kind": "rest", "connection": "Nope", "path": "/rates"}), "no REST connection “Nope”");
    refused(&mut t, "datasource_add", json!({"kind": "rest", "connection": "Rates", "path": "/gone"}), "HTTP 404");
    refused(&mut t, "datasource_add", json!({"kind": "rest", "connection": "Rates", "path": "/page"}), "the answer of Rates");
    refused(&mut t, "datasource_add", json!({"kind": "csv", "path": "data/targets-2026.csv", "name": "T-B", "table": "t_b", "cache_seconds": 5}), "'cache_seconds' is for a REST service or a file on S3");
    let added = ok(&mut t, "datasource_add", json!({"kind": "rest", "connection": "Rates", "path": "/rates", "cache_seconds": 3600}));
    assert_eq!((added["source"].as_str(), added["table"].as_str()), (Some("RATES"), Some("rates")), "named for its path: {added}");
    let written = std::fs::read_to_string(dir.join("insights/datasources/RATES.cdsrc")).unwrap();
    assert!(written.contains("cache_seconds = 3600") && !written.contains(&at), "{written}");
    let tested = ok(&mut t, "datasource_test", json!({"name": "RATES"}));
    assert_eq!((tested["ok"].as_bool(), tested["kind"].as_str(), tested["rows"].as_u64()), (Some(true), Some("rest"), Some(2)), "{tested}");
    clean(&dir);
}

#[test]
fn a_model_is_described_and_changed_whole_or_not_at_all() {
    let dir = project("model");
    let mut t = tools(&dir);
    let path = dir.join("insights/models/sales.csem");

    let m = ok(&mut t, "model_describe", json!({"name": "sales"}));
    assert_eq!((m["file"].as_str(), m["ok"].as_bool()), (Some("insights/models/sales.csem"), Some(true)), "{m}");
    assert_eq!(m["insights"], json!([ID]));
    let dims = m["model"]["dimensions"].as_array().unwrap();
    let month = dims.iter().position(|d| d["name"] == "month").unwrap();

    let before = std::fs::read_to_string(&path).unwrap();
    refused(&mut t, "model_apply_patch", json!({"name": "sales", "patch": [{"op": "replace", "path": format!("/dimensions/{month}/table"), "value": "payroll"}]}), "payroll");
    refused(&mut t, "model_apply_patch", json!({"name": "sales", "patch": [{"op": "replace", "path": "/name", "value": "costs"}]}), "cannot be changed");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before, "nothing written");

    let c = ok(&mut t, "model_apply_patch", json!({"name": "insights/models/sales.csem", "patch": [{"op": "add", "path": format!("/dimensions/{month}/synonyms/-"), "value": "period"}]}));
    assert_eq!(c["changed"], true);
    assert_eq!(c["insights"], json!([ID]), "who sees the change");
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(after.contains("\"period\""), "{after}");
    let head = |t: &str| t.lines().take_while(|l| l.starts_with('#')).map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(head(&after), head(&before), "the leading comment is kept");
    assert_eq!(ok(&mut t, "model_describe", json!({"name": "sales"}))["ok"], true);

    // Edited by hand to name a table no source has: model_describe and insight_validate both say so.
    std::fs::write(&path, after.replacen("table = \"customers\"", "table = \"payroll\"", 1)).unwrap();
    let m = ok(&mut t, "model_describe", json!({"name": "sales"}));
    assert_eq!(m["ok"], false);
    assert!(m["problems"].to_string().contains("no data source has the table payroll"), "{m}");
    let v = ok(&mut t, "insight_validate", json!({"name": ID}));
    assert!(v["errors"].to_string().contains("insights/models/sales.csem: the"), "Publish would stop: {v}");
    clean(&dir);
}

/// `insight_render` with no data caller (`rcrun mcp` alone): the page is laid out and the answer says why
/// there is no data. Needs the web view helper; without it the tool says what to build.
#[test]
fn a_render_with_no_backend_lays_the_page_out_and_says_so() {
    let dir = project("render");
    let mut t = tools(&dir);
    if cobolt_project_tools::web::preview::helper_path().is_none() {
        refused(&mut t, "insight_render", json!({"name": ID}), "prc-web-preview");
        println!("insight_render: no helper here, so the refusal was checked");
        clean(&dir);
        return;
    }
    let (png, meta) = t.insight_render(&json!({"name": ID, "form_factor": "phone"})).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!((meta["width"].as_u64(), meta["form_factor"].as_str(), meta["version"].as_str()), (Some(390), Some("phone"), Some("draft")), "{meta}");
    assert!(meta["height"].as_u64().unwrap() > 844, "a phone page of stacked visuals is pictured whole: {meta}");
    assert!(meta["data"].as_str().unwrap().starts_with("none"), "{meta}");
    refused(&mut t, "insight_render", json!({"name": ID, "page": "nowhere"}), "its pages are");
    refused(&mut t, "insight_render", json!({"name": ID, "form_factor": "watch"}), "desktop, tablet or phone");
    clean(&dir);
}

/// `insight_render` with real data: the example's Backend run by `rcrun backend run --relay`, as the IDE runs
/// it. Saves each picture under PRC_T37_RENDER_OUT for a look. Needs the built rcrun and the helper.
#[test]
#[ignore = "runs the example's Backend: cargo build -p cobolt-cli --bin rcrun first"]
fn a_render_reads_the_development_backend_as_the_identity_asked_for() {
    use std::io::{BufRead, Write};
    let rcrun = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/rcrun");
    assert!(rcrun.is_file(), "build rcrun first");
    let dir = project("render-data");
    std::fs::write(dir.join("backend/backend.toml"), "[server]\nlisten = \"127.0.0.1:0\"\n").unwrap();
    // Stopped when the test ends, a failed assertion included: a Backend left running holds the
    // test's output open, and whoever reads it waits for ever.
    struct Reaped(std::process::Child);
    impl Drop for Reaped {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut child = Reaped(
        std::process::Command::new(&rcrun)
            .args(["backend", "run"])
            .arg(&dir)
            .arg("--relay")
            .current_dir(&dir)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap(),
    );
    type Waiting = Arc<std::sync::Mutex<std::collections::HashMap<u64, std::sync::mpsc::Sender<Result<String, String>>>>>;
    let stdin = Arc::new(std::sync::Mutex::new(child.0.stdin.take().unwrap()));
    let waiting: Waiting = Arc::default();
    let routed = waiting.clone();
    let out = child.0.stdout.take().unwrap();
    let (up_tx, up_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            if line.contains("listening") {
                let _ = up_tx.send(());
            }
            if let Some(reply) = line.strip_prefix("relay-reply ") {
                let v: Value = serde_json::from_str(reply).unwrap();
                if let Some(tx) = routed.lock().unwrap().remove(&v["id"].as_u64().unwrap()) {
                    let _ = tx.send(v["returning"].as_str().map(String::from).ok_or_else(|| v["error"].as_str().unwrap_or("?").to_string()));
                }
            }
        }
    });
    up_rx.recv_timeout(std::time::Duration::from_secs(240)).expect("the Backend listens");
    let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = calls.clone();
    let next = Arc::new(std::sync::atomic::AtomicU64::new(1));
    let caller: DataCaller = Arc::new(move |c: &DataCall| {
        seen.lock().unwrap().push(c.claims.clone());
        let id = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (tx, rx) = std::sync::mpsc::channel();
        waiting.lock().unwrap().insert(id, tx);
        writeln!(stdin.lock().unwrap(), "{}", json!({"id": id, "claims": c.claims, "frame": c.frame})).map_err(|e| e.to_string())?;
        rx.recv_timeout(std::time::Duration::from_secs(60)).map_err(|e| e.to_string())?
    });
    let mut t = ProjectTools::new(DataHost { inner: HeadlessHost::new(&dir, "test"), caller: Some(caller) });
    let save = std::env::var("PRC_T37_RENDER_OUT").ok().map(PathBuf::from);
    for (args, file) in [
        (json!({"name": ID}), "desktop.png"),
        (json!({"name": ID, "form_factor": "phone"}), "phone.png"),
        (json!({"name": ID, "as": {"regions": "North"}}), "north.png"),
        (json!({"name": ID, "page": "regions", "form_factor": "tablet"}), "regions-tablet.png"),
    ] {
        let (png, meta) = match t.insight_render(&args) {
            Ok(x) => x,
            Err(e) if e.contains("no page") => {
                println!("skipped {args}: {e}");
                continue;
            }
            Err(e) => panic!("{args}: {e}"),
        };
        assert!(meta.get("data").is_none(), "with data: {meta}");
        println!("{file}: {meta}");
        if let Some(out) = &save {
            std::fs::create_dir_all(out).unwrap();
            std::fs::write(out.join(file), &png).unwrap();
        }
    }
    let calls = calls.lock().unwrap();
    assert!(calls.iter().any(|c| c.get("regions").map(String::as_str) == Some("*")), "the developer reads every row");
    assert!(calls.iter().any(|c| c.get("regions").map(String::as_str) == Some("North")), "and as the identity asked for");
    drop(child);
    clean(&dir);
}

/// Spec 118 T11: a reference table is added from a project CSV as `reference_add` does, and a flow enriches from it.
#[test]
fn a_data_source_is_classified_from_its_names_and_first_rows_and_a_flow_carries_it() {
    use cobolt_project_tools::insight_flow as flow;
    let dir = project("classified");
    let mut t = tools(&dir);
    std::fs::write(
        dir.join("data/contacts.csv"),
        "id,full_name,contact,cpf,region,score\n1,Ana Lima,ana@example.com,529.982.247-25,East,7\n2,Bo Dias,bo@example.org,111.444.777-35,West,9\n3,Cy Reis,cy@example.net,52998224725,North,4\n",
    )
    .unwrap();
    let a = ok(&mut t, "datasource_add", json!({"kind": "csv", "path": "data/contacts.csv", "name": "CONTACTS", "sensitivity": {"region": "internal"}}));
    let got: Vec<(&str, &str)> = a["columns"].as_array().unwrap().iter().map(|c| (c["name"].as_str().unwrap(), c["sensitivity"].as_str().unwrap())).collect();
    assert_eq!(got, [("id", "none"), ("full_name", "personal"), ("contact", "personal"), ("cpf", "personal"), ("region", "internal"), ("score", "none")], "{a}");
    let why = |name: &str| a["columns"].as_array().unwrap().iter().find(|c| c["name"] == name).unwrap()["why"].clone();
    assert_eq!(why("contact"), "3 of its 3 sample values look like email addresses, so it is personal.");
    assert_eq!(why("full_name"), "Its name says it holds people's names, so it is personal.");
    assert_eq!(why("region"), Value::Null, "the caller chose");
    let text = std::fs::read_to_string(dir.join("insights/datasources/CONTACTS.cdsrc")).unwrap();
    assert_eq!(text.matches("sensitivity = \"personal\"").count(), 3, "{text}");
    refused(&mut t, "datasource_add", json!({"kind": "csv", "path": "data/contacts.csv", "name": "CONTACTS-B", "sensitivity": {"region": "secret"}}), "none, internal, personal or special");
    refused(&mut t, "datasource_add", json!({"kind": "csv", "path": "data/contacts.csv", "name": "CONTACTS-B", "sensitivity": {"colour": "none"}}), "has no column “colour”");

    // The developer's word stands, even below the classifier's.
    ok(&mut t, "datasource_add", json!({"kind": "csv", "path": "data/contacts.csv", "name": "CONTACTS-B", "table": "contacts_b", "sensitivity": {"full_name": "none"}}));
    let text = std::fs::read_to_string(dir.join("insights/datasources/CONTACTS-B.cdsrc")).unwrap();
    assert_eq!(text.matches("sensitivity = \"personal\"").count(), 2, "{text}");

    // A flow reads each column's sensitivity from the source and carries it to the curated fields.
    let root = cobolt_project_tools::ProjectRoot::open(&dir).unwrap();
    let mut host = HeadlessHost::new(&dir, "test");
    let mut history = cobolt_project_tools::insight_draft::History::default();
    flow::create(&mut host, &root, "contact_scores", "").unwrap();
    let add = |node: Value| json!([{"op": "add", "path": "/nodes/-", "value": node}]);
    for node in [
        json!({"id": "c", "kind": "source", "source": "CONTACTS"}),
        json!({"id": "out", "kind": "output", "inputs": ["c"], "fields": [{"column": "region", "label": "Region", "role": "dimension"}, {"column": "contact", "label": "Contact", "role": "dimension"}, {"column": "score", "label": "Score", "role": "measure", "agg": "sum"}]}),
    ] {
        flow::apply_patch(&mut host, &root, "contact_scores", &add(node), &mut history).unwrap();
    }
    let opened = flow::open(&root, "contact_scores").unwrap();
    let fields = opened["analysis"]["fields"].as_array().unwrap_or_else(|| panic!("{}", opened["analysis"]));
    let got: Vec<(&str, &str)> = fields.iter().map(|f| (f["name"].as_str().unwrap(), f["sensitivity"].as_str().unwrap())).collect();
    assert_eq!(got, [("region", "internal"), ("contact", "personal"), ("score", "none")]);
    clean(&dir);
}

#[test]
fn a_reference_table_is_added_and_a_flow_enriches_from_it() {
    use cobolt_project_tools::insight_draft::History;
    use cobolt_project_tools::insight_flow as flow;
    let dir = project("references");
    let mut t = tools(&dir);
    std::fs::write(dir.join("data/managers.csv"), "region,manager,headcount\nEast,Aiko Tanaka,12\nwest,Bruno Lima,9\nNorth,Carla Dias,7\n").unwrap();
    let args = json!({"name": "managers", "path": "data/managers.csv", "key": ["region"], "match": "folded", "label": "Region to sales manager",
        "source": "Sales operations", "columns": [{"name": "headcount", "type": "integer"}, {"name": "manager", "sensitivity": "personal"}]});
    let a = ok(&mut t, "reference_add", args.clone());
    assert_eq!((a["provider"].as_str(), a["rows"].as_u64(), a["rel"].as_str()), (Some("ref.managers"), Some(3), Some("insights/reference/managers.cref")), "{a}");
    assert_eq!(a["catalogue"]["outputs"], json!([{"name": "manager", "type": "text", "sensitivity": "personal"}, {"name": "headcount", "type": "integer", "sensitivity": "none"}]));
    assert_eq!(a["proposed"], json!({}), "every level given stands, even none: nothing is proposed");
    refused(&mut t, "reference_add", args, "already");
    // A level not given is proposed from the column's name and first rows, and declared (spec 118 T12, T18).
    std::fs::write(dir.join("data/contacts_by_region.csv"), "region,contact_email,notes
East,a@x.com,ok
West,b@y.org,
North,c@z.net,late
").unwrap();
    let c = ok(&mut t, "reference_add", json!({"name": "region_contacts", "path": "data/contacts_by_region.csv", "key": ["region"]}));
    assert_eq!(c["proposed"]["contact_email"]["sensitivity"], "personal", "{c}");
    assert!(c["proposed"]["contact_email"]["why"].as_str().unwrap().contains("email"), "{c}");
    assert!(c["proposed"].get("notes").is_none(), "{c}");
    let cref = std::fs::read_to_string(dir.join("insights/reference/region_contacts.cref")).unwrap();
    assert!(cref.contains("name = \"contact_email\"\nsensitivity = \"personal\""), "{cref}");
    refused(&mut t, "reference_add", json!({"name": "bad", "path": "data/managers.csv", "key": ["zone"]}), "zone");
    refused(&mut t, "reference_add", json!({"name": "Bad Name", "path": "data/managers.csv", "key": ["region"]}), "");
    refused(&mut t, "reference_add", json!({"name": "far", "path": "../outside.csv", "key": ["region"]}), "");

    let root = cobolt_project_tools::ProjectRoot::open(&dir).unwrap();
    let mut host = HeadlessHost::new(&dir, "test");
    let mut history = History::default();
    let made = flow::create(&mut host, &root, "targets_by_manager", "").unwrap();
    assert!(made["providers"].as_array().unwrap().iter().any(|p| p["name"] == "ref.managers"), "the palette offers the table");
    let add = |node: Value| json!([{"op": "add", "path": "/nodes/-", "value": node}]);
    for node in [
        json!({"id": "t", "kind": "source", "source": "TARGETS"}),
        json!({"id": "m", "kind": "enrich", "inputs": ["t"], "provider": "ref.managers", "map": {"region": "region"}, "add": {"manager": "manager", "team": "headcount"}}),
        json!({"id": "out", "kind": "output", "inputs": ["m"], "fields": [{"column": "manager", "label": "Manager", "role": "dimension"}, {"column": "target", "label": "Target", "role": "measure", "agg": "sum"}]}),
    ] {
        flow::apply_patch(&mut host, &root, "targets_by_manager", &add(node), &mut history).unwrap();
    }
    let opened = flow::open(&root, "targets_by_manager").unwrap();
    let problems: Vec<&str> = opened["analysis"]["problems"].as_array().unwrap().iter().filter_map(|p| p["text"].as_str()).collect();
    assert!(problems.is_empty(), "{problems:?}");
    let p = flow::preview(&host, &root, "targets_by_manager", "m").unwrap();
    let cols: Vec<&str> = p["columns"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(cols, ["region", "month", "target", "manager", "team"]);
    assert_eq!((p["columns"][3]["type"].as_str(), p["columns"][4]["type"].as_str()), (Some("text"), Some("integer")), "typed as described: {}", p["columns"]);
    for r in p["rows"].as_array().unwrap() {
        let want = match r[0].as_str().unwrap() {
            "East" => json!(["Aiko Tanaka", "12"]),
            "West" => json!(["Bruno Lima", "9"]),
            "North" => json!(["Carla Dias", "7"]),
            _ => json!([null, null]),
        };
        assert_eq!(json!([r[3], r[4]]), want, "{r:?}");
    }

    // The CSV changed by hand: the table is not read, and the flow's step says which provider it lacks and why.
    std::fs::write(dir.join("insights/reference/managers.csv"), "region,manager,headcount\nEast,Someone Else,1\n").unwrap();
    let opened = flow::open(&root, "targets_by_manager").unwrap();
    let why = opened["sourceProblems"].as_array().unwrap().iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n");
    assert!(why.contains("insights/reference/managers.cref") && why.contains("is not the file that was installed"), "{why}");
    clean(&dir);
}

/// An invented list in the form OFAC publishes, of `date` (month/day/year); no real person or company is meant.
fn sanctions_xml(date: &str, second: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?><sdnList xmlns=\"https://example.test/XML\"><publshInformation><Publish_Date>{date}</Publish_Date><Record_Count>2</Record_Count></publshInformation>\
         <sdnEntry><uid>101</uid><lastName>ZORVANE MARITIME CO., LTD.</lastName><sdnType>Entity</sdnType><programList><program>ALPHA</program></programList>\
         <akaList><aka><uid>1</uid><type>a.k.a.</type><category>strong</category><lastName>QUELDRIN SHIPPING</lastName></aka></akaList></sdnEntry>\
         <sdnEntry><uid>102</uid><lastName>{second}</lastName><sdnType>Entity</sdnType><programList><program>BETA</program></programList></sdnEntry></sdnList>"
    )
}

/// Spec 118 T13, AC5: a sanctions list is installed from its official file, and a query's step over a supplier list
/// flags the listed names, with the list's date on every supplier screened. A newer file replaces it and keeps the
/// threshold set by hand; an older one, or a file that is not the list, changes nothing.
#[test]
fn a_supplier_list_is_screened_against_a_sanctions_list_with_its_date() {
    use cobolt_project_tools::insight_draft::History;
    use cobolt_project_tools::insight_flow as flow;
    let dir = project("sanctions");
    let mut t = tools(&dir);
    std::fs::write(dir.join("data/suppliers.csv"), "code,supplier\n1,Zorvane Maritime\n2,Northwind Traders\n3,Queldrin Shiping Ltda\n4,\n").unwrap();
    std::fs::write(dir.join("data/SDN.XML"), sanctions_xml("12/18/2026", "KELDARI METALS")).unwrap();
    ok(&mut t, "datasource_add", json!({"kind": "csv", "path": "data/suppliers.csv", "name": "SUPPLIERS"}));
    let a = ok(&mut t, "reference_install", json!({"dataset": "sanctions_ofac", "path": "data/SDN.XML"}));
    assert_eq!((a["provider"].as_str(), a["rows"].as_u64(), a["listDate"].as_str()), (Some("ref.sanctions_ofac"), Some(3), Some("2026-12-18")), "{a}");

    let root = cobolt_project_tools::ProjectRoot::open(&dir).unwrap();
    let mut host = HeadlessHost::new(&dir, "test");
    let mut history = History::default();
    flow::create(&mut host, &root, "screened_suppliers", "").unwrap();
    for node in [
        json!({"id": "s", "kind": "source", "source": "SUPPLIERS"}),
        json!({"id": "x", "kind": "enrich", "inputs": ["s"], "provider": "ref.sanctions_ofac", "map": {"name": "supplier"},
               "add": {"on_list": "listed", "score": "match_score", "listed_as": "listed_name", "programs": "programs", "list_date": "list_date"}}),
        json!({"id": "out", "kind": "output", "inputs": ["x"], "fields": [{"column": "supplier", "label": "Supplier", "role": "dimension"},
               {"column": "on_list", "label": "On the list", "role": "dimension"}, {"column": "list_date", "label": "List of", "role": "dimension"}]}),
    ] {
        flow::apply_patch(&mut host, &root, "screened_suppliers", &json!([{"op": "add", "path": "/nodes/-", "value": node}]), &mut history).unwrap();
    }
    let opened = flow::open(&root, "screened_suppliers").unwrap();
    assert_eq!(opened["analysis"]["problems"].as_array().map(Vec::len), Some(0), "{}", opened["analysis"]["problems"]);
    // Each supplier as [on the list, score, listed as, programs, list's date], whatever order the columns come in.
    let rows = |host: &HeadlessHost| {
        let p = flow::preview(host, &root, "screened_suppliers", "x").unwrap();
        let at = ["on_list", "score", "listed_as", "programs", "list_date"].map(|n| p["columns"].as_array().unwrap().iter().position(|c| c["name"] == n).unwrap());
        Value::Array(p["rows"].as_array().unwrap().iter().map(|r| Value::Array(at.iter().map(|&i| r[i].clone()).collect())).collect())
    };
    let got = rows(&host);
    assert_eq!(got[0], json!(["true", "100", "ZORVANE MARITIME CO., LTD.", "ALPHA", "2026-12-18"]));
    assert_eq!(got[1], json!(["false", null, null, null, "2026-12-18"]));
    assert_eq!((&got[2][0], &got[2][2], &got[2][4]), (&json!("true"), &json!("QUELDRIN SHIPPING"), &json!("2026-12-18")), "an alias, one letter missing: {got}");
    assert_eq!((&got[3][0], &got[3][4]), (&json!(null), &json!(null)), "a blank name was not screened: {got}");

    // Read again with nothing changed, it is the same table in memory: a list takes a moment to make ready.
    let table = || cobolt_project_tools::insight_reference::load(&root).unwrap().0.remove(0).table;
    assert!(std::sync::Arc::ptr_eq(&table(), &table()));

    // Updated: the new list answers, and the threshold the developer wrote stays.
    let cref = dir.join("insights/reference/sanctions_ofac.cref");
    let text = std::fs::read_to_string(&cref).unwrap().replace("match = \"screening\"\n", "match = \"screening\"\nthreshold = 97\n");
    std::fs::write(&cref, text).unwrap();
    std::fs::write(dir.join("data/SDN-new.XML"), sanctions_xml("12/22/2026", "NORTHWIND TRADERS")).unwrap();
    ok(&mut t, "reference_install", json!({"dataset": "sanctions_ofac", "path": "data/SDN-new.XML"}));
    let got = rows(&host);
    assert_eq!((&got[1][0], &got[1][4], &got[2][0]), (&json!("true"), &json!("2026-12-22"), &json!("false")), "{got}");
    refused(&mut t, "reference_install", json!({"dataset": "sanctions_ofac", "path": "data/SDN.XML"}), "which is older");
    refused(&mut t, "reference_install", json!({"dataset": "sanctions_eu", "path": "data/SDN.XML"}), "not the EU's");
    refused(&mut t, "reference_install", json!({"dataset": "sanctions_mars"}), "the datasets are");
    refused(&mut t, "reference_install", json!({"dataset": "sanctions_ofac", "path": "../SDN.XML"}), "");
    assert_eq!(rows(&host), got, "a refusal changes nothing");
    clean(&dir);
}

/// Spec 118 T22: a connector is written once, holds no key, is offered to a flow with who receives the values, is never
/// asked by a preview, and a published version freezes it.
#[test]
fn an_outside_service_is_added_and_a_query_says_what_it_sends() {
    use cobolt_project_tools::insight_draft::History;
    use cobolt_project_tools::insight_flow as flow;
    let dir = project("connectors");
    let mut t = tools(&dir);
    let a = ok(&mut t, "connector_add", json!({"preset": "gleif"}));
    assert_eq!((a["provider"].as_str(), a["sendsTo"].as_str(), a["rel"].as_str()), (Some("web.gleif"), Some("GLEIF"), Some("insights/reference/gleif.cconn")), "{a}");
    assert_eq!((a["catalogue"]["tier"].as_u64(), a["catalogue"]["sendsTo"].as_str()), (Some(3), Some("GLEIF")), "{a}");
    refused(&mut t, "connector_add", json!({"preset": "gleif"}), "already");
    refused(&mut t, "connector_add", json!({"preset": "wikidata"}), "the presets are");
    refused(&mut t, "connector_add", json!({}), "either");
    let blank = cobolt_project_tools::insight_connector::preset("my_service").unwrap().text;
    refused(&mut t, "connector_add", json!({"definition": format!("api_key = \"x\"\n{blank}")}), "a credential never goes in a project file");
    let b = ok(&mut t, "connector_add", json!({"definition": blank.replace("# auth =", "auth =").replace("my_service", "ratings")}));
    assert_eq!(b["keyEnvironmentVariable"], "MY_SERVICE_KEY", "{b}");
    let manifest = std::fs::read_to_string(std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).find(|p| p.to_string_lossy().ends_with(".project.toml")).unwrap()).unwrap();
    assert!(manifest.contains("insights/reference/gleif.cconn") && manifest.contains("insights/reference/ratings.cconn"), "{manifest}");

    let root = cobolt_project_tools::ProjectRoot::open(&dir).unwrap();
    let mut host = HeadlessHost::new(&dir, "test");
    let mut history = History::default();
    flow::create(&mut host, &root, "targets_rated", "").unwrap();
    let add = |node: Value| json!([{"op": "add", "path": "/nodes/-", "value": node}]);
    for node in [
        json!({"id": "t", "kind": "source", "source": "TARGETS"}),
        json!({"id": "g", "kind": "enrich", "inputs": ["t"], "provider": "web.gleif", "map": {"lei": "region"}, "add": {"legal_name": "legal_name"}}),
        json!({"id": "out", "kind": "output", "inputs": ["g"], "fields": [{"column": "legal_name", "label": "Company", "role": "dimension"}]}),
    ] {
        flow::apply_patch(&mut host, &root, "targets_rated", &add(node), &mut history).unwrap();
    }
    let opened = flow::open(&root, "targets_rated").unwrap();
    let texts = |o: &Value| o["analysis"]["problems"].as_array().unwrap().iter().filter_map(|p| p["text"].as_str().map(str::to_string)).collect::<Vec<_>>();
    let why = texts(&opened).join("\n");
    assert!(why.contains("sends values to GLEIF: write its purpose first") && why.contains("must be materialized"), "{why}");
    let patch = json!([{"op": "add", "path": "/nodes/1/purpose", "value": "Know our buyers"}, {"op": "add", "path": "/refresh", "value": {"mode": "materialized"}}]);
    flow::apply_patch(&mut host, &root, "targets_rated", &patch, &mut history).unwrap();
    assert_eq!(texts(&flow::open(&root, "targets_rated").unwrap()), Vec::<String>::new());
    flow::preview(&host, &root, "targets_rated", "t").unwrap();
    let e = flow::preview(&host, &root, "targets_rated", "g").unwrap_err().to_string();
    assert!(e.contains("runs only when the query is refreshed"), "{e}");

    // Damaged by hand: said, and offered to no step.
    std::fs::write(dir.join("insights/reference/gleif.cconn"), "format = 1\n").unwrap();
    let opened = flow::open(&root, "targets_rated").unwrap();
    let why = opened["sourceProblems"].as_array().unwrap().iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n");
    assert!(why.contains("insights/reference/gleif.cconn"), "{why}");
    clean(&dir);
}

/// Spec 118 T24 (R29, AC8): the example's sales model converts to a flow with its fields; the flow's revenue is the
/// ledger's, row for row (no join repeats a ledger row), and the model stays. The oficina model's order lines and
/// payments are named as joins that may repeat rows.
#[test]
fn the_examples_models_convert_to_flows_and_say_which_joins_may_repeat_rows() {
    let dir = project("convert");
    let mut t = tools(&dir);
    let model_before = std::fs::read_to_string(dir.join("insights/models/sales.csem")).unwrap();
    let c = ok(&mut t, "model_to_flow", json!({"name": "sales", "flow": "sales_flow", "label": "Sales (flow)"}));
    assert_eq!((c["flow"].as_str(), c["file"].as_str(), c["model"].as_str()), (Some("sales_flow"), Some("insights/flows/sales_flow.cflow"), Some("insights/models/sales.csem")), "{c}");
    assert_eq!(c["problems"], json!([]), "{c}");
    assert_eq!(c["notes"], json!([]), "customers and tickets are joined on their keys: {c}");
    let model = ok(&mut t, "model_describe", json!({"name": "sales"}));
    let mut wanted: Vec<String> = ["dimensions", "measures"].iter().flat_map(|k| model["model"][k].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap().to_string())).collect();
    let mut got: Vec<String> = c["fields"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap().to_string()).collect();
    wanted.sort();
    got.sort();
    assert_eq!(got, wanted);
    assert_eq!(std::fs::read_to_string(dir.join("insights/models/sales.csem")).unwrap(), model_before, "the model stays");
    assert!(std::fs::read_to_string(dir.join("PowerInsights.project.toml")).unwrap().contains("insights/flows/sales_flow.cflow"));

    // The numbers: the flow's revenue adds up to the ledger's.
    let root = cobolt_project_tools::root::ProjectRoot::open(&dir).unwrap();
    let host = HeadlessHost::new(&dir, "test");
    let sum = |node: &str| -> (usize, f64) {
        let p = cobolt_project_tools::insight_flow::preview_page(&host, &root, "sales_flow", node, cobolt_project_tools::insight_flow::Page { offset: 0, sort: None, desc: false }).unwrap();
        let at = p["columns"].as_array().unwrap().iter().position(|c| c["name"] == "revenue").unwrap();
        let total = p["total"].as_u64().unwrap() as usize;
        assert!(total <= p["limit"].as_u64().unwrap() as usize, "one page holds them all");
        (total, p["rows"].as_array().unwrap().iter().map(|r| r[at].as_str().unwrap_or("0").parse::<f64>().unwrap()).sum())
    };
    let (ledger_rows, ledger) = sum("ledger");
    let (flow_rows, flowed) = sum("with_tickets");
    assert!(ledger_rows > 0, "the example's ledger has rows");
    assert_eq!(flow_rows, ledger_rows, "every ledger row has its customer, and a customer's month has one ticket row at most");
    assert!((ledger - flowed).abs() < 0.005, "revenue {ledger} became {flowed}");

    refused(&mut t, "model_to_flow", json!({"name": "sales", "flow": "sales_flow"}), "has a query sales_flow already");
    refused(&mut t, "model_to_flow", json!({"name": "sales", "flow": "ledger"}), "a query needs a name of its own");
    refused(&mut t, "model_to_flow", json!({"name": "sales", "flow": "Sales Flow"}), "");

    // Tickets joined on the customer alone: a customer has a ticket row for each month.
    let loose = model_before.replace("name   = \"sales\"", "name   = \"loose\"").replace(r#"on    = [["cust_id", "cust_id"], ["month", "month"]]"#, r#"on    = [["cust_id", "cust_id"]]"#);
    assert!(loose.contains("\"loose\"") && !loose.contains("[\"month\", \"month\"]"), "{loose}");
    std::fs::write(dir.join("insights/models/loose.csem"), loose).unwrap();
    let manifest = std::fs::read_to_string(dir.join("PowerInsights.project.toml")).unwrap();
    std::fs::write(dir.join("PowerInsights.project.toml"), manifest.replacen("models = [", "models = [\"insights/models/loose.csem\", ", 1)).unwrap();
    let o = ok(&mut t, "model_to_flow", json!({"name": "loose", "flow": "loose_flow"}));
    let notes = o["notes"].to_string();
    assert!(notes.contains("tickets") && notes.contains("may repeat rows") && notes.contains("A sum of"), "{o}");
    clean(&dir);
}

/// Spec 124 R22: an agent gives an insight a filter, and reads it back.
#[test]
fn an_agent_adds_a_filter_and_describe_lists_it() {
    let dir = project("filter");
    let mut t = tools(&dir);
    let id = "sales-performance-2026";
    let field = {
        let d = ok(&mut t, "insight_describe", json!({ "name": id }));
        assert!(d["insight"].get("filters").is_none());
        d["insight"]["pages"][0]["visuals"].as_array().unwrap().iter().find(|v| v["type"] == "column" || v["type"] == "bar").unwrap()["dim"].as_str().unwrap().to_string()
    };
    let v = ok(&mut t, "insight_add_filter", json!({ "name": id, "field": field, "label": "Pick one", "kind": "values", "values": ["North"] }));
    assert_eq!(v["changed"], true);
    let d = ok(&mut t, "insight_describe", json!({ "name": id }));
    let f = &d["insight"]["filters"][0];
    assert_eq!((f["field"].as_str(), f["label"].as_str(), f["kind"].as_str(), &f["default"]), (Some(field.as_str()), Some("Pick one"), Some("values"), &json!({ "values": ["North"] })));
    refused(&mut t, "insight_add_filter", json!({ "name": id, "field": field }), "has a filter already");
    refused(&mut t, "insight_add_filter", json!({ "name": id, "field": "no_such" }), "is not a field of the insight's queries");
    refused(&mut t, "insight_add_filter", json!({ "name": id, "field": "x", "kind": "slider" }), "'kind' is values, range or period");
    clean(&dir);
}

/// A parameter of the insight's address: added alone, and as what a filter starts with.
#[test]
fn an_agent_adds_a_parameter_and_links_a_filter_to_it() {
    let dir = project("parameter");
    let mut t = tools(&dir);
    let id = "sales-performance-2026";
    refused(&mut t, "insight_add_parameter", json!({ "name": id, "parameter": "channel", "filter": "channel" }), "Add it with insight_add_filter first");
    ok(&mut t, "insight_add_filter", json!({ "name": id, "field": "channel", "kind": "values" }));
    let v = ok(&mut t, "insight_add_parameter", json!({ "name": id, "parameter": "channel", "list": true, "default": ["Web"], "filter": "channel" }));
    assert_eq!(v["changed"], true);
    ok(&mut t, "insight_add_parameter", json!({ "name": id, "parameter": "since", "type": "date" }));
    let d = ok(&mut t, "insight_describe", json!({ "name": id }));
    assert_eq!(d["insight"]["parameters"], json!([{ "name": "channel", "type": "text", "list": true, "default": ["Web"] }, { "name": "since", "type": "date" }]));
    assert_eq!(d["insight"]["filters"][0]["param"], json!({ "value": "channel" }));
    refused(&mut t, "insight_add_parameter", json!({ "name": id, "parameter": "since" }), "Two parameters are named since");
    refused(&mut t, "insight_add_parameter", json!({ "name": id, "parameter": "Since when" }), "is not a parameter's name");
    refused(&mut t, "insight_add_parameter", json!({ "name": id, "parameter": "year", "type": "integer", "default": ["soon"] }), "takes a whole number");
    refused(&mut t, "insight_add_parameter", json!({ "name": id, "parameter": "year", "type": "year" }), "'type' is text");
    clean(&dir);
}
