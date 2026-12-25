// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T78, A12: a published insight's paper report page in a real browser. It reads its rows in parts, shows its
//! sheets, and prints them and nothing else: one sheet to a page, at its true size.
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
        ],
    }))
    .unwrap();
    let mut doc = PlayerDoc::new(&insight, &Default::default());
    doc.fields.insert("q".into(), serde_json::from_value(json!([{ "name": "no", "label": "No", "kind": "dimension", "ty": "integer" }, { "name": "item", "label": "Item", "kind": "dimension", "ty": "text" }])).unwrap());
    let part = |f: &str| std::fs::read(format!("{ROOT}/assets/web-player/parts/insight/{f}")).unwrap();
    let bundle = assemble_insight_bundle(&InsightBundleInput { doc: &doc, sources: &[], queries: &insight.queries, version: 3, player: "2.1.0", part_js: &part("insight.js"), part_wasm: &part("insight_bg.wasm"), entropy_len: 0 }).unwrap();
    let port = serve(bundle.files.iter().map(|f| (f.path.clone(), f.bytes.clone())).collect());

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
    assert!(page.exceptions.is_empty(), "{:#?}", page.exceptions);
    println!("T78: {sheets} sheets shown and {pages} pages printed, each 612 by 792 points");
}
