// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 §12: a dashboard page read from a Backend, drawn on its sheets and written as a PDF, with one of every kind
//! of visual: those of the example, asked for the rows the golden pictures of the player are drawn from.
//!
//! `BOARD_OUT=<folder>` keeps the PDF and the sheets, to be looked at.

use std::collections::BTreeMap;

use cobolt_insight::cross::{CrossFilter, Selection};
use cobolt_insight::fields::Catalog;
use cobolt_insight::model::{DataSource, Insight, Page, SemanticModel, Visual, VisualKind};
use cobolt_insight::paper::data::{BoardData, Kept};
use cobolt_insight::player::PlayerDoc;
use cobolt_insight::sql::Literal;
use cobolt_insight_draw::board::Printed;
use serde_json::{json, Value};

const CRATES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/..");

fn read(rel: &str) -> String {
    std::fs::read_to_string(format!("{CRATES}/{rel}")).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn doc() -> PlayerDoc {
    let example = |rel: &str| read(&format!("../examples/PowerInsights/insights/{rel}"));
    let sources: Vec<DataSource> = ["LEDGER", "CUSTMAST", "TICKETS", "TARGETS"].iter().map(|n| DataSource::from_toml(&example(&format!("datasources/{n}.cdsrc"))).unwrap()).collect();
    let model = SemanticModel::from_toml(&example("models/sales.csem")).unwrap();
    let mut insight = Insight::from_json(&example("sales-performance-2026/insight.cins")).unwrap();
    // The example has no word cloud and no map: its treemap is one of each too.
    for page in &mut insight.pages {
        if let Some(tree) = page.visuals.iter().find(|v| v.id == "v-tree") {
            let mut cloud = Visual { id: "v-cloud".into(), kind: VisualKind::Cloud, ..tree.clone() };
            cloud.layout.values_mut().for_each(|c| c.y += 100);
            let mut map = Visual { id: "v-map".into(), kind: VisualKind::Map, map: Some("US".into()), ..tree.clone() };
            map.layout.values_mut().for_each(|c| c.y += 200);
            page.visuals.extend([cloud, map]);
        }
    }
    PlayerDoc::freeze(&insight, &Catalog::new(&sources, Some(&model)).unwrap()).unwrap()
}

/// The answer of each visual the golden pictures are drawn from, as `INSIGHT-ANSWER`.
fn answers() -> BTreeMap<String, Value> {
    let cases: Value = serde_json::from_str(&read("cobolt-web-player/parts/insight/tests/golden/cases.json")).unwrap();
    let mut out = BTreeMap::new();
    for c in cases["cases"].as_array().unwrap() {
        let a = &c["answer"];
        let body = json!({ "columns": a["columns"], "rows": a["rows"] }).to_string();
        out.entry(c["visual"].as_str().unwrap().to_owned()).or_insert_with(|| json!({ "IA-STATUS": "00", "IA-TRUNCATED": "N", "IA-MESSAGE": "", "IA-JSON": body }));
    }
    out.insert("v-cloud".into(), out["v-tree"].clone());
    let states = json!({ "columns": ["channel", "revenue"], "rows": [["California", 400], ["Texas", 100]] }).to_string();
    out.insert("v-map".into(), json!({ "IA-STATUS": "00", "IA-TRUNCATED": "N", "IA-MESSAGE": "", "IA-JSON": states }));
    out
}

fn refused(why: &str) -> Value {
    json!({ "IA-STATUS": "90", "IA-TRUNCATED": "N", "IA-MESSAGE": why, "IA-JSON": "" })
}

fn fonts() -> fontdb::Database {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    db
}

fn read_board(doc: &PlayerDoc, page: &Page, kept: Kept, ask: &mut dyn FnMut(&Value) -> Result<Value, String>) -> Result<BoardData, String> {
    let mut data = BoardData::start(doc, page, kept);
    while let Some(record) = data.ask(doc, page, "1") {
        data.answered(&ask(&record)?)?;
    }
    Ok(data)
}

#[test]
fn every_kind_of_visual_is_in_the_pdf_of_its_page() {
    let doc = doc();
    let mut kinds: Vec<VisualKind> = doc.insight.pages.iter().filter(|p| p.paper.is_none()).flat_map(|p| printed(&doc, p)).collect();
    kinds.sort_by_key(|k| format!("{k:?}"));
    kinds.dedup();
    // The narrative has its own test, below.
    assert_eq!(kinds.len(), cobolt_insight_draw::DRAWN.len() - 1, "one of every other kind: {kinds:?}");
}

/// Prints `page` with a selection in one of its visuals; answers the kinds it drew from rows.
fn printed(doc: &PlayerDoc, page: &Page) -> Vec<VisualKind> {
    let known = answers();
    let shown: Vec<_> = page.visuals.iter().filter(|v| known.contains_key(&v.id)).collect();

    // A selection in one visual reaches the requests of the others, and the heading says it.
    let by = shown.iter().find(|v| v.dim.as_deref() == Some("channel")).unwrap_or_else(|| panic!("{} has no visual by channel", page.id));
    let field = doc.fields_of(by).iter().find(|f| f.name == "channel").unwrap();
    let cross = CrossFilter { visual: by.id.clone(), title: by.title.clone(), query: by.query.clone(), selection: Selection::point(field, Literal::Text("Web".into())) };
    let chip = cross.selection.chip();
    let mut asked = 0;
    let mut filtered = 0;
    let mut ask = |r: &Value| {
        asked += 1;
        filtered += usize::from(r["IQ-FILTERS"].as_str().unwrap().contains("\"Web\""));
        Ok(known.get(r["IQ-VISUAL"].as_str().unwrap()).cloned().unwrap_or_else(|| refused("Not in this test.")))
    };
    let data = read_board(doc, page, Kept { cross: vec![cross], slicers: vec![] }, &mut ask).unwrap();
    assert_eq!((asked, filtered > 0 && filtered < asked), (page.visuals.len(), true), "{filtered} of {asked} asked with the selection");
    assert_eq!(data.said(page).len(), page.visuals.len() - shown.len(), "{:?}", data.said(page));
    let printed = Printed::new(page, "en-US", "24/12/2026 12:00", data).unwrap();

    let sheets = printed.sheets(doc).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let out = std::env::var("BOARD_OUT").map_or(dir.path().to_owned(), Into::into).join(format!("{}.pdf", page.id));
    let size = (printed.layout.width, printed.layout.height);
    let problems = cobolt_insight_pdf::write_drawn(&sheets, size, "Dashboard", "en-US", &fonts(), &out).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    if std::env::var_os("BOARD_OUT").is_some() {
        sheets.iter().enumerate().for_each(|(n, s)| std::fs::write(out.with_file_name(format!("{}-{n}.svg", page.id)), s).unwrap());
    }

    let pdf = lopdf::Document::load(&out).expect("a PDF another reader opens");
    let pages: Vec<u32> = pdf.get_pages().into_keys().collect();
    assert_eq!(pages.len(), sheets.len());
    // Another reader finds the words where they were drawn: the headings, the selection and the date on every sheet.
    let text: String = pages.iter().map(|p| pdf.extract_text(&[*p]).unwrap()).collect();
    let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = words(&text);
    for v in &shown {
        assert!(text.contains(&words(&v.title)), "{} is not in {text}", v.title);
    }
    assert_eq!((text.matches(&chip).count(), text.matches("24/12/2026 12:00").count()), (sheets.len(), sheets.len()), "{text}");
    shown.iter().map(|v| v.kind).collect()
}

#[test]
fn a_page_nobody_may_read_is_refused_with_the_reason() {
    let doc = doc();
    let page = &doc.insight.pages[0];
    let said = read_board(&doc, page, Kept::default(), &mut |_| Ok(refused("Not yours.")));
    assert_eq!(said.err().as_deref(), Some("Not yours."));
    let said = read_board(&doc, page, Kept::default(), &mut |_| Err("no Backend answers".into()));
    assert_eq!(said.err().as_deref(), Some("no Backend answers"));
}

/// What a PDF is not written with is said, never left out.
#[test]
fn an_unknown_mark_is_an_error() {
    let sheet = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><ellipse cx="5" cy="5" rx="2" ry="3"/></svg>"#;
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("a.pdf");
    let said = cobolt_insight_pdf::write_drawn(&[sheet.to_owned()], (10.0, 10.0), "A", "en", &fonts(), &out);
    assert!(said.unwrap_err().contains("<ellipse>") && !out.exists());
}

/// A narrative prints as text, on lines that fit, with the clock of whoever prints and what the page is narrowed to.
#[test]
fn a_narrative_prints_its_words() {
    let mut doc = doc();
    let known = answers();
    let page = &mut doc.insight.pages[0];
    let v = page.visuals.iter_mut().find(|v| v.dim.as_deref() == Some("channel") && v.measure.is_some() && v.dim2.is_none() && known.contains_key(&v.id)).unwrap();
    v.kind = VisualKind::Narrative;
    v.text = Some("# Printed [param:current_date] at [param:time]\nHighest: **[by:highest]**, of [param:page], 東京の売上\n\n[analysis]".into());
    let (id, name) = (v.id.clone(), page.name.clone());
    let page = doc.insight.pages[0].clone();
    let data = read_board(&doc, &page, Kept::default(), &mut |r| Ok(known.get(r["IQ-VISUAL"].as_str().unwrap()).cloned().unwrap_or_else(|| refused("Not in this test.")))).unwrap();
    assert!(!data.said(&page).iter().any(|s| s.contains(&id)));
    let mut printed = Printed::new(&page, "pt-BR", "", data).unwrap();
    printed.now = "2026-12-25T07:30:00".into();
    let sheets = printed.sheets(&doc).unwrap().join("");
    assert!(sheets.contains("Printed 25/12/2026 at 07:30") && sheets.contains(&format!(", of {name}, 東京")) && sheets.contains("has the highest"), "{sheets}");
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("a.pdf");
    cobolt_insight_pdf::write_drawn(&printed.sheets(&doc).unwrap(), (printed.layout.width, printed.layout.height), "A", "pt-BR", &fonts(), &out).unwrap();
    assert!(out.exists());
}
