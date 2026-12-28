// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Paper report pages in the player (spec 117 T78): the page's card, its rows part by part, its sheets.

use cobolt_insight::model::FormFactor;
use cobolt_insight::player::Answered;
use cobolt_web_part_insight::cross::Gesture;
use cobolt_web_part_insight::Player;
use serde_json::{json, Value};

fn text(id: &str, what: Value) -> Value {
    json!({ "id": id, "x": 0.0, "y": 0.0, "w": 400.0, "h": 20.0, "what": what })
}

fn player() -> Player {
    let page = |id: &str, rows: Value, bands: Value| json!({ "id": id, "name": id, "visuals": [], "paper": { "rows": rows, "bands": bands } });
    let doc = json!({ "format": 2, "insight": { "id": "bills", "name": "Bills & co", "pictures": { "logo": "data:image/png;base64,iVBORw0KGgo=" }, "pages": [
        page("invoice", json!({ "query": "q" }), json!([
            { "kind": "pageHeader", "height": 40.0, "elements": [text("h", json!({ "text": { "text": "{insight} for {user} ({access})" } })), { "id": "l", "x": 500.0, "y": 0.0, "w": 40.0, "h": 40.0, "what": { "image": { "asset": "logo" } } }] },
            { "kind": "detail", "height": 20.0, "elements": [text("d", json!({ "text": { "text": "{no}" } }))] },
        ])),
        page("terms", json!({ "inline": { "fields": ["c"], "rows": [["One."], ["Two."]] } }), json!([{ "kind": "detail", "height": 600.0, "elements": [text("t", json!({ "text": { "text": "{c}" } }))] }])),
    ] }, "fields": { "q": [{ "name": "no", "label": "No", "kind": "dimension", "ty": "integer" }] } });
    Player::open(&doc.to_string()).unwrap()
}

/// The part of the rows a frame asks for, answered as the Backend answers it.
fn answered(rows: std::ops::Range<usize>, total: usize, digest: &str) -> Answered {
    let rows: Vec<Value> = rows.map(|n| json!([n])).collect();
    let body = json!({ "columns": ["no"], "rows": rows, "total": total, "digest": digest, "user": "ana", "access": "Region is South" });
    Answered::read(&json!({ "IA-STATUS": "00", "IA-TRUNCATED": "N", "IA-MESSAGE": "", "IA-JSON": body.to_string() })).unwrap()
}

/// The record a step's frame sends.
fn asked(step: &Value) -> Value {
    let frame: Value = serde_json::from_str(step["frame"].as_str().unwrap_or_else(|| panic!("no frame: {step}"))).unwrap();
    for word in ["SELECT", "FROM", "WHERE"] {
        assert!(!frame.to_string().contains(word), "the page sends {word}: {frame}");
    }
    frame["args"][0]["json"].clone()
}

#[test]
fn the_rows_come_in_parts_and_end_as_sheets() {
    let mut p = player();
    let step = |p: &mut Player, a: Option<Answered>| p.paper("invoice", "3", a, "2026-12-24 09:00:00", "en").unwrap();
    let first = step(&mut p, None);
    assert_eq!(asked(&first)["IQ-VISUAL"], "@rows");
    let second = step(&mut p, Some(answered(0..60, 100, "a")));
    assert_ne!(asked(&first), asked(&second), "the second part starts further on");
    let done = step(&mut p, Some(answered(60..100, 100, "a")));
    let sheets = done["sheets"].as_u64().unwrap() as usize;
    assert!(sheets > 1, "{done}");
    assert_eq!(done["problems"], json!([]));
    let all: Vec<String> = (0..sheets).map(|n| p.sheet(n).unwrap()).collect();
    assert!(all[0].contains("Bills &amp; co for ana (Region is South)"), "{}", all[0]);
    assert!(all[0].contains("data:image/png;base64,iVBORw0KGgo="), "the insight's own picture");
    assert!(all[sheets - 1].contains(">99<"), "the last row is on the last sheet");
    assert_eq!(p.sheet(sheets).unwrap_err(), format!("There is no sheet {}.", sheets + 1));
}

#[test]
fn a_refusal_is_said_and_no_sheet_stays() {
    let mut p = player();
    p.paper("terms", "3", None, "", "en").unwrap();
    assert!(p.sheet(0).is_ok());
    p.paper("invoice", "3", None, "", "en").unwrap();
    assert!(p.sheet(0).is_err(), "the sheets of the page before are gone");
    let no = Answered { status: "90".into(), message: "Not allowed.".into(), ..Answered::default() };
    assert_eq!(p.paper("invoice", "3", Some(no), "", "en").unwrap_err(), "Not allowed.");
    assert!(p.sheet(0).is_err());
}

#[test]
fn rows_kept_in_the_insight_ask_nothing() {
    let mut p = player();
    let done = p.paper("terms", "3", None, "", "en").unwrap();
    assert_eq!((&done["frame"], &done["sheets"]), (&Value::Null, &json!(2)));
    assert!(p.sheet(1).unwrap().contains("Two."));
}

#[test]
fn the_page_has_one_card_and_a_slicer_asks_its_rows_again() {
    let mut p = player();
    let s = p.skeleton("invoice", FormFactor::Desktop).unwrap();
    assert_eq!(s["paper"], json!(true));
    assert!(s["html"].as_str().unwrap().contains("data-visual=\"@rows\""));
    assert_eq!(p.requests("invoice", "3").unwrap(), json!([{ "visual": "@rows", "paper": true }]));
    let plain = asked(&p.paper("invoice", "3", None, "", "en").unwrap());
    let out = p.gesture("invoice", "3", Gesture::Slice { field: "no", values: &[json!("7")], from: None, to: None }).unwrap();
    assert_eq!(out["requests"], json!([{ "visual": "@rows", "paper": true }]));
    assert_ne!(asked(&p.paper("invoice", "3", None, "", "en").unwrap()), plain, "the slicer goes with the request");
    // Terms has no query, so nothing there is asked again.
    assert_eq!(p.requests("terms", "3").unwrap(), json!([{ "visual": "@rows", "paper": true }]));
}

/// What the address gives: a value the sheet prints and its filter starts with, and one it does not take, said to the reader.
#[test]
fn a_parameter_of_the_address_is_printed_and_starts_its_filter() {
    let doc = json!({ "format": 2, "insight": { "id": "bills", "name": "Bills", "parameters": [{ "name": "no", "type": "integer", "list": true }, { "name": "since", "type": "date" }],
        "filters": [{ "id": "f", "field": "no", "label": "Bill", "kind": "values", "param": { "value": "no" } }],
        "pages": [{ "id": "invoice", "name": "Invoice", "visuals": [], "paper": { "rows": { "query": "q" }, "bands": [{ "kind": "detail", "height": 20.0, "elements": [text("d", json!({ "text": { "text": "{no} of {param:no}" } }))] }] } }] },
        "fields": { "q": [{ "name": "no", "label": "No", "kind": "dimension", "ty": "integer" }] } });
    let given = cobolt_insight::parameters::from_query("?no=7&no=8&since=soon&other=1");
    let mut p = Player::open_with(&doc.to_string(), "2026-12-26", &given).unwrap();
    let said = p.summary()["problems"].to_string();
    assert!(said.contains("since") && !said.contains("[]"), "{said}");
    let step = p.paper("invoice", "3", None, "2026-12-26 09:00:00", "en").unwrap();
    let filters = asked(&step)["IQ-FILTERS"].to_string();
    assert!(filters.contains('7') && filters.contains('8'), "{filters}");
    p.paper("invoice", "3", Some(answered(7..9, 2, "a")), "2026-12-26 09:00:00", "en").unwrap();
    assert!(p.sheet(0).unwrap().contains(">7 of 7, 8<"), "{}", p.sheet(0).unwrap());
}
