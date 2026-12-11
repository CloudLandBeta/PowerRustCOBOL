// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T24 (R18, A17): cross-filtering, brushing and slicers in the player's part, on the
//! PowerInsights example.
//!
//! ```text
//! cargo test --manifest-path crates/cobolt-web-player/Cargo.toml -p cobolt-web-part-insight --test cross -- --nocapture
//! ```

use cobolt_insight::cross::{CrossFilter, Filters, Selection, Slicer};
use cobolt_insight::fields::Catalog;
use cobolt_insight::model::{DataSource, Insight, SemanticModel};
use cobolt_insight::player::{Answered, PlayerDoc};
use cobolt_insight::sql::Literal;
use cobolt_web_part_insight::cross::Gesture;
use cobolt_web_part_insight::{DrawRequest, Player};
use serde_json::{json, Value};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../examples/PowerInsights");

fn doc() -> PlayerDoc {
    let read = |rel: &str| std::fs::read_to_string(format!("{EXAMPLE}/{rel}")).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let sources: Vec<DataSource> = ["LEDGER", "CUSTMAST", "TICKETS", "TARGETS"].iter().map(|n| DataSource::from_toml(&read(&format!("insights/datasources/{n}.cdsrc"))).unwrap()).collect();
    let model = SemanticModel::from_toml(&read("insights/models/sales.csem")).unwrap();
    let insight = Insight::from_json(&read("insights/sales-performance-2026/insight.cins")).unwrap();
    PlayerDoc::freeze(&insight, &Catalog::new(&sources, Some(&model)).unwrap()).unwrap()
}

fn months() -> Answered {
    let rows = ["Jan", "Feb", "Mar", "Apr", "May", "Jun"].iter().zip([9750, 11025, 11700, 12375, 13250, 14125]).map(|(m, v)| vec![json!(m), json!(v)]).collect();
    Answered { status: "00".into(), columns: vec!["month".into(), "revenue".into()], rows, ..Answered::default() }
}

/// The statement each request sends: its `IQ-TEXT`, by visual.
fn sent(answer: &Value) -> Vec<(String, String)> {
    answer["requests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let frame: Value = serde_json::from_str(r["frame"].as_str().unwrap()).unwrap();
            (r["visual"].as_str().unwrap().to_string(), frame["args"][0]["json"]["IQ-TEXT"].as_str().unwrap().to_string())
        })
        .collect()
}

fn text(s: &str) -> Literal {
    Literal::Text(s.into())
}

/// A17: brushing Mar–Jun on the line re-queries every other visual on its query, each with the
/// statement `cobolt_insight::cross` (T12) builds for that brush; the visuals on other queries send
/// nothing; the line keeps its data and is drawn with the period shaded.
#[test]
fn brushing_mar_jun_requeries_the_same_query_with_t12s_text() {
    let d = doc();
    let mut p = Player::open(&d.to_json()).unwrap();
    let a = months();
    let out = p.gesture("overview", "draft", Gesture::Brush { visual: "v-line", from: &json!("Jun"), to: &json!("Mar"), answer: &a }).unwrap();

    // T12's statements for the same brush.
    let page = d.page("overview").unwrap();
    let line = page.visuals.iter().find(|v| v.id == "v-line").unwrap();
    let month = d.fields[&line.query].iter().find(|f| f.name == "month").unwrap();
    let axis: Vec<Literal> = ["Jan", "Feb", "Mar", "Apr", "May", "Jun"].iter().map(|m| text(m)).collect();
    let cross = [CrossFilter { visual: line.id.clone(), title: line.title.clone(), query: line.query.clone(), selection: Selection::brush(month, &axis, &text("Mar"), &text("Jun")).unwrap() }];
    let expected: Vec<(String, String)> = page
        .visuals
        .iter()
        .filter(|v| v.query == line.query && v.id != line.id)
        .map(|v| (v.id.clone(), d.statement(page, v, &Filters { cross: &cross, ..Filters::default() }).unwrap().sent.to_string()))
        .collect();

    let got = sent(&out);
    assert_eq!(got, expected, "each visual on the line's query, with T12's text, and nothing else");
    assert_eq!(got.len(), 4);
    for (v, sql) in &got {
        assert!(sql.contains("month IN ('Mar', 'Apr', 'May', 'Jun')"), "{v}:\n{sql}");
    }
    let others: Vec<&str> = page.visuals.iter().filter(|v| v.query != line.query).map(|v| v.id.as_str()).collect();
    assert_eq!(others.len(), 5, "the four KPIs and the heatmap (CSAT) are on another query");
    assert!(got.iter().all(|(v, _)| !others.contains(&v.as_str()) && v != "v-line"), "the others and the line itself sent nothing");
    assert_eq!(out["chips"][0]["text"], "Month = Mar–Jun");
    assert!(out["chips"][0]["tip"].as_str().unwrap().contains(&line.title));
    assert_eq!(out["selection"], json!({ "visual": "v-line", "values": ["Mar", "Apr", "May", "Jun"], "brushed": true }));
    assert_eq!(out["toast"], "4 visuals updated");
    let donut = got.iter().find(|(v, _)| v == "v-donut").unwrap();
    println!("the donut sends, after the brush:\n{}", donut.1);

    // The page's requests now carry the brush too; the line's own stays whole.
    let all = p.requests("overview", "draft").unwrap();
    let line_sql = sent(&json!({ "requests": all })).into_iter().find(|(v, _)| v == "v-line").unwrap().1;
    assert!(!line_sql.contains("IN ("), "the brushed line keeps all its data:\n{line_sql}");

    // The line is drawn with Mar–Jun shaded and the other months' markers dimmed, from the session.
    let drawn = p.draw(&DrawRequest { page: "overview".into(), visual: "v-line".into(), answer: a.clone(), width: 640.0, height: 300.0, t: 1.0, ..DrawRequest::default() }).unwrap();
    assert!(drawn.markup.contains("class=\"pr-iv-band\""), "the band");
    assert_eq!(drawn.markup.matches("pr-iv-mark pr-iv-dim").count(), 2, "Jan and Feb dimmed");

    // Clear: the four go back to their whole statements, and only they.
    let cleared = p.gesture("overview", "draft", Gesture::Clear { what: "selection" }).unwrap();
    let back = sent(&cleared);
    assert_eq!(back.iter().map(|(v, _)| v.clone()).collect::<Vec<_>>(), expected.iter().map(|(v, _)| v.clone()).collect::<Vec<_>>());
    assert!(back.iter().all(|(_, s)| !s.contains("IN (")));
    assert_eq!(cleared["chips"], json!([]));
    assert_eq!(cleared["selection"], Value::Null);
}

/// Click, click again, Shift-click: one value, cleared, then a list; another visual's click replaces
/// the selection.
#[test]
fn clicks_select_toggle_and_extend() {
    let mut p = Player::open(&doc().to_json()).unwrap();
    let click = |p: &mut Player, v: &str, value: &str, add: bool| p.gesture("overview", "draft", Gesture::Select { visual: v, value: &json!(value), add }).unwrap();

    let one = click(&mut p, "v-donut", "Web", false);
    assert_eq!(one["chips"][0]["text"], "Channel = Web");
    assert!(sent(&one).iter().all(|(v, s)| v != "v-donut" && s.contains("channel = 'Web'")), "{:?}", sent(&one));
    assert_eq!(sent(&one).len(), 4);

    let again = click(&mut p, "v-donut", "Web", false);
    assert_eq!(again["selection"], Value::Null, "clicked again: cleared");
    assert_eq!(sent(&again).len(), 4);

    click(&mut p, "v-donut", "Web", false);
    let two = click(&mut p, "v-donut", "Retail", true);
    assert_eq!(two["chips"][0]["text"], "Channel = Web, Retail");
    assert!(sent(&two).iter().all(|(_, s)| s.contains("channel IN ('Web', 'Retail')")));
    let back_to_one = click(&mut p, "v-donut", "Web", true);
    assert_eq!(back_to_one["selection"]["values"], json!(["Retail"]), "Shift-click removes a value too");

    // A click in another visual replaces the selection: the donut is filtered by Partner now, and the
    // bar, the selecting visual, re-queries too: it loses the donut's Retail and shows all its data.
    let bar = click(&mut p, "v-bar", "Partner", false);
    assert_eq!(bar["selection"]["visual"], "v-bar");
    let by: std::collections::BTreeMap<String, String> = sent(&bar).into_iter().collect();
    assert!(by["v-donut"].contains("channel = 'Partner'"), "{}", by["v-donut"]);
    assert!(!by["v-bar"].contains("channel =") && !by["v-bar"].contains("channel IN"), "{}", by["v-bar"]);
    assert_eq!(by.len(), 5, "the line too: it was filtered by Retail, now by Partner");

    // What cannot be selected says why.
    let kpi = p.gesture("overview", "draft", Gesture::Select { visual: "v-kpi-rev", value: &json!(1), add: false }).unwrap_err();
    assert!(kpi.contains("no axis"), "{kpi}");
    let donut_brush = p.gesture("overview", "draft", Gesture::Brush { visual: "v-donut", from: &json!("Web"), to: &json!("Retail"), answer: &months() }).unwrap_err();
    assert!(donut_brush.contains("line and area charts"), "{donut_brush}");
    let off_axis = p.gesture("overview", "draft", Gesture::Brush { visual: "v-line", from: &json!("Mar"), to: &json!("Dec"), answer: &months() }).unwrap_err();
    assert!(off_axis.contains("not on the axis"), "{off_axis}");
    let empty = p.gesture("overview", "draft", Gesture::Select { visual: "v-donut", value: &Value::Null, add: false }).unwrap_err();
    assert!(empty.contains("empty value"), "{empty}");
}

/// A slicer reaches every visual whose query has the field, across queries; clearing it sends them
/// back; a new page starts with no filters.
#[test]
fn slicers_reach_every_query_with_the_field_and_a_page_change_resets() {
    let d = doc();
    let mut p = Player::open(&d.to_json()).unwrap();
    let page = d.page("overview").unwrap();
    let has = |v: &cobolt_insight::model::Visual, f: &str| d.fields[&v.query].iter().any(|q| q.name == f);
    let field = "channel";
    let reached: Vec<String> = page.visuals.iter().filter(|v| has(v, field)).map(|v| v.id.clone()).collect();

    let out = p.gesture("overview", "draft", Gesture::Slice { field, values: &[json!("Web")] }).unwrap();
    let ids: Vec<String> = sent(&out).into_iter().map(|(v, _)| v).collect();
    assert_eq!(ids, reached, "every visual whose query has {field}, and only those");
    let f = d.fields.values().flatten().find(|q| q.name == field).unwrap();
    let slicers = [Slicer { field: field.into(), label: f.label.clone(), values: vec![text("Web")] }];
    for (v, sql) in sent(&out) {
        let visual = page.visuals.iter().find(|x| x.id == v).unwrap();
        assert_eq!(sql, d.statement(page, visual, &Filters { slicers: &slicers, ..Filters::default() }).unwrap().sent.to_string());
    }
    assert_eq!(out["chips"][0]["kind"], "slicer");
    assert_eq!(out["chips"][0]["text"], format!("{} = Web", f.label));

    let none = p.gesture("overview", "draft", Gesture::Slice { field: "nothing", values: &[json!("x")] }).unwrap_err();
    assert!(none.contains("No query on this page has the field nothing"), "{none}");

    let cleared = p.gesture("overview", "draft", Gesture::Clear { what: field }).unwrap();
    assert_eq!(sent(&cleared).len(), reached.len());
    assert_eq!(cleared["chips"], json!([]));

    // Selections are session state of one page: another page starts with none.
    p.gesture("overview", "draft", Gesture::Slice { field, values: &[json!("Web")] }).unwrap();
    let regions = p.requests("regions", "draft").unwrap();
    assert!(sent(&json!({ "requests": regions })).iter().all(|(_, s)| !s.contains("'Web'")), "the slicer stayed on its page");
    let moved = p.gesture("regions", "draft", Gesture::Clear { what: "all" }).unwrap();
    assert_eq!(sent(&moved).len(), 0, "a new page had nothing to clear");
    let overview = p.requests("overview", "draft").unwrap();
    assert!(sent(&json!({ "requests": overview })).iter().all(|(_, s)| !s.contains("'Web'")), "and going back finds the page reset");
}
