// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T61 (plan §10.6): a published insight's page, the example's real bundle with the real insight part, shown
//! in a sandboxed frame by a stand-in player, as a deployed application's player will show it. The page asks its
//! parent for a host, takes the port, asks each visual's data through it, and tells the parent it is ready and which
//! page it shows. Its stylesheet and module pass their SRI checks from the frame's opaque origin. The parent answers
//! every call with a refusal, and the page shows it on the visuals.
//!
//! With no Chrome on the machine (`CHROME` names one) the test says it was skipped, and why.

mod support;

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

use cobolt_insight::fields::Catalog;
use cobolt_insight::model::{DataSource, Insight, SemanticModel};
use cobolt_insight::player::PlayerDoc;
use cobolt_web_bundle::insight::{assemble_insight_bundle, page::PAGE_CSP, InsightBundleInput};
use serde_json::{json, Value};
use support::cdp::{find_chrome, Chrome};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn read(rel: &str) -> String {
    std::fs::read_to_string(format!("{ROOT}/{rel}")).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The stand-in player: a sandboxed frame, a host given only to that frame and only with an opaque origin.
const PARENT_HTML: &str = r#"<!DOCTYPE html><html><head><meta charset="utf-8"><title>T61</title>
<script src="/parent.js"></script></head><body><div id="frames"></div></body></html>"#;

const PARENT_JS: &str = r#"
window.t61 = { hellos: [], calls: [], notes: [], refusedHellos: 0 };
localStorage.setItem('session-token', 'the player keeps this');
addEventListener('DOMContentLoaded', () => {
  const f = document.createElement('iframe');
  f.setAttribute('sandbox', 'allow-scripts allow-modals');
  f.src = '/insights/sales-performance-2026/' + (new URLSearchParams(location.search).get('v') || 'v0003') + '/index.html';
  f.width = 1200;
  f.height = 800;
  addEventListener('message', (e) => {
    if (!e.data || e.data.t !== 'pr-insight-hello') return;
    if (e.source !== f.contentWindow || e.origin !== 'null') { t61.refusedHellos++; return; }
    t61.hellos.push(e.origin);
    const ch = new MessageChannel();
    ch.port1.onmessage = (m) => {
      const d = m.data || {};
      if (d.t === 'call') {
        t61.calls.push(d.frame);
        ch.port1.postMessage({ t: 'answer', id: d.id, ok: false, error: 'No data in this test.' });
      } else if (d.t === 'note') t61.notes.push(d.note);
    };
    f.contentWindow.postMessage({ t: 'pr-insight-host', view: { formFactor: 'desktop' } }, '*', [ch.port2]);
  });
  document.getElementById('frames').append(f);
});
"#;

fn serve(files: Vec<(String, Vec<u8>)>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut s = stream;
            let mut line = String::new();
            if BufReader::new(&s).read_line(&mut line).is_err() {
                continue;
            }
            // The query is the page's (which version the stand-in frames); the file is the path.
            let path = line.split_whitespace().nth(1).unwrap_or("/").split('?').next().unwrap_or("/").to_owned();
            let (status, body, mut headers) = if path == "/" {
                ("200 OK", PARENT_HTML.as_bytes().to_vec(), vec![("Content-Type", "text/html".to_owned())])
            } else if path == "/parent.js" {
                ("200 OK", PARENT_JS.as_bytes().to_vec(), vec![("Content-Type", "text/javascript".to_owned())])
            } else if let Some((_, bytes)) = files.iter().find(|(p, _)| *p == path) {
                let ty = match path.rsplit('.').next().unwrap_or("") {
                    "html" => "text/html",
                    "css" => "text/css",
                    "js" => "text/javascript",
                    "wasm" => "application/wasm",
                    _ => "application/json",
                };
                ("200 OK", bytes.clone(), vec![("Content-Type", ty.to_owned())])
            } else {
                ("404 Not Found", b"not here".to_vec(), vec![("Content-Type", "text/plain".to_owned())])
            };
            // As T60's nginx locations say: the player's policy may frame its own pages; a version carries its page's
            // policy with `frame-ancestors 'self'`, and CORS for the frame's opaque origin.
            if path.starts_with("/insights/") {
                headers.push(("Content-Security-Policy", format!("{PAGE_CSP}; frame-ancestors 'self'")));
                headers.push(("Access-Control-Allow-Origin", "*".into()));
            } else {
                headers.push(("Content-Security-Policy", "default-src 'none'; script-src 'self'; frame-src 'self'; frame-ancestors 'none'".into()));
            }
            let mut head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
            for (k, v) in headers {
                head.push_str(&format!("{k}: {v}\r\n"));
            }
            head.push_str("\r\n");
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(&body);
        }
    });
    port
}

#[test]
fn insight_frame_chrome_the_page_takes_its_host_from_the_player_and_nothing_else() {
    let Some(exe) = find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    // The example's insight, bundled as Publish bundles it, with the real part.
    let sources: Vec<DataSource> = ["LEDGER", "CUSTMAST", "TICKETS", "TARGETS"].iter().map(|n| DataSource::from_toml(&read(&format!("examples/PowerInsights/insights/datasources/{n}.cdsrc"))).unwrap()).collect();
    let model = SemanticModel::from_toml(&read("examples/PowerInsights/insights/models/sales.csem")).unwrap();
    let insight = Insight::from_json(&read("examples/PowerInsights/insights/sales-performance-2026/insight.cins")).unwrap();
    let doc = PlayerDoc::freeze(&insight, &Catalog::new(&sources, Some(&model)).unwrap()).unwrap();
    let dir = format!("{ROOT}/assets/web-player");
    let (js, wasm) = (std::fs::read(format!("{dir}/parts/insight/insight.js")).unwrap(), std::fs::read(format!("{dir}/parts/insight/insight_bg.wasm")).unwrap());
    let bundle = assemble_insight_bundle(&InsightBundleInput { doc: &doc, sources: &sources, queries: &insight.queries, version: 3, player: "2.1.0", part_js: &js, part_wasm: &wasm, entropy_len: 0 }).unwrap();
    let mut files: Vec<(String, Vec<u8>)> = bundle.files.iter().map(|f| (format!("/insights/sales-performance-2026/v0003/{}", f.path), f.bytes.clone())).collect();
    // P13: the same page, served with another insight.js (v0004) or another insight.wasm (v0005) than it pins.
    for (folder, changed, extra) in [("v0004", "insight.js", &b"\n// changed\n"[..]), ("v0005", "insight.wasm", &[0u8][..])] {
        for f in &bundle.files {
            let mut bytes = f.bytes.clone();
            if f.path == changed {
                bytes.extend_from_slice(extra);
            }
            files.push((format!("/insights/sales-performance-2026/{folder}/{}", f.path), bytes));
        }
    }
    let port = serve(files);

    let chrome = Chrome::launch(&exe).unwrap();
    let mut page = chrome.new_page().unwrap();
    page.navigate(&format!("http://127.0.0.1:{port}/")).unwrap();
    let wanted = "window.t61 && t61.notes.some(n => n.note === 'ready') && t61.notes.some(n => n.note === 'page') && t61.calls.length > 0";
    if let Err(e) = page.wait_for(wanted, 30) {
        let state = page.eval("JSON.stringify(window.t61)").unwrap_or(Value::Null);
        panic!("{e}\nstate: {state}\nconsole: {:#?}\nexceptions: {:#?}\nlog: {:#?}", page.console, page.exceptions, page.browser_log);
    }
    // Let the page take the refusals of its first calls.
    std::thread::sleep(std::time::Duration::from_millis(500));
    let t: Value = serde_json::from_str(page.eval("JSON.stringify(t61)").unwrap().as_str().unwrap()).unwrap();
    assert_eq!(t["hellos"], json!(["null"]), "one hello, from the frame's opaque origin: {t}");
    assert_eq!(t["refusedHellos"], 0);
    let calls = t["calls"].as_array().unwrap();
    for c in calls {
        let frame: Value = serde_json::from_str(c.as_str().unwrap()).unwrap_or_else(|e| panic!("a call is a frame's JSON ({e}): {c}"));
        let text = frame.to_string();
        assert!(text.contains("INSIGHT-SERVICE"), "each call is for the insight service: {text}");
        assert!(!text.to_ascii_uppercase().contains("SELECT "), "a page names its visual, never a statement: {text}");
    }
    let page_note = t["notes"].as_array().unwrap().iter().find(|n| n["note"] == "page").unwrap();
    assert!(page_note["page"].as_str().is_some_and(|p| !p.is_empty()), "{page_note}");

    // Inside the frame: its stylesheet passed its SRI check from the opaque origin, and the refusals are on the visuals.
    // A sandboxed frame runs in a process of its own: it is a target of its own.
    let frames = chrome.frames().unwrap();
    let target = frames.iter().find(|f| f["url"].as_str().is_some_and(|u| u.ends_with("/v0003/index.html"))).unwrap_or_else(|| panic!("the frame is a target: {frames:#?}"));
    let mut frame = chrome.attach(target["webSocketDebuggerUrl"].as_str().unwrap()).unwrap();
    let inside = frame
        .eval("JSON.stringify({ origin: self.origin, bodies: [...document.querySelectorAll('.pr-insight-body')].slice(0, 3).map(b => b.className + ': ' + b.textContent.slice(0, 80)), sheets: document.styleSheets.length, rules: [...document.styleSheets].reduce((n, s) => n + s.cssRules.length, 0), messages: [...document.querySelectorAll('.pr-insight-message')].map(p => p.textContent), cards: document.querySelectorAll('.pr-insight-card').length, ground: getComputedStyle(document.querySelector('.pr-insight')).backgroundColor, tab: getComputedStyle(document.querySelector('.pr-insight-tabs button')).color, notice: document.querySelector('.pr-insight-notice').hidden, token: (() => { try { return parent.localStorage.getItem('session-token'); } catch (e) { return 'unreachable'; } })() })")
        .unwrap();
    let inside: Value = serde_json::from_str(inside.as_str().unwrap()).unwrap();
    assert_eq!((inside["origin"].as_str(), inside["token"].as_str()), (Some("null"), Some("unreachable")), "the page's origin is opaque and the player's storage out of reach: {inside}");
    assert!(inside["sheets"].as_u64() == Some(1) && inside["rules"].as_u64().unwrap_or(0) > 10, "insight.css loaded and readable: {inside}");
    assert!(inside["cards"].as_u64().unwrap_or(0) > 0 && inside["notice"] == true, "laid out, with no notice: {inside}");
    assert_eq!((inside["ground"].as_str(), inside["tab"].as_str()), (Some("rgb(10, 15, 29)"), Some("rgb(246, 248, 250)")), "the page is its own color, and its tabs are read on it: {inside}");
    let messages = inside["messages"].as_array().unwrap();
    assert!(!messages.is_empty() && messages.iter().all(|m| m.as_str().unwrap_or("").contains("No data in this test.")), "the parent's refusal is shown on the visuals: {inside}");
    assert!(page.exceptions.is_empty(), "{:#?}", page.exceptions);

    // P13: a page served with a part it does not pin runs nothing of it. Another insight.js: the module graph fails,
    // so the page never says hello. Another insight.wasm: the page says it could not start, and asks for nothing.
    page.navigate(&format!("http://127.0.0.1:{port}/?v=v0004")).unwrap();
    std::thread::sleep(std::time::Duration::from_secs(6));
    let other_js = page.eval("JSON.stringify(window.t61)").unwrap();
    let other_js: Value = serde_json::from_str(other_js.as_str().unwrap()).unwrap();
    assert_eq!((other_js["hellos"].as_array().map(Vec::len), other_js["calls"].as_array().map(Vec::len)), (Some(0), Some(0)), "another insight.js runs nothing: {other_js}");
    page.navigate(&format!("http://127.0.0.1:{port}/?v=v0005")).unwrap();
    page.wait_for("window.t61 && t61.hellos.length === 1", 30).unwrap();
    let frames = chrome.frames().unwrap();
    let target = frames.iter().find(|f| f["url"].as_str().is_some_and(|u| u.ends_with("/v0005/index.html"))).unwrap_or_else(|| panic!("the frame is a target: {frames:#?}"));
    let mut frame = chrome.attach(target["webSocketDebuggerUrl"].as_str().unwrap()).unwrap();
    frame.wait_for("!document.querySelector('.pr-insight-notice').hidden", 30).unwrap();
    let notice = frame.eval("document.querySelector('.pr-insight-notice').textContent").unwrap();
    assert_eq!(notice.as_str(), Some("This insight could not start: insight.wasm could not be read as it was published (the network failed, or the server sent another copy)"));
    assert_eq!(page.eval("t61.calls.length").unwrap(), json!(0), "another insight.wasm asks for nothing");
    println!("P13: a page served with another insight.js said no hello; with another insight.wasm it showed “{}”", notice.as_str().unwrap_or_default());
    println!("T61: the page in a sandboxed frame took its host, made {} calls, told ready and its page; {} cards, {} CSS rules", calls.len(), inside["cards"], inside["rules"]);
}
