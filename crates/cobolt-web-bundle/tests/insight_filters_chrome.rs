// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A published insight while its reader changes its filters (operator, 2026-12-25), in a real browser: what a visual shows
//! is the answer to the last thing the reader asked, in whatever order the Backend's answers come.
//!
//! With no Chrome on the machine (`CHROME` names one) the test says it was skipped, and why.

mod support;

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

use cobolt_insight::model::Insight;
use cobolt_insight::player::PlayerDoc;
use cobolt_web_bundle::insight::{assemble_insight_bundle, page::PAGE_CSP, InsightBundleInput};
use serde_json::json;
use support::cdp::{find_chrome, Chrome, Page};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// The application's side. A visual's answer has one row for each region kept (all three without a filter), and comes
/// when the test lets it: `asked` holds a call for each question, `go(i)` answers the one numbered `i`.
const HOST: &str = r#"
window.asked = [];
window.held = false;
const said = (columns, rows) => JSON.stringify({ 'IA-STATUS': '00', 'IA-TRUNCATED': 'N', 'IA-MESSAGE': '', 'IA-JSON': JSON.stringify({ columns, rows }) });
globalThis.prInsightHost = { note() {}, call: (frame) => {
  const q = JSON.parse(frame).args[0].json;
  const f = q['IQ-FILTERS'] ? JSON.parse(q['IQ-FILTERS']) : {};
  if (q['IQ-VISUAL'] === '@values') return Promise.resolve(said(['region'], [['East'], ['North'], ['South']]));
  const kept = (f.slicers || []).find((s) => s.field === 'region')?.values || ['East', 'North', 'South'];
  const text = said(['region', 'sales'], kept.map((r) => [r, r.length * 10]));
  if (!window.held) return Promise.resolve(text);
  return new Promise((done) => window.asked.push({ visual: q['IQ-VISUAL'], filters: f, kept, go: () => done(text) }));
} };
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

/// The page of an insight with a chart of sales by region and a filter on it, open in Chrome.
fn open(chrome: &Chrome) -> Page {
    let insight: Insight = serde_json::from_value(json!({
        "format": 1, "id": "sales", "name": "Sales", "queries": [{ "id": "q", "name": "Sales", "source": "x", "lang": "sql", "text": "" }],
        "filters": [{ "id": "f-region", "field": "region", "label": "Region", "kind": "values" }], "filters_at": "panel",
        "pages": [{ "id": "board", "name": "Board", "visuals": [{ "id": "one", "type": "column", "title": "Sales", "query": "q", "dim": "region", "measure": "sales", "layout": { "desktop": { "x": 0, "y": 0, "w": 12, "h": 7 } } }] }],
    }))
    .unwrap();
    let mut doc = PlayerDoc::new(&insight, &Default::default());
    let fields = json!([{ "name": "region", "label": "Region", "kind": "dimension", "ty": "text" }, { "name": "sales", "label": "Sales", "kind": { "measure": "sum" }, "ty": "integer" }]);
    doc.fields.insert("q".into(), serde_json::from_value(fields).unwrap());
    let part = |f: &str| std::fs::read(format!("{ROOT}/assets/web-player/parts/insight/{f}")).unwrap();
    let bundle = assemble_insight_bundle(&InsightBundleInput { doc: &doc, sources: &[], queries: &insight.queries, version: 3, player: "2.1.0", part_js: &part("insight.js"), part_wasm: &part("insight_bg.wasm"), entropy_len: 0 }).unwrap();
    let port = serve(bundle.files.iter().map(|f| (f.path.clone(), f.bytes.clone())).collect());

    let mut page = chrome.new_page().unwrap();
    page.call("Page.addScriptToEvaluateOnNewDocument", json!({ "source": HOST })).unwrap();
    page.navigate(&format!("http://127.0.0.1:{port}/index.html")).unwrap();
    page.wait_for("document.querySelectorAll('[data-visual=\"one\"] svg [data-key]').length >= 3 && document.querySelectorAll('.pr-insight-side input[type=checkbox]').length === 3", 30)
        .unwrap_or_else(|e| panic!("{e}\n{}\n{:#?}\n{:#?}", page.eval("document.body.innerText").unwrap(), page.console, page.exceptions));
    // Its entrance is over.
    std::thread::sleep(std::time::Duration::from_millis(900));
    page
}

/// The regions the chart shows.
const SHOWN: &str = "[...new Set([...document.querySelectorAll('[data-visual=\"one\"] svg [data-key]')].map((e) => e.dataset.key))].sort().join()";

fn tick(page: &mut Page, region: &str) {
    page.eval(&format!("document.querySelector('.pr-insight-side input[value=\"{region}\"]').click()")).unwrap();
}

/// BUG-028: the reader ticks East, then North too. The first answer comes last, and does not take the second's place.
#[test]
fn a_late_answer_does_not_replace_a_newer_one() {
    let Some(exe) = find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let chrome = Chrome::launch(&exe).unwrap();
    let mut page = open(&chrome);
    page.eval("window.held = true").unwrap();
    tick(&mut page, "East");
    page.wait_for("asked.length === 1", 10).unwrap();
    tick(&mut page, "North");
    page.wait_for("asked.length === 2", 10).unwrap();
    assert_eq!(page.eval("asked.map((a) => a.kept.join()).join(' / ')").unwrap(), json!("East / East,North"));
    page.eval("asked[1].go()").unwrap();
    page.wait_for(&format!("{SHOWN} === 'East,North'"), 10).unwrap();
    page.eval("asked[0].go()").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1000));
    assert_eq!(page.eval(SHOWN).unwrap(), json!("East,North"), "the page shows what was asked last");
    assert_eq!(page.eval("document.querySelectorAll('.pr-insight-busy').length").unwrap(), json!(0));
    assert!(page.exceptions.is_empty(), "{:#?}", page.exceptions);
}
