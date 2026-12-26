// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Asking in words (spec 117 M10), in the page: the frames it sends, what it says a model's visual shows, and the
//! visual drawn as every other is.

use cobolt_web_part_insight::{asked::read_reply, cross::Gesture, DrawRequest, Player};
use serde_json::{json, Value};

fn player() -> Player {
    let field = |name: &str, label: &str, kind: Value, ty: &str| json!({ "name": name, "label": label, "kind": kind, "ty": ty });
    let doc = json!({ "format": 2, "insight": { "id": "sales", "name": "Sales", "ask": true, "pages": [{ "id": "overview", "name": "Overview", "visuals": [
        { "id": "v-region", "type": "column", "title": "By region", "query": "q", "dim": "region", "measure": "revenue", "layout": { "desktop": { "x": 0, "y": 0, "w": 4, "h": 4 } } },
    ] }] }, "fields": { "q": [field("region", "Region", json!("dimension"), "text"), field("year", "Year", json!("dimension"), "integer"), field("revenue", "Revenue", json!({ "measure": "sum" }), "decimal")] } });
    Player::open(&doc.to_string()).unwrap()
}

fn plan() -> Value {
    json!({ "type": "bar", "query": "q", "title": "Best <regions>", "dim": "region", "measure": "revenue", "sort": "desc", "limit": 5, "filters": [{ "field": "year", "from": "2025", "to": "2026" }] })
}

#[test]
fn a_question_and_its_visual_are_asked_by_name() {
    let mut p = player();
    assert_eq!(p.summary()["ask"], true);
    let frame = p.ask(&json!({ "page": "overview", "version": "3", "question": " Best regions? " })).unwrap();
    assert!(frame.contains("INSIGHT-SERVICE") && frame.contains("@ask") && frame.contains("Best regions?"), "{frame}");
    assert!(p.ask(&json!({ "page": "overview", "question": " " })).is_err());

    let ask = |p: &Player| p.asked(&json!({ "page": "overview", "version": "3", "visual": "asked-1", "plan": plan() })).unwrap();
    let a = ask(&p);
    assert_eq!(a["shows"], "Sum of Revenue by Region · Year: 2025 to 2026 · the first 5");
    assert!(a["frame"].as_str().unwrap().contains("@asked") && a["colors"].is_object() && a["look"]["css"].is_object(), "{a}");
    // The page's filters reach it, and the page can tell that they changed.
    p.gesture("overview", "3", Gesture::Slice { field: "region", values: &[json!("South")], from: None, to: None }).unwrap();
    let b = ask(&p);
    assert!(b["filters"] != a["filters"] && b["frame"].as_str().unwrap().contains("South"), "{b}");

    let mut wrong = plan();
    wrong["measure"] = json!("salary");
    assert!(p.asked(&json!({ "page": "overview", "visual": "asked-1", "plan": wrong })).unwrap_err().contains("salary"));
}

#[test]
fn a_reply_is_a_plan_or_a_reason() {
    let answer = |status: &str, message: &str, body: Value| json!({ "IA-STATUS": status, "IA-MESSAGE": message, "IA-JSON": body.to_string() }).to_string();
    assert_eq!(read_reply(&answer("00", "", json!({ "plan": plan() }))).unwrap()["plan"]["title"], "Best <regions>");
    assert_eq!(read_reply(&answer("00", "", json!({ "cannot": "No weather here." }))).unwrap(), json!({ "cannot": "No weather here." }));
    assert_eq!(read_reply(&answer("90", "Sales takes no questions.", json!({}))).unwrap_err(), "Sales takes no questions.");
    assert!(read_reply("{}").is_err() && read_reply(&answer("00", "", json!({ "plan": { "type": "bar" } }))).is_err());
}

#[test]
fn an_asked_visual_is_drawn_as_the_page_draws_its_own() {
    let p = player();
    let draw = |plan: Value| {
        let r = json!({ "page": "overview", "visual": "asked-1", "plan": plan, "width": 400, "height": 240, "answer": { "status": "00", "truncated": false, "message": "", "columns": ["region", "revenue"], "rows": [["South", 12.5], ["North", 4]] } });
        p.draw(&DrawRequest::from_json(&r).unwrap())
    };
    let markup = draw(plan()).unwrap().markup;
    assert!(markup.contains("South") && markup.contains("<svg"), "{markup}");
    assert!(draw(Value::Null).unwrap_err().contains("asked-1"), "without its plan it is no visual of the page");
}
