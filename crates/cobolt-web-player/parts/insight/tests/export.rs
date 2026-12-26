// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The page's data as files (spec 117 §13): what its visuals show and nothing else, and the rows of a report page.

use cobolt_insight::player::Answered;
use cobolt_web_part_insight::Player;
use serde_json::{json, Value};

fn player() -> Player {
    let visual = |id: &str, title: &str| json!({ "id": id, "type": "column", "title": title, "query": "q", "dim": "region", "measure": "revenue", "layout": { "desktop": { "x": 0, "y": 0, "w": 4, "h": 4 } } });
    let doc = json!({ "format": 2, "insight": { "id": "sales-2026", "name": "Sales", "export": ["xml", "CSV", "PDF"], "pages": [
        { "id": "overview", "name": "Overview", "visuals": [visual("v-region", "By region"), visual("v-other", "Others")] },
        { "id": "terms", "name": "Terms", "visuals": [], "paper": { "rows": { "inline": { "fields": ["c"], "rows": [["One, two"], ["Three"]] } }, "bands": [] } },
    ] }, "fields": { "q": [{ "name": "region", "label": "Region", "kind": "dimension", "ty": "text" }, { "name": "revenue", "label": "Revenue", "kind": { "measure": "sum" }, "ty": "decimal" }] } });
    Player::open(&doc.to_string()).unwrap()
}

fn answer(truncated: bool) -> Value {
    json!({ "status": if truncated { "10" } else { "00" }, "truncated": truncated, "message": "", "columns": ["region", "revenue"], "rows": [["South", 12.5], ["North", null]] })
}

#[test]
fn a_page_is_saved_as_it_is_shown() {
    let p = player();
    assert_eq!(p.summary()["export"], json!(["CSV", "XML"]), "the formats of data the insight lists, in one order");
    let ask = |format: &str, answers: Value, messages: Value| p.export(&json!({ "page": "overview", "version": "3", "format": format, "answers": answers, "messages": messages }));

    let both = ask("CSV", json!({ "v-region": answer(false), "v-other": answer(true) }), json!({})).unwrap();
    assert_eq!(both["files"][0], json!({ "name": "sales-2026-overview-v-region.csv", "text": "region,revenue\r\nSouth,12.5\r\nNorth,\r\n" }));
    assert_eq!(both["files"][1]["name"], "sales-2026-overview-v-other.csv");
    assert!(both["problems"][0].as_str().unwrap().starts_with("Others: the Backend left rows out"), "{both}");

    // A visual whose data was refused is not in the file, and is said; one alone is one file.
    let one = ask("json", json!({ "v-region": answer(false) }), json!({ "v-other": "Restricted." })).unwrap();
    assert_eq!((one["files"].as_array().unwrap().len(), one["files"][0]["name"].as_str(), &one["problems"]), (1, Some("sales-2026-overview.json"), &json!(["Others: Restricted."])));
    let text = one["files"][0]["text"].as_str().unwrap();
    assert!(text.contains("South") && !text.contains("v-other"), "{text}");

    assert_eq!(ask("CSV", json!({}), json!({ "v-region": "Restricted.", "v-other": "Restricted." })).unwrap_err(), "By region: Restricted.");
    assert_eq!(ask("CSV", json!({}), json!({})).unwrap_err(), "This page has no data to export.");
    assert_eq!(ask("PDF", json!({}), json!({})).unwrap_err(), "PDF is not a format of data.");
}

/// Explain (§13): the sentences come from the answer the page has, with the rows they cite.
#[test]
fn a_visual_is_explained_from_its_own_answer() {
    let p = player();
    let ask = |visual: &str, answer: Value| p.explain(&json!({ "page": "overview", "visual": visual, "answer": answer }));
    let said = json!(ask("v-region", answer(true)).unwrap());
    let facts: Vec<&str> = said["facts"].as_array().unwrap().iter().map(|f| f["text"].as_str().unwrap()).collect();
    assert_eq!(facts, ["Revenue is 12.5 for South.", "1 row has no value, and is left out of this.", "The Backend left rows out: this is about the ones it sent."]);
    assert_eq!((&said["facts"][1]["rows"], &said["columns"], &said["rows"]), (&json!([1]), &json!(["Region", "Revenue"]), &json!([["South", "12.5"], ["North", "—"]])));
    assert_eq!(ask("v-none", answer(false)).unwrap_err(), "Page overview has no visual v-none.");
}

#[test]
fn a_report_page_is_saved_as_its_rows() {
    let mut p = player();
    let ask = |p: &Player| p.export(&json!({ "page": "terms", "version": "3", "format": "CSV" }));
    assert_eq!(ask(&p).unwrap_err(), "The rows of this page are still being read.");
    p.paper("terms", "3", None::<Answered>, "", "en").unwrap();
    assert_eq!(ask(&p).unwrap()["files"], json!([{ "name": "sales-2026-terms.csv", "text": "c\r\n\"One, two\"\r\nThree\r\n" }]));
}
