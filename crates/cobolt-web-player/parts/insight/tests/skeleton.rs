// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T21: the insight part lays out `examples/PowerInsights` on each form factor and builds the
//! frame each visual sends.
//!
//! ```text
//! cargo test --manifest-path crates/cobolt-web-player/Cargo.toml -p cobolt-web-part-insight -- --nocapture
//! ```

use cobolt_insight::fields::Catalog;
use cobolt_insight::model::{DataSource, FormFactor, Insight, SemanticModel};
use cobolt_insight::player::PlayerDoc;
use cobolt_web_part_insight::{read_answer, Player};
use serde_json::{json, Value};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../examples/PowerInsights");

/// The example's draft as a version's `insight.json` carries it.
fn document() -> String {
    let read = |rel: &str| std::fs::read_to_string(format!("{EXAMPLE}/{rel}")).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let sources: Vec<DataSource> = ["LEDGER", "CUSTMAST", "TICKETS", "TARGETS"].iter().map(|n| DataSource::from_toml(&read(&format!("insights/datasources/{n}.cdsrc"))).unwrap()).collect();
    let model = SemanticModel::from_toml(&read("insights/models/sales.csem")).unwrap();
    let insight = Insight::from_json(&read("insights/sales-performance-2026/insight.cins")).unwrap();
    PlayerDoc::freeze(&insight, &Catalog::new(&sources, Some(&model)).unwrap()).unwrap().to_json()
}

/// `(visual, x, y, w, h)` of each card.
fn positions(sk: &Value) -> Vec<(String, u64, u64, u64, u64)> {
    sk["cards"].as_array().unwrap().iter().map(|c| (c["visual"].as_str().unwrap().to_string(), c["x"].as_u64().unwrap(), c["y"].as_u64().unwrap(), c["w"].as_u64().unwrap(), c["h"].as_u64().unwrap())).collect()
}

#[test]
fn the_example_is_laid_out_on_each_form_factor_and_each_visual_has_its_frame() {
    let player = Player::open(&document()).unwrap();
    assert_eq!(player.summary(), json!({ "id": "sales-performance-2026", "name": "Sales performance 2026", "notes": false, "ask": false, "problems": [], "themes": [], "export": [], "pages": [
        { "id": "overview", "name": "Overview", "visuals": 10, "paper": false }, { "id": "regions", "name": "Regions & channels", "visuals": 5, "paper": false } ] }));

    let mut block = vec!["T21: examples/PowerInsights in the insight part".to_string()];
    for page in ["overview", "regions"] {
        for ff in [FormFactor::Desktop, FormFactor::Tablet, FormFactor::Phone] {
            let sk = player.skeleton(page, ff).unwrap();
            let cards = positions(&sk);
            let html = sk["html"].as_str().unwrap();
            assert_eq!(sk["columns"], json!(ff.columns()));
            assert_eq!((&sk["ground"], &sk["ink"], &sk["dark"]), (&json!("#0a0f1d"), &json!("#f6f8fa"), &json!(true)), "a page nobody colored is dark, and its tabs are read on it");
            assert_eq!(html.matches("<section class=\"pr-insight-card\"").count(), cards.len(), "one card each");
            // No two cards overlap, and none runs off the grid.
            for (i, a) in cards.iter().enumerate() {
                assert!(a.1 + a.3 <= ff.columns() as u64, "{page} {ff:?}: {a:?} off the grid");
                for b in &cards[i + 1..] {
                    let apart = a.1 + a.3 <= b.1 || b.1 + b.3 <= a.1 || a.2 + a.4 <= b.2 || b.2 + b.4 <= a.2;
                    assert!(apart, "{page} {ff:?}: {a:?} overlaps {b:?}");
                }
            }
            let rows = cards.iter().map(|c| c.2 + c.4).max().unwrap();
            block.push(format!("  {page:<8} {:<7} {:>2} cards on {:>2} columns, {rows:>2} rows", ff.name(), cards.len(), ff.columns()));
        }
    }
    // Desktop is the file's cells, in reading order; the markup places each one.
    let desktop = player.skeleton("overview", FormFactor::Desktop).unwrap();
    assert_eq!(positions(&desktop)[..6], [
        ("v-kpi-rev".into(), 0, 0, 3, 2), ("v-kpi-mar".into(), 3, 0, 3, 2), ("v-kpi-ord".into(), 6, 0, 3, 2),
        ("v-kpi-csat".into(), 9, 0, 3, 2), ("v-line".into(), 0, 2, 8, 5), ("v-donut".into(), 8, 2, 4, 5),
    ]);
    let html = desktop["html"].as_str().unwrap();
    assert!(html.starts_with("<div class=\"pr-insight-page\" data-page=\"overview\" data-form-factor=\"desktop\">"), "{html}");
    assert!(html.contains("<section class=\"pr-insight-card\" data-visual=\"v-donut\" data-kind=\"donut\"><h3 class=\"pr-insight-title\">"), "{html}");
    assert!(!html.contains("style="), "no style attribute: the host's CSP is style-src 'self'");
    let donut = desktop["cards"].as_array().unwrap().iter().find(|c| c["visual"] == "v-donut").unwrap();
    assert_eq!(donut["colors"], json!({ "card": "#131b2e", "ink": "#f6f8fa", "muted": "#858a94", "rule": "#404757" }), "the host colors the card: the dark glass card nobody colored, its ink Auto (T45)");
    assert_eq!(desktop["columns"], 12);
    assert!(desktop["cards"].as_array().unwrap().iter().all(|c| c["flowed"] == json!(false)));
    // A width the host leaves to the page.
    assert_eq!(cobolt_web_part_insight_form_factor(390), "phone");

    // Each visual's frame: INSIGHT-SERVICE, one INSIGHT-QUERY, the RETURNING wanted.
    for page in ["overview", "regions"] {
        let reqs = player.requests(page, "draft").unwrap();
        for r in reqs.as_array().unwrap() {
            let visual = r["visual"].as_str().unwrap();
            assert!(r.get("error").is_none(), "{visual}: {r}");
            let frame: Value = serde_json::from_str(r["frame"].as_str().unwrap()).unwrap();
            assert_eq!((frame["program"].as_str(), frame["returning"].as_bool()), (Some("INSIGHT-SERVICE"), Some(true)));
            let q = &frame["args"][0]["json"];
            assert_eq!((q["IQ-INSIGHT"].as_str(), q["IQ-PAGE"].as_str(), q["IQ-VISUAL"].as_str()), (Some("sales-performance-2026"), Some(page), Some(visual)));
            // T39b: the visual is named and no statement travels; with no filters, IQ-FILTERS is empty.
            assert_eq!(q["IQ-CONTRACT"], 3, "{q}");
            assert!(q.get("IQ-TEXT").is_none() && q.get("IQ-LANG").is_none(), "{q}");
            assert_eq!((q["IQ-FILTERS-LEN"].as_u64(), q["IQ-FILTERS"].as_str()), (Some(0), Some("")), "{q}");
        }
        block.push(format!("  {page:<8} {} frames to INSIGHT-SERVICE", reqs.as_array().unwrap().len()));
    }

    let read = read_answer(r#"{"IA-STATUS":"00","IA-TRUNCATED":" ","IA-MESSAGE":" ","IA-JSON":"{\"columns\":[\"channel\"],\"rows\":[[\"Web\"]]}"}"#).unwrap();
    assert_eq!(read, json!({ "status": "00", "truncated": false, "message": "", "columns": ["channel"], "rows": [["Web"]] }));
    assert_eq!(player.skeleton("nowhere", FormFactor::Phone).unwrap_err(), "The insight has no page nowhere (its pages: overview, regions).");
    println!("{}", block.join("\n"));
}

#[test]
fn a_title_is_text_in_the_markup() {
    let mut doc: Value = serde_json::from_str(&document()).unwrap();
    doc["insight"]["pages"][0]["visuals"][0]["title"] = json!("<img src=x onerror=alert(1)> & \"q\"");
    let player = Player::open(&doc.to_string()).unwrap();
    let html = player.skeleton("overview", FormFactor::Desktop).unwrap()["html"].as_str().unwrap().to_string();
    assert!(html.contains("&lt;img src=x onerror=alert(1)&gt; &amp; &quot;q&quot;"), "{html}");
    assert!(!html.contains("<img"), "{html}");
}

fn cobolt_web_part_insight_form_factor(width: u32) -> &'static str {
    FormFactor::for_width(width).name()
}
