// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T24 (R18, A17): cross-filtering, brushing and slicers in the player's part, on the
//! PowerInsights example. Since T39b each request names its visual and carries the filters that
//! reach it as values (`IQ-FILTERS`); no request holds a statement.
//!
//! ```text
//! cargo test --manifest-path crates/cobolt-web-player/Cargo.toml -p cobolt-web-part-insight --test cross -- --nocapture
//! ```

use cobolt_insight::cross::{CrossFilter, FilterValues, Selection, Slicer};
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

/// The filters each request sends: its `IQ-FILTERS`, read as the Backend reads them, by visual.
fn sent(answer: &Value) -> Vec<(String, FilterValues)> {
    answer["requests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let frame: Value = serde_json::from_str(r["frame"].as_str().unwrap()).unwrap();
            let record = &frame["args"][0]["json"];
            assert_eq!(record["IQ-CONTRACT"], 3);
            for keyword in ["SELECT", "FROM", "WHERE", "IQ-TEXT"] {
                assert!(!frame.to_string().contains(keyword), "a request holds {keyword}: {frame}");
            }
            (r["visual"].as_str().unwrap().to_string(), FilterValues::from_json(record["IQ-FILTERS"].as_str().unwrap()).unwrap())
        })
        .collect()
}

/// The values of the one selection a request carries, if it carries one.
fn selected(f: &FilterValues) -> Vec<String> {
    f.selections.first().map(|s| s.values.clone()).unwrap_or_default()
}

fn text(s: &str) -> Literal {
    Literal::Text(s.into())
}

/// A17: brushing Mar–Jun on the line re-queries every other visual on its query, each with the
/// brush as values ([`cobolt_insight::cross::reach`]); the visuals on other queries send nothing;
/// the line keeps its data and is drawn with the period shaded.
#[test]
fn brushing_mar_jun_requeries_the_same_query_with_the_brush_as_values() {
    let d = doc();
    let mut p = Player::open(&d.to_json()).unwrap();
    let a = months();
    let out = p.gesture("overview", "draft", Gesture::Brush { visual: "v-line", from: &json!("Jun"), to: &json!("Mar"), answer: &a }).unwrap();
    assert_eq!(out["clicked"], Value::Null, "a brush is not a click");

    // What reaches each visual for the same brush.
    let page = d.page("overview").unwrap();
    let line = page.visuals.iter().find(|v| v.id == "v-line").unwrap();
    let month = d.fields[&line.query].iter().find(|f| f.name == "month").unwrap();
    let axis: Vec<Literal> = ["Jan", "Feb", "Mar", "Apr", "May", "Jun"].iter().map(|m| text(m)).collect();
    let cross = [CrossFilter { visual: line.id.clone(), title: line.title.clone(), query: line.query.clone(), selection: Selection::brush(month, &axis, &text("Mar"), &text("Jun")).unwrap() }];
    let expected: Vec<(String, FilterValues)> = page
        .visuals
        .iter()
        .filter(|v| v.query == line.query && v.id != line.id)
        .map(|v| (v.id.clone(), d.filters(v, &[], &cross).0))
        .collect();

    let got = sent(&out);
    assert_eq!(got, expected, "each visual on the line's query, with the brush, and nothing else");
    assert_eq!(got.len(), 4);
    for (v, f) in &got {
        let s = &f.selections[0];
        assert_eq!((s.visual.as_str(), s.field.as_str(), s.values.clone(), s.brushed), ("v-line", "month", vec!["Mar".to_string(), "Apr".into(), "May".into(), "Jun".into()], true), "{v}");
    }
    let others: Vec<&str> = page.visuals.iter().filter(|v| v.query != line.query).map(|v| v.id.as_str()).collect();
    assert_eq!(others.len(), 5, "the four KPIs and the heatmap (CSAT) are on another query");
    assert!(got.iter().all(|(v, _)| !others.contains(&v.as_str()) && v != "v-line"), "the others and the line itself sent nothing");
    assert_eq!(out["chips"][0]["text"], "Month = Mar–Jun");
    assert!(out["chips"][0]["tip"].as_str().unwrap().contains(&line.title));
    assert_eq!(out["selection"], json!({ "visual": "v-line", "values": ["Mar", "Apr", "May", "Jun"], "brushed": true }));
    assert_eq!(out["toast"], "4 visuals updated");
    let donut = got.iter().find(|(v, _)| v == "v-donut").unwrap();
    println!("the donut sends, after the brush: {}", donut.1.to_json());

    // The page's requests now carry the brush too; the line's own stays whole.
    let all = p.requests("overview", "draft").unwrap();
    let line_sent = sent(&json!({ "requests": all })).into_iter().find(|(v, _)| v == "v-line").unwrap().1;
    assert!(line_sent.is_empty(), "the brushed line keeps all its data: {line_sent:?}");

    // The line is drawn with Mar–Jun shaded and the other months' markers dimmed, from the session.
    let drawn = p.draw(&DrawRequest { page: "overview".into(), visual: "v-line".into(), answer: a.clone(), width: 640.0, height: 300.0, t: 1.0, ..DrawRequest::default() }).unwrap();
    assert!(drawn.markup.contains("class=\"pr-iv-band\""), "the band");
    assert_eq!(drawn.markup.matches("pr-iv-mark pr-iv-dim").count(), 2, "Jan and Feb dimmed");

    // Clear: the four go back to no filters, and only they.
    let cleared = p.gesture("overview", "draft", Gesture::Clear { what: "selection" }).unwrap();
    let back = sent(&cleared);
    assert_eq!(back.iter().map(|(v, _)| v.clone()).collect::<Vec<_>>(), expected.iter().map(|(v, _)| v.clone()).collect::<Vec<_>>());
    assert!(back.iter().all(|(_, f)| f.is_empty()));
    assert_eq!(cleared["chips"], json!([]));
    assert_eq!(cleared["selection"], Value::Null);
}

/// Click, click again, Shift-click: one value, cleared, then a list; another visual's click replaces
/// the selection.
#[test]
fn clicks_select_toggle_and_extend() {
    let mut p = Player::open(&doc().to_json()).unwrap();
    let click = |p: &mut Player, v: &str, value: &str, add: bool| p.gesture("overview", "draft", Gesture::Select { visual: v, value: &json!(value), level: 0, add }).unwrap();

    let one = click(&mut p, "v-donut", "Web", false);
    assert_eq!(one["chips"][0]["text"], "Channel = Web");
    assert!(sent(&one).iter().all(|(v, f)| v != "v-donut" && selected(f) == ["Web"]), "{:?}", sent(&one));
    assert_eq!(sent(&one).len(), 4);

    // What was clicked, for a host's onInsightVisualClick: the visual, its axis's field and the value.
    assert_eq!(one["clicked"], json!({"visual": "v-donut", "field": "channel", "value": "Web"}));

    let again = click(&mut p, "v-donut", "Web", false);
    assert_eq!(again["selection"], Value::Null, "clicked again: cleared");
    assert_eq!(again["clicked"]["value"], "Web", "a click that clears the selection is still a click");
    assert_eq!(sent(&again).len(), 4);

    click(&mut p, "v-donut", "Web", false);
    let two = click(&mut p, "v-donut", "Retail", true);
    assert_eq!(two["chips"][0]["text"], "Channel = Web, Retail");
    assert!(sent(&two).iter().all(|(_, f)| selected(f) == ["Web", "Retail"]));
    let back_to_one = click(&mut p, "v-donut", "Web", true);
    assert_eq!(back_to_one["selection"]["values"], json!(["Retail"]), "Shift-click removes a value too");

    // A click in another visual replaces the selection: the donut is filtered by Partner now, and the
    // bar, the selecting visual, re-queries too: it loses the donut's Retail and shows all its data.
    let bar = click(&mut p, "v-bar", "Partner", false);
    assert_eq!(bar["selection"]["visual"], "v-bar");
    let by: std::collections::BTreeMap<String, FilterValues> = sent(&bar).into_iter().collect();
    assert_eq!(selected(&by["v-donut"]), ["Partner"], "{:?}", by["v-donut"]);
    assert!(by["v-bar"].is_empty(), "{:?}", by["v-bar"]);
    assert_eq!(by.len(), 5, "the line too: it was filtered by Retail, now by Partner");

    // What cannot be selected says why.
    let kpi = p.gesture("overview", "draft", Gesture::Select { visual: "v-kpi-rev", value: &json!(1), level: 0, add: false }).unwrap_err();
    assert!(kpi.contains("no axis"), "{kpi}");
    let donut_brush = p.gesture("overview", "draft", Gesture::Brush { visual: "v-donut", from: &json!("Web"), to: &json!("Retail"), answer: &months() }).unwrap_err();
    assert!(donut_brush.contains("line and area charts"), "{donut_brush}");
    let off_axis = p.gesture("overview", "draft", Gesture::Brush { visual: "v-line", from: &json!("Mar"), to: &json!("Dec"), answer: &months() }).unwrap_err();
    assert!(off_axis.contains("not on the axis"), "{off_axis}");
    let empty = p.gesture("overview", "draft", Gesture::Select { visual: "v-donut", value: &Value::Null, level: 0, add: false }).unwrap_err();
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

    let out = p.gesture("overview", "draft", Gesture::Slice { field, values: &[json!("Web")], from: None, to: None }).unwrap();
    let ids: Vec<String> = sent(&out).into_iter().map(|(v, _)| v).collect();
    assert_eq!(ids, reached, "every visual whose query has {field}, and only those");
    let f = d.fields.values().flatten().find(|q| q.name == field).unwrap();
    let slicers = [Slicer { field: field.into(), label: f.label.clone(), values: vec![text("Web")], ..Default::default() }];
    for (v, f) in sent(&out) {
        let visual = page.visuals.iter().find(|x| x.id == v).unwrap();
        assert_eq!(f, d.filters(visual, &slicers, &[]).0);
        assert_eq!((f.slicers[0].field.as_str(), f.slicers[0].values.clone()), ("channel", vec!["Web".to_string()]));
    }
    assert_eq!(out["chips"][0]["kind"], "slicer");
    assert_eq!(out["chips"][0]["text"], format!("{} = Web", f.label));

    let none = p.gesture("overview", "draft", Gesture::Slice { field: "nothing", values: &[json!("x")], from: None, to: None }).unwrap_err();
    assert!(none.contains("No query on this page has the field nothing"), "{none}");

    let cleared = p.gesture("overview", "draft", Gesture::Clear { what: field }).unwrap();
    assert_eq!(sent(&cleared).len(), reached.len());
    assert_eq!(cleared["chips"], json!([]));

    // Selections are session state of one page: another page starts with none.
    p.gesture("overview", "draft", Gesture::Slice { field, values: &[json!("Web")], from: None, to: None }).unwrap();
    let regions = p.requests("regions", "draft").unwrap();
    assert!(sent(&json!({ "requests": regions })).iter().all(|(_, f)| f.is_empty()), "the slicer stayed on its page");
    let moved = p.gesture("regions", "draft", Gesture::Clear { what: "all" }).unwrap();
    assert_eq!(sent(&moved).len(), 0, "a new page had nothing to clear");
    let overview = p.requests("overview", "draft").unwrap();
    assert!(sent(&json!({ "requests": overview })).iter().all(|(_, f)| f.is_empty()), "and going back finds the page reset");
}

/// Spec 124 R16: the insight's filters start at their defaults, stay when the page changes, show in the bar and not as
/// chips, and reach only the visuals whose query has the field.
#[test]
fn the_insights_filters_start_at_their_defaults_and_stay_across_pages() {
    let mut d = doc();
    d.insight.filters = serde_json::from_value(json!([
        { "id": "f-region", "field": "region", "label": "Sales region", "kind": "values", "default": { "values": ["North"] } },
        { "id": "f-rev", "field": "revenue", "label": "Revenue", "kind": "range" },
    ]))
    .unwrap();
    let mut p = Player::open(&d.to_json()).unwrap();
    let words = cobolt_web_part_insight::bar::Words::default();
    let on = |answer: &Value, field: &str| -> Vec<(String, Vec<String>)> {
        sent(answer).into_iter().filter_map(|(v, f)| f.slicers.into_iter().find(|s| s.field == field).map(|s| (v, s.values))).collect()
    };
    let has = |page: &str| -> Vec<String> { d.page(page).unwrap().visuals.iter().filter(|v| d.fields_of(v).iter().any(|f| f.name == "region")).map(|v| v.id.clone()).collect() };
    let first = json!({ "requests": p.requests("overview", "3").unwrap() });
    assert_eq!(on(&first, "region").into_iter().map(|(v, _)| v).collect::<Vec<_>>(), has("overview"), "the default, on every visual that has the field and no other");
    assert!(on(&first, "region").iter().all(|(_, v)| v == &["North"]));
    let bar = p.filters("overview", &words).unwrap();
    assert!(bar.contains("<b>Sales region</b> <span title=\"North\">North</span>") && bar.contains("value=\"North\" data-at=\"f-region=North\" checked"), "{bar}");

    // The values: one frame for each query with the field, then what the answers hold, each once.
    let frames = p.offer("f-region", "3", false).unwrap();
    assert_eq!(frames.len(), 1);
    assert!(frames[0].contains("@values") && !frames[0].contains("SELECT"), "{}", frames[0]);
    let list = |rows: &[&str]| Answered { status: "00".into(), columns: vec!["region".into()], rows: rows.iter().map(|r| vec![json!(r)]).collect(), ..Answered::default() };
    p.offered("f-region", &[list(&["South", "East  ", "South", "<b>"])], false).unwrap();
    let bar = p.filters("overview", &words).unwrap();
    let ticks: Vec<&str> = bar.split("value=\"").skip(1).map(|s| s.split('"').next().unwrap()).filter(|s| !s.is_empty()).collect();
    assert_eq!(ticks, ["North", "&lt;b&gt;", "East", "South"], "what is ticked first, then the list; escaped");
    p.offered("f-region", &[Answered { status: "90".into(), message: "region is restricted".into(), ..Answered::default() }], false).unwrap();
    assert!(p.filters("overview", &words).unwrap().contains("<p>region is restricted</p>"));

    // Two values, then the other page: still set, and no chip repeats what the bar says.
    let out = p.gesture("overview", "3", Gesture::Slice { field: "region", values: &[json!("South"), json!("East")], from: None, to: None }).unwrap();
    assert_eq!(out["chips"], json!([]));
    let regions = json!({ "requests": p.requests("regions", "3").unwrap() });
    assert_eq!(on(&regions, "region").len(), has("regions").len());
    assert!(!has("regions").is_empty() && on(&regions, "region").iter().all(|(_, v)| v == &["South", "East"]));

    // A range: either end, sent as its ends; cleared with its button.
    let out = p.gesture("regions", "3", Gesture::Slice { field: "revenue", values: &[], from: Some("10"), to: Some("") }).unwrap();
    let ends = sent(&out).into_iter().find_map(|(_, f)| f.slicers.into_iter().find(|s| s.field == "revenue")).unwrap();
    assert_eq!((ends.from.as_deref(), ends.to, ends.values.len()), (Some("10"), None, 0));
    assert!(p.filters("regions", &words).unwrap().contains("data-clear=\"revenue\""));
    p.gesture("regions", "3", Gesture::Clear { what: "revenue" }).unwrap();
    assert!(!p.filters("regions", &words).unwrap().contains("data-clear=\"revenue\""));
    p.gesture("regions", "3", Gesture::Clear { what: "region" }).unwrap();
    assert!(on(&json!({ "requests": p.requests("overview", "3").unwrap() }), "region").is_empty(), "cleared on every page");
}

/// A range has a knob for each end once the Backend has said its lowest and highest, at round steps around them; without
/// them, or with nothing to choose between, only its boxes.
#[test]
fn a_range_has_knobs_once_its_ends_are_known() {
    let mut d = doc();
    d.insight.filters = serde_json::from_value(json!([{ "id": "f-rev", "field": "revenue", "label": "Revenue", "kind": "range", "default": { "from": "250" } }])).unwrap();
    let words = cobolt_web_part_insight::bar::Words::default();
    let mut p = Player::open(&d.to_json()).unwrap();
    assert!(!p.offer("f-rev", "3", false).unwrap().is_empty() && !p.filters("overview", &words).unwrap().contains("data-knob"));
    let ends = |a: Value, b: Value| Answered { status: "00".into(), columns: vec!["a".into(), "b".into()], rows: vec![vec![a, b]], ..Answered::default() };
    // The knobs' `min max step value`, and the boxes' placeholders.
    let mut track = |answers: &[Answered]| -> (Vec<String>, Vec<String>) {
        p.offered("f-rev", answers, false).unwrap();
        let html = p.filters("overview", &words).unwrap();
        let of = |tag: &str, name: &str| tag.split(&format!(" {name}=\"")).nth(1).map(|s| s.split('"').next().unwrap().to_string()).unwrap_or_default();
        let inputs: Vec<&str> = html.split("<input").skip(1).map(|s| s.split('>').next().unwrap()).collect();
        let knobs = inputs.iter().filter(|t| t.contains("data-knob")).map(|t| ["min", "max", "step", "value"].map(|n| of(t, n)).join(" ")).collect();
        (knobs, inputs.iter().filter(|t| t.contains("data-end")).map(|t| of(t, "placeholder")).collect())
    };
    let (knobs, boxes) = track(&[ends(json!("12.40"), json!(980.5)), ends(json!(-3), json!(Value::Null))]);
    assert_eq!((knobs, boxes), (vec!["-10 990 10 250".to_string(), "-10 990 10 990".to_string()], vec!["-3".to_string(), "980.5".to_string()]), "the two queries' together");
    let (knobs, _) = track(&[ends(json!(0.12), json!(0.31))]);
    assert_eq!(knobs, ["0.120 0.310 0.002 0.310", "0.120 0.310 0.002 0.310"], "small steps have their decimals, and an end beyond the track is at its end");
    for nothing in [ends(json!(5), json!(5)), ends(Value::Null, Value::Null), Answered { status: "90".into(), message: "no".into(), ..Answered::default() }] {
        assert_eq!(track(&[nothing]).0.len(), 0);
    }
}

/// In the panel each filter is a section that says what it keeps; folded, a button that says it too. An insight that says
/// nothing has the bar.
#[test]
fn the_panel_says_what_each_filter_keeps_and_folds_to_a_button_for_each() {
    let mut d = doc();
    d.insight.filters = serde_json::from_value(json!([
        { "id": "f-region", "field": "region", "label": "Sales <region>", "kind": "values", "default": { "values": ["North", "East", "West"] } },
        { "id": "f-rev", "field": "revenue", "label": "Revenue", "kind": "range", "default": { "from": "5" } },
        { "id": "f-ch", "field": "channel", "label": "Channel", "kind": "values" },
    ]))
    .unwrap();
    let words = cobolt_web_part_insight::bar::Words::default();
    let shown = |d: &PlayerDoc| Player::open(&d.to_json()).unwrap().filters_shown("overview", &words).unwrap();
    let bar = shown(&d);
    assert_eq!((bar["at"].as_str(), bar["set"].as_u64(), bar.get("rail")), (Some("bar"), Some(2), None));
    assert_eq!(bar["html"], json!(Player::open(&d.to_json()).unwrap().filters("overview", &words).unwrap()));

    d.insight.filters_at = Some(cobolt_insight::model::insight::FiltersAt::Folded);
    let panel = shown(&d);
    let (html, rail) = (panel["html"].as_str().unwrap(), panel["rail"].as_str().unwrap());
    assert_eq!((panel["at"].as_str(), panel["words"]["clearAll"].as_str()), (Some("folded"), Some("Clear all")));
    assert_eq!((html.matches("<details>").count(), html.matches("data-end=").count(), rail.matches("data-go=").count()), (3, 2, 3), "{html}");
    assert!(html.contains("<b>Sales &lt;region&gt;</b> <span title=\"North, East, West\">3 chosen</span>") && html.contains(">≥ 5</span>") && html.contains(">All</span>"), "{html}");
    assert!(rail.contains("title=\"Sales &lt;region&gt;: 3 chosen\"") && rail.matches("pr-insight-set").count() == 2, "{rail}");

    // A long list has a box to find a value in; a short one has none. What is kept is told to the page.
    let mut p = Player::open(&d.to_json()).unwrap();
    let list = |n: usize| Answered { status: "00".into(), columns: vec!["channel".into()], rows: (0..n).map(|i| vec![json!(format!("c{i}"))]).collect(), ..Answered::default() };
    assert_eq!(p.offered("f-ch", &[list(8)], false).unwrap()["values"].as_array().unwrap().len(), 8);
    assert!(!p.filters_shown("overview", &words).unwrap()["html"].as_str().unwrap().contains("data-find"));
    p.offered("f-ch", &[list(9)], false).unwrap();
    assert!(p.filters_shown("overview", &words).unwrap()["html"].as_str().unwrap().contains("data-find"));
}

/// Each value of a list has the rows it has under the reader's other filters, asked again when one of them changes, and
/// none where its field is in two queries or the Backend does not count.
#[test]
fn a_list_says_how_many_rows_each_value_has() {
    let mut d = doc();
    d.insight.filters = serde_json::from_value(json!([
        { "id": "f-r", "field": "region", "label": "Region", "kind": "values" },
        { "id": "f-c", "field": "channel", "label": "Channel", "kind": "values" },
    ]))
    .unwrap();
    d.insight.filters_at = Some(cobolt_insight::model::insight::FiltersAt::Panel);
    let words = cobolt_web_part_insight::bar::Words::default();
    let only = d.queries_with(&d.insight.filters[0]).into_iter().map(String::from).collect::<Vec<_>>();
    assert_eq!(only.len(), 1, "region is in one query: {only:?}");
    let list = |rows: Value| Answered { status: "00".into(), columns: vec!["region".into(), "region_rows".into()], rows: serde_json::from_value(rows).unwrap(), ..Answered::default() };
    let mut p = Player::open(&d.to_json()).unwrap();
    let shown = |p: &Player| p.filters_shown("overview", &words).unwrap();
    let row = |p: &Player, v: &str| {
        let html = shown(p)["html"].as_str().unwrap().to_string();
        let line = html.split("<label").find(|l| l.contains(&format!("value=\"{v}\""))).unwrap().to_string();
        (line.split("<small data-n>").nth(1).map(|n| n.split('<').next().unwrap().to_string()), line.starts_with(" class=\"pr-none\""))
    };
    let slice = |p: &mut Player, field: &str, v: &[Value]| drop(p.gesture("overview", "3", Gesture::Slice { field, values: v, from: None, to: None }).unwrap());

    // No other filter: the values' own answer counts them, and nothing is asked again.
    assert_eq!(p.offer("f-r", "3", false).unwrap().len(), 1);
    p.offered("f-r", &[list(json!([["North", 1200], ["South", "7"], [null, 3]]))], false).unwrap();
    assert_eq!((row(&p, "North"), row(&p, "South")), ((Some("1200".into()), false), (Some("7".into()), false)));
    assert_eq!(shown(&p)["again"], json!([]));
    // Its own filter counts for nothing here.
    slice(&mut p, "region", &[json!("South")]);
    assert_eq!((shown(&p)["again"].clone(), p.offer("f-r", "3", true).unwrap().len()), (json!([]), 0));

    // Another filter: asked under it, by value; until the answer comes the last numbers stay.
    slice(&mut p, "channel", &[json!("Web")]);
    assert_eq!((shown(&p)["again"].clone(), row(&p, "North").0), (json!(["f-r"]), Some("1200".into())));
    let frames = p.offer("f-r", "3", true).unwrap();
    assert!(frames.len() == 1 && frames[0].contains("Web") && !frames[0].contains("South") && !frames[0].contains("SELECT"), "{frames:?}");
    assert_eq!(p.offer("f-r", "3", false).unwrap().len(), 2, "the values, and their rows now");
    p.offered("f-r", &[list(json!([["North", 9]]))], true).unwrap();
    assert_eq!((row(&p, "North"), row(&p, "South")), ((Some("9".into()), false), (Some("0".into()), true)), "a value with no row is still there");
    assert_eq!(shown(&p)["again"], json!([]));
    // Without it, the first numbers are back and nothing is asked.
    p.gesture("overview", "3", Gesture::Clear { what: "channel" }).unwrap();
    assert_eq!((row(&p, "North").0, shown(&p)["again"].clone()), (Some("1200".into()), json!([])));

    // A Backend that refuses the count leaves the list without numbers, and is not asked for ever.
    slice(&mut p, "channel", &[json!("Web")]);
    p.offer("f-r", "3", true).unwrap();
    p.offered("f-r", &[Answered { status: "90".into(), message: "unknown field slicers".into(), ..Answered::default() }], true).unwrap();
    assert_eq!((row(&p, "North"), shown(&p)["again"].clone()), ((None, false), json!([])));
    // One that does not count at all.
    let old = Answered { status: "00".into(), columns: vec!["region".into()], rows: vec![vec![json!("North")]], ..Answered::default() };
    p.offer("f-r", "3", false).unwrap();
    p.offered("f-r", &[old.clone(), old], false).unwrap();
    assert_eq!((row(&p, "North"), shown(&p)["again"].clone()), ((None, false), json!([])));

    // Channel is in two queries, whose rows are not the same things.
    assert!(d.queries_with(&d.insight.filters[1]).len() > 1);
    let frames = p.offer("f-c", "3", false).unwrap();
    let web = Answered { status: "00".into(), columns: vec!["channel".into(), "channel_rows".into()], rows: vec![vec![json!("Web"), json!(5)]], ..Answered::default() };
    p.offered("f-c", &vec![web; frames.len()], false).unwrap();
    assert_eq!(row(&p, "Web"), (None, false));
    let html = shown(&p)["html"].as_str().unwrap().to_string();
    assert_eq!(html.matches("value=\"Web\"").count(), 1, "in both answers, in the list once");
    assert!(html.contains("<button type=\"button\" data-only=\"Web\" data-at=\"f-c!Web\" aria-label=\"Only Web\">Only</button>"), "{html}");
}

/// A range in the panel has bars over its track, asked once its ends are known and again under every other filter.
#[test]
fn a_range_has_bars_that_say_where_its_rows_are() {
    let mut d = doc();
    d.insight.filters = serde_json::from_value(json!([{ "id": "f-rev", "field": "revenue", "label": "Revenue", "kind": "range" }])).unwrap();
    d.insight.filters_at = Some(cobolt_insight::model::insight::FiltersAt::Panel);
    // Bars are of the rows of one query.
    for (_, fields) in d.fields.iter_mut().filter(|(q, _)| *q != "q-sales-all-sources") {
        fields.retain(|f| f.name != "revenue");
    }
    let words = cobolt_web_part_insight::bar::Words::default();
    let shown = |p: &Player| p.filters_shown("overview", &words).unwrap();
    let answer = |columns: [&str; 2], rows: Value| Answered { status: "00".into(), columns: columns.map(String::from).to_vec(), rows: serde_json::from_value(rows).unwrap(), ..Answered::default() };
    let bars_of = |frame: &str| -> Value {
        let frame: Value = serde_json::from_str(frame).unwrap();
        serde_json::from_str(frame["args"][0]["json"]["IQ-FILTERS"].as_str().unwrap()).unwrap()
    };
    let mut p = Player::open(&d.to_json()).unwrap();
    assert_eq!((p.offer("f-rev", "3", false).unwrap().len(), p.offer("f-rev", "3", true).unwrap().len()), (1, 0), "its ends first");
    assert_eq!(shown(&p)["again"], json!([]));
    p.offered("f-rev", &[answer(["revenue_from", "revenue_to"], json!([[3, 970]]))], false).unwrap();
    assert_eq!(shown(&p)["again"], json!(["f-rev"]));
    let frames = p.offer("f-rev", "3", true).unwrap();
    assert_eq!((frames.len(), bars_of(&frames[0])["bars"].clone()), (1, json!({ "from": "0", "to": "970", "count": 24 })));
    p.offered("f-rev", &[answer(["bar", "rows"], json!([[0, 10], [23, 5]]))], true).unwrap();
    let html = shown(&p)["html"].as_str().unwrap().to_string();
    assert_eq!((html.matches("<path d=\"M0.5 36V0.0H9.5V36zM230.5 36V18.0H239.5V36z\"/>").count(), shown(&p)["again"].clone()), (2, json!([])), "{html}");
    // Its own ends change nothing of it; another filter does.
    p.gesture("overview", "3", Gesture::Slice { field: "revenue", values: &[], from: Some("10"), to: None }).unwrap();
    assert_eq!(shown(&p)["again"], json!([]));
    p.gesture("overview", "3", Gesture::Slice { field: "region", values: &[json!("North")], from: None, to: None }).unwrap();
    assert_eq!(shown(&p)["again"], json!(["f-rev"]));
    assert_eq!(bars_of(&p.offer("f-rev", "3", true).unwrap()[0])["slicers"], json!([{ "field": "region", "values": ["North"] }]));
}

/// A date filter has the periods the calendar gives on the reader's day, and says which one it keeps; past midnight, the
/// same days have another name. A host that does not say the day has no list.
#[test]
fn a_period_is_chosen_by_name_and_says_which_it_keeps() {
    let mut d = doc();
    d.insight.filters = serde_json::from_value(json!([{ "id": "f-m", "field": "month", "label": "Month", "kind": "period", "default": { "during": "current-month" } }])).unwrap();
    d.insight.filters_at = Some(cobolt_insight::model::insight::FiltersAt::Panel);
    let words = cobolt_web_part_insight::bar::Words::default();
    let shown = |p: &Player| p.filters_shown("overview", &words).unwrap()["html"].as_str().unwrap().to_string();
    let mut p = Player::open_on(&d.to_json(), "2026-12-25T10:00:00").unwrap();
    let html = shown(&p);
    assert!(html.contains("<option value=\"current-month\" data-from=\"2026-12-01\" data-to=\"2026-12-31\" selected>This month</option>"), "{html}");
    assert!(html.contains("<span title=\"2026-12-01 – 2026-12-31\">This month</span>"), "{html}");
    assert_eq!((html.matches("<option").count(), html.matches(" selected").count()), (12, 1), "every row and eleven periods: {html}");
    let mut slice = |from: &str, to: &str| {
        p.gesture("overview", "3", Gesture::Slice { field: "month", values: &[], from: Some(from), to: Some(to) }).unwrap();
        shown(&p)
    };
    assert!(slice("2026-11-26", "2026-12-25").contains(">Last 30 days</span>"));
    let own = slice("2026-12-03", "2026-12-04");
    assert!(own.contains("<option value=\"dates\" selected>Other dates</option>") && own.contains(">2026-12-03 – 2026-12-04</span>"), "{own}");
    let all = slice("", "");
    assert!(all.contains("<option value=\"\" data-from=\"\" data-to=\"\" selected>All</option>") && !all.contains("Other dates"), "{all}");
    assert!(slice("2026-12-25", "2026-12-25").contains(">Today</span>"));
    p.set_clock("2026-12-26T00:00:01".into());
    assert!(shown(&p).contains(">Yesterday</span>"));

    let words = cobolt_web_part_insight::bar::Words { during: [("yesterday".to_string(), "<Ontem>".to_string())].into(), ..Default::default() };
    assert!(p.filters("overview", &words).unwrap().contains(">&lt;Ontem&gt;</option>"));
    assert!(!Player::open(&d.to_json()).unwrap().filters("overview", &words).unwrap().contains("data-during"));
}

/// A selection stays behind when the reader goes to another page, and does not come back with the page.
#[test]
fn a_selection_is_left_behind_on_another_page() {
    let d = doc();
    let mut p = Player::open(&d.to_json()).unwrap();
    p.gesture("overview", "3", Gesture::Slice { field: "channel", values: &[json!("Web")], from: None, to: None }).unwrap();
    let filtered = |p: &Player| sent(&json!({ "requests": p.requests("overview", "3").unwrap() })).iter().any(|(_, f)| !f.slicers.is_empty() || !f.selections.is_empty());
    assert!(filtered(&p));
    p.visit("regions").unwrap();
    p.visit("overview").unwrap();
    assert!(!filtered(&p));
    assert!(p.visit("no_such").is_err());
}

/// A click on a value goes down to the level below it: the visual asks again with the way, the others on its query are
/// narrowed as by a selection, the trail and a chip say where the reader is, and either leads back up.
#[test]
fn a_click_drills_down_and_the_trail_leads_back() {
    let mut d = doc();
    d.visual_mut("overview", "v-donut").unwrap().drill = vec!["month".into()];
    let mut p = Player::open(&d.to_json()).unwrap();
    let html = |p: &Player| p.skeleton("overview", cobolt_insight::model::FormFactor::Desktop).unwrap()["html"].as_str().unwrap().to_string();
    assert!(html(&p).contains("<nav class=\"pr-insight-trail\"><b aria-current=\"step\">Channel</b><i aria-hidden=\"true\">›</i><span>Month</span></nav>"), "{}", html(&p));
    assert_eq!(html(&p).matches("pr-insight-trail").count(), 1, "only the visual with levels");
    let click = |p: &mut Player, v: &str, value: &str, add: bool| p.gesture("overview", "draft", Gesture::Select { visual: v, value: &json!(value), level: 0, add }).unwrap();
    let of = |out: &Value, v: &str| sent(out).into_iter().find(|(id, _)| id == v).map(|(_, f)| f);

    // Shift-click still selects, and stays on the level.
    let kept = click(&mut p, "v-donut", "Web", true);
    assert!(of(&kept, "v-donut").is_none() && kept["moved"] == json!([]) && kept["selection"]["values"] == json!(["Web"]), "{kept}");

    let down = click(&mut p, "v-donut", "Web", false);
    assert_eq!(down["clicked"], json!({ "visual": "v-donut", "field": "channel", "value": "Web" }));
    assert_eq!((&down["moved"], &down["selection"]), (&json!(["v-donut"]), &Value::Null));
    let own = of(&down, "v-donut").expect("the visual asks again");
    assert!(own.path == ["Web"] && own.selections.is_empty() && own.slicers.is_empty(), "{own:?}");
    assert_eq!(down["trails"][0]["html"], "<button type=\"button\" data-rise=\"0\">Channel: Web</button><i aria-hidden=\"true\">›</i><b aria-current=\"step\">Month</b>");
    assert_eq!((down["chips"][0]["kind"].as_str(), down["chips"][0]["text"].as_str()), (Some("drill"), Some("Channel = Web")));
    assert!(html(&p).contains("data-rise=\"0\""), "a page laid out again keeps the level");
    let line = p.requests("overview", "draft").unwrap();
    let line = of(&json!({ "requests": line }), "v-line").unwrap();
    assert_eq!((line.path.len(), line.selections[0].visual.as_str(), selected(&line)), (0, "v-donut", vec!["Web".to_string()]), "narrowed as by a selection");

    // Drawn and told by the level shown.
    let answer = Answered { status: "00".into(), columns: vec!["month".into(), "revenue".into()], rows: vec![vec![json!("Jan"), json!(10)], vec![json!("Feb"), json!(30)]], ..Answered::default() };
    let drawn = p.draw(&DrawRequest { page: "overview".into(), visual: "v-donut".into(), answer: answer.clone(), width: 400.0, height: 300.0, t: 1.0, ..DrawRequest::default() }).unwrap();
    assert!(drawn.markup.contains("data-key=\"Feb\"") && !drawn.markup.contains("pr-iv-dim"), "{}", drawn.markup);
    let told = p.explain(&json!({ "page": "overview", "visual": "v-donut", "answer": answer })).unwrap();
    assert!(told.facts[0].text.contains("2 values of Month") && told.facts[1].text.contains("Feb has the highest"), "{:?}", told.facts);

    // The lowest level selects, as any visual does.
    let feb = click(&mut p, "v-donut", "Feb", false);
    assert!(feb["moved"] == json!([]) && feb["selection"]["values"] == json!(["Feb"]), "{feb}");
    let both = of(&feb, "v-line").unwrap();
    assert_eq!(both.selections.iter().map(|s| (s.field.as_str(), s.values[0].as_str())).collect::<Vec<_>>(), [("channel", "Web"), ("month", "Feb")]);

    let up = p.gesture("overview", "draft", Gesture::Rise { visual: "v-donut", to: 0 }).unwrap();
    assert_eq!((&up["chips"], &up["selection"], &up["moved"]), (&json!([]), &Value::Null, &json!(["v-donut"])));
    assert!(of(&up, "v-donut").unwrap().is_empty() && of(&up, "v-line").unwrap().is_empty());
    // Every filter cleared, and a page left, go to the top too.
    click(&mut p, "v-donut", "Web", false);
    let all = p.gesture("overview", "draft", Gesture::Clear { what: "all" }).unwrap();
    assert!(all["moved"] == json!(["v-donut"]) && all["chips"] == json!([]), "{all}");
    click(&mut p, "v-donut", "Web", false);
    p.visit("regions").unwrap();
    p.visit("overview").unwrap();
    assert!(!html(&p).contains("data-rise"));
}

/// A value is what the data holds: written on the trail, never markup.
#[test]
fn a_value_on_the_trail_is_text() {
    let mut d = doc();
    d.visual_mut("overview", "v-donut").unwrap().drill = vec!["month".into()];
    let mut p = Player::open(&d.to_json()).unwrap();
    let out = p.gesture("overview", "draft", Gesture::Select { visual: "v-donut", value: &json!("<img src=x onerror=alert(1)>"), level: 0, add: false }).unwrap();
    assert!(out["trails"][0]["html"].as_str().unwrap().contains("Channel: &lt;img src=x onerror=alert(1)&gt;</button>"), "{out}");
}

/// A pivot table: a click on a row under another selects its own field's value, with Shift one more of the same field; a
/// folded row hides those under it, and stays folded when the page is left and shown again.
#[test]
fn a_pivot_tables_rows_are_selected_and_folded() {
    let mut d = doc();
    let v = d.visual_mut("overview", "v-donut").unwrap();
    (v.kind, v.drill) = (cobolt_insight::model::VisualKind::Pivot, vec!["month".into()]);
    let mut p = Player::open(&d.to_json()).unwrap();
    let select = |p: &mut Player, value: &str, level: usize, add: bool| p.gesture("overview", "draft", Gesture::Select { visual: "v-donut", value: &json!(value), level, add });
    let of = |out: &Value| sent(out).into_iter().find(|(v, _)| v == "v-line").map(|(_, f)| f.selections.into_iter().map(|s| (s.field, s.values)).collect::<Vec<_>>()).unwrap();
    let feb = select(&mut p, "Feb", 1, false).unwrap();
    assert_eq!((of(&feb), feb["clicked"]["field"].as_str()), (vec![("month".to_string(), vec!["Feb".to_string()])], Some("month")), "{feb}");
    assert_eq!(of(&select(&mut p, "Jan", 1, true).unwrap()), [("month".to_string(), vec!["Feb".to_string(), "Jan".into()])]);

    let answer: Answered = serde_json::from_value(json!({
        "status": "00", "message": "", "truncated": false, "columns": ["channel", "month", "revenue"],
        "rows": [["Web", "Jan", 10], ["Web", "Feb", 20], ["Retail", "Jan", 5]],
        "totals": [{ "by": [], "rows": [[null, null, 35]] }, { "by": [0], "rows": [["Web", null, 30], ["Retail", null, 5]] }]
    }))
    .unwrap();
    let draw = |p: &Player| p.draw(&DrawRequest { page: "overview".into(), visual: "v-donut".into(), answer: answer.clone(), width: 400.0, height: 300.0, t: 1.0, ..DrawRequest::default() }).unwrap().markup;
    let rows = |m: &str| m.split("<tr class=\"pr-iv-mark").skip(1).map(|r| (r.split('"').nth(2).unwrap().to_string(), r.split('"').next().unwrap().contains("pr-iv-dim"))).collect::<Vec<_>>();
    let row = |k: &str, dim: bool| (k.to_string(), dim);
    // What is lit are the months picked; a channel is none of them.
    assert_eq!(rows(&draw(&p)), [row("Web", true), row("Jan", false), row("Feb", false), row("Retail", true), row("Jan", false)]);

    // A click on another level starts again: a value of one field is never added to another's.
    let web = select(&mut p, "Web", 0, true).unwrap();
    assert_eq!(of(&web), [("channel".to_string(), vec!["Web".to_string()])]);
    assert_eq!(rows(&draw(&p)), [row("Web", false), row("Jan", false), row("Feb", false), row("Retail", true), row("Jan", true)]);
    assert!(select(&mut p, "x", 2, false).is_err(), "there is no third level");

    assert_eq!(p.fold("v-donut", "[\"Web\"]"), Ok(false));
    let folded = draw(&p);
    assert_eq!(rows(&folded).iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["Web", "Retail", "Jan"]);
    assert!(folded.contains("aria-expanded=\"false\"") && folded.contains(">30</td>"), "{folded}");
    p.visit("regions").unwrap();
    p.visit("overview").unwrap();
    assert_eq!(rows(&draw(&p)).len(), 3, "still folded");
    assert_eq!(p.fold("v-donut", "[\"Web\"]"), Ok(true));
    assert_eq!(rows(&draw(&p)).len(), 5);
    assert!(p.fold("v-line", "[\"Jan\"]").unwrap_err().contains("is not a pivot table"));
}
