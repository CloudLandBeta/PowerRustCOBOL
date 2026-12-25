// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A dashboard page as it prints (spec 117 §12): the example's own pages on landscape sheets, dark on white.
//!
//! `BOARD_OUT=<folder>` writes the sheets there, to look at them.

use std::collections::BTreeMap;

use cobolt_insight::contrast::{ratio, WHITE};
use cobolt_insight::fields::Catalog;
use cobolt_insight::model::{DataSource, FormFactor, Insight, SemanticModel};
use cobolt_insight::player::PlayerDoc;
use cobolt_web_part_insight::cross::Gesture;
use cobolt_web_part_insight::Player;
use serde_json::{json, Value};

const HERE: &str = env!("CARGO_MANIFEST_DIR");

fn player(change: impl FnOnce(&mut Insight)) -> Player {
    let read = |rel: &str| std::fs::read_to_string(format!("{HERE}/../../../../examples/PowerInsights/{rel}")).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let sources: Vec<DataSource> = ["LEDGER", "CUSTMAST", "TICKETS", "TARGETS"].iter().map(|n| DataSource::from_toml(&read(&format!("insights/datasources/{n}.cdsrc"))).unwrap()).collect();
    let model = SemanticModel::from_toml(&read("insights/models/sales.csem")).unwrap();
    let mut insight = Insight::from_json(&read("insights/sales-performance-2026/insight.cins")).unwrap();
    change(&mut insight);
    Player::open(&PlayerDoc::freeze(&insight, &Catalog::new(&sources, Some(&model)).unwrap()).unwrap().to_json()).unwrap()
}

/// The page and the answer of each visual the golden pictures are drawn from.
fn answers(page: &str) -> BTreeMap<String, Value> {
    let cases: Value = serde_json::from_str(&std::fs::read_to_string(format!("{HERE}/tests/golden/cases.json")).unwrap()).unwrap();
    let mut out = BTreeMap::new();
    for c in cases["cases"].as_array().unwrap() {
        let r = c.get("request").unwrap_or(c);
        if r["page"] == page {
            out.entry(r["visual"].as_str().unwrap().to_string()).or_insert_with(|| r["answer"].clone());
        }
    }
    out
}

fn sheets(p: &mut Player, arg: Value) -> Vec<String> {
    let said = p.board(&arg).unwrap();
    let all: Vec<String> = (0..said["sheets"].as_u64().unwrap() as usize).map(|n| p.sheet(n).unwrap()).collect();
    if let Ok(dir) = std::env::var("BOARD_OUT") {
        for (n, s) in all.iter().enumerate() {
            std::fs::write(format!("{dir}/{}-{n}.svg", arg["page"].as_str().unwrap()), s).unwrap();
        }
    }
    all
}

fn ask(page: &str, answers: &BTreeMap<String, Value>) -> Value {
    json!({ "page": page, "answers": answers, "messages": {}, "printed": "24/12/2026, 12:00", "language": "en-US" })
}

#[test]
fn a_dashboard_prints_whole_and_dark_on_white() {
    let mut p = player(|_| {});
    let data = answers("overview");
    assert!(data.len() > 3, "the example's overview has answers: {:?}", data.keys());
    let all = sheets(&mut p, ask("overview", &data));
    let text = all.concat();
    let titles: Vec<String> = p.skeleton("overview", FormFactor::Desktop).unwrap()["cards"].as_array().unwrap().iter().map(|c| c["title"].as_str().unwrap().replace('&', "&amp;")).collect();
    for t in &titles {
        assert_eq!(text.matches(&format!("font-size=\"13\" font-weight=\"600\" fill=\"#1f2328\">{t}<")).count(), titles.iter().filter(|o| *o == t).count(), "each {t} is on one sheet, once");
    }
    for (n, s) in all.iter().enumerate() {
        assert!(s.starts_with("<svg") && s.contains("viewBox=\"0 0 1056 816\"") && s.contains(&format!(">{} / {}<", n + 1, all.len())) && s.contains("24/12/2026, 12:00"), "{s}");
        assert!(!s.contains("<table") && !s.contains("style=") && !s.contains("filter=") && !s.contains("Gradient"), "SVG alone, with no effect: {s}");
        assert_eq!(s.matches("<svg").count(), s.matches("</svg>").count());
    }
}

#[test]
fn a_dark_theme_prints_as_a_light_one() {
    let shades = |p: &mut Player| {
        let text = sheets(p, ask("overview", &answers("overview"))).concat();
        let mut inks: Vec<[u8; 3]> = Vec::new();
        for t in text.split("<text ").skip(1) {
            let fill = &t[t.find("fill=\"#").unwrap() + 7..][..6];
            inks.push([0, 2, 4].map(|i| u8::from_str_radix(&fill[i..i + 2], 16).unwrap()));
        }
        inks.sort_unstable();
        inks.dedup();
        inks
    };
    let night = |i: &mut Insight| i.theme.look = Some("Midnight".into());
    let dark = shades(&mut player(night));
    assert_eq!(dark, shades(&mut player(|i| i.theme = Default::default())), "the same inks whatever the theme");
    // White text is on a mark; every other text reads on the paper.
    assert!(dark.iter().all(|c| *c == WHITE || ratio(*c, WHITE) >= 4.5), "{dark:?}");
}

#[test]
fn the_readers_filters_and_a_visual_with_no_data_are_said() {
    let mut p = player(|_| {});
    let data = answers("overview");
    p.visit("overview").unwrap();
    p.gesture("overview", "3", Gesture::Slice { field: "region", values: &[json!("South"), json!("North & East")], from: None, to: None }).unwrap();
    let mut arg = ask("overview", &data);
    let first = p.skeleton("overview", FormFactor::Desktop).unwrap()["cards"][0]["visual"].as_str().unwrap().to_string();
    arg["messages"] = json!({ first: "No data for these <filters>." });
    let text = sheets(&mut p, arg).concat();
    assert!(text.contains("= South, North &amp; East<"), "{text}");
    assert!(text.contains("No data for these &lt;filters&gt;."), "{text}");
}

#[test]
fn a_page_shown_as_its_sheets_has_one_card() {
    let p = player(|_| {});
    let s = p.paper_skeleton("overview").unwrap();
    assert!(s["paper"] == true && s["report"] == false && s["cards"] == json!([]), "{s}");
    assert!(s["html"].as_str().unwrap().contains("pr-insight-sheets"));
}
