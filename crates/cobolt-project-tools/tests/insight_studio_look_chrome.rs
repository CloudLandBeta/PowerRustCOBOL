// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The Studio's Style tab and canvas, in Chrome** (spec 125).
//!
//! The built Studio is served on a copy of `examples/PowerInsights` and driven as a developer drives it: a theme is put
//! on two visuals and then on the insight, a slider shows on the canvas before it is written, a card is dragged and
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
    // A new treemap starts on the default query: revenue by month.
    answers["v-treemap"] = answers["v-line"].clone();
    format!(
        "(() => {{ const A = {answers}; const real = window.fetch; window.refused = []; document.addEventListener('securitypolicyviolation', (e) => window.refused.push(e.violatedDirective + ' ' + e.blockedURI + ' ' + e.sourceFile + ':' + e.lineNumber));
        window.fetch = (path, o) => {{ if (path !== 'api/call') return real(path, o);
          const v = JSON.parse(JSON.parse(o.body).frame).args[0].json['IQ-VISUAL']; const a = A[v] || [['none'], []];
          const text = JSON.stringify({{ 'IA-STATUS': A[v] ? '00' : '20', 'IA-TRUNCATED': 'N', 'IA-MESSAGE': A[v] ? '' : 'Not drawn yet', 'IA-JSON': JSON.stringify({{ columns: a[0], rows: a[1] }}) }});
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

#[test]
fn themes_controls_places_and_movement_work_as_a_developer_uses_them() {
    let Some(exe) = cdp::find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let started = Instant::now();
    let tmp = std::env::temp_dir().join(format!("prc-studio-look-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let proj = tmp.join("PowerInsights");
    copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/PowerInsights"), &proj);
    let host: HostFactory = {
        let dir = proj.clone();
        std::sync::Arc::new(move || Box::new(HeadlessHost::new(&dir, "test")) as Box<dyn cobolt_project_tools::ProjectHost + Send>)
    };
    let project = StudioProject { dir: proj.clone(), name: "PowerInsights".into(), lang: "en".into(), insights: vec![format!("insights/{ID}/insight.cins")] };
    let texts = StudioTexts { not_launched: "Start it from the IDE.".into(), no_data: "No backend.".into() };
    let server = start(&studio_dir().unwrap(), project, texts, host).unwrap();
    let chrome = cdp::Chrome::launch(&exe).unwrap_or_else(|e| panic!("{e}"));
    let mut page = chrome.new_page().unwrap_or_else(|e| panic!("{e}"));
    page.call("Page.enable", json!({})).unwrap();
    page.call("Page.addScriptToEvaluateOnNewDocument", json!({"source": canned()})).unwrap();
    page.resize(1500, 1000).unwrap();
    page.navigate(&server.launch_url(Some(ID)).unwrap()).unwrap();
    let shots = std::env::var_os("PRC_LOOK_SHOTS").map(PathBuf::from);
    let mut s = Studio { page, draft: proj.join("insights").join(ID).join("insight.cins"), shots };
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
    s.wait("document.querySelector('.fmt[data-visual=\"v-3d\"] [data-change=\"turn\"]')?.value > 0", "the Format tab does not say the angle");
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
    s.drag((r[0] + r[2] / 2.0, r[1] + r[3] / 2.0), (-150.0, 0.0));
    s.wait(&format!("{picture} !== {before}"), "it does not turn in Preview");
    assert_eq!(s.eval("document.querySelectorAll('.canvas .pr-insight-chip').length"), 0, "a drag selects nothing");
    s.shot("00-turned-preview");
    s.click("[data-mode=\"design\"]");
    s.wait(&format!("!document.querySelector('.canvas .pr-insight-filters') && !!document.querySelector({deep:?})"), "Design did not come back");
    s.kept("v-3d", "Preview changed the draft", |v| v["view"].is_null());
    s.click(".pgs [data-page=\"regions\"]");
    s.wait("document.querySelectorAll('.canvas [data-visual=\"v-tree\"] svg rect.pr-iv-mark').length === 3", "the treemap did not draw");
    s.wait("document.querySelectorAll('.canvas [data-visual=\"v-scatter\"] svg circle.pr-iv-mark').length === 3", "the scatter did not draw");
    s.eval(&format!("document.querySelector({:?}).scrollIntoView({{ block: 'center' }}); true", card("v-tree")));
    s.shot("00-treemap-scatter");
    s.click(".pgs [data-page=\"overview\"]");
    s.wait("!!document.querySelector('.canvas [data-visual=\"v-donut\"] svg')", "the first page did not come back");
    s.click("[data-ltab=\"visuals\"]");
    s.click(".tile[data-kind=\"treemap\"]");
    s.kept("v-treemap", "the treemap was not added", |v| v["type"] == "treemap" && v["dim"].is_string() && v["measure"].is_string());
    s.wait("document.querySelectorAll('.canvas .selected[data-visual=\"v-treemap\"] svg rect.pr-iv-mark').length === 6", "the new treemap did not draw");
    s.shot("00-treemap-added");
    s.page.call("Input.dispatchKeyEvent", json!({"type": "rawKeyDown", "key": "Delete", "code": "Delete", "windowsVirtualKeyCode": 46})).unwrap();
    s.wait("!document.querySelector('.canvas [data-visual=\"v-treemap\"]')", "Delete did not remove it");

    // Two changes at once, the second before the first is written: both are kept (BUG-019).
    s.click(&card("v-line"));
    s.wait("!!document.querySelector('.fmt[data-visual=\"v-line\"] [data-change=\"bg\"]')", "the Format tab does not show the line");
    s.eval("(() => { const set = (what, v) => { const e = document.querySelector(`.fmt [data-change=\"${what}\"]`); e.value = v; e.dispatchEvent(new Event('change', { bubbles: true })); }; set('title', 'Both at once'); set('bg', '#102030'); return true; })()");
    s.kept("v-line", "the second change was not kept", |v| v["style"]["bg"] == "#102030");
    std::thread::sleep(Duration::from_millis(400));
    s.kept("v-line", "the second change put the first back", |v| v["title"] == "Both at once" && v["style"]["bg"] == "#102030");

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

    // The insight's theme dresses the others, and its page moves behind them.
    s.eval("document.querySelector('.device').dispatchEvent(new MouseEvent('click', { bubbles: true })); true");
    s.page.click_at("(() => { const b = document.querySelector('.canvas').getBoundingClientRect(); return { x: b.x + 2, y: b.y + 2, width: 4, height: 4 }; })()").unwrap();
    s.wait("document.querySelectorAll('.canvas .selected').length === 0", "a click on the page selected nothing");
    for (name, _) in BUILT_IN {
        s.click(&format!(".pane.style [data-value={name:?}]"));
        s.kept("theme", "the insight's theme was not kept", |t| t["look"] == *name);
        s.wait("!document.querySelector('.canvas .pr-insight-busy')", "still asking");
        s.shot(&format!("02-{name}"));
    }
    s.click(".pane.style [data-value=\"glass\"]");
    s.kept("theme", "glass", |t| t["look"] == "glass");
    s.wait("!!document.querySelector('.canvas .pr-insight-page > .pr-bd-aurora')", "no aurora behind the page");
    assert_eq!(s.css("v-table", "backdrop-filter"), "blur(16px)");
    assert_eq!(s.css("v-bar", "border-radius"), "12px", "the one with a theme of its own keeps it");

    // A vector image behind the page (spec 117 M11): a pattern, then a file, cleaned, that the browser does draw.
    let drawn = "(async () => { const url = getComputedStyle(document.querySelector('.canvas .pr-insight-page')).backgroundImage.match(/url\\(\"(data:image\\/svg.*?)\"\\)/); if (!url) return 'no image'; const i = new Image(); i.src = url[1]; await i.decode().catch(() => {}); return `${i.naturalWidth}x${i.naturalHeight}`; })()";
    let pick = |what: &str, v: &str| format!("(() => {{ const e = document.querySelector('.pane.style select[data-look=\"{what}\"]'); e.value = '{v}'; e.dispatchEvent(new Event('change', {{ bubbles: true }})); return true; }})()");
    for (name, size) in [("contours", "1200x800"), ("blueprint", "120x120"), ("isometric", "104x60")] {
        s.eval(&pick("canvas.picture", name));
        s.kept("theme", "the pattern was not kept", |t| t["canvas"]["kind"] == "image" && t["canvas"]["image"]["name"] == format!("{name}.svg"));
        s.wait("!!document.querySelector('.pane.style select[data-look=\"canvas.fit\"]')", "no fit to choose");
        assert_eq!(s.eval(drawn), size, "{name}");
        s.shot(&format!("02-picture-{name}"));
    }
    s.eval("(() => { const t = new DataTransfer(); t.items.add(new File(['<svg viewBox=\"0 0 40 30\" onload=\"window.bad = 1\"><script>window.bad = 1</script><image href=\"https://x.test/a.png\"/><text x=\"1\" y=\"20\" fill=\"#4cc9f0\">é &amp; 100%</text></svg>'], 'mine.svg', { type: 'image/svg+xml' })); const e = document.querySelector('.pane.style [data-act=\"import-svg\"]'); e.files = t.files; e.dispatchEvent(new Event('change', { bubbles: true })); return true; })()");
    let kept = s.kept("theme", "the file was not kept", |t| t["canvas"]["image"]["name"] == "mine.svg")["canvas"]["image"].clone();
    assert_eq!(kept["svg"], "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"40\" height=\"30\" viewBox=\"0 0 40 30\"><text x=\"1\" y=\"20\" fill=\"#4cc9f0\">é &amp; 100%</text></svg>");
    s.wait("(document.querySelector('#app .status') || {}).textContent.includes('without 3 parts')", "it does not say what it took out");
    assert_eq!((s.eval(drawn), s.eval("typeof window.bad")), (json!("40x30"), json!("undefined")));
    s.eval(&pick("canvas.fit", "tile"));
    s.wait("getComputedStyle(document.querySelector('.canvas .pr-insight-page')).backgroundRepeat.startsWith('repeat')", "it is not repeated");
    s.shot("02-picture-mine");
    s.click(".pane.style [data-value=\"glass\"]");
    s.wait("!!document.querySelector('.canvas .pr-insight-page > .pr-bd-aurora')", "the theme's own page did not come back");

    // A slider shows while it moves, and is written when it is let go.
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
    // Held down against the page's edge, it stops there.
    for _ in 0..14 {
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
