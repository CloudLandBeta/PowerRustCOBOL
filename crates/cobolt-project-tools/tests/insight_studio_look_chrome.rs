// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The Studio's cards, Styles tab and canvas, in Chrome** (spec 117 T34–T53, spec 125).
//!
//! The built Studio is served on a copy of `examples/PowerInsights` and driven as a developer drives it: a visual is
//! made card by card, its fields chosen, then its kind, then changed; and in the other test a theme is put on two visuals and then on the insight, a slider shows on the canvas before it is written, a card is dragged and
//! resized on the grid and off it, a theme is written in CSS, and Preview plays the entrance, moves a card under the
//! pointer and shows a value beside it. What a visual looks like is read from the page (computed styles, the SVG), and
//! what is kept from the draft on disk. The Backend's answers are canned.
//!
//! With `PRC_LOOK_SHOTS=<folder>` it writes a picture of each step there. With no Chrome on the machine (`CHROME` names
//! one) the test says it was skipped, and why.

#[path = "../../cobolt-web-bundle/tests/support/cdp.rs"]
#[allow(dead_code)]
mod cdp;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::Engine;
use cobolt_insight::look::BUILT_IN;
use cobolt_project_tools::insight_studio::{start, studio_dir, HostFactory, StudioProject, StudioTexts};
use cobolt_project_tools::HeadlessHost;
use serde_json::{json, Value};

const ID: &str = "sales-performance-2026";
/// The example's visuals of the second set (spec 117 M15).
const SECOND_SET: &[&str] = &["v-tree", "v-scatter", "v-heat", "v-3d"];

fn copy(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if ["dist", "bin", "debug", "temp", "Knowledge Base", "versions", "state.toml"].contains(&n.as_str()) {
            continue;
        }
        if e.path().is_dir() {
            copy(&e.path(), &dst.join(&n));
        } else {
            std::fs::copy(e.path(), dst.join(&n)).unwrap();
        }
    }
}

/// What the Backend would answer, by visual; the page's own `fetch` gives it.
fn canned() -> String {
    let m = json!([["Web", 24223, 9484.23, 111], ["Retail", 24023, 9696.03, 122], ["Partner", 23979, 9100.5, 122]]);
    let months = json!([["Jan", 9750], ["Feb", 11025], ["Mar", 11700], ["Apr", 12375], ["May", 13250], ["Jun", 14125]]);
    let by = json!([["Web", 24223], ["Retail", 24023], ["Partner", 19979]]);
    let mut answers = json!({
        "v-kpi-rev": [["revenue", "target"], [[72225, 73800]]], "v-kpi-mar": [["margin"], [[29365.29]]], "v-kpi-ord": [["orders"], [[355]]], "v-kpi-csat": [["csat"], [[4.4]]],
        "v-line": [["month", "revenue"], months], "v-area": [["month", "revenue"], months], "v-donut": [["channel", "revenue"], by], "v-bar": [["channel", "revenue"], by],
        "v-table": [["channel", "revenue", "margin", "orders"], m], "v-gauge": [["revenue", "cost"], [[72225, 42859.71]]],
        "v-col": [["region", "channel", "revenue"], [["East", "Partner", 7550], ["East", "Retail", 8120], ["East", "Web", 8300], ["North", "Partner", 4100], ["North", "Retail", 4475], ["North", "Web", 3980], ["South", "Partner", 6200], ["South", "Retail", 5600], ["South", "Web", 6150], ["West", "Partner", 6129], ["West", "Retail", 5828], ["West", "Web", 5793]]],
    });
    // The treemap, scatter, heatmap and 3D columns answer what the player's own reference drawings are made from.
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../cobolt-web-player/parts/insight/tests/golden/cases.json");
    let cases: Value = serde_json::from_str(&std::fs::read_to_string(cases).unwrap()).unwrap();
    for id in SECOND_SET {
        let a = &cases["cases"].as_array().unwrap().iter().find(|c| c["visual"] == *id).unwrap()["answer"];
        answers[*id] = json!([a["columns"], a["rows"]]);
    }
    // What a filter's list offers.
    answers["@values"] = json!([["region"], [["East"], ["North"], ["South"], ["West"], ["Centre"], ["Coast"], ["Hills"], ["Lakes"], ["Plains"]]]);
    // A new treemap starts on the default query: revenue by month.
    answers["v-treemap"] = answers["v-line"].clone();
    format!(
        "(() => {{ const A = window.canned = {answers}; const real = window.fetch; window.refused = []; document.addEventListener('securitypolicyviolation', (e) => window.refused.push(e.violatedDirective + ' ' + e.blockedURI + ' ' + e.sourceFile + ':' + e.lineNumber));
        window.fetch = (path, o) => {{ if (path !== 'api/call') return real(path, o);
          const q = JSON.parse(JSON.parse(o.body).frame).args[0].json; const down = JSON.parse(q['IQ-FILTERS'] || '{{}}').path;
          const v = down ? 'v-line' : q['IQ-VISUAL']; const a = A[v] || [['none'], []];
          const text = JSON.stringify({{ 'IA-STATUS': A[v] ? '00' : '20', 'IA-TRUNCATED': 'N', 'IA-MESSAGE': A[v] ? '' : 'Not drawn yet', 'IA-JSON': JSON.stringify({{ columns: a[0], rows: a[1], totals: a[2] }}) }});
          return Promise.resolve(new Response(JSON.stringify({{ returning: text }}), {{ status: 200 }})); }}; }})();"
    )
}

struct Studio {
    page: cdp::Page,
    draft: PathBuf,
    shots: Option<PathBuf>,
}

impl Studio {
    fn eval(&mut self, js: &str) -> Value {
        self.page.eval(js).unwrap_or_else(|e| panic!("{js}: {e}"))
    }

    fn wait(&mut self, js: &str, what: &str) {
        if let Err(e) = self.page.wait_for(js, 10) {
            let s = self.eval("(document.querySelector('#app .status') || {}).textContent || ''");
            self.shot("failed");
            panic!("{what}: {e}; status {s}");
        }
    }

    fn click(&mut self, selector: &str) {
        self.eval(&format!("document.querySelector({selector:?}).scrollIntoView({{ block: 'center' }}); true"));
        self.page.click_at(&format!("(() => {{ const b = document.querySelector({selector:?}).getBoundingClientRect(); return {{ x: b.x, y: b.y, width: b.width, height: Math.min(b.height, 40) }}; }})()")).unwrap_or_else(|e| panic!("{selector}: {e}"));
    }

    fn mouse(&mut self, kind: &str, (x, y): (f64, f64), modifiers: u32) {
        let buttons = u32::from(kind != "mouseReleased");
        self.page.call("Input.dispatchMouseEvent", json!({"type": kind, "x": x, "y": y, "button": if kind == "mouseMoved" { "none" } else { "left" }, "buttons": buttons, "clickCount": 1, "modifiers": modifiers})).unwrap();
    }

    /// `selector`'s box on the screen.
    fn rect(&mut self, selector: &str) -> [f64; 4] {
        let v = self.eval(&format!("(() => {{ const b = document.querySelector({selector:?}).getBoundingClientRect(); return JSON.stringify([b.x, b.y, b.width, b.height]); }})()"));
        serde_json::from_str(v.as_str().unwrap()).unwrap()
    }

    fn drag(&mut self, from: (f64, f64), by: (f64, f64)) {
        self.mouse("mousePressed", from, 0);
        for i in 1..=6 {
            let t = f64::from(i) / 6.0;
            self.page.call("Input.dispatchMouseEvent", json!({"type": "mouseMoved", "x": from.0 + by.0 * t, "y": from.1 + by.1 * t, "button": "left", "buttons": 1})).unwrap();
        }
        self.mouse("mouseReleased", (from.0 + by.0, from.1 + by.1), 0);
    }

    /// The visual in the draft on disk, once it is as `ok` says.
    fn kept(&mut self, id: &str, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let d: Value = serde_json::from_str(&std::fs::read_to_string(&self.draft).unwrap()).unwrap_or(Value::Null);
            let v = d["pages"].as_array().into_iter().flatten().flat_map(|p| p["visuals"].as_array().into_iter().flatten()).find(|v| v["id"] == id).cloned().unwrap_or(d["theme"].clone());
            if ok(&v) {
                return v;
            }
            if Instant::now() > until {
                let s = self.eval("(document.querySelector('#app .status') || {}).textContent || ''");
                self.shot("failed");
                panic!("{what}: the draft has {v}; status {s}");
            }
            std::thread::sleep(Duration::from_millis(60));
        }
    }

    fn shot(&mut self, name: &str) {
        let Some(dir) = self.shots.clone() else { return };
        std::thread::sleep(Duration::from_millis(1400));
        let r = self.page.call("Page.captureScreenshot", json!({"format": "png"})).unwrap();
        std::fs::write(dir.join(format!("{name}.png")), base64::engine::general_purpose::STANDARD.decode(r["data"].as_str().unwrap()).unwrap()).unwrap();
    }

    fn css(&mut self, visual: &str, property: &str) -> String {
        self.eval(&format!("getComputedStyle(document.querySelector('.canvas [data-visual={visual:?}]')).getPropertyValue({property:?})")).as_str().unwrap().to_string()
    }
}

fn card(visual: &str) -> String {
    format!(".canvas .pr-insight-card[data-visual=\"{visual}\"]")
}

/// The Studio on a copy of the example under `tmp`, in `page`; the server lives as long as what is returned with it.
fn open(tmp: &Path, mut page: cdp::Page) -> (Studio, impl Sized) {
    let _ = std::fs::remove_dir_all(tmp);
    let proj = tmp.join("PowerInsights");
    copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/PowerInsights"), &proj);
    let host: HostFactory = {
        let dir = proj.clone();
        std::sync::Arc::new(move || Box::new(HeadlessHost::new(&dir, "test")) as Box<dyn cobolt_project_tools::ProjectHost + Send>)
    };
    let project = StudioProject { dir: proj.clone(), name: "PowerInsights".into(), lang: "en".into(), insights: vec![format!("insights/{ID}/insight.cins")] };
    let texts = StudioTexts { not_launched: "Start it from the IDE.".into(), no_data: "No backend.".into() };
    let server = start(&studio_dir().unwrap(), project, texts, host).unwrap();
    page.call("Page.enable", json!({})).unwrap();
    page.call("Page.addScriptToEvaluateOnNewDocument", json!({"source": canned()})).unwrap();
    page.resize(1500, 1000).unwrap();
    page.navigate(&server.launch_url(Some(ID)).unwrap()).unwrap();
    let shots = std::env::var_os("PRC_LOOK_SHOTS").map(PathBuf::from);
    (Studio { page, draft: proj.join("insights").join(ID).join("insight.cins"), shots }, server)
}

/// The Studio's changes are answered 0.7 s late: a slow computer.
const LATE: &str = "(() => { const soon = window.fetch; window.fetch = async (path, o) => { const r = await soon(path, o); if (path === 'api/patch') await new Promise((done) => setTimeout(done, 700)); return r; }; return true; })()";

/// A key or a drag that comes before the last change is answered goes on from that change. The key's step was worked out
/// from the place before the drag, and put the visual back there.
#[test]
fn a_key_or_a_drag_before_the_answer_goes_on_from_the_last_change() {
    let Some(exe) = cdp::find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let tmp = std::env::temp_dir().join(format!("prc-studio-late-{}", std::process::id()));
    let chrome = cdp::Chrome::launch(&exe).unwrap_or_else(|e| panic!("{e}"));
    let (mut s, _server) = open(&tmp, chrome.new_page().unwrap_or_else(|e| panic!("{e}")));
    s.wait("!!document.querySelector('.canvas [data-visual=\"v-donut\"] svg')", "the canvas did not draw");
    s.click(&card("v-table"));
    s.wait("!!document.querySelector('.canvas .selected[data-visual=\"v-table\"]')", "not selected");
    let x = s.kept("v-table", "the table", |_| true)["layout"]["desktop"]["x"].as_i64().unwrap();
    let cell = s.eval("(() => { const p = document.querySelector('.canvas .pr-insight-page'); return (p.clientWidth + 4) / 12; })()").as_f64().unwrap();
    s.eval(LATE);
    let drag = |s: &mut Studio, cells: f64| {
        let r = s.rect(&card("v-table"));
        s.drag((r[0] + 60.0, r[1] + 14.0), (cell * cells, 0.0));
    };
    drag(&mut s, -2.0);
    s.page.call("Input.dispatchKeyEvent", json!({"type": "rawKeyDown", "key": "ArrowLeft", "code": "ArrowLeft", "windowsVirtualKeyCode": 37})).unwrap();
    s.kept("v-table", "the key did not go on from the drag", |v| v["layout"]["desktop"]["x"] == x - 3);
    s.wait("!document.querySelector('.canvas .moving')", "still dragging");
    std::thread::sleep(Duration::from_millis(900));
    drag(&mut s, 1.0);
    drag(&mut s, 1.0);
    s.kept("v-table", "the second drag did not go on from the first", |v| v["layout"]["desktop"]["x"] == x - 1);
    drop(s);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The insight's filters are written in Design and nowhere else (operator, 2026-12-25): from the funnel beside a field and
/// from the panel's list; named, given a start, moved, removed with the keyboard and brought back by Undo. Preview has the
/// panel its readers get: it folds to give the visuals its width, says what it keeps, and is a sheet on a phone.
#[test]
fn the_filters_are_written_in_design_and_set_in_preview() {
    let Some(exe) = cdp::find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let tmp = std::env::temp_dir().join(format!("prc-studio-filters-{}", std::process::id()));
    let chrome = cdp::Chrome::launch(&exe).unwrap_or_else(|e| panic!("{e}"));
    let page = chrome.new_page().unwrap_or_else(|e| panic!("{e}"));
    let (mut s, _server) = open(&tmp, page);
    s.wait("!!document.querySelector('.canvas [data-visual=\"v-donut\"] svg')", "the canvas did not draw");
    let written = |s: &Studio| -> Value { serde_json::from_str(&std::fs::read_to_string(&s.draft).unwrap()).unwrap() };
    let ids = "[...document.querySelectorAll('.fside [data-filterbox]')].map((b) => b.dataset.filterbox).join()";
    // A filter whose name the panel says, in Design.
    let named = |id: &str| format!("document.querySelector('.fside [data-filterbox=\"{id}\"] summary b')?.textContent");

    // No filter yet: a strip at the stage's left. Step 2 has nothing about filters.
    assert_eq!(s.eval("document.querySelector('.fside').classList.contains('pr-folded')"), true);
    s.click("[data-mode=data]");
    s.wait("!!document.querySelector('.fhost .fleft')", "the Queries step did not open");
    assert_eq!(s.eval("document.querySelectorAll('.fhost [data-filteradd], .fhost [data-filterbox]').length"), 0);
    s.click("[data-mode=design]");
    s.wait("!!document.querySelector('.canvas [data-visual=\"v-donut\"] svg')", "Design did not draw again");

    // The funnel beside a field adds a filter on it, opens the panel on it with the name ready to change, and lights up.
    s.click(".query[data-query=\"q-sales-all-sources\"]");
    s.wait("!!document.querySelector('.fun[data-filterfield=region]')", "the fields have no funnel");
    s.click(".fun[data-filterfield=region]");
    s.wait("document.activeElement?.dataset.at === 'f-region:label'", "the new filter's name has not the keyboard");
    s.wait("document.querySelector('.fun[data-filterfield=region]').classList.contains('on')", "the funnel is not lit");
    s.wait("document.querySelectorAll('.fside [data-filtertick]').length === 9", "the Backend's values are not offered");
    assert_eq!((written(&s)["filters_at"].as_str(), written(&s)["filters"][0]["field"].as_str()), (Some("panel"), Some("region")));
    s.shot("20-filter-added");
    s.eval("(() => { const e = document.activeElement; e.value = 'Sales region'; e.dispatchEvent(new Event('change', { bubbles: true })); })()");
    s.wait(&format!("{} === 'Sales region'", named("f-region")), "the filter is not renamed");
    let hint = "document.querySelectorAll('.fside fieldset legend small').length";
    assert_eq!(s.eval(hint), 1, "nothing is chosen yet");
    s.click(".fside [data-filtertick][value=North]");
    s.wait("document.querySelector('.fside summary[data-at=f-region] span').textContent === 'North'", "the start is not kept");
    assert_eq!(s.eval(hint), 0, "a value is chosen");
    assert_eq!(written(&s)["filters"][0]["default"], json!({ "values": ["North"] }));

    // Another from the panel's list, moved up, then removed with Delete on its name: the visual selected stays.
    s.click(&card("v-donut"));
    s.click(".fside .fadd summary");
    s.click(".fside [data-filteradd=revenue]");
    s.wait(&format!("{ids} === 'f-region,f-revenue'"), "the second filter is not added");
    s.click(".fside [data-filter=f-revenue][data-filtermove=up]");
    s.wait(&format!("{ids} === 'f-revenue,f-region'"), "the filter did not move");
    s.shot("20-two-filters");
    // The panel opened of itself when the first filter came: the cards beside it are drawn for the width they have left.
    assert_eq!(s.eval("[...document.querySelectorAll('.canvas .pr-insight-body svg.pr-iv')].every((g) => g.getBoundingClientRect().right <= g.closest('.pr-insight-card').getBoundingClientRect().right + 1)"), true);
    s.eval("document.querySelector('.fside summary[data-at=f-revenue]').focus()");
    s.page.press_key("Delete").unwrap();
    s.wait(&format!("{ids} === 'f-region'"), "Delete did not remove the filter");
    assert_eq!(s.eval("!!document.querySelector('.canvas [data-visual=\"v-donut\"]')"), true, "the visual stays");
    s.click("[data-action=undo]");
    s.wait(&format!("{ids} === 'f-revenue,f-region'"), "Undo did not bring the filter back");

    // Preview: the readers' panel, with what each keeps. A value ticked is kept; folded, the visuals have its width.
    s.click("[data-mode=preview]");
    let side = ".canvas .pr-insight-side";
    s.wait("document.querySelectorAll('.canvas .pr-insight-side input[type=checkbox]').length === 9", "the readers' list is not offered");
    assert_eq!(s.eval("document.querySelector('.fside').offsetWidth"), 0, "the editor is not the readers'");
    let says = "document.querySelector('.canvas .pr-insight-side summary[data-at=f-region] span').textContent";
    assert_eq!(s.eval(says), "North");
    s.click(".canvas .pr-insight-side input[value=South]");
    s.wait(&format!("{says} === 'North, South' || {says} === 'South, North'"), "the value ticked is not kept");
    s.click(".canvas .pr-insight-side input[value=West]");
    s.wait(&format!("{says} === '3 chosen'"), "three values are not counted");
    s.eval("(() => { const e = document.querySelector('.canvas .pr-insight-side [data-find]'); e.focus(); e.value = 'co'; e.dispatchEvent(new Event('input', { bubbles: true })); })()");
    assert_eq!(s.eval("[...document.querySelectorAll('.canvas .pr-insight-side .pr-insight-offer label')].filter((l) => l.offsetHeight && l.querySelector('[type=checkbox]')).map((l) => l.querySelector('[type=checkbox]').value).join()"), "Coast");
    s.shot("21-preview-panel");
    let wide = s.rect(&card("v-donut"))[2];
    s.click(".canvas .pr-insight-side [data-fold]");
    s.wait(&format!("document.querySelector('{side}').offsetWidth < 60"), "the panel does not fold");
    assert!(s.rect(&card("v-donut"))[2] > wide, "the visuals have the panel's width");
    assert_eq!(s.eval("document.querySelector('.canvas .pr-insight-rail-count').textContent"), "1");
    s.shot("22-preview-folded");
    s.click(".canvas .pr-insight-rail [data-go=f-region]");
    s.wait("document.activeElement?.dataset.at === 'f-region'", "the strip's button does not open its filter");
    s.click(".canvas .pr-insight-side [data-all]");
    s.wait(&format!("{says} === 'All'"), "Clear all does not clear");

    // A phone has no room beside the page: a button opens the panel over it, and Escape closes it.
    s.click(".ffs .ff[data-ff=phone]");
    s.wait("document.querySelector('.canvas .pr-insight-filters-open')?.offsetHeight > 0", "the phone has no button for the filters");
    s.click(".canvas .pr-insight-filters-open");
    s.wait(&format!("document.querySelector('{side}').classList.contains('pr-shown') && document.querySelector('{side}').getBoundingClientRect().x >= document.querySelector('.canvas').getBoundingClientRect().x"), "the sheet does not open");
    s.wait(&format!("/^rgb\\(/.test(getComputedStyle(document.querySelector('{side}')).backgroundColor)"), "the page shows through the sheet");
    s.shot("23-preview-phone");
    s.page.press_key("Escape").unwrap();
    s.wait(&format!("getComputedStyle(document.querySelector('{side}')).visibility === 'hidden'"), "Escape does not close the sheet");
    assert_eq!(s.eval("JSON.stringify(window.refused)"), "[]");
    assert!(s.page.exceptions.is_empty(), "the Studio threw: {:#?}", s.page.exceptions);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The table shown as a pivot table: a level goes under its rows, its totals are turned off and on, and a row folds in the
/// design as it does for a reader, leaving the draft as it is.
#[test]
fn a_table_becomes_a_pivot_table() {
    let Some(exe) = cdp::find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let tmp = std::env::temp_dir().join(format!("prc-studio-pivot-{}", std::process::id()));
    let chrome = cdp::Chrome::launch(&exe).unwrap_or_else(|e| panic!("{e}"));
    let page = chrome.new_page().unwrap_or_else(|e| panic!("{e}"));
    let (mut s, _server) = open(&tmp, page);
    s.wait("!!document.querySelector('.canvas [data-visual=\"v-table\"] table')", "the canvas did not draw");
    s.click(&card("v-table"));
    s.wait("!!document.querySelector('.fmt[data-visual=\"v-table\"]')", "the table is not selected");
    s.eval("canned['v-table'] = [['channel', 'month', 'revenue', 'margin', 'orders'], [['Web', 'Jan', 9750, 3900, 40], ['Web', 'Feb', 11025, 4410, 51], ['Retail', 'Jan', 8200, 3100, 38], ['Retail', 'Feb', 8900, 3500, 41]], [{ by: [], rows: [[null, null, 37875, 14910, 170]] }, { by: [0], rows: [['Web', null, 20775, 8310, 91], ['Retail', null, 17100, 6600, 79]] }]]; true");
    s.click("[data-kind=pivot]");
    s.kept("v-table", "the kind was not kept", |v| v["type"] == "pivot");
    s.wait("!!document.querySelector('.fmt [data-change=drill]')", "there is no well for the rows under them");
    s.eval("(() => { const e = document.querySelector('.fmt [data-change=drill]'); e.value = 'month'; e.dispatchEvent(new Event('change', { bubbles: true })); return true; })()");
    s.kept("v-table", "the level was not kept", |v| v["drill"] == json!(["month"]));
    let rows = |n: usize| format!("document.querySelectorAll('.canvas .pr-iv-pivot tbody tr').length === {n}");
    s.wait(&rows(7), "the pivot table did not draw");
    s.shot("32-pivot");
    s.eval("document.querySelector('[data-change=totals]').click(); true");
    let off = s.kept("v-table", "the totals were not turned off", |v| v["totals"] == json!(false));
    s.wait(&rows(6), "the total is still there");
    s.click(".canvas .pr-iv-fold");
    s.wait(&rows(4), "the row did not fold");
    assert_eq!(s.kept("v-table", "", |_| true), off, "the draft is as it was");
    s.eval("document.querySelector('[data-change=totals]').click(); true");
    s.kept("v-table", "the totals were not turned on", |v| v.get("totals").is_none());
    // The page is drawn anew from the draft, with every row open.
    s.wait(&rows(7), "the total did not come back");
    s.click(".canvas .pr-iv-fold");
    s.wait(&rows(5), "the row did not fold again");
    s.shot("33-pivot-folded");
    assert_eq!(s.eval("JSON.stringify(window.refused)"), "[]");
    assert!(s.page.exceptions.is_empty(), "the Studio threw: {:#?}", s.page.exceptions);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A level goes in the Drill down well; in Preview a click on a value opens it, its trail and its chip lead back, and the
/// draft is as it was.
#[test]
fn a_visual_drills_down_in_preview() {
    let Some(exe) = cdp::find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let tmp = std::env::temp_dir().join(format!("prc-studio-drill-{}", std::process::id()));
    let chrome = cdp::Chrome::launch(&exe).unwrap_or_else(|e| panic!("{e}"));
    let page = chrome.new_page().unwrap_or_else(|e| panic!("{e}"));
    let (mut s, _server) = open(&tmp, page);
    s.wait("!!document.querySelector('.canvas [data-visual=\"v-bar\"] svg')", "the canvas did not draw");
    s.eval(&format!("document.querySelector({:?}).scrollIntoView({{ block: 'center' }}); true", card("v-bar")));
    s.click(&card("v-bar"));
    s.wait("!!document.querySelector('.fmt[data-visual=\"v-bar\"] [data-well=drill] select')", "there is no well for the levels");
    s.eval("(() => { const e = document.querySelector('.fmt [data-change=drill]'); e.value = 'month'; e.dispatchEvent(new Event('change', { bubbles: true })); return true; })()");
    let drilled = s.kept("v-bar", "the level was not kept", |v| v["drill"] == json!(["month"]));
    s.wait("!!document.querySelector('.fmt .chip[data-from=\"drill:0\"]')", "the level has no chip");
    let trail = format!("document.querySelector('{} > .pr-insight-trail')?.textContent", card("v-bar"));
    s.wait(&format!("{trail} === 'Channel›Month'"), "the card does not say its levels");
    s.shot("30-drill-well");

    s.click("[data-mode=preview]");
    let marks = |n: usize| format!("document.querySelectorAll('.canvas [data-visual=\"v-bar\"] rect.pr-iv-mark').length === {n}");
    s.wait(&marks(3), "Preview did not draw");
    std::thread::sleep(Duration::from_millis(1500));
    s.click(&format!("{} rect.pr-iv-mark[data-key=\"Web\"]", card("v-bar")));
    s.wait(&format!("{trail} === 'Channel: Web›Month' && {}", marks(6)), "the level below did not open");
    assert_eq!(s.eval("[...document.querySelectorAll('.canvas .pr-insight-chip')].map((c) => c.textContent).join()"), "Channel = Web×");
    s.shot("31-drilled");
    s.click(&format!("{} > .pr-insight-trail button", card("v-bar")));
    s.wait(&format!("{trail} === 'Channel›Month' && {}", marks(3)), "the trail did not lead back");
    std::thread::sleep(Duration::from_millis(1200));
    s.click(&format!("{} rect.pr-iv-mark[data-key=\"Retail\"]", card("v-bar")));
    s.wait(&marks(6), "it did not go down again");
    s.click(".canvas .pr-insight-chip button");
    s.wait(&format!("{} && !document.querySelector('.canvas .pr-insight-chip')", marks(3)), "the chip did not lead back");
    s.click("[data-mode=design]");
    s.wait(&marks(3), "Design did not come back");
    assert_eq!(s.kept("v-bar", "", |_| true), drilled, "the draft is as it was");
    assert_eq!(s.eval("JSON.stringify(window.refused)"), "[]");
    assert!(s.page.exceptions.is_empty(), "the Studio threw: {:#?}", s.page.exceptions);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The Design step's cards in the order they are used (operator, 2026-12-24): a query and its fields, the wells they go to,
/// the kind that draws them. Then the same visual changed from its cards, and the next one started.
#[test]
fn a_visual_is_made_and_changed_card_by_card() {
    let Some(exe) = cdp::find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let tmp = std::env::temp_dir().join(format!("prc-studio-cards-{}", std::process::id()));
    let chrome = cdp::Chrome::launch(&exe).unwrap_or_else(|e| panic!("{e}"));
    let page = chrome.new_page().unwrap_or_else(|e| panic!("{e}"));
    let (mut s, _server) = open(&tmp, page);
    s.wait("!!document.querySelector('.canvas [data-visual=\"v-donut\"] svg')", "the canvas did not draw");
    s.shot("10-opened");
    // The cards from left to right, then the insight, none over another.
    let at: Vec<[f64; 4]> = ["[data-card=data]", "[data-card=wells]", "[data-card=visuals]", ".stage"].iter().map(|c| s.rect(c)).collect();
    assert!(at.windows(2).all(|w| w[0][0] + w[0][2] <= w[1][0]) && at.iter().all(|r| r[2] > 150.0), "{at:?}");
    assert_eq!(s.eval("document.documentElement.scrollWidth <= innerWidth"), true);

    // 1 and 2: a query, and of it a dimension and a measure. Nothing is written until the kind is chosen.
    let chips = "JSON.stringify([...document.querySelectorAll('.fmt .chip')].map((c) => [c.dataset.from, c.dataset.field]))";
    let has = |want: Value| format!("{chips} === {:?}", want.to_string());
    let before = std::fs::read_to_string(&s.draft).unwrap();
    s.click(".query[data-query=\"q-ledger-pg\"]");
    s.click(".fld[data-field=\"month\"]");
    s.wait(&has(json!([["dim", "month"]])), "the dimension is not in its well");
    s.click(".fld[data-field=\"revenue\"]");
    s.wait(&has(json!([["dim", "month"], ["measure", "revenue"]])), "the measure is not in its well");
    assert_eq!(s.eval("[...document.querySelectorAll('.fld.on')].map((f) => f.dataset.field).join()"), "month,revenue");
    s.wait("document.querySelector('.tile .best')?.closest('.tile').dataset.kind === 'line'", "a line is not said to suit them");
    assert_eq!(s.eval("document.querySelector('.tile[data-kind=heatmap]').className"), "tile kind no");
    s.shot("11-fields-chosen");
    s.click(".tile[data-kind=\"heatmap\"]");
    s.wait("document.querySelector('#app .status').textContent.includes('Add 1 dimension')", "it does not say what a heatmap needs");
    assert_eq!(std::fs::read_to_string(&s.draft).unwrap(), before, "nothing is written yet");
    // 3: its kind.
    s.click(".tile[data-kind=\"line\"]");
    let id = "[...document.querySelectorAll('.canvas .selected')].map((c) => c.dataset.visual).join()";
    s.wait(&format!("{id}.startsWith('v-line-')"), "the new visual does not come up selected");
    let new = s.eval(id).as_str().unwrap().to_string();
    s.kept(&new, "the line was not added", |v| v["type"] == "line" && v["query"] == "q-ledger-pg" && v["dim"] == "month" && v["measure"] == "revenue");
    // It went to the first free place, below what the window shows: the page scrolls to it.
    s.wait("(() => { const r = document.querySelector('.canvas .selected').getBoundingClientRect(), h = document.querySelector('.stage').getBoundingClientRect(); return r.top >= h.top && r.bottom <= h.bottom + 1; })()", "the new visual is not on the screen");

    // The same cards now change it: a second dimension by a click, a measure dragged to its well, its kind, a chip out.
    s.click(".fld[data-field=\"channel\"]");
    s.kept(&new, "the click did not add the dimension", |v| v["dim2"] == "channel");
    s.eval("(() => { const d = new DataTransfer(); const go = (e, type) => e.dispatchEvent(new DragEvent(type, { dataTransfer: d, bubbles: true, cancelable: true })); const well = () => document.querySelector('.well[data-well=measures]'); const f = document.querySelector('.fld[data-field=margin]'); go(f, 'dragstart'); go(well(), 'dragover'); go(well(), 'drop'); go(f, 'dragend'); return true; })()");
    s.kept(&new, "the drag did not add the measure", |v| v["measure2"] == "margin");
    s.click(".tile[data-kind=\"bar3d\"]");
    s.kept(&new, "the tile did not change its kind", |v| v["type"] == "bar3d" && v["dim2"] == "channel");
    s.wait("document.querySelector('.tile.on')?.dataset.kind === 'bar3d' && !!document.querySelector('.fmt .role.no')", "the margin 3D columns do not draw is not said");
    s.shot("12-changed");
    s.click(".chip[data-field=\"channel\"] [data-change=\"remove\"]");
    s.kept(&new, "a kind that lost a field it needs did not give way to the one that suits the rest", |v| v["type"] == "line" && v.get("dim2").is_none());
    s.wait(&has(json!([["dim", "month"], ["measure", "revenue"], ["measure2", "margin"]])), "the chip did not go");
    // The keyboard on a chip's button takes the field out, not the visual.
    s.eval("document.querySelector('.chip[data-field=margin] [data-change=up]').focus(); true");
    s.page.call("Input.dispatchKeyEvent", json!({"type": "rawKeyDown", "key": "Delete", "code": "Delete", "windowsVirtualKeyCode": 46})).unwrap();
    s.kept(&new, "Delete on a chip did not take its field out", |v| v["id"] == new.as_str() && v.get("measure2").is_none());

    // The Styles tab is the selected visual's; its style goes on every other with one button.
    s.click("[data-itab=\"style\"]");
    s.wait("document.querySelector('.pane.style:not([hidden]) .of b')?.textContent.includes('Revenue')", "the tab does not say whose style it is");
    s.click(".pane.style [data-value=\"neon\"]");
    s.kept(&new, "the theme was not kept", |v| v["style"]["theme"] == "neon");
    s.shot("13-styles");
    s.click(".pane.style [data-look=\"every\"]");
    s.kept("v-tree", "the style did not go on a visual of another page", |v| v["style"]["theme"] == "neon");

    // The strip after the page starts the next one: none selected, no field chosen, and one click still starts a visual.
    s.click("[data-action=\"new-visual\"]");
    s.wait(&format!("document.querySelectorAll('.canvas .selected').length === 0 && {}", has(json!([]))), "the cards still hold the last one");
    assert!(s.eval("document.querySelector('.pane.style').textContent").as_str().unwrap().contains("Select a visual"));
    s.click("[data-itab=\"visual\"]");
    s.click(".tile[data-kind=\"donut\"]");
    s.wait(&format!("{id}.startsWith('v-donut-')"), "a kind alone did not start a visual");
    // Another query chosen with one selected: a new visual on it, and the one selected keeps its own.
    s.click(".query[data-query=\"q-sales-all-sources\"]");
    s.wait("document.querySelectorAll('.canvas .selected').length === 0 && document.querySelector('#app .status').textContent.startsWith('A new visual on')", "it is not said that this is a new visual");

    // The Page panel: the insight's themes and this page's settings, whole on the screen; Escape closes it.
    s.click("[data-tool=\"page\"]");
    s.wait("!!document.querySelector('#page-pop:not([hidden]) [data-pp=page_name]')", "no settings of the page");
    let r = s.rect("#page-pop");
    assert!(r[0] >= 0.0 && r[0] + r[2] <= 1500.0 && r[1] + r[3] <= 1000.0, "{r:?}");
    s.shot("14-page");
    s.page.call("Input.dispatchKeyEvent", json!({"type": "rawKeyDown", "key": "Escape", "code": "Escape", "windowsVirtualKeyCode": 27})).unwrap();
    s.wait("document.querySelector('#page-pop').hidden", "Escape did not close it");

    // A card folds to a strip and opens again; one button hides them all, and the page remembers it.
    s.click("[data-card=wells] .fold");
    s.wait("document.querySelector('[data-card=wells]').getBoundingClientRect().width < 50", "it did not fold");
    s.shot("15-folded");
    s.click("[data-card=wells] .fold");
    s.wait("document.querySelector('[data-card=wells]').getBoundingClientRect().width > 150", "it did not open again");
    s.click("[data-toggle=\"all\"]");
    let folded = "[...document.querySelectorAll('.card')].every((c) => c.getBoundingClientRect().width < 50)";
    s.wait(folded, "the cards were not hidden");
    assert_eq!(s.eval("document.querySelector('[data-toggle=all]').textContent"), "Show panels");
    // The mark goes with the page: what is waited for is the new page's, not the old one's while it is still there.
    s.eval("window.before = true; location.reload(); true");
    s.page.wait_through_navigation(&format!("!window.before && !!document.querySelector('.canvas [data-visual=\"v-donut\"] svg') && {folded}"), 10).unwrap_or_else(|e| panic!("it was not remembered: {e}"));
    s.click("[data-toggle=\"all\"]");
    // A narrow window stacks them, each open and none cut at the side.
    for (width, name) in [(1100, "16-narrow"), (700, "17-stacked")] {
        s.page.resize(width, 900).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(s.eval("document.documentElement.scrollWidth <= innerWidth && [...document.querySelectorAll('.card .pane:not([hidden])')].every((p) => p.scrollWidth <= p.clientWidth + 1)"), true, "{width} px");
        s.shot(name);
    }
    assert_eq!(s.eval("window.refused.join('\\n')"), "", "the page's own policy refused something");
    drop(s);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn themes_controls_places_and_movement_work_as_a_developer_uses_them() {
    let Some(exe) = cdp::find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let started = Instant::now();
    let tmp = std::env::temp_dir().join(format!("prc-studio-look-{}", std::process::id()));
    let chrome = cdp::Chrome::launch(&exe).unwrap_or_else(|e| panic!("{e}"));
    let page = chrome.new_page().unwrap_or_else(|e| panic!("{e}"));
    let (mut s, _server) = open(&tmp, page);
    s.wait("!!document.querySelector('.canvas [data-visual=\"v-donut\"] svg')", "the canvas did not draw");
    s.shot("00-before");

    // The second set draws too, every mark in the page, and a new one is added from its tile (M15).
    s.wait("document.querySelectorAll('.canvas [data-visual=\"v-heat\"] svg rect.pr-iv-mark').length === 22", "the heatmap did not draw");
    s.wait("document.querySelectorAll('.canvas [data-visual=\"v-3d\"] svg g.pr-iv-mark').length === 18", "the 3D columns did not draw");
    s.eval(&format!("document.querySelector({:?}).scrollIntoView({{ block: 'center' }}); true", card("v-3d")));
    s.shot("00-heatmap-3d");
    // Dragged on the chart it turns, and its card stays; it opens at the angle it was left at, one undo.
    let deep = format!("{} svg.pr-iv-bar3d", card("v-3d"));
    let picture = format!("document.querySelector({deep:?}).outerHTML");
    let (opened, was) = (s.eval(&picture), s.kept("v-3d", "the 3D columns", |_| true));
    let r = s.rect(&deep);
    let middle = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    s.drag(middle, (120.0, 30.0));
    let v = s.kept("v-3d", "the angle was not kept", |v| v["view"]["turn"].is_number());
    assert!(v["view"]["turn"].as_f64().unwrap() > 0.0 && v["view"]["tilt"].as_f64().unwrap() > 28.0, "{v}");
    assert_eq!(v["layout"], was["layout"], "the card did not move");
    s.wait("document.querySelector('.pane.visuals .fmt[data-visual=\"v-3d\"] [data-change=\"turn\"]')?.value > 0", "the Visual tab does not say the angle");
    s.wait(&format!("{picture} !== {opened}"), "it did not turn");
    s.shot("00-turned");
    s.eval("document.activeElement.blur(); true");
    s.page.call("Input.dispatchKeyEvent", json!({"type": "rawKeyDown", "key": "z", "code": "KeyZ", "windowsVirtualKeyCode": 90, "modifiers": 4})).unwrap();
    s.kept("v-3d", "undo did not turn it back", |v| v["view"].is_null());
    s.wait(&format!("document.querySelector({deep:?}) && {picture} === {opened}"), "it is not back where it was");
    // In Preview it turns as a reader turns it, and the draft is left alone.
    s.click("[data-mode=\"preview\"]");
    s.wait(&format!("{}?.dataset.turns === 'keys' && !!document.querySelector({deep:?})", format!("document.querySelector('{} .pr-insight-body')", card("v-3d"))), "Preview did not draw it");
    std::thread::sleep(Duration::from_millis(1500));
    s.eval(&format!("document.querySelector({deep:?}).scrollIntoView({{ block: 'center' }}); true"));
    let before = s.eval(&picture);
    let r = s.rect(&deep);
    // A busy computer runs its timers late: the click after the drag is heard all the same (BUG-049).
    s.eval("window.soon = window.setTimeout; window.setTimeout = (f, ms, ...a) => window.soon(f, ms || 3000, ...a); true");
    s.drag((r[0] + r[2] / 2.0, r[1] + r[3] / 2.0), (-150.0, 0.0));
    s.wait(&format!("{picture} !== {before}"), "it does not turn in Preview");
    assert_eq!(s.eval("document.querySelectorAll('.canvas .pr-insight-chip').length"), 0, "a drag selects nothing");
    s.shot("00-turned-preview");
    s.click("[data-mode=\"design\"]");
    s.wait(&format!("!document.querySelector('.canvas .pr-insight-filters') && !!document.querySelector({deep:?})"), "Design did not come back");
    s.eval("window.setTimeout = window.soon; true");
    s.kept("v-3d", "Preview changed the draft", |v| v["view"].is_null());
    s.click(".pgs [data-page=\"regions\"]");
    s.wait("document.querySelectorAll('.canvas [data-visual=\"v-tree\"] svg rect.pr-iv-mark').length === 3", "the treemap did not draw");
    s.wait("document.querySelectorAll('.canvas [data-visual=\"v-scatter\"] svg circle.pr-iv-mark').length === 3", "the scatter did not draw");
    s.eval(&format!("document.querySelector({:?}).scrollIntoView({{ block: 'center' }}); true", card("v-tree")));
    s.shot("00-treemap-scatter");
    s.click(".pgs [data-page=\"overview\"]");
    s.wait("!!document.querySelector('.canvas [data-visual=\"v-donut\"] svg')", "the first page did not come back");
    s.click("[data-action=\"new-visual\"]");
    s.click(".tile[data-kind=\"treemap\"]");
    s.kept("v-treemap", "the treemap was not added", |v| v["type"] == "treemap" && v["dim"].is_string() && v["measure"].is_string());
    s.wait("document.querySelectorAll('.canvas .selected[data-visual=\"v-treemap\"] svg rect.pr-iv-mark').length === 6", "the new treemap did not draw");
    s.shot("00-treemap-added");
    // The same fields as words, then as the words of a text: both are drawn, and one undo takes the setting back.
    s.click(".tile[data-kind=\"cloud\"]");
    s.wait("document.querySelectorAll('.canvas .selected[data-visual=\"v-treemap\"] svg text.pr-iv-word[data-key]').length === 6", "the word cloud did not draw");
    s.shot("00-word-cloud");
    s.click(".fmt [data-change=\"split\"]");
    s.kept("v-treemap", "the words of the text were not asked for", |v| v["type"] == "cloud" && v["split"] == true);
    s.wait("document.querySelectorAll('.canvas .selected[data-visual=\"v-treemap\"] svg text.pr-iv-word:not([data-key])').length === 6", "the words of the text did not draw");
    // As a text: it is written from the data at once, a field goes in where the caret was, and the sentence written is filled in.
    s.click(".tile[data-kind=\"narrative\"]");
    let said = "(document.querySelector('.canvas .selected[data-visual=\"v-treemap\"] .pr-iv-text')?.textContent || '')";
    s.wait(&format!("{said}.length > 40 && !{said}.includes('[')"), "no text was written from the data");
    s.shot("00-narrative");
    s.eval("(() => { const e = document.querySelector('.fmt textarea[data-change=text]'); e.value = 'In all: '; e.selectionStart = e.selectionEnd = 8; const i = document.querySelector('.fmt [data-insert]'); i.value = '[revenue]'; i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()");
    s.kept("v-treemap", "the field was not put in the text", |v| v["type"] == "narrative" && v["text"] == "In all: [revenue]");
    s.wait(&format!("/^In all: \\D*\\d/.test({said}.trim())"), "the sentence was not filled in");
    // As a map: the world, which knows one of its months by a country's code; a file with a region for each makes a map of the insight's own.
    let map = |css: &str| format!(".canvas .selected[data-visual=\"v-treemap\"] {css}");
    s.click(".tile[data-kind=\"cloud\"]");
    s.wait(&format!("document.querySelectorAll({:?}).length === 6", map("svg text.pr-iv-word")), "the word cloud did not come back");
    let words = s.eval("JSON.stringify([...document.querySelectorAll('.canvas .selected[data-visual=\"v-treemap\"] svg text.pr-iv-word')].map((e) => e.textContent.replace(e.querySelector('title')?.textContent || '', '')))");
    let words: Vec<String> = serde_json::from_str(words.as_str().unwrap()).unwrap();
    s.click(".tile[data-kind=\"map\"]");
    s.wait(&format!("document.querySelectorAll({:?}).length === 1 && [...document.querySelectorAll({:?})].some((e) => e.textContent === '+5')", map("svg path.pr-iv-mark[data-key]"), map("svg text")), "the world did not draw");
    let features: Vec<Value> = words.iter().enumerate().map(|(i, w)| { let (x, y) = ((i % 3) as f64, (i / 3) as f64); json!({"type": "Feature", "properties": {"name": w}, "geometry": {"type": "Polygon", "coordinates": [[[x, y], [x + 1.0, y], [x + 1.0, y + 1.0], [x, y + 1.0], [x, y]]]}}) }).collect();
    let file = json!({"type": "FeatureCollection", "features": features}).to_string();
    s.eval(&format!("(() => {{ const e = document.querySelector('.fmt [data-map-file]'); const d = new DataTransfer(); d.items.add(new File([{}], 'Our areas.geojson')); e.files = d.files; e.dispatchEvent(new Event('change', {{ bubbles: true }})); return true; }})()", json!(file)));
    s.kept("v-treemap", "the file made no map", |v| v["type"] == "map" && v["map"] == "Our areas");
    s.wait(&format!("document.querySelectorAll({:?}).length === {}", map("svg path.pr-iv-mark[data-key]"), words.len()), "the map did not draw");
    s.wait("document.querySelector('.fmt [data-change=\"map\"]')?.value === 'Our areas'", "the settings do not say which map it is");
    s.shot("00-map");
    s.eval("(() => { const e = document.querySelector('.fmt [data-change=map]'); e.value = 'BR'; e.dispatchEvent(new Event('change', { bubbles: true })); return true; })()");
    s.kept("v-treemap", "another map was not chosen", |v| v["map"] == "BR");
    s.eval("document.activeElement.blur(); true");
    s.page.call("Input.dispatchKeyEvent", json!({"type": "rawKeyDown", "key": "Delete", "code": "Delete", "windowsVirtualKeyCode": 46})).unwrap();
    s.wait("!document.querySelector('.canvas [data-visual=\"v-treemap\"]')", "Delete did not remove it");

    // Two changes at once, the second before the first is written: both are kept (BUG-019).
    s.click(&card("v-line"));
    s.wait("!!document.querySelector('.fmt[data-visual=\"v-line\"] [data-change=\"title\"]')", "the Visual tab does not show the line");
    s.eval("(() => { const e = document.querySelector('.fmt [data-change=title]'); e.value = 'Both at once'; e.dispatchEvent(new Event('change', { bubbles: true })); document.querySelector('.fld[data-field=channel]').click(); return true; })()");
    s.kept("v-line", "the second change was not kept", |v| v["dim2"] == "channel");
    std::thread::sleep(Duration::from_millis(400));
    s.kept("v-line", "the second change put the first back", |v| v["title"] == "Both at once" && v["dim2"] == "channel");

    // Two visuals, one click: both wear the theme, in the draft and on the page.
    s.click(&card("v-bar"));
    s.eval(&format!("document.querySelector({:?}).scrollIntoView({{ block: 'center' }}); true", card("v-donut")));
    let r = s.rect(&card("v-donut"));
    s.mouse("mousePressed", (r[0] + 30.0, r[1] + 20.0), 8);
    s.mouse("mouseReleased", (r[0] + 30.0, r[1] + 20.0), 8);
    s.wait("document.querySelectorAll('.canvas .selected').length === 2", "Shift+click did not add the second visual");
    s.click("[data-itab=\"style\"]");
    s.click(".pane.style [data-value=\"neon\"]");
    for id in ["v-bar", "v-donut"] {
        s.kept(id, "the theme was not kept", |v| v["style"] == json!({"theme": "neon"}));
        s.wait(&format!("!!document.querySelector('.canvas [data-visual=\"{id}\"] svg defs filter')"), "the marks do not glow");
        assert_eq!(s.css(id, "border-radius"), "12px");
        assert!(s.css(id, "box-shadow").contains("76, 201, 240"), "{}", s.css(id, "box-shadow"));
    }
    s.shot("01-two-visuals");

    // No panel has the browser put it together again whenever the page moves (BUG-058).
    assert_eq!(
        s.eval("[document.querySelectorAll('.glass').length > 3, [...document.querySelectorAll('.glass')].filter((g) => getComputedStyle(g).backdropFilter !== 'none').length]"),
        json!([true, 0]),
        "a panel of the Studio blurs what is behind it"
    );

    // The insight's theme dresses the others, and its page moves behind them.
    s.eval("document.querySelector('.device').dispatchEvent(new MouseEvent('click', { bubbles: true })); true");
    s.page.click_at("(() => { const b = document.querySelector('.canvas').getBoundingClientRect(); return { x: b.x + 2, y: b.y + 2, width: 4, height: 4 }; })()").unwrap();
    s.wait("document.querySelectorAll('.canvas .selected').length === 0", "a click on the page selected nothing");
    s.click("[data-tool=\"page\"]");
    for (name, _) in BUILT_IN {
        s.click(&format!(".page-look [data-value={name:?}]"));
        s.kept("theme", "the insight's theme was not kept", |t| t["look"] == *name);
        s.wait("!document.querySelector('.canvas .pr-insight-busy')", "still asking");
        s.shot(&format!("02-{name}"));
    }
    s.click(".page-look [data-value=\"glass\"]");
    s.kept("theme", "glass", |t| t["look"] == "glass");
    s.wait("!!document.querySelector('.canvas .pr-insight-page > .pr-bd-aurora')", "no aurora behind the page");
    assert_eq!(s.css("v-table", "backdrop-filter"), "blur(16px)");
    assert_eq!(s.css("v-bar", "border-radius"), "12px", "the one with a theme of its own keeps it");

    // Passing stars: as many as asked, each with its own speed, all to the right, set through the page's strict CSP.
    let pick_stars = |what: &str, v: &str| format!("(() => {{ const e = document.querySelector('.page-look [data-look=\"{what}\"]'); e.value = '{v}'; e.dispatchEvent(new Event('change', {{ bubbles: true }})); return true; }})()");
    s.eval(&pick_stars("canvas.anim", "stars"));
    s.wait("document.querySelectorAll('.canvas .pr-insight-page > .pr-bd-stars i').length === 60", "no stars behind the page");
    s.eval(&pick_stars("canvas.stars", "100"));
    s.wait("document.querySelectorAll('.canvas .pr-insight-page > .pr-bd-stars i').length === 100", "the number of stars did not change");
    s.eval(&pick_stars("canvas.speed", "2"));
    s.kept("theme", "the stars were not kept", |t| t["canvas"]["anim"] == "stars" && t["canvas"]["stars"] == 100 && t["canvas"]["seconds"] == 12.0);
    s.wait("getComputedStyle(document.querySelector('.canvas .pr-insight-page > .pr-bd-stars')).getPropertyValue('--pr-turn') === '12s'", "they are not faster");
    let flight = "(() => { const e = [...document.querySelectorAll('.canvas .pr-insight-page > .pr-bd-stars i')]; const turns = new Set(e.map((i) => getComputedStyle(i).animationDuration)); const place = (i, at) => { const a = i.getAnimations()[0]; a.pause(); const c = a.effect.getComputedTiming(); a.currentTime = c.delay + c.duration * (3 + at); return i.getBoundingClientRect().left; }; const right = e.every((i) => place(i, 0.2) < place(i, 0.7)); e.forEach((i) => i.getAnimations()[0].play()); const wide = e.map((i) => parseFloat(getComputedStyle(i, '::before').width)); return [turns.size, right, Math.max(...wide) / Math.min(...wide) <= 4.01, document.querySelectorAll('.canvas .pr-bd-stars b').length]; })()";
    assert_eq!(s.eval(flight), json!([100, true, true, 2]), "speeds, to the right, at most four times a dot, comets");
    s.shot("02-stars");

    // A vector image behind the page (spec 117 M11): a pattern, then a file, cleaned, that the browser does draw.
    let drawn = "(async () => { const url = getComputedStyle(document.querySelector('.canvas .pr-insight-page')).backgroundImage.match(/url\\(\"(data:image\\/svg.*?)\"\\)/); if (!url) return 'no image'; const i = new Image(); i.src = url[1]; await i.decode().catch(() => {}); return `${i.naturalWidth}x${i.naturalHeight}`; })()";
    let pick = |what: &str, v: &str| format!("(() => {{ const e = document.querySelector('.page-look select[data-look=\"{what}\"]'); e.value = '{v}'; e.dispatchEvent(new Event('change', {{ bubbles: true }})); return true; }})()");
    for (name, size) in [("contours", "1200x800"), ("blueprint", "120x120"), ("isometric", "104x60")] {
        s.eval(&pick("canvas.picture", name));
        s.kept("theme", "the pattern was not kept", |t| t["canvas"]["kind"] == "image" && t["canvas"]["image"]["name"] == format!("{name}.svg"));
        s.wait("!!document.querySelector('.page-look select[data-look=\"canvas.fit\"]')", "no fit to choose");
        // Kept first, drawn after: the page is asked until it shows this picture.
        s.wait(&format!("{drawn}.then((size) => size === '{size}')"), &format!("{name} is not drawn at {size}"));
        s.shot(&format!("02-picture-{name}"));
    }
    s.eval("(() => { const t = new DataTransfer(); t.items.add(new File(['<svg viewBox=\"0 0 40 30\" onload=\"window.bad = 1\"><script>window.bad = 1</script><image href=\"https://x.test/a.png\"/><text x=\"1\" y=\"20\" fill=\"#4cc9f0\">é &amp; 100%</text></svg>'], 'mine.svg', { type: 'image/svg+xml' })); const e = document.querySelector('.page-look [data-act=\"import-svg\"]'); e.files = t.files; e.dispatchEvent(new Event('change', { bubbles: true })); return true; })()");
    let kept = s.kept("theme", "the file was not kept", |t| t["canvas"]["image"]["name"] == "mine.svg")["canvas"]["image"].clone();
    assert_eq!(kept["svg"], "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"40\" height=\"30\" viewBox=\"0 0 40 30\"><text x=\"1\" y=\"20\" fill=\"#4cc9f0\">é &amp; 100%</text></svg>");
    s.wait("(document.querySelector('#app .status') || {}).textContent.includes('without 3 parts')", "it does not say what it took out");
    assert_eq!((s.eval(drawn), s.eval("typeof window.bad")), (json!("40x30"), json!("undefined")));
    s.eval(&pick("canvas.fit", "tile"));
    s.wait("getComputedStyle(document.querySelector('.canvas .pr-insight-page')).backgroundRepeat.startsWith('repeat')", "it is not repeated");
    s.shot("02-picture-mine");
    s.click(".page-look [data-value=\"glass\"]");
    s.wait("!!document.querySelector('.canvas .pr-insight-page > .pr-bd-aurora')", "the theme's own page did not come back");

    // A slider shows while it moves, and is written when it is let go. The Page panel lies over the insight until it is closed.
    s.click("[data-tool=\"page\"]");
    s.wait("document.querySelector('#page-pop').hidden", "the button did not close the panel");
    s.click(&card("v-table"));
    s.eval("document.querySelectorAll('.pane.style details').forEach((d) => { d.open = true; }); true");
    let slide = |what: &str, v: &str, ev: &str| format!("(() => {{ const e = document.querySelector('.pane.style input[data-look=\"{what}\"]'); e.value = '{v}'; e.dispatchEvent(new Event('{ev}', {{ bubbles: true }})); return true; }})()");
    s.eval(&slide("radius", "36", "input"));
    s.wait("getComputedStyle(document.querySelector('.canvas [data-visual=\"v-table\"]')).borderRadius === '36px'", "the slider does not show as it moves");
    s.kept("v-table", "nothing is written yet", |v| v.get("style").is_none());
    s.eval(&slide("radius", "36", "change"));
    s.kept("v-table", "the slider was not kept", |v| v["style"] == json!({"radius": 36.0}));
    s.wait("[...document.querySelectorAll('.pane.style details')].every((d) => d.open)", "the folds closed");
    s.shot("03-style-tab");

    // On the grid: dragged down three rows, then made a column narrower by its corner.
    let before = s.kept("v-table", "the table", |_| true)["layout"]["desktop"].clone();
    let r = s.rect(&card("v-table"));
    let cell = s.eval("(() => { const p = document.querySelector('.canvas .pr-insight-page'); return (p.clientWidth + 4) / 12; })()").as_f64().unwrap();
    s.drag((r[0] + 60.0, r[1] + 14.0), (-cell * 2.0, 0.0));
    let x = before["x"].as_u64().unwrap() - 2;
    s.kept("v-table", "the drag did not move it", |v| v["layout"]["desktop"]["x"] == x);
    s.wait("!!document.querySelector('.canvas .selected > .rsz')", "no corner to resize by");
    let r = s.rect(&format!("{} > .rsz", card("v-table")));
    s.drag((r[0] + 9.0, r[1] + 9.0), (-cell, 76.0));
    s.kept("v-table", "the corner did not resize it", |v| v["layout"]["desktop"]["w"] == before["w"].as_u64().unwrap() - 1 && v["layout"]["desktop"]["h"] == before["h"].as_u64().unwrap() + 1);

    // Off the grid it stays where it was, and goes to the pixel.
    s.wait("!document.querySelector('.canvas .moving')", "still dragging");
    let was = s.rect(&card("v-table"));
    s.click(".pane.style input[data-place=\"free\"]");
    s.kept("v-table", "not off the grid", |v| v["free"]["desktop"]["w"].is_number());
    s.wait("getComputedStyle(document.querySelector('.canvas [data-visual=\"v-table\"]')).position === 'absolute'", "not placed freely");
    s.eval(&format!("document.querySelector({:?}).scrollIntoView({{ block: 'center' }}); true", card("v-table")));
    let now = s.rect(&card("v-table"));
    assert!((was[0] - now[0]).abs() < 1.5 && (was[2] - now[2]).abs() < 1.5 && (was[3] - now[3]).abs() < 1.5, "{was:?} then {now:?}");
    let f = s.kept("v-table", "free", |_| true)["free"]["desktop"].clone();
    s.drag((now[0] + 60.0, now[1] + 14.0), (33.0, -47.0));
    s.kept("v-table", "the free drag did not move it", |v| v["free"]["desktop"]["y"].as_f64() == f["y"].as_f64().map(|y| y - 47.0));
    s.shot("04-free");
    s.eval("document.activeElement.blur(); true");
    s.page.call("Input.dispatchKeyEvent", json!({"type": "rawKeyDown", "key": "ArrowDown", "code": "ArrowDown", "windowsVirtualKeyCode": 40})).unwrap();
    s.kept("v-table", "the arrow key did not move it", |v| v["free"]["desktop"]["y"].as_f64() == f["y"].as_f64().map(|y| y - 43.0));
    // Held down against the page's edge, it stops there. A step not yet kept takes no other, so it is held as long as the
    // machine needs to come back past where the drag began.
    let until = Instant::now() + Duration::from_secs(20);
    while s.kept("v-table", "free", |_| true)["free"]["desktop"]["x"].as_f64() > Some(0.0) && Instant::now() < until {
        s.page.call("Input.dispatchKeyEvent", json!({"type": "rawKeyDown", "key": "ArrowLeft", "code": "ArrowLeft", "windowsVirtualKeyCode": 37, "autoRepeat": true})).unwrap();
        std::thread::sleep(Duration::from_millis(40));
    }
    for _ in 0..2 {
        s.page.call("Input.dispatchKeyEvent", json!({"type": "rawKeyDown", "key": "ArrowLeft", "code": "ArrowLeft", "windowsVirtualKeyCode": 37, "autoRepeat": true})).unwrap();
        std::thread::sleep(Duration::from_millis(40));
    }
    let left = s.kept("v-table", "the arrow key did not move it left", |v| v["free"]["desktop"]["x"].as_f64() < f["x"].as_f64())["free"]["desktop"]["x"].as_f64().unwrap();
    assert!(left >= 0.0, "{left}");
    let said = s.eval("(document.querySelector('#app .status') || {}).textContent || ''");
    assert!(said.as_str().unwrap().starts_with("Moved"), "a held key is refused nothing: {said}");

    // ⌘A takes the whole page; a click takes one again.
    s.page.call("Input.dispatchKeyEvent", json!({"type": "rawKeyDown", "key": "a", "code": "KeyA", "windowsVirtualKeyCode": 65, "modifiers": 4})).unwrap();
    s.wait("(() => { const all = document.querySelectorAll('.canvas .pr-insight-card'); return all.length > 5 && [...all].every((c) => c.classList.contains('selected')); })()", "⌘A did not select every visual");
    s.eval(&format!("document.querySelector({:?}).scrollIntoView({{ block: 'center' }}); true", card("v-table")));
    s.click(&card("v-table"));
    s.wait("document.querySelectorAll('.canvas .selected').length === 1", "a click did not take one alone");

    // A theme of its own, in CSS: refused with its line, then saved and worn.
    s.click(".pane.style [data-act=\"new-css\"]");
    let write = |css: &str| format!("(() => {{ const e = document.querySelector('.pane.style [data-css=\"text\"]'); e.value = {css:?}; e.dispatchEvent(new Event('input', {{ bubbles: true }})); return document.querySelector('.css-says').textContent; }})()");
    let bad = s.eval(&write(".visual { position: fixed }"));
    assert!(bad.as_str().unwrap().contains("line 1: position is not a property"), "{bad}");
    s.eval(&write(".visual { background: linear-gradient(90deg, #102030, #203040); border-radius: 27px; animation: zoom 900ms }"));
    s.shot("05-css");
    s.click(".pane.style [data-act=\"save-css\"]");
    s.kept("v-table", "the new theme is not worn", |v| v["style"] == json!({"theme": "my-theme"}));
    s.wait("getComputedStyle(document.querySelector('.canvas [data-visual=\"v-table\"]')).borderRadius === '27px'", "the new theme does not show");

    // Preview: the cards come in, one tilts under the pointer, and the mark's value shows beside it.
    s.click("[data-mode=\"preview\"]");
    s.wait("!!document.querySelector('.canvas .pr-entering')", "no card comes in");
    s.wait("!document.querySelector('.canvas .pr-entering') && !!document.querySelector('.canvas [data-visual=\"v-bar\"] svg rect.pr-iv-mark')", "the cards never settled");
    std::thread::sleep(Duration::from_millis(1000));
    let mark = format!("{} rect.pr-iv-mark", card("v-bar"));
    s.eval(&format!("document.querySelector({mark:?}).scrollIntoView({{ block: 'center' }}); true"));
    let r = s.rect(&mark);
    for dx in [20.0, 24.0] {
        s.page.call("Input.dispatchMouseEvent", json!({"type": "mouseMoved", "x": r[0] + dx, "y": r[1] + r[3] / 2.0, "button": "none", "buttons": 0})).unwrap();
    }
    s.wait("document.querySelector('.canvas [data-visual=\"v-bar\"]').classList.contains('pr-over') && !!document.querySelector('.canvas rect.pr-iv-mark.pr-over')", "the pointer moves nothing");
    let tip = s.eval("(() => { const t = document.querySelector('.pr-insight-tip'); return t.hidden ? '' : t.textContent; })()");
    assert!(tip.as_str().unwrap().contains("24"), "the value beside the pointer: {tip}");
    std::thread::sleep(Duration::from_millis(300));
    assert!(s.css("v-bar", "transform").starts_with("matrix3d"), "neon's card tilts: {}", s.css("v-bar", "transform"));
    s.shot("06-preview-pointer");

    // A hand that trembles on a border does not make the card rise and fall, nor the value beside it blink (BUG-056).
    for (what, side) in [("v-bar", "left"), ("v-bar", "top"), ("mark", "top")] {
        let r = s.rect(&if what == "mark" { mark.clone() } else { card(what) });
        let (x, y, dx, dy) = if side == "left" { (r[0], r[1] + r[3] / 2.0, 1.0, 0.0) } else { (r[0] + r[2] / 2.0, r[1], 0.0, 1.0) };
        let mut to = |s: &mut Studio, by: f64| s.page.call("Input.dispatchMouseEvent", json!({"type": "mouseMoved", "x": x + dx * by, "y": y + dy * by, "button": "none", "buttons": 0})).unwrap();
        to(&mut s, 6.0);
        std::thread::sleep(Duration::from_millis(350));
        s.eval("(() => { globalThis.blinks = 0; const seen = () => [document.querySelector('.canvas [data-visual=\"v-bar\"]').classList.contains('pr-over'), document.querySelectorAll('.canvas .pr-iv-mark.pr-over').length, document.querySelector('.pr-insight-tip').hidden].join(); let was = seen(); globalThis.watch = new MutationObserver(() => { const now = seen(); if (now !== was) globalThis.blinks++; was = now; }); watch.observe(document.body, { subtree: true, attributes: true, attributeFilter: ['class', 'hidden'] }); return true; })()");
        for by in [1.0, -1.0, 2.0, -2.0, 1.0, -1.0, 0.0, -2.0, 1.0, -1.0, 2.0, -1.0] {
            to(&mut s, by);
            std::thread::sleep(Duration::from_millis(15));
        }
        let blinks = s.eval("(() => { watch.disconnect(); return globalThis.blinks; })()").as_f64().unwrap();
        assert!(blinks <= 1.0, "{side} of {what}: {blinks} changes while the pointer trembled on it");
    }

    // Asked to reduce motion, nothing moves; everything still shows.
    s.page.call("Emulation.setEmulatedMedia", json!({"features": [{"name": "prefers-reduced-motion", "value": "reduce"}]})).unwrap();
    let moving = s.eval("(() => { const all = document.getAnimations().filter((a) => a.playState === 'running'); return all.map((a) => a.animationName || a.transitionProperty).join(' '); })()");
    assert_eq!(moving, "", "still moving with reduced motion");
    assert_eq!(s.css("v-bar", "transform"), "none");

    let refused = s.eval("window.refused.join('\\n')");
    assert_eq!(refused, "", "the page's own policy refused something");
    drop(s);
    let _ = std::fs::remove_dir_all(&tmp);
    println!("Studio look in Chrome: {} themes, sliders, places, CSS, entrance, pointer, reduced motion; {:.1} s", BUILT_IN.len(), started.elapsed().as_secs_f64());
}
