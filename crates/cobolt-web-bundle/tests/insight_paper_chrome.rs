// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T78, A12: a published insight's paper report page in a real browser. It reads its rows in parts, shows its
//! sheets, and prints them and nothing else: one sheet to a page, at its true size. A dashboard page prints on landscape
//! sheets of its visuals, and shows them when its form asks for `Paper` (§12).
//!
//! With no Chrome on the machine (`CHROME` names one) the test says it was skipped, and why.

mod support;

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

use base64::Engine;
use cobolt_insight::model::Insight;
use cobolt_insight::player::PlayerDoc;
use cobolt_web_bundle::insight::{assemble_insight_bundle, page::PAGE_CSP, InsightBundleInput};
use serde_json::{json, Value};
use support::cdp::{find_chrome, Chrome};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// The application's side: a host that answers the bill's 100 rows, 40 at a time, as the Backend does.
const HOST: &str = r#"
window.asked = [];
const answer = (frame) => {
  const q = JSON.parse(frame).args[0].json;
  const from = JSON.parse(q['IQ-FILTERS']).from ?? 0;
  window.asked.push(q);
  const rows = Array.from({ length: Math.min(40, 100 - from) }, (_, i) => [from + i + 1, 'Bolt & nut <' + (from + i + 1) + '>']);
  const body = { columns: ['no', 'item'], rows, total: 100, digest: 'a', user: 'ana', access: '' };
  return JSON.stringify({ 'IA-STATUS': '00', 'IA-TRUNCATED': 'N', 'IA-MESSAGE': '', 'IA-JSON': JSON.stringify(body) });
};
globalThis.prInsightHost = { call: async (frame) => answer(frame), note() {} };
"#;

fn serve(files: Vec<(String, Vec<u8>)>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let mut line = String::new();
            if BufReader::new(&s).read_line(&mut line).is_err() {
                continue;
            }
            let path = line.split_whitespace().nth(1).unwrap_or("/").trim_start_matches('/').to_owned();
            let ty = match path.rsplit('.').next().unwrap_or("") {
                "html" => "text/html",
                "css" => "text/css",
                "js" => "text/javascript",
                "wasm" => "application/wasm",
                _ => "application/json",
            };
            let (status, body) = files.iter().find(|(p, _)| *p == path).map_or(("404 Not Found", &b""[..]), |(_, b)| ("200 OK", b));
            let _ = write!(s, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nContent-Type: {ty}\r\nContent-Security-Policy: {PAGE_CSP}\r\nConnection: close\r\n\r\n", body.len());
            let _ = s.write_all(body);
        }
    });
    port
}

/// The frozen version of `insight` with its page, served; the port.
fn publish(doc: &PlayerDoc, insight: &Insight) -> u16 {
    let part = |f: &str| std::fs::read(format!("{ROOT}/assets/web-player/parts/insight/{f}")).unwrap();
    let bundle = assemble_insight_bundle(&InsightBundleInput { doc, sources: &[], queries: &insight.queries, version: 3, player: "2.1.0", part_js: &part("insight.js"), part_wasm: &part("insight_bg.wasm"), entropy_len: 0 }).unwrap();
    serve(bundle.files.iter().map(|f| (f.path.clone(), f.bytes.clone())).collect())
}

#[test]
fn insight_paper_chrome_the_sheets_are_shown_and_printed() {
    let Some(exe) = find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let el = |id: &str, x: f64, w: f64, what: Value| json!({ "id": id, "x": x, "y": 4.0, "w": w, "h": 20.0, "what": what });
    let insight: Insight = serde_json::from_value(json!({
        "format": 1, "id": "bills", "name": "Bills", "queries": [{ "id": "q", "name": "Bill", "source": "x", "lang": "sql", "text": "" }],
        "pages": [
            { "id": "bill", "name": "Bill", "visuals": [], "paper": { "sheet": { "size": "letter" }, "rows": { "query": "q" }, "bands": [
                { "kind": "pageHeader", "height": 40.0, "elements": [el("t", 0.0, 400.0, json!({ "text": { "text": "{insight} for {user}" } }))] },
                { "kind": "detail", "height": 28.0, "elements": [el("n", 0.0, 60.0, json!({ "field": { "field": "no" } })), el("i", 80.0, 400.0, json!({ "field": { "field": "item" } }))] },
                { "kind": "pageFooter", "height": 30.0, "elements": [el("p", 0.0, 200.0, json!({ "text": { "text": "Sheet {page} of {pages}" } }))] } ] } },
            { "id": "other", "name": "Other", "visuals": [] },
            { "id": "label", "name": "Label", "visuals": [], "paper": { "sheet": { "size": { "custom": { "width": 100, "height": 150, "unit": "mm" } }, "margins": [12, 12, 12, 12] },
                "rows": { "inline": { "fields": ["item"], "rows": [["Bolt"], ["Nut"]] } }, "groups": [{ "field": "item", "newPage": true }],
                "bands": [{ "kind": "detail", "height": 28.0, "elements": [el("i", 0.0, 200.0, json!({ "field": { "field": "item" } }))] }] } },
        ],
    }))
    .unwrap();
    let mut doc = PlayerDoc::new(&insight, &Default::default());
    doc.fields.insert("q".into(), serde_json::from_value(json!([{ "name": "no", "label": "No", "kind": "dimension", "ty": "integer" }, { "name": "item", "label": "Item", "kind": "dimension", "ty": "text" }])).unwrap());
    let port = publish(&doc, &insight);

    let chrome = Chrome::launch(&exe).unwrap();
    let mut page = chrome.new_page().unwrap();
    page.call("Page.addScriptToEvaluateOnNewDocument", json!({ "source": HOST })).unwrap();
    page.navigate(&format!("http://127.0.0.1:{port}/index.html")).unwrap();
    if let Err(e) = page.wait_for("document.querySelectorAll('.pr-insight-sheet svg').length > 0", 30) {
        panic!("{e}\n{}\n{:#?}\n{:#?}", page.eval("document.body.innerText").unwrap(), page.console, page.exceptions);
    }
    let seen = page
        .eval("JSON.stringify({ asked: asked.length, sheets: document.querySelectorAll('.pr-insight-sheet').length, bar: document.querySelector('.pr-insight-paperbar').textContent, first: document.querySelector('.pr-insight-sheet').textContent, box: (r => [r.width, r.height])(document.querySelector('.pr-insight-sheet').getBoundingClientRect()), wide: document.documentElement.scrollWidth - innerWidth })")
        .unwrap();
    let seen: Value = serde_json::from_str(seen.as_str().unwrap()).unwrap();
    let sheets = seen["sheets"].as_u64().unwrap();
    assert_eq!(seen["asked"], 3, "100 rows in parts of 40: {seen}");
    assert!(sheets > 1 && seen["bar"] == format!("{sheets} sheets"), "a desktop host prints with the Viewer's own Print, so there is no button: {seen}");
    assert!(seen["first"].as_str().unwrap().contains("Bills for ana") && seen["first"].as_str().unwrap().contains("Bolt & nut <1>"), "{seen}");
    let (w, h) = (seen["box"][0].as_f64().unwrap(), seen["box"][1].as_f64().unwrap());
    assert!((w / h - 816.0 / 1056.0).abs() < 0.01 && w <= 816.5 && seen["wide"].as_i64().unwrap() <= 0, "a Letter sheet, no wider than itself or the window: {seen}");

    // Printed: the browser's own command, with the page's own size.
    let pdf = page.call("Page.printToPDF", json!({ "preferCSSPageSize": true, "printBackground": true })).unwrap();
    let pdf = base64::engine::general_purpose::STANDARD.decode(pdf["data"].as_str().unwrap()).unwrap();
    if let Ok(out) = std::env::var("PAPER_PDF") {
        std::fs::write(out, &pdf).unwrap();
    }
    let text: String = pdf.iter().map(|b| if b.is_ascii() { *b as char } else { '?' }).collect();
    let pages = text.matches("/Type /Page\n").count();
    assert_eq!(pages as u64, sheets, "one sheet to a printed page");
    assert_eq!(text.matches("/MediaBox [0 0 612 792]").count(), pages, "each at its true size, 8.5 by 11 inches");
    assert_eq!(page.eval("document.querySelectorAll('.pr-insight-print, .pr-insight-printing').length").unwrap(), json!(0), "the page is as it was");

    // Another page prints as itself.
    page.eval("[...document.querySelectorAll('.pr-insight-tabs button')].find(b => b.dataset.page === 'other').click()").unwrap();
    page.eval("dispatchEvent(new Event('beforeprint'))").unwrap();
    assert_eq!(page.eval("document.querySelectorAll('.pr-insight-print').length").unwrap(), json!(0));
    page.eval("dispatchEvent(new Event('afterprint'))").unwrap();

    // Labels of 100 by 150 mm, one to a page of that size.
    page.eval("[...document.querySelectorAll('.pr-insight-tabs button')].find(b => b.dataset.page === 'label').click()").unwrap();
    page.wait_for("document.querySelectorAll('.pr-insight-sheet svg').length === 2", 10).unwrap();
    let pdf = page.call("Page.printToPDF", json!({ "preferCSSPageSize": true, "printBackground": true })).unwrap();
    let pdf = base64::engine::general_purpose::STANDARD.decode(pdf["data"].as_str().unwrap()).unwrap();
    let text: String = pdf.iter().map(|b| if b.is_ascii() { *b as char } else { '?' }).collect();
    let boxes: Vec<Vec<f64>> = text.split("/MediaBox [").skip(1).map(|t| t.split(']').next().unwrap().split_whitespace().map(|n| n.parse().unwrap()).collect()).collect();
    assert_eq!(boxes.len(), 2, "{boxes:?}");
    assert!(boxes.iter().all(|b| (b[2] - 283.46).abs() < 1.0 && (b[3] - 425.2).abs() < 1.0), "in points: {boxes:?}");
    assert!(page.exceptions.is_empty(), "{:#?}", page.exceptions);
    println!("T78: {sheets} sheets shown and {pages} pages printed, each 612 by 792 points");
}

/// Two months of sales for every visual, as the Backend answers a chart.
const SALES: &str = r#"
globalThis.prInsightHost = { call: async () => JSON.stringify({ 'IA-STATUS': '00', 'IA-TRUNCATED': 'N', 'IA-MESSAGE': '',
  'IA-JSON': JSON.stringify({ columns: ['month', 'sales'], rows: [['Jan', 120], ['Feb', 340]] }) }), note() {} };
"#;

#[test]
fn insight_paper_chrome_a_dashboard_prints_as_landscape_sheets() {
    let Some(exe) = find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let v = |id: &str, kind: &str, y: u32| json!({ "id": id, "type": kind, "title": format!("Sales {id}"), "query": "q", "dim": "month", "measure": "sales", "layout": { "desktop": { "x": 0, "y": y, "w": 12, "h": 5 } } });
    let insight: Insight = serde_json::from_value(json!({
        "format": 1, "id": "sales", "name": "Sales", "queries": [{ "id": "q", "name": "Sales", "source": "x", "lang": "sql", "text": "" }],
        "theme": { "look": "Midnight" },
        "pages": [{ "id": "board", "name": "Board", "visuals": [v("one", "column", 0), v("two", "line", 5), v("three", "table", 10)] }],
    }))
    .unwrap();
    let mut doc = PlayerDoc::new(&insight, &Default::default());
    doc.fields.insert("q".into(), serde_json::from_value(json!([{ "name": "month", "label": "Month", "kind": "dimension", "ty": "text" }, { "name": "sales", "label": "Sales", "kind": { "measure": "sum" }, "ty": "integer" }])).unwrap());
    let port = publish(&doc, &insight);

    let chrome = Chrome::launch(&exe).unwrap();
    let mut page = chrome.new_page().unwrap();
    page.call("Page.addScriptToEvaluateOnNewDocument", json!({ "source": SALES })).unwrap();
    page.navigate(&format!("http://127.0.0.1:{port}/index.html")).unwrap();
    page.wait_for("document.querySelectorAll('.pr-insight-body > .pr-iv').length === 3", 30).unwrap_or_else(|e| panic!("{e}\n{:#?}\n{:#?}", page.console, page.exceptions));

    // Printed as it is on the screen, cards and all: its sheets come out, on the reader's own size of paper.
    let printed = |page: &mut support::cdp::Page| -> (usize, bool, bool) {
        let pdf = page.call("Page.printToPDF", json!({ "preferCSSPageSize": true, "printBackground": true })).unwrap();
        let pdf = base64::engine::general_purpose::STANDARD.decode(pdf["data"].as_str().unwrap()).unwrap();
        if let Ok(out) = std::env::var("PAPER_PDF") {
            std::fs::write(out, &pdf).unwrap();
        }
        let text: String = pdf.iter().map(|b| if b.is_ascii() { *b as char } else { '?' }).collect();
        let pages = text.matches("/Type /Page\n").count();
        let of = |size: &str| text.matches(size).count() == pages;
        (pages, of("/MediaBox [0 0 792 612]"), of("/MediaBox [0 0 842 595]") || text.matches("/MediaBox [0 0 841.").count() == pages)
    };
    let (pages, letter, a4) = printed(&mut page);
    assert!(pages == 2 && (letter || a4), "two rows on a landscape sheet, and the third on the next: {pages} pages, Letter {letter}, A4 {a4}");
    let after = "[document.querySelectorAll('.pr-insight-print, .pr-insight-printing').length, document.querySelectorAll('.pr-insight-body > .pr-iv').length].join()";
    assert_eq!(page.eval(after).unwrap(), json!("0,3"), "the page is as it was");

    // InsightFormFactor Paper shows them, dark on white under a dark theme, and Auto brings the cards back.
    page.eval("prInsightSetView(JSON.stringify({ formFactor: 'paper' }))").unwrap();
    let seen = page.eval("JSON.stringify({ sheets: document.querySelectorAll('.pr-insight-sheet').length, first: document.querySelector('.pr-insight-sheet').textContent, cards: document.querySelectorAll('.pr-insight-card:not(.pr-insight-sheets)').length })").unwrap();
    assert!(page.wait_for("document.querySelectorAll('.pr-insight-sheet svg text').length > 0", 10).is_ok(), "{seen}");
    let seen: Value = serde_json::from_str(page.eval("JSON.stringify({ sheets: document.querySelectorAll('.pr-insight-sheet').length, text: document.querySelector('.pr-insight-sheets').textContent, cards: document.querySelectorAll('.pr-insight-card:not(.pr-insight-sheets)').length })").unwrap().as_str().unwrap()).unwrap();
    assert!(seen["sheets"] == 2 && seen["cards"] == 0 && seen["text"].as_str().unwrap().contains("Sales — Board") && seen["text"].as_str().unwrap().contains("Sales two"), "{seen}");
    assert_eq!(printed(&mut page).0, 2);
    page.eval("prInsightSetView(JSON.stringify({ formFactor: '' }))").unwrap();
    assert_eq!(page.eval("document.querySelectorAll('.pr-insight-body > .pr-iv').length").unwrap(), json!(3));
    assert!(page.exceptions.is_empty(), "{:#?}", page.exceptions);
    println!("§12: a dashboard of three rows printed on {pages} landscape pages");
}
