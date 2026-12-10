// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T21: the player's document, the layout of a page on each form factor, and what the page sends.

use std::collections::BTreeMap;

use cobolt_insight::cross::Filters;
use cobolt_insight::fields::Catalog;
use cobolt_insight::layout::cards;
use cobolt_insight::model::{Cell, DataSource, FormFactor, Insight, SemanticModel};
use cobolt_insight::player::{call_frame, Answered, PlayerDoc, PLAYER_FORMAT};
use serde_json::{json, Value};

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
    let insight = Insight::from_json(include_str!("fixtures/sales-performance-2026.cins")).unwrap();
    PlayerDoc::freeze(&insight, &Catalog::new(&sources, Some(&model)).unwrap()).unwrap()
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
    assert_eq!(d.fields.len(), d.insight.queries.len(), "every query resolved");
    let text = d.to_json();
    assert_eq!(PlayerDoc::from_json(&text).unwrap(), d);
    // The physical names of the fixtures' sources never reach the page (A9).
    // (A data source's own name is logical: a query names it, and so does the service's DS- program.)
    for physical in ["public.ledger", "period_month", "period_quarter", "revenue - cost", "CM-REGION", "CM-CUST-ID", "targets-2026.csv", "tickets-2026.csv"] {
        assert!(!text.contains(physical), "the document names {physical}");
    }

    let mut later: Value = serde_json::from_str(&text).unwrap();
    later["format"] = json!(2);
    assert_eq!(PlayerDoc::from_json(&later.to_string()).unwrap_err().message, "The insight's document has format 2; this player reads format 1. Publish the insight again.");
    let mut short: Value = serde_json::from_str(&text).unwrap();
    short["fields"].as_object_mut().unwrap().remove("q-ledger-pg");
    assert!(PlayerDoc::from_json(&short.to_string()).unwrap_err().message.contains("reads the query q-ledger-pg, which the document does not carry"));
    assert_eq!(d.page("").unwrap().id, "overview", "no page named: the first");
    assert_eq!(d.page("nowhere").unwrap_err().message, "The insight has no page nowhere (its pages: overview, regions).");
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
fn each_visual_sends_its_statement_in_an_insight_query_frame() {
    let d = doc();
    let page = d.page("overview").unwrap();
    let donut = page.visuals.iter().find(|v| v.id == "v-donut").unwrap();
    let sent = d.statement(page, donut, &Filters::default()).unwrap().sent.to_string();
    assert_eq!(sent, "SELECT l.channel, SUM(l.revenue) AS revenue\nFROM ledger AS l\nGROUP BY l.channel\nORDER BY revenue DESC");
    let record = d.query_record(page, donut, "draft", &sent);
    let frame: Value = serde_json::from_str(&call_frame(&record)).unwrap();
    assert_eq!(
        frame,
        json!({
            "program": "INSIGHT-SERVICE",
            "args": [{ "mode": "value", "json": {
                "IQ-CONTRACT": 2, "IQ-INSIGHT": "sales-performance-2026", "IQ-VERSION": "draft", "IQ-PAGE": "overview",
                "IQ-VISUAL": "v-donut", "IQ-LANG": "SQL", "IQ-TEXT-LEN": sent.len(), "IQ-TEXT": sent,
            }}],
            "returning": true,
        })
    );
    // Every visual of both pages has a statement.
    for p in &d.insight.pages {
        for v in &p.visuals {
            d.statement(p, v, &Filters::default()).unwrap_or_else(|e| panic!("{}: {e}", v.id));
        }
    }
}

#[test]
fn an_answer_reads_back() {
    let a = Answered::read(&json!({
        "IA-STATUS": "00", "IA-TRUNCATED": " ", "IA-MESSAGE": "  ", "IA-STATEMENT": "SELECT …",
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
