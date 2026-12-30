// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A published insight while its reader changes its filters (operator, 2026-12-25), in a real browser: what a visual shows
//! is the answer to the last thing the reader asked, in whatever order the Backend's answers come; dragging a range's knob
//! asks nothing until it is let go; a chart with levels goes down to the one picked and back by its trail; and the pictures are worked out behind the page, or on it where a worker cannot start.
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
window.bars = []; // each question of a range's bars
window.counted = []; // the filters each list of values was asked under
// Every picture the page had worked out behind it, by visual; a line for each worker that could not start.
window.behind = [];
window.stopped = 0;
const Own = window.Worker;
window.Worker = class extends Own {
  constructor(...a) { super(...a); this.addEventListener('error', () => { window.stopped += 1; }); }
  postMessage(m, ...more) { if (m.fn === 'draw') window.behind.push(JSON.parse(m.arg).visual); super.postMessage(m, ...more); }
};
const said = (columns, rows) => JSON.stringify({ 'IA-STATUS': '00', 'IA-TRUNCATED': 'N', 'IA-MESSAGE': '', 'IA-JSON': JSON.stringify({ columns, rows }) });
globalThis.prInsightHost = { note() {}, call: (frame) => {
  const q = JSON.parse(frame).args[0].json;
  const f = q['IQ-FILTERS'] ? JSON.parse(q['IQ-FILTERS']) : {};
  if (f.bars) { window.bars.push(f); return Promise.resolve(said(['bar', 'rows'], [[0, 2], [f.bars.count - 1, 1]])); }
  if (q['IQ-VISUAL'] === '@values' && f.filter === 'f-sales') return Promise.resolve(said(['sales_from', 'sales_to'], [[3, 970]]));
  if (q['IQ-VISUAL'] === '@values') {
    window.counted.push(f.slicers || []);
    return Promise.resolve(said(['region', 'region_rows'], f.slicers ? [['North', 4]] : [['East', 12345], ['North', 20], ['South', 3]]));
  }
  if (q['IQ-VISUAL'] === 'piv') {
    const rows = ['East', 'North'].flatMap((r) => ['City', 'Port'].flatMap((t) => ['Shop', 'Web'].map((c) => [r, r + ' ' + t, c, 5])));
    const totals = [{ by: [], rows: [[null, null, null, 40]] }, { by: [2], rows: [[null, null, 'Shop', 20], [null, null, 'Web', 20]] }, { by: [0], rows: [['East', null, null, 20], ['North', null, null, 20]] },
      { by: [0, 2], rows: rows.filter((r) => r[1].endsWith('City')).map((r) => [r[0], null, r[2], 10]) }, { by: [0, 1], rows: rows.filter((r) => r[2] === 'Web').map((r) => [r[0], r[1], null, 10]) }];
    return Promise.resolve(JSON.stringify({ ...JSON.parse(said([], [])), 'IA-JSON': JSON.stringify({ columns: ['region', 'town', 'channel', 'sales'], rows, totals }) }));
  }
  const level = f.path ? 'town' : 'region';
  const towns = f.path && [f.path[0] + ' City', f.path[0] + ' Port'];
  const kept = towns || (f.slicers || []).find((s) => s.field === 'region')?.values || ['East', 'North', 'South'];
  const text = said([level, 'sales'], kept.map((r) => [r, r.length * 10]));
  if (!window.held) return Promise.resolve(text);
  return new Promise((done) => window.asked.push({ visual: q['IQ-VISUAL'], filters: f, kept, go: () => done(text) }));
} };
"#;

fn serve(files: Vec<(String, Vec<u8>)>, csp: String) -> u16 {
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
            let _ = write!(s, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nContent-Type: {ty}\r\nContent-Security-Policy: {csp}\r\nConnection: close\r\n\r\n", body.len());
            let _ = s.write_all(body);
        }
    });
    port
}

/// The page of an insight with a chart of sales by region, a filter on it and a range, open in Chrome; served with the
/// policy `csp`.
fn open(chrome: &Chrome, csp: &str) -> Page {
    open_with(chrome, csp, None, None)
}

/// The same, with one filter more, or a second visual.
fn open_with(chrome: &Chrome, csp: &str, more: Option<serde_json::Value>, second: Option<serde_json::Value>) -> Page {
    let mut insight: Insight = serde_json::from_value(json!({
        "format": 1, "id": "sales", "name": "Sales", "queries": [{ "id": "q", "name": "Sales", "source": "x", "lang": "sql", "text": "" }],
        "filters": [{ "id": "f-region", "field": "region", "label": "Region", "kind": "values" }, { "id": "f-sales", "field": "sales", "label": "Sales", "kind": "range" }], "filters_at": "panel",
        "pages": [{ "id": "board", "name": "Board", "visuals": [{ "id": "one", "type": "column", "title": "Sales", "query": "q", "dim": "region", "drill": ["town"], "measure": "sales", "layout": { "desktop": { "x": 0, "y": 0, "w": 12, "h": 7 } } }] }],
    }))
    .unwrap();
    insight.filters.extend(more.map(|f| serde_json::from_value(f).unwrap()));
    insight.pages[0].visuals.extend(second.map(|v| serde_json::from_value(v).unwrap()));
    let mut doc = PlayerDoc::new(&insight, &Default::default());
    let fields = json!([{ "name": "region", "label": "Region", "kind": "dimension", "ty": "text" }, { "name": "sales", "label": "Sales", "kind": { "measure": "sum" }, "ty": "integer" }, { "name": "day", "label": "Day", "kind": "dimension", "ty": "date" }, { "name": "town", "label": "Town", "kind": "dimension", "ty": "text" }, { "name": "channel", "label": "Channel", "kind": "dimension", "ty": "text" }]);
    doc.fields.insert("q".into(), serde_json::from_value(fields).unwrap());
    let part = |f: &str| std::fs::read(format!("{ROOT}/assets/web-player/parts/insight/{f}")).unwrap();
    let bundle = assemble_insight_bundle(&InsightBundleInput { doc: &doc, sources: &[], queries: &insight.queries, version: 3, player: "2.1.0", part_js: &part("insight.js"), part_wasm: &part("insight_bg.wasm"), entropy_len: 0 }).unwrap();
    let port = serve(bundle.files.iter().map(|f| (f.path.clone(), f.bytes.clone())).collect(), csp.to_string());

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
    let mut page = open(&chrome, PAGE_CSP);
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

/// Operator, 2026-12-26: "when insight backend is busy loading information, the visuals must show a spinning until the
/// values arrives". On a page just opened, where the card is empty, and on one asked again; without movement for a reader
/// who asked for none.
#[test]
fn a_visual_shows_a_ring_until_its_values_arrive() {
    let Some(exe) = find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    const RING: &str = "(() => { const s = getComputedStyle(document.querySelector('[data-visual=\"one\"]'), '::after'); return s.content === 'none' ? 'none' : s.animationName })()";
    const SEEN: &str = "getComputedStyle(document.querySelector('[data-visual=\"one\"]'), '::after').opacity + ' ' + [...document.querySelector('.pr-insight-body').children].map((e) => getComputedStyle(e).opacity).join()";
    let chrome = Chrome::launch(&exe).unwrap();
    let mut page = open(&chrome, PAGE_CSP);
    assert_eq!(page.eval(RING).unwrap(), json!("none"), "its values are there");

    // Asked again: over the picture it had, until the answer is drawn.
    page.eval("window.held = true").unwrap();
    tick(&mut page, "East");
    page.wait_for("asked.length === 1", 10).unwrap();
    assert_eq!((page.eval(RING).unwrap(), page.eval(SHOWN).unwrap()), (json!("pr-spin, pr-in-fade"), json!("East,North,South")));
    page.wait_for(&format!("{SEEN} === '1 1'"), 10).unwrap();
    // A KPI's old number would be read as the new one: it is not shown.
    page.eval("document.querySelector('[data-visual=\"one\"]').dataset.kind = 'kpi'").unwrap();
    page.wait_for(&format!("{SEEN} === '1 0'"), 10).unwrap();
    page.eval("asked[0].go()").unwrap();
    page.wait_for(&format!("{SHOWN} === 'East' && {SEEN}.endsWith(' 1') && {RING} === 'none'"), 10).unwrap();

    // Opened with a Backend that takes its time: the card is empty, and says so.
    page.call("Page.addScriptToEvaluateOnNewDocument", json!({ "source": "window.held = true" })).unwrap();
    page.eval("window.before = true").unwrap();
    page.call("Page.reload", json!({})).unwrap();
    page.wait_through_navigation("!window.before && window.asked && asked.length === 1", 30).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1200));
    assert_eq!((page.eval(RING).unwrap(), page.eval(SHOWN).unwrap()), (json!("pr-spin, pr-in-fade"), json!("")));
    assert_eq!(page.eval(SEEN).unwrap(), json!("1 "), "the ring alone");
    if let Ok(dir) = std::env::var("PRC_LOOK_SHOTS") {
        let shot = page.call("Page.captureScreenshot", json!({ "format": "png" })).unwrap();
        std::fs::write(format!("{dir}/waiting.b64"), shot["data"].as_str().unwrap()).unwrap();
    }
    page.call("Emulation.setEmulatedMedia", json!({ "features": [{ "name": "prefers-reduced-motion", "value": "reduce" }] })).unwrap();
    assert_eq!(page.eval(RING).unwrap(), json!("pr-wait"));
    page.eval("asked[0].go()").unwrap();
    page.wait_for(&format!("{SHOWN} === 'East,North,South' && {RING} === 'none'"), 10).unwrap();
    assert!(page.exceptions.is_empty(), "{:#?}", page.exceptions);
}

/// Operator, 2026-12-25: "do not change the insights when the user is dragging a range knob, but only after he release the
/// mouse button". While it is held its box says where it is; let go, the visual is asked once.
#[test]
fn a_range_is_asked_when_its_knob_is_let_go() {
    let Some(exe) = find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let chrome = Chrome::launch(&exe).unwrap();
    let mut page = open(&chrome, PAGE_CSP);
    page.wait_for("document.querySelectorAll('.pr-insight-side [data-knob]').length === 2", 10).unwrap();
    // Round steps around 3 and 970; both ends open, with what the Backend said in their boxes.
    let ends = "[...document.querySelectorAll('.pr-insight-side [data-end]')].map((e) => e.value + '|' + e.placeholder).join(' ')";
    assert_eq!(page.eval("[...document.querySelectorAll('[data-knob]')].map((k) => [k.min, k.max, k.step, k.value].join()).join(' ')").unwrap(), json!("0,970,10,0 0,970,10,970"));
    assert_eq!(page.eval(ends).unwrap(), json!("|3 |970"));

    page.eval("window.held = true").unwrap();
    let at: Vec<f64> = serde_json::from_str(page.eval("(r => JSON.stringify([r.left, r.width, r.top + r.height / 2]))(document.querySelector('.pr-insight-track').getBoundingClientRect())").unwrap().as_str().unwrap()).unwrap();
    let x = |part: f64| at[0] + 8.0 + (at[1] - 16.0) * part;
    let mouse = |page: &mut Page, kind: &str, x: f64| {
        page.call("Input.dispatchMouseEvent", json!({ "type": kind, "x": x, "y": at[2], "button": "left", "buttons": u32::from(kind != "mouseReleased"), "clickCount": 1 })).unwrap();
    };
    mouse(&mut page, "mousePressed", x(0.0));
    for i in 1..=10 {
        mouse(&mut page, "mouseMoved", x(0.05 * f64::from(i)));
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
    // The other filters' answers come meanwhile: the knob stays under the pointer.
    page.eval("prInsightSetSlicers(JSON.stringify({ slicers: [] }))").unwrap();
    let dragged: i64 = page.eval("document.querySelector('.pr-insight-side [data-end=from]').value").unwrap().as_str().unwrap().parse().unwrap();
    assert!((400..=560).contains(&dragged) && dragged % 10 == 0, "the box follows the knob, in round steps: {dragged}");
    assert_eq!(page.eval("asked.length").unwrap(), json!(0), "nothing is asked while it is held");
    mouse(&mut page, "mouseReleased", x(0.5));
    page.wait_for("asked.length > 0", 10).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert_eq!(page.eval("asked.length + ' ' + JSON.stringify(asked[0].filters.slicers)").unwrap(), json!(format!("1 [{{\"field\":\"sales\",\"from\":\"{dragged}\"}}]")));

    // The arrow keys move it too: asked once, when they have rested.
    page.eval("document.querySelector('[data-knob=to]').focus()").unwrap();
    for _ in 0..3 {
        page.call("Input.dispatchKeyEvent", json!({ "type": "keyDown", "key": "ArrowLeft", "code": "ArrowLeft", "windowsVirtualKeyCode": 37 })).unwrap();
        page.call("Input.dispatchKeyEvent", json!({ "type": "keyUp", "key": "ArrowLeft", "code": "ArrowLeft", "windowsVirtualKeyCode": 37 })).unwrap();
    }
    page.wait_for("asked.length > 1", 10).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(700));
    assert_eq!(page.eval("asked.length + ' ' + asked[1].filters.slicers[0].to + ' ' + document.activeElement.dataset.knob").unwrap(), json!("2 940 to"));

    // Several values ticked one after the other are one question, with all of them.
    for r in ["East", "North", "South"] {
        tick(&mut page, r);
    }
    page.wait_for("asked.length > 2", 10).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert_eq!(page.eval("asked.length + ' ' + asked[2].kept.join()").unwrap(), json!("3 East,North,South"));
    assert!(page.exceptions.is_empty(), "{:#?}", page.exceptions);
}

/// Drill-down: a click on a region opens its towns, the trail and the chip say where the reader is, and either leads back.
/// The answer of the level left is not drawn on the one shown.
#[test]
fn a_click_opens_the_level_below_and_the_trail_leads_back() {
    let Some(exe) = find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let chrome = Chrome::launch(&exe).unwrap();
    let mut page = open(&chrome, PAGE_CSP);
    const TRAIL: &str = "document.querySelector('.pr-insight-trail').textContent";
    const PICK: &str = "document.querySelector('[data-visual=\"one\"] svg [data-key=\"East\"]').dispatchEvent(new MouseEvent('click', { bubbles: true }))";
    assert_eq!(page.eval(TRAIL).unwrap(), json!("Region›Town"));
    page.eval("window.held = true").unwrap();
    page.eval(PICK).unwrap();
    page.wait_for("asked.length === 1", 10).unwrap();
    assert_eq!(page.eval("JSON.stringify(asked[0].filters)").unwrap(), json!(r#"{"path":["East"]}"#));
    assert_eq!(page.eval(TRAIL).unwrap(), json!("Region: East›Town"));
    page.eval("asked[0].go()").unwrap();
    page.wait_for(&format!("{SHOWN} === 'East City,East Port'"), 10).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(900));
    if let Ok(dir) = std::env::var("PRC_LOOK_SHOTS") {
        let shot = page.call("Page.captureScreenshot", json!({ "format": "png" })).unwrap();
        std::fs::write(format!("{dir}/drill.b64"), shot["data"].as_str().unwrap()).unwrap();
    }
    assert!(page.eval("document.querySelector('.pr-insight-chip').textContent").unwrap().as_str().unwrap().contains("Region = East"));
    // Another width draws the level shown, with nothing asked.
    page.resize(900, 700).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(600));
    assert_eq!(page.eval(&format!("{SHOWN} + ' ' + asked.length")).unwrap(), json!("East City,East Port 1"));

    // Up by the trail, by the keyboard; then down again and up by the chip.
    page.eval("document.querySelector('.pr-insight-trail button').focus()").unwrap();
    for kind in ["keyDown", "keyUp"] {
        page.call("Input.dispatchKeyEvent", json!({ "type": kind, "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13, "text": "\r" })).unwrap();
    }
    page.wait_for("asked.length === 2", 10).unwrap();
    assert_eq!(page.eval("JSON.stringify(asked[1].filters)").unwrap(), json!("{}"));
    page.eval("asked[1].go()").unwrap();
    page.wait_for(&format!("{SHOWN} === 'East,North,South'"), 10).unwrap();
    assert_eq!(page.eval(&format!("{TRAIL} + document.querySelectorAll('.pr-insight-trail button').length")).unwrap(), json!("Region›Town0"));
    std::thread::sleep(std::time::Duration::from_millis(900));
    page.eval(PICK).unwrap();
    page.wait_for("asked.length === 3", 10).unwrap();
    page.eval("document.querySelector('.pr-insight-chip button').click()").unwrap();
    page.wait_for("asked.length === 4", 10).unwrap();
    // The towns come late, after the regions were asked for again.
    page.eval("asked[3].go()").unwrap();
    page.wait_for(&format!("{SHOWN} === 'East,North,South'"), 10).unwrap();
    page.eval("asked[2].go()").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(900));
    assert_eq!(page.eval(SHOWN).unwrap(), json!("East,North,South"));
    assert!(page.exceptions.is_empty(), "{:#?}", page.exceptions);
}

/// The pictures are worked out by a worker, which the page's own policy allows; where a server's does not, the page
/// draws them itself and everything else is as it was.
#[test]
fn pictures_are_worked_out_behind_the_page() {
    let Some(exe) = find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let chrome = Chrome::launch(&exe).unwrap();
    for (csp, behind) in [(PAGE_CSP.to_string(), true), (PAGE_CSP.replace("worker-src blob:", "worker-src 'none'"), false)] {
        let mut page = open(&chrome, &csp);
        tick(&mut page, "East");
        page.wait_for(&format!("{SHOWN} === 'East'"), 10).unwrap();
        // Another width: drawn again for it.
        page.resize(900, 700).unwrap();
        page.wait_for("(v => Math.abs(v.querySelector('svg').getBoundingClientRect().width - v.querySelector('.pr-insight-body').clientWidth) <= 20)(document.querySelector('[data-visual=\"one\"]'))", 10).unwrap();
        assert_eq!(page.eval(SHOWN).unwrap(), json!("East"));
        let drawn = page.eval("behind.length").unwrap().as_u64().unwrap();
        println!("{drawn} pictures asked of the worker; {} worker stopped", page.eval("stopped").unwrap());
        assert_eq!(page.eval("stopped").unwrap() == json!(0), behind, "{csp}");
        assert!(!behind || drawn >= 2, "{drawn}");
    }
}

/// A date filter starts with the month it is, by name; another period chosen from its list is asked once, with its days.
#[test]
fn a_period_is_chosen_from_a_list() {
    let Some(exe) = find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let chrome = Chrome::launch(&exe).unwrap();
    let mut page = open_with(&chrome, PAGE_CSP, Some(json!({ "id": "f-day", "field": "day", "label": "Day", "kind": "period", "default": { "during": "current-month" } })), None);
    let kept = "(() => { const b = document.querySelector('.pr-insight-side [data-filter=f-day]'); return [b.querySelector('summary span').textContent, b.querySelector('select').value, ...[...b.querySelectorAll('[data-end]')].map((e) => e.value)].join(' ') })()";
    let day = "((back) => { const d = new Date(); d.setDate(d.getDate() - back); return [d.getFullYear(), d.getMonth() + 1, d.getDate()].map((n) => String(n).padStart(2, '0')).join('-') })";
    assert!(page.eval(kept).unwrap().as_str().unwrap().starts_with("This month current-month "), "{}", page.eval(kept).unwrap());
    let choose = |page: &mut Page, value: &str| {
        page.eval(&format!("(() => {{ const s = document.querySelector('.pr-insight-side [data-during]'); s.value = '{value}'; s.dispatchEvent(new Event('change', {{ bubbles: true }})); }})()")).unwrap();
    };
    page.eval("window.held = true").unwrap();
    choose(&mut page, "last-7-days");
    page.wait_for("asked.length === 1", 10).unwrap();
    assert_eq!(
        page.eval("(({ from, to }) => from + ' ' + to)(asked[0].filters.slicers.find((s) => s.field === 'day'))").unwrap(),
        page.eval(&format!("{day}(6) + ' ' + {day}(0)")).unwrap()
    );
    assert_eq!(page.eval(kept).unwrap(), page.eval(&format!("'Last 7 days last-7-days ' + {day}(6) + ' ' + {day}(0)")).unwrap());
    choose(&mut page, "");
    page.wait_for("asked.length === 2", 10).unwrap();
    assert_eq!(page.eval("(asked[1].filters.slicers || []).length").unwrap(), json!(0), "every row");
    assert_eq!(page.eval(kept).unwrap(), json!("All   "));
    assert!(page.exceptions.is_empty(), "{:#?}", page.exceptions);
}

/// Each value says how many rows it has under the other filters, and **Only** keeps it alone, with one question.
#[test]
fn a_list_counts_its_values_and_keeps_only_one() {
    let Some(exe) = find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let chrome = Chrome::launch(&exe).unwrap();
    let mut page = open(&chrome, PAGE_CSP);
    let list = "[...document.querySelectorAll('.pr-insight-side [data-filter=f-region] label')].map((l) => l.querySelector('input').value + ' ' + l.querySelector('small').textContent.replace(/\\D/g, '') + (l.classList.contains('pr-none') ? ' none' : '')).join()";
    assert_eq!(page.eval(list).unwrap(), json!("East 12345,North 20,South 3"));
    assert_eq!(page.eval("document.querySelector('.pr-insight-side small').textContent === (12345).toLocaleString()").unwrap(), json!(true));
    // Another filter: the list is counted under it, once.
    page.eval("counted.length = 0; const e = document.querySelector('.pr-insight-side [data-end=from]'); e.value = '15'; e.dispatchEvent(new Event('change', { bubbles: true }))").unwrap();
    page.wait_for(&format!("{list} === 'East 0 none,North 4,South 0 none'"), 10).unwrap_or_else(|e| panic!("{e} {}", page.eval(list).unwrap()));
    assert_eq!(page.eval("JSON.stringify(counted)").unwrap(), json!(r#"[[{"field":"sales","from":"15"}]]"#));
    // The range's bars were asked once: its own end does not change them. Blue starts where its knob is.
    assert_eq!(page.eval("bars.length + ' ' + JSON.stringify(bars[0].bars)").unwrap(), json!(r#"1 {"from":"0","to":"970","count":24}"#));
    let drawn = "(() => { const [gray, blue] = [...document.querySelectorAll('.pr-insight-bars svg')].map((s) => getComputedStyle(s)); return [gray.height, gray.clipPath, blue.clipPath].join(' ') })()";
    assert_eq!(page.eval(drawn).unwrap(), json!("36px none inset(0px 0% 0px 2.06186%)"));
    if let Ok(dir) = std::env::var("PRC_LOOK_SHOTS") {
        let shot = page.call("Page.captureScreenshot", json!({ "format": "png" })).unwrap();
        std::fs::write(format!("{dir}/filter-counts.b64"), shot["data"].as_str().unwrap()).unwrap();
    }
    // Only: the chart keeps one region, the list keeps its three lines and asks nothing more.
    page.eval("window.held = true; asked.length = 0; document.querySelector('.pr-insight-side [data-only=North]').click()").unwrap();
    page.wait_for("asked.length === 1", 10).unwrap();
    assert_eq!(page.eval("asked[0].kept.join()").unwrap(), json!("North"));
    page.eval("asked[0].go()").unwrap();
    page.wait_for(&format!("{SHOWN} === 'North'"), 10).unwrap();
    assert_eq!(page.eval("[...document.querySelectorAll('.pr-insight-side input:checked')].map((i) => i.value).join() + ' ' + counted.length + ' ' + asked.length").unwrap(), json!("North 1 1"));
    assert!(page.exceptions.is_empty(), "{:#?}", page.exceptions);
}

/// A pivot table on the page: an arrow folds a row and keeps the keyboard, a click on a row under another selects its own
/// field's value, and its headings and its rows' names stay while the rest scrolls.
#[test]
fn a_pivot_table_folds_scrolls_and_selects() {
    let Some(exe) = find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let chrome = Chrome::launch(&exe).unwrap();
    let piv = json!({ "id": "piv", "type": "pivot", "title": "Sales by town", "query": "q", "dim": "region", "drill": ["town"], "dim2": "channel", "measure": "sales", "layout": { "desktop": { "x": 0, "y": 7, "w": 3, "h": 3 } } });
    let mut page = open_with(&chrome, PAGE_CSP, None, Some(piv));
    page.wait_for("document.querySelectorAll('.pr-iv-pivot tbody tr').length === 7", 10).unwrap();
    const ROWS: &str = "[...document.querySelectorAll('.pr-iv-pivot tbody tr')].map((r) => [...r.children].map((c) => c.textContent).join(' ')).join('|')";
    assert_eq!(page.eval(ROWS).unwrap(), json!("East 10 10 20|East City 5 5 10|East Port 5 5 10|North 10 10 20|North City 5 5 10|North Port 5 5 10|Total 20 20 40"));

    let shot = |page: &mut Page, name: &str| {
        if let Ok(dir) = std::env::var("PRC_LOOK_SHOTS") {
            page.eval("document.querySelector('[data-visual=\"piv\"]').scrollIntoView()").unwrap();
            let shot = page.call("Page.captureScreenshot", json!({ "format": "png" })).unwrap();
            std::fs::write(format!("{dir}/{name}.b64"), shot["data"].as_str().unwrap()).unwrap();
        }
    };
    shot(&mut page, "pivot");
    // The body scrolls; the headings and the names do not.
    let held = "(() => { const b = document.querySelector('[data-visual=\"piv\"] .pr-insight-body'); b.style.maxWidth = '190px'; b.style.maxHeight = '120px'; b.scrollTop = 40; b.scrollLeft = 40; const at = b.getBoundingClientRect(); const h = b.querySelector('thead th').getBoundingClientRect(); const n = b.querySelector('tbody tr:nth-child(3) th').getBoundingClientRect(); const said = [b.scrollTop, b.scrollLeft, Math.abs(h.top - at.top) < 3, Math.abs(h.left - at.left) < 3, Math.abs(n.left - at.left) < 3].join(); b.removeAttribute('style'); b.scrollTop = b.scrollLeft = 0; return said; })()";
    assert_eq!(page.eval(held).unwrap(), json!("40,40,true,true,true"));

    // The keyboard: the arrow folds East and still has the focus.
    page.eval("document.querySelector('.pr-iv-fold').focus()").unwrap();
    for kind in ["keyDown", "keyUp"] {
        page.call("Input.dispatchKeyEvent", json!({ "type": kind, "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13, "text": "\r" })).unwrap();
    }
    page.wait_for("document.querySelectorAll('.pr-iv-pivot tbody tr').length === 5", 10).unwrap();
    assert_eq!(page.eval("document.activeElement.className + document.activeElement.getAttribute('aria-expanded') + document.activeElement.getAttribute('aria-label')").unwrap(), json!("pr-iv-foldfalseEast"));
    assert_eq!(page.eval("asked.length").unwrap(), json!(0), "folding asks nothing");
    shot(&mut page, "pivot-folded");

    page.eval("window.held = true").unwrap();
    page.eval("document.querySelector('.pr-iv-pivot [data-key=\"North Port\"] td').dispatchEvent(new MouseEvent('click', { bubbles: true }))").unwrap();
    page.wait_for("asked.length === 1", 10).unwrap();
    assert_eq!(page.eval("asked[0].visual + JSON.stringify(asked[0].filters.selections.map((s) => [s.field, s.values]))").unwrap(), json!(r#"one[["town",["North Port"]]]"#));
    page.wait_for("[...document.querySelectorAll('.pr-iv-pivot tr.pr-iv-mark:not(.pr-iv-dim)')].map((r) => r.dataset.key).join() === 'North Port'", 10).unwrap();
    shot(&mut page, "pivot-selected");
    assert!(page.exceptions.is_empty(), "{:#?}", page.exceptions);
}
