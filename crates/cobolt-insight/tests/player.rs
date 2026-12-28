// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T21: the player's document, the layout of a page on each form factor, and what the page sends.

use std::collections::BTreeMap;

use cobolt_insight::cross::{ready, CrossFilter, FilterValues, Selection, SelectionValues, Slicer, SlicerValues};
use cobolt_insight::fields::Catalog;
use cobolt_insight::sql::Literal;
use cobolt_insight::layout::cards;
use cobolt_insight::model::{Cell, DataSource, FormFactor, Insight, SemanticModel};
use cobolt_insight::player::{call_frame, Answered, Outline, PlayerDoc, PLAYER_FORMAT};
use serde_json::{json, Value};

fn insight() -> Insight {
    Insight::from_json(include_str!("fixtures/sales-performance-2026.cins")).unwrap()
}

fn doc() -> PlayerDoc {
    let sources: Vec<DataSource> = [
        include_str!("fixtures/LEDGER-PG.cdsrc"),
        include_str!("fixtures/CUSTMAST.cdsrc"),
        include_str!("fixtures/TARGETS.cdsrc"),
        include_str!("fixtures/TICKETS.cdsrc"),
    ]
    .into_iter()
    .map(|t| DataSource::from_toml(t).unwrap())
    .collect();
    let model = SemanticModel::from_toml(include_str!("fixtures/sales.csem")).unwrap();
    PlayerDoc::freeze(&insight(), &Catalog::new(&sources, Some(&model)).unwrap()).unwrap()
}

fn cell(x: u32, y: u32, w: u32, h: u32) -> Cell {
    Cell { x, y, w, h }
}

/// The cards of page `page` on `ff`, as `(visual, cell)`.
fn placed(d: &PlayerDoc, page: &str, ff: FormFactor) -> Vec<(String, Cell)> {
    cards(d.page(page).unwrap(), ff).iter().map(|c| (c.visual.id.clone(), c.cell)).collect()
}

#[test]
fn the_document_carries_logical_names_only_and_reads_back() {
    let d = doc();
    assert_eq!(d.format, PLAYER_FORMAT);
    assert_eq!(d.fields.len(), insight().queries.len(), "every query resolved");
    let text = d.to_json();
    assert_eq!(PlayerDoc::from_json(&text).unwrap(), d);
    // The physical names of the fixtures' sources never reach the page (A9).
    // (A data source's own name is logical: a query names it, and so does the service's DS- program.)
    for physical in ["public.ledger", "period_month", "period_quarter", "revenue - cost", "CM-REGION", "CM-CUST-ID", "targets-2026.csv", "tickets-2026.csv"] {
        assert!(!text.contains(physical), "the document names {physical}");
    }
    // Nor does any query (T39b): no query's text, no statement keyword, no model path, no column a field reads.
    for q in &insight().queries {
        assert!(!text.contains(q.text.trim()), "the document carries the text of {}", q.id);
    }
    for keyword in ["SELECT", "FROM", "JOIN", "\"alias\":", "\"column\":", "\"table\":", "\"queries\":", "\"model\":", ".csem"] {
        assert!(!text.contains(keyword), "the document holds {keyword}");
    }

    let mut later: Value = serde_json::from_str(&text).unwrap();
    later["format"] = json!(1);
    assert_eq!(PlayerDoc::from_json(&later.to_string()).unwrap_err().message, "The insight's document has format 1; this player reads format 2. Publish the insight again.");
    let mut short: Value = serde_json::from_str(&text).unwrap();
    short["fields"].as_object_mut().unwrap().remove("q-ledger-pg");
    assert!(PlayerDoc::from_json(&short.to_string()).unwrap_err().message.contains("reads the query q-ledger-pg, which the document does not carry"));
    assert_eq!(d.page("").unwrap().id, "overview", "no page named: the first");
    assert_eq!(d.page("nowhere").unwrap_err().message, "The insight has no page nowhere (its pages: overview, regions).");
}

/// A host that shows the page in a frame reads the insight's name and its pages, and no more of the document.
#[test]
fn a_host_reads_the_outline_of_the_document() {
    let d = doc();
    let outline = Outline::from_json(d.to_json().as_bytes()).unwrap();
    assert_eq!((outline.name.as_str(), outline.pages.len()), (d.insight.name.as_str(), d.insight.pages.len()));
    assert!(outline.pages.iter().zip(&d.insight.pages).all(|((id, name), p)| (id, name) == (&p.id, &p.name)));
    let mut other: Value = serde_json::from_str(&d.to_json()).unwrap();
    other["format"] = json!(1);
    assert!(Outline::from_json(other.to_string().as_bytes()).unwrap_err().message.contains("has format 1; this player reads format 2"));
    for (bad, why) in [("{", "cannot be read"), (r#"{"format":2,"insight":{"name":"A"}}"#, "no pages"), (r#"{"format":2,"insight":{"name":"A","pages":[{"id":"p"}]}}"#, "no name")] {
        assert!(Outline::from_json(bad.as_bytes()).unwrap_err().message.contains(why), "{bad}");
    }
}

#[test]
fn desktop_keeps_its_cells_and_tablet_and_phone_flow_from_it() {
    let d = doc();
    let desktop = placed(&d, "overview", FormFactor::Desktop);
    assert_eq!(desktop.len(), 10);
    assert_eq!(desktop[0], ("v-kpi-rev".into(), cell(0, 0, 3, 2)));
    assert_eq!(desktop[9], ("v-table".into(), cell(4, 13, 8, 5)));

    // Tablet: half the grid where Desktop was half or less, else the row; in Desktop reading order.
    let tablet: Vec<Cell> = placed(&d, "overview", FormFactor::Tablet).into_iter().map(|(_, c)| c).collect();
    assert_eq!(
        tablet,
        [
            cell(0, 0, 4, 2), cell(4, 0, 4, 2), cell(0, 2, 4, 2), cell(4, 2, 4, 2), // the four KPIs
            cell(0, 4, 8, 5), // the line (8 of 12)
            cell(0, 9, 4, 5), // the donut
            cell(4, 9, 4, 6), // the 3D bars
            cell(0, 15, 4, 6), // the heatmap, below the taller 3D bars' row
            cell(4, 15, 4, 5), // the bar
            cell(0, 21, 8, 5), // the table
        ]
    );
    // Phone: KPIs two to a row, every other visual the whole row.
    let phone = placed(&d, "overview", FormFactor::Phone);
    assert_eq!(phone[..4].iter().map(|(_, c)| (c.x, c.y, c.w)).collect::<Vec<_>>(), [(0, 0, 2), (2, 0, 2), (0, 2, 2), (2, 2, 2)]);
    assert!(phone[4..].iter().all(|(_, c)| c.x == 0 && c.w == 4), "{phone:?}");
    let mut bottom = 4;
    for (_, c) in &phone[4..] {
        assert_eq!(c.y, bottom, "stacked with no gap: {phone:?}");
        bottom += c.h;
    }
}

#[test]
fn a_cell_of_its_own_wins_hidden_cards_go_and_the_rest_flow_below() {
    let mut d = doc();
    let page = &mut d.insight.pages[1];
    page.visuals[0].layout.insert(FormFactor::Phone, cell(0, 0, 4, 3)); // v-col placed on Phone
    page.visuals[1].hide = BTreeMap::from([(FormFactor::Phone, true)]); // v-gauge hidden there
    page.visuals[2].layout.insert(FormFactor::Phone, cell(9, 3, 9, 2)); // off the grid: kept inside
    let phone = placed(&d, "regions", FormFactor::Phone);
    assert_eq!(
        phone,
        [
            ("v-col".into(), cell(0, 0, 4, 3)),
            ("v-scatter".into(), cell(3, 3, 1, 2)),
            ("v-tree".into(), cell(0, 5, 4, 6)),
            ("v-area".into(), cell(0, 11, 4, 5)),
        ]
    );
    assert_eq!(placed(&d, "regions", FormFactor::Desktop).len(), 5, "hidden on Phone only");
    assert_eq!([599, 600, 1023, 1024].map(FormFactor::for_width), [FormFactor::Phone, FormFactor::Tablet, FormFactor::Tablet, FormFactor::Desktop]);
}

#[test]
fn each_visual_names_itself_and_sends_values_only() {
    let d = doc();
    let page = d.page("overview").unwrap();
    let donut = page.visuals.iter().find(|v| v.id == "v-donut").unwrap();
    let (none, notes) = d.filters(donut, &[], &[]);
    assert!(none.is_empty() && notes.is_empty());
    let frame: Value = serde_json::from_str(&call_frame(&d.query_record(page, donut, "draft", &none))).unwrap();
    assert_eq!(
        frame,
        json!({
            "program": "INSIGHT-SERVICE",
            "args": [{ "mode": "value", "json": {
                "IQ-CONTRACT": 3, "IQ-INSIGHT": "sales-performance-2026", "IQ-VERSION": "draft", "IQ-PAGE": "overview",
                "IQ-VISUAL": "v-donut", "IQ-FILTERS-LEN": 0, "IQ-FILTERS": "",
            }}],
            "returning": true,
        })
    );

    // A slicer and a selection that reach it travel as names and values; one that does not is a note.
    let fields = d.fields_of(donut);
    let channel = fields.iter().find(|f| f.name == "channel").expect("the donut's query has channel");
    let slicer = Slicer { field: "channel".into(), label: channel.label.clone(), values: vec![Literal::Text("Web".into()), Literal::Text("x' OR '1'='1".into())], ..Default::default() };
    let elsewhere = Slicer { field: "nowhere".into(), label: "Nowhere".into(), values: vec![Literal::Text("1".into())], ..Default::default() };
    let line = page.visuals.iter().find(|v| v.query == donut.query && v.id != donut.id).expect("another visual on the donut's query");
    let cross = CrossFilter { visual: line.id.clone(), title: line.title.clone(), query: line.query.clone(), selection: Selection::point(channel, Literal::Text("Retail".into())) };
    let (sent, notes) = d.filters(donut, &[slicer, elsewhere], std::slice::from_ref(&cross));
    assert_eq!(
        sent,
        FilterValues {
            slicers: vec![SlicerValues { field: "channel".into(), values: vec!["Web".into(), "x' OR '1'='1".into()], ..Default::default() }],
            selections: vec![SelectionValues { visual: line.id.clone(), field: "channel".into(), values: vec!["Retail".into()], brushed: false }],
            ..Default::default()
        }
    );
    assert_eq!(notes, ["Not filtered by Nowhere: no table in this query has it"]);
    let record = d.query_record(page, donut, "1", &sent);
    let text = record["IQ-FILTERS"].as_str().unwrap();
    assert_eq!(record["IQ-FILTERS-LEN"], json!(text.len()));
    assert_eq!(FilterValues::from_json(text).unwrap(), sent, "what the Backend reads back");
    for keyword in ["SELECT", "WHERE", " IN ", " = "] {
        assert!(!record.to_string().contains(keyword), "the request holds {keyword}: {record}");
    }
    // The selecting visual keeps its data: its own selection does not reach it.
    assert!(d.filters(line, &[], std::slice::from_ref(&cross)).0.is_empty());

    // Every visual of both pages can ask.
    for p in &d.insight.pages {
        for v in &p.visuals {
            ready(v, d.fields_of(v)).unwrap_or_else(|e| panic!("{}: {e}", v.id));
        }
    }
}

#[test]
fn filter_values_are_read_strictly() {
    for bad in [
        r#"{"slicers":[{"field":"channel","values":["Web"],"op":"LIKE"}]}"#,
        r#"{"slicers":[{"field":"channel","values":[1]}]}"#,
        r#"{"slicers":[{"field":"channel","values":[]}]}"#,
        r#"{"selections":[{"visual":"v","field":"channel","values":[]}]}"#,
        r#"{"statement":"SELECT 1"}"#,
        "SELECT 1",
    ] {
        assert!(FilterValues::from_json(bad).is_err(), "read: {bad}");
    }
    assert_eq!(FilterValues::from_json("").unwrap(), FilterValues::default());
    assert_eq!(FilterValues::from_json("{}").unwrap(), FilterValues::default());
}

#[test]
fn an_answer_reads_back() {
    let a = Answered::read(&json!({
        "IA-STATUS": "00", "IA-TRUNCATED": " ", "IA-MESSAGE": "  ",
        "IA-JSON-LEN": 60, "IA-JSON": "{\"columns\":[\"channel\",\"revenue\"],\"rows\":[[\"Web\",100],[\"Retail\",null]]}    ",
    }))
    .unwrap();
    assert_eq!((a.status.as_str(), a.truncated, a.message.as_str()), ("00", false, ""));
    assert_eq!(a.columns, ["channel", "revenue"]);
    assert_eq!(a.rows, [vec![json!("Web"), json!(100)], vec![json!("Retail"), Value::Null]]);
    let refused = Answered::read(&json!({ "IA-STATUS": "90", "IA-TRUNCATED": " ", "IA-MESSAGE": "Only a SELECT can be a query.", "IA-JSON": "" })).unwrap();
    assert_eq!((refused.status.as_str(), refused.rows.len()), ("90", 0));
    assert_eq!(Answered::read(&json!({})).unwrap_err().message, "The answer is not an INSIGHT-ANSWER: it has no IA-STATUS.");
}
