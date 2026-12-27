// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The click after a drag on a published insight, in Chrome** (BUG-049).
//!
//! A real bundle is opened with an application's side that answers from the test. A period is dragged on a line and let go
//! outside the visuals, where the browser gives the page no click; the reader's next click on a visual is heard.
//!
//! With no Chrome on the machine (`CHROME` names one) the test says it was skipped, and why.

#[path = "support/cdp.rs"]
#[allow(dead_code)]
mod cdp;

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::time::Duration;

use cobolt_insight::model::Insight;
use cobolt_insight::player::PlayerDoc;
use cobolt_web_bundle::insight::{assemble_insight_bundle, page::PAGE_CSP, InsightBundleInput};
use serde_json::json;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// Every visual is answered with three regions; `asked` keeps the filters of each question.
const HOST: &str = r#"
window.asked = [];
globalThis.prInsightHost = { note() {}, call: (frame) => {
  const q = JSON.parse(frame).args[0].json;
  window.asked.push(q['IQ-VISUAL'] + ' ' + (q['IQ-FILTERS'] || ''));
  const rows = [['East', 40], ['North', 50], ['South', 60]];
  return Promise.resolve(JSON.stringify({ 'IA-STATUS': '00', 'IA-TRUNCATED': 'N', 'IA-MESSAGE': '', 'IA-JSON': JSON.stringify({ columns: ['region', 'sales'], rows }) }));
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

#[test]
fn the_click_after_a_drag_let_go_elsewhere_is_heard() {
    let Some(exe) = cdp::find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let insight: Insight = serde_json::from_value(json!({
        "format": 1, "id": "sales", "name": "Sales", "queries": [{ "id": "q", "name": "Sales", "source": "x", "lang": "sql", "text": "" }],
        "pages": [{ "id": "board", "name": "Board", "visuals": [
            { "id": "one", "type": "column", "title": "Columns", "query": "q", "dim": "region", "measure": "sales", "layout": { "desktop": { "x": 0, "y": 0, "w": 12, "h": 5 } } },
            { "id": "two", "type": "line", "title": "Line", "query": "q", "dim": "region", "measure": "sales", "layout": { "desktop": { "x": 0, "y": 5, "w": 12, "h": 5 } } },
        ] }],
    }))
    .unwrap();
    let mut doc = PlayerDoc::new(&insight, &Default::default());
    let fields = json!([{ "name": "region", "label": "Region", "kind": "dimension", "ty": "text" }, { "name": "sales", "label": "Sales", "kind": { "measure": "sum" }, "ty": "integer" }]);
    doc.fields.insert("q".into(), serde_json::from_value(fields).unwrap());
    let part = |f: &str| std::fs::read(format!("{ROOT}/assets/web-player/parts/insight/{f}")).unwrap();
    let bundle = assemble_insight_bundle(&InsightBundleInput { doc: &doc, sources: &[], queries: &insight.queries, version: 1, player: "2.1.0", part_js: &part("insight.js"), part_wasm: &part("insight_bg.wasm"), entropy_len: 0 }).unwrap();
    let port = serve(bundle.files.iter().map(|f| (f.path.clone(), f.bytes.clone())).collect());

    let chrome = cdp::Chrome::launch(&exe).unwrap();
    let mut page = chrome.new_page().unwrap();
    page.resize(1300, 1100).unwrap();
    page.call("Page.addScriptToEvaluateOnNewDocument", json!({ "source": HOST })).unwrap();
    page.navigate(&format!("http://127.0.0.1:{port}/index.html")).unwrap();
    page.wait_for("document.querySelectorAll('[data-visual=\"two\"] .pr-insight-body circle[data-key]').length === 3 && document.querySelectorAll('[data-visual=\"one\"] svg [data-key]').length >= 3", 30).unwrap();
    // Its entrance is over.
    std::thread::sleep(Duration::from_millis(900));

    // From the middle of the line to above the visuals: the period is chosen, and no click comes to them.
    let at = page
        .eval("(() => { const m = document.querySelectorAll('[data-visual=\"two\"] circle[data-key]'), p = document.querySelector('.pr-insight-pages').getBoundingClientRect(), a = m[1].getBoundingClientRect(), b = m[2].getBoundingClientRect(); return [a.x, a.y + 30, b.x, p.top - 6]; })()")
        .unwrap();
    let n = |i: usize| at[i].as_f64().unwrap();
    assert!(n(3) > 0.0, "there is room above the visuals: {at}");
    let asked = page.eval("asked.length").unwrap();
    for (kind, x, y) in [("mousePressed", n(0), n(1)), ("mouseMoved", n(2), n(3)), ("mouseReleased", n(2), n(3))] {
        page.call("Input.dispatchMouseEvent", json!({ "type": kind, "x": x, "y": y, "button": "left", "buttons": u32::from(kind != "mouseReleased"), "clickCount": 1 })).unwrap();
    }
    page.wait_for(&format!("asked.length > {asked}"), 10).expect("the period is chosen");
    std::thread::sleep(Duration::from_millis(900));

    page.click_at("(() => { const b = document.querySelector('[data-visual=\"one\"] svg [data-key=\"East\"]').getBoundingClientRect(); return { x: b.x, y: b.y, width: b.width, height: b.height }; })()").unwrap();
    page.wait_for("asked.some((q) => q.startsWith('two ') && q.includes('East'))", 5)
        .unwrap_or_else(|e| panic!("the click is not heard: {e}\n{}", page.eval("asked.join('\\n')").unwrap()));
    assert!(page.exceptions.is_empty(), "{:#?}", page.exceptions);
}
