// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T78: `SaveAsPdf` and `Print` of an insight's paper report page write its own sheets. The rows come from the
//! Backend, part by part, under the slicers the page's reader set, else the insight's defaults and the form's filters; a
//! refusal writes no file. `InsightExport` writes the same rows as data, or the same sheets as pictures.
#![cfg(feature = "pdf")]

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use cobolt_runtime::viewer_door::{self, ViewerSide, ViewerState};
use cobolt_wire::call::{CallReply, CallRequest, Transport};
use cobolt_wire::CallError;
use serde_json::{json, Value};

#[derive(Default)]
struct Side {
    props: HashMap<String, String>,
    events: Vec<String>,
}

impl ViewerSide for Side {
    fn name(&self) -> &str {
        "VWR-1"
    }
    fn get(&self, prop: &str) -> String {
        self.props.get(&prop.to_ascii_uppercase()).cloned().unwrap_or_default()
    }
    fn get_opt(&self, prop: &str) -> Option<String> {
        self.props.get(&prop.to_ascii_uppercase()).cloned()
    }
    fn set(&mut self, prop: &str, value: String) {
        self.props.insert(prop.to_ascii_uppercase(), value);
    }
    fn put_quiet(&mut self, prop: &str, value: String) {
        self.set(prop, value);
    }
    fn event(&mut self, name: &str) {
        self.events.push(name.to_string());
    }
    fn sign_in_connection(&self, _control: &str) -> Option<String> {
        None
    }
}

/// The Backend: 100 rows, 40 at a time; the region North is refused. Every request is kept.
struct Backend;
static ASKED: Mutex<Vec<Value>> = Mutex::new(Vec::new());

impl Transport for Backend {
    fn call(&mut self, request: &CallRequest) -> Result<CallReply, CallError> {
        let record: Value = serde_json::from_str(&request.args[0].json).unwrap();
        if record["IQ-PAGE"] == "board" {
            // A dashboard's visual: two rows; the one named v-shut is not this user's.
            let shut = record["IQ-VISUAL"] == "v-shut" || record["IQ-FILTERS"].as_str().unwrap().contains("North");
            ASKED.lock().unwrap().push(record);
            let answer = if shut {
                json!({ "IA-STATUS": "90", "IA-TRUNCATED": "N", "IA-MESSAGE": "North is not yours.", "IA-JSON": "" })
            } else {
                json!({ "IA-STATUS": "00", "IA-TRUNCATED": "N", "IA-MESSAGE": "", "IA-JSON": json!({ "columns": ["region", "no"], "rows": [["South", 40], ["East", 60]] }).to_string() })
            };
            return Ok(CallReply { returning: Some(answer.to_string()), ..Default::default() });
        }
        let rows: Value = serde_json::from_str(record["IQ-FILTERS"].as_str().unwrap()).unwrap();
        let from = rows["from"].as_u64().unwrap();
        let refused = rows.to_string().contains("North");
        ASKED.lock().unwrap().push(record);
        let sent: Vec<Value> = (from..100.min(from + 40)).map(|n| json!([n + 1, "South"])).collect();
        let body = json!({ "columns": ["no", "region"], "rows": sent, "total": 100, "digest": "a", "user": "ana", "access": "" }).to_string();
        let answer = if refused {
            json!({ "IA-STATUS": "90", "IA-TRUNCATED": "N", "IA-MESSAGE": "North is not yours.", "IA-JSON": "" })
        } else {
            json!({ "IA-STATUS": "00", "IA-TRUNCATED": "N", "IA-MESSAGE": "", "IA-JSON": body })
        };
        Ok(CallReply { returning: Some(answer.to_string()), ..Default::default() })
    }
}

/// The slicers of each request since the last look, and the rows each starts from.
fn asked() -> Vec<(Value, u64)> {
    let read = |r: Value| {
        assert_eq!((&r["IQ-VISUAL"], &r["IQ-PAGE"], &r["IQ-VERSION"]), (&json!("@rows"), &json!("bill"), &json!("1")));
        let rows: Value = serde_json::from_str(r["IQ-FILTERS"].as_str().unwrap()).unwrap();
        (rows["slicers"].clone(), rows["from"].as_u64().unwrap())
    };
    std::mem::take(&mut *ASKED.lock().unwrap()).into_iter().map(read).collect()
}

/// The visuals of the dashboard page asked since the last look, each with its filters.
fn asked_of(page: &str) -> Vec<(String, Value)> {
    let read = |r: Value| {
        assert_eq!((&r["IQ-PAGE"], &r["IQ-VERSION"]), (&json!(page), &json!("1")));
        (r["IQ-VISUAL"].as_str().unwrap().to_owned(), serde_json::from_str(r["IQ-FILTERS"].as_str().unwrap()).unwrap_or(Value::Null))
    };
    std::mem::take(&mut *ASKED.lock().unwrap()).into_iter().filter(|r| r["IQ-PAGE"] == page).map(read).collect()
}

fn call(side: &mut Side, method: &str, args: &[&str]) {
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    assert!(viewer_door::method(&mut ViewerState::default(), side, method, &args).is_some());
}

#[test]
fn a_paper_page_is_saved_and_printed_from_its_own_rows() {
    let root = tempfile::tempdir().unwrap();
    let el = |x: f64, field: &str| json!({ "id": field, "x": x, "y": 0.0, "w": 200.0, "h": 20.0, "what": { "field": { "field": field } } });
    let bars = |id: &str, title: &str| json!({ "id": id, "type": "column", "title": title, "query": "q", "dim": "region", "measure": "no", "layout": { "desktop": { "x": 0, "y": if id == "v-open" { 0 } else { 4 }, "w": 12, "h": 4 } } });
    let insight = json!({
        "format": 1, "id": "bills", "name": "Bills",
        "filters": [{ "id": "f", "field": "region", "label": "Region", "kind": "values", "default": { "values": ["South"] } }],
        "queries": [{ "id": "q", "name": "Bill", "source": "x", "lang": "sql", "text": "" }],
        "pages": [{ "id": "bill", "name": "Bill", "visuals": [], "paper": { "rows": { "query": "q" }, "bands": [{ "kind": "detail", "height": 24.0, "elements": [el(0.0, "no"), el(220.0, "region")] }] } }, {
            "id": "board", "name": "Board", "visuals": [bars("v-open", "Bills by region"), bars("v-shut", "Closed")],
        }],
    });
    let mut doc = cobolt_insight::player::PlayerDoc::new(&serde_json::from_value(insight.clone()).unwrap(), &Default::default());
    let field = |name: &str, kind: Value, ty: &str| json!({ "name": name, "label": name, "kind": kind, "ty": ty });
    doc.fields.insert("q".into(), serde_json::from_value(json!([field("no", json!({ "measure": "sum" }), "integer"), field("region", json!("dimension"), "text")])).unwrap());
    cobolt_insight::version::testing::publish_with(root.path(), "bills", &[&insight.to_string()], &[("bundle/insight.json".into(), doc.to_json().into_bytes())]).unwrap();
    cobolt_forms::assets::set_base(root.path());
    assert!(cobolt_runtime::interpreter::remote::set_default_transport_factory(|| Some(Box::new(Backend) as Box<dyn Transport>)));

    let mut side = Side::default();
    side.set("Source", "insight:bills".into());
    viewer_door::written(&mut side, "Source", "insight:bills");
    assert_eq!(side.get("InsightVersion"), "1", "{}", side.get("LastError"));
    side.events.clear();

    // Before the page asked for anything: the insight's own default.
    let south = json!([{ "field": "region", "values": ["South"] }]);
    let out = root.path().join("bill.pdf");
    call(&mut side, "SAVEASPDF", &[out.to_str().unwrap()]);
    assert_eq!((side.events.as_slice(), side.get("LastError").as_str()), (&["onSaveComplete".to_string()][..], ""));
    assert_eq!(asked(), [(south.clone(), 0), (south.clone(), 40), (south, 80)]);
    let sheets = pages(&out);
    assert!(sheets > 1);
    assert_eq!(side.get("PrintedSheets"), sheets.to_string());

    // The form's filter takes the place of the default; then what the reader set on the page, of both.
    side.set("InsightFilters", json!({ "slicers": [{ "field": "region", "values": ["East"] }] }).to_string());
    call(&mut side, "PRINT", &[]);
    assert_eq!(asked()[0].0, json!([{ "field": "region", "values": ["East"] }]));
    assert_eq!(pages(Path::new(&side.get(viewer_door::PRINT_REQUEST))), sheets);
    side.set("_InsightRows", json!({ "page": "bill", "slicers": [{ "field": "no", "from": "1", "to": "9" }] }).to_string());
    call(&mut side, "SAVEASPDF", &[out.to_str().unwrap()]);
    assert_eq!(asked()[0].0, json!([{ "field": "no", "from": "1", "to": "9" }]));

    // Refused: the reason, and no file.
    side.events.clear();
    side.set("_InsightRows", json!({ "page": "bill", "slicers": [{ "field": "region", "values": ["North"] }] }).to_string());
    let none = root.path().join("none.pdf");
    call(&mut side, "SAVEASPDF", &[none.to_str().unwrap()]);
    assert_eq!((side.events.as_slice(), side.get("LastError").as_str()), (&["onError".to_string()][..], "North is not yours."));
    assert!(!none.exists());
    // The dashboard page: each visual asked with what the page last asked with, drawn, and the refused one said.
    side.events.clear();
    asked_of("board");
    call(&mut side, "INSIGHTGOTOPAGE", &["board"]);
    side.events.clear();
    side.set("_InsightRows", json!({ "page": "board", "slicers": [{ "field": "region", "values": ["East"] }], "selections": [{ "visual": "v-open", "field": "region", "values": ["South"] }] }).to_string());
    let board = root.path().join("board.pdf");
    call(&mut side, "SAVEASPDF", &[board.to_str().unwrap()]);
    assert_eq!((side.events.as_slice(), side.get("LastError").as_str()), (&["onSaveComplete".to_string()][..], "Closed: North is not yours."));
    assert_eq!(pages(&board).to_string(), side.get("PrintedSheets"));
    let east = json!([{ "field": "region", "values": ["East"] }]);
    assert_eq!(
        asked_of("board"),
        [("v-open".to_owned(), json!({ "slicers": east.clone() })), ("v-shut".to_owned(), json!({ "slicers": east, "selections": [{ "visual": "v-open", "field": "region", "values": ["South"] }] }))],
        "a selection filters the other visuals, not its own"
    );
    // Nothing of it may be read: the reason, and no file.
    side.events.clear();
    side.set("_InsightRows", json!({ "page": "board", "slicers": [{ "field": "region", "values": ["North"] }] }).to_string());
    call(&mut side, "SAVEASPDF", &[none.to_str().unwrap()]);
    assert_eq!((side.events.as_slice(), side.get("LastError").as_str()), (&["onError".to_string()][..], "North is not yours."));
    assert!(!none.exists());
    exports(&mut side, root.path());
    asked_of("board");
    // A sign-in control the form does not have: nothing is asked as somebody else.
    asked();
    side.set("InsightIdentity", "COG-9".into());
    call(&mut side, "SAVEASPDF", &[none.to_str().unwrap()]);
    assert!(side.get("LastError").contains("COG-9") && asked().is_empty() && !none.exists());
}

/// `InsightExport` (§11.2) of the dashboard page, then of the paper page, which is left as the page shown.
fn exports(side: &mut Side, root: &Path) {
    let path = |name: &str| root.join(name).to_str().unwrap().to_owned();
    let read = |name: &str| std::fs::read_to_string(root.join(name)).unwrap();
    let mut export = |side: &mut Side, format: &str, name: &str| {
        side.events.clear();
        side.set("LastError", String::new());
        call(side, "INSIGHTEXPORT", &[format, &path(name)]);
        (side.events.join(","), side.get("LastError"))
    };
    let saved = |said: &str| ("onSaveComplete".to_owned(), said.to_owned());

    // Only what the form allows; and what the Backend refuses is in no file.
    assert_eq!(export(side, "CSV", "no.csv").0, "onError");
    side.set("InsightAllowExport", "All".into());
    assert_eq!(export(side, "JSON", "no.json"), ("onError".to_owned(), "North is not yours.".to_owned()));
    assert!(!root.join("no.csv").exists() && !root.join("no.json").exists());

    side.set("_InsightRows", json!({ "page": "board", "slicers": [{ "field": "region", "values": ["East"] }] }).to_string());
    asked_of("board");
    let said = saved("Closed: North is not yours.");
    assert_eq!(export(side, "csv", "board.csv"), said);
    assert_eq!(asked_of("board").len(), 2, "each visual asked, with the policies of the page's own requests");
    assert_eq!(read("board.csv"), "region,no\r\nSouth,40\r\nEast,60\r\n", "one visual was answered, so one file");
    assert_eq!(export(side, "JSON", "board.json"), said);
    let v: Value = serde_json::from_str(&read("board.json")).unwrap();
    assert_eq!((&v["insight"], &v["version"], &v["page"]), (&json!("bills"), &json!("1"), &json!("board")));
    assert_eq!(v["tables"].as_array().unwrap().len(), 1);
    assert_eq!((&v["tables"][0]["id"], &v["tables"][0]["rows"]), (&json!("v-open"), &json!([["South", 40], ["East", 60]])));
    assert_eq!(export(side, "XML", "board.xml"), said);
    assert!(read("board.xml").contains("<row><value column=\"region\">South</value><value column=\"no\">40</value></row>"));
    assert_eq!(export(side, "SQL", "board.sql"), said);
    assert!(read("board.sql").contains("INSERT INTO \"board_v-open\" (\"region\", \"no\") VALUES ('South', 40);"));
    assert_eq!(export(side, "PNG", "board.png"), said);
    let (w, h) = png(&root.join("board.png"));
    assert!(w > h && w > 2000, "a landscape sheet at twice its size: {w} x {h}");
    assert_eq!(export(side, "PDF", "again.pdf"), said);
    assert_eq!(pages(&root.join("again.pdf")), 1);

    // The paper page: all of its rows, whatever the parts they came in; a picture for each sheet.
    call(side, "INSIGHTGOTOPAGE", &["bill"]);
    side.set("_InsightRows", String::new());
    assert_eq!(export(side, "CSV", "bill.csv"), saved(""));
    let bill = read("bill.csv");
    assert_eq!((bill.lines().count(), bill.lines().next(), bill.lines().last()), (101, Some("no,region"), Some("100,South")));
    assert_eq!(export(side, "PNG", "bill.png"), saved(""));
    assert!(!root.join("bill.png").exists() && root.join("bill-1.png").exists() && root.join("bill-2.png").exists());
    let (w, h) = png(&root.join("bill-1.png"));
    assert!(h > w);
    assert!(std::fs::read_dir(root).unwrap().all(|f| !f.unwrap().path().to_string_lossy().ends_with(".part")));

    // A folder that is not there: the reason, and `onError`.
    let (event, why) = export(side, "CSV", "nowhere/bill.csv");
    assert!(event == "onError" && why.contains("could not write"), "{why}");
}

/// The width and height of a PNG.
fn png(path: &Path) -> (u32, u32) {
    let b = std::fs::read(path).unwrap();
    assert!(b.starts_with(b"\x89PNG"));
    let at = |i: usize| u32::from_be_bytes(b[i..i + 4].try_into().unwrap());
    (at(16), at(20))
}

fn pages(pdf: &Path) -> usize {
    let text: String = std::fs::read(pdf).unwrap().iter().map(|b| if b.is_ascii() { *b as char } else { '?' }).collect();
    assert!(text.starts_with("%PDF-"));
    text.matches("/Type/Page/").count()
}
