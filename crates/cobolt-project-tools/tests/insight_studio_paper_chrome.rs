// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The band designer in Chrome** (spec 117 §12.3, T79).
//!
//! The built Studio is served on a copy of `examples/PowerInsights` and driven as a developer drives it: **Paper** shows a
//! dashboard page as the sheets it prints on; a template adds
//! a paper report page; an element is clicked, dragged to another band, made wider by its corner, nudged with an arrow,
//! removed and brought back; a band is made taller by its edge; an element is dropped from the rail; settings are typed;
//! a page is added from the + menu, renamed and removed; and a page whose rows are its own text shows its sheets in
//! Preview. Each change is looked for in the draft on disk. `PRC_SHOTS` names a folder for pictures of it. With no
//! Chrome on the machine (`CHROME` names one) the test says it was skipped, and why.

#[path = "../../cobolt-web-bundle/tests/support/cdp.rs"]
#[allow(dead_code)]
mod cdp;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::Engine;
use cobolt_project_tools::insight_studio::{start, studio_dir, HostFactory, StudioProject, StudioTexts};
use cobolt_project_tools::HeadlessHost;
use serde_json::{json, Value};

const ID: &str = "sales-performance-2026";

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

struct Studio {
    page: cdp::Page,
    draft: PathBuf,
}

impl Studio {
    fn draft(&self) -> Value {
        serde_json::from_str(&std::fs::read_to_string(&self.draft).unwrap()).unwrap()
    }

    /// The paper of the page `id` in the draft on disk.
    fn paper(&self, id: &str) -> Value {
        self.draft()["pages"].as_array().unwrap().iter().find(|p| p["id"] == id).map(|p| p["paper"].clone()).unwrap_or_default()
    }

    /// The element `id` of page `page`, and the kind of the band it is in.
    fn element(&self, page: &str, id: &str) -> Option<(Value, Value)> {
        let p = self.paper(page);
        let bands = p["bands"].as_array()?.clone();
        bands.iter().find_map(|b| b["elements"].as_array()?.iter().find(|e| e["id"] == id).map(|e| (e.clone(), b["kind"].clone())))
    }

    fn band(&self, page: &str, kind: &str) -> (usize, Value) {
        let p = self.paper(page);
        p["bands"].as_array().unwrap().iter().cloned().enumerate().find(|(_, b)| b["kind"] == kind).unwrap()
    }

    fn until(&mut self, what: &str, ok: impl Fn(&mut Studio) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(15);
        while !ok(self) {
            if Instant::now() > deadline {
                self.shot("failed");
                let status = self.page.eval("document.querySelector('#app .status')?.textContent || ''").unwrap();
                panic!("{what}; status {status}");
            }
            std::thread::sleep(Duration::from_millis(60));
        }
    }

    fn click(&mut self, css: &str) {
        self.page.wait_for(&format!("!!document.querySelector({css:?})"), 10).unwrap_or_else(|e| panic!("{css}: {e}"));
        self.page.eval(&format!("document.querySelector({css:?}).scrollIntoView({{ block: 'nearest', inline: 'nearest' }})")).unwrap();
        self.page.click_at(&format!("(() => {{ const b = document.querySelector({css:?}).getBoundingClientRect(); return {{ x: b.x, y: b.y, width: b.width, height: b.height }}; }})()")).unwrap();
    }

    /// The middle of an element, brought into view.
    fn center(&mut self, css: &str) -> (f64, f64) {
        self.page.eval(&format!("document.querySelector({css:?}).scrollIntoView({{ block: 'nearest', inline: 'nearest' }})")).unwrap();
        self.at(css)
    }

    fn at(&mut self, css: &str) -> (f64, f64) {
        let v = self.page.eval(&format!("(() => {{ const b = document.querySelector({css:?}).getBoundingClientRect(); return JSON.stringify([b.x + b.width / 2, b.y + b.height / 2]); }})()")).unwrap();
        serde_json::from_str(v.as_str().unwrap()).unwrap()
    }

    fn mouse(&mut self, kind: &str, (x, y): (f64, f64), buttons: u32) {
        self.page.call("Input.dispatchMouseEvent", json!({ "type": kind, "x": x, "y": y, "button": "left", "buttons": buttons, "clickCount": 1 })).unwrap();
    }

    fn drag(&mut self, css: &str, (dx, dy): (f64, f64)) {
        let from = self.center(css);
        self.mouse("mousePressed", from, 1);
        for n in 1..=4 {
            let t = f64::from(n) / 4.0;
            self.mouse("mouseMoved", (from.0 + dx * t, from.1 + dy * t), 1);
        }
        self.mouse("mouseReleased", (from.0 + dx, from.1 + dy), 0);
    }

    fn key(&mut self, key: &str, vk: u32, modifiers: u32) {
        for kind in ["rawKeyDown", "keyUp"] {
            self.page.call("Input.dispatchKeyEvent", json!({ "type": kind, "key": key, "windowsVirtualKeyCode": vk, "nativeVirtualKeyCode": vk, "modifiers": modifiers })).unwrap();
        }
    }

    /// A setting changed as a person leaves the field.
    fn set(&mut self, what: &str, value: &str) {
        let css = format!(".fmt-body [data-pp={what}]");
        self.page.wait_for(&format!("!!document.querySelector({css:?})"), 10).unwrap_or_else(|e| panic!("{what}: {e}"));
        self.page.eval(&format!("(() => {{ const e = document.querySelector({css:?}); e.value = {value:?}; e.dispatchEvent(new Event('change', {{ bubbles: true }})); }})()")).unwrap();
    }

    fn shot(&mut self, name: &str) {
        let Ok(dir) = std::env::var("PRC_SHOTS") else { return };
        let r = self.page.call("Page.captureScreenshot", json!({ "format": "png" })).unwrap();
        std::fs::write(Path::new(&dir).join(format!("paper-{name}.png")), base64::engine::general_purpose::STANDARD.decode(r["data"].as_str().unwrap()).unwrap()).unwrap();
    }
}

/// The Studio's changes are answered 0.7 s late: a slow computer.
const LATE: &str = "(() => { const soon = window.fetch; window.fetch = async (path, o) => { const r = await soon(path, o); if (path === 'api/patch') await new Promise((done) => setTimeout(done, 700)); return r; }; return true; })()";

#[test]
fn a_paper_page_is_designed_with_the_mouse_and_the_keyboard() {
    let Some(exe) = cdp::find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let started = Instant::now();
    let tmp = std::env::temp_dir().join(format!("prc-studio-paper-{}", std::process::id()));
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
    page.resize(1500, 950).unwrap();
    // What the page's own policy refuses is a fault of the Studio's markup.
    page.call("Page.addScriptToEvaluateOnNewDocument", json!({ "source": "window.refused = []; document.addEventListener('securitypolicyviolation', (e) => window.refused.push(e.violatedDirective + ' ' + e.blockedURI));" })).unwrap();
    page.navigate(&server.launch_url(Some(ID)).unwrap()).unwrap();
    let mut s = Studio { page, draft: proj.join("insights").join(ID).join("insight.cins") };
    s.until("the canvas did not draw", |s| s.page.eval("!!document.querySelector('.canvas .pr-insight-card')").unwrap() == true);

    // The dashboard page as it prints: its sheets, landscape, in place of its cards; the cards come back as they were.
    let cards = s.page.eval("document.querySelectorAll('.canvas .pr-insight-card').length").unwrap().as_u64().unwrap();
    s.click("button[data-ff=paper]");
    s.until("the dashboard's sheets did not show", |s| s.page.eval("!!document.querySelector('.canvas .pr-insight-sheet svg')").unwrap() == true);
    let seen = s.page.eval("(() => { const r = document.querySelector('.canvas .pr-insight-sheet').getBoundingClientRect(); return JSON.stringify([document.querySelector('.canvas .pr-insight-sheet').textContent.includes('Revenue'), r.width > r.height && r.width > 500 && r.right <= innerWidth, document.querySelector('button[data-ff=paper]').getAttribute('aria-pressed'), document.querySelectorAll('.canvas .pr-insight-card').length]); })()").unwrap();
    assert_eq!(seen, "[true,true,\"true\",1]");
    s.shot("dashboard");
    s.click("button[data-ff=desktop]");
    s.until("the cards did not come back", |s| s.page.eval("document.querySelectorAll('.canvas .pr-insight-card').length").unwrap().as_u64() == Some(cards));

    // A template, from the + menu: the page is added and its bands show, with its elements in the first card.
    s.click("[data-tool=addpage]");
    s.click("[data-addpage=tpl_listing]");
    s.until("the listing's bands did not show", |s| s.page.eval("document.querySelectorAll('.canvas svg.bands [data-band]').length").unwrap().as_u64().unwrap_or(0) >= 4);
    assert!(s.paper("listing")["bands"].as_array().unwrap().len() >= 4);
    assert_eq!(s.page.eval("document.querySelector('.device').dataset.ff").unwrap(), "paper");
    assert_eq!(s.page.eval("document.querySelectorAll('.prail [data-pel]').length > 8").unwrap(), true, "the elements and the rows' fields");
    // Its two cards are named for what they hold, and the visuals' one is put away.
    let heads = s.page.eval("[...document.querySelectorAll('.card')].filter((c) => c.offsetWidth).map((c) => [...c.querySelectorAll('h2')].filter((h) => h.offsetWidth).map((h) => h.textContent).join()).join('|')").unwrap();
    assert_eq!(heads, "Elements|Format");
    s.shot("listing");

    // The first text, dragged from the page header into the detail, then by its corner, then with an arrow.
    let (_, header) = s.band("listing", "pageHeader");
    let title = header["elements"][0]["id"].as_str().unwrap().to_owned();
    let of = format!("svg.bands [data-el=\"{title}\"]");
    let detail = s.band("listing", "detail").0;
    let from = s.center(&of);
    let to = s.at(&format!("svg.bands [data-band=\"{detail}\"] > .area"));
    s.drag(&of, (20.0, to.1 - from.1));
    let id = title.clone();
    s.until("the title did not land in the detail", move |s| s.element("listing", &id).is_some_and(|(_, band)| band == "detail"));
    let (was, _) = s.element("listing", &title).unwrap();
    s.until("it is not selected", |s| s.page.eval("document.querySelectorAll('svg.bands [data-corner]').length").unwrap() == 1);
    s.drag("svg.bands [data-corner]", (-60.0, 0.0));
    let (id, width) = (title.clone(), was["w"].as_f64().unwrap());
    s.until("its corner did not make it narrower", move |s| (s.element("listing", &id).unwrap().0["w"].as_f64().unwrap() - (width - 60.0)).abs() <= 2.0);
    let x = s.element("listing", &title).unwrap().0["x"].as_f64().unwrap();
    s.key("ArrowRight", 39, 0);
    let id = title.clone();
    s.until("the arrow did not move it", move |s| s.element("listing", &id).unwrap().0["x"].as_f64().unwrap() == x + 2.0);
    s.shot("moved");

    // Typed settings; Delete removes it and Ctrl+Z brings it back.
    s.set("text", "Sales by region");
    let id = title.clone();
    s.until("the text did not change", move |s| s.element("listing", &id).unwrap().0["what"]["text"]["text"] == "Sales by region");
    s.page.eval("document.activeElement.blur()").unwrap();
    s.key("Delete", 46, 0);
    let id = title.clone();
    s.until("Delete did not remove it", move |s| s.element("listing", &id).is_none());
    s.key("z", 90, 2);
    let id = title.clone();
    s.until("Ctrl+Z did not bring it back", move |s| s.element("listing", &id).is_some());

    // A band by its edge, and an element dropped from the rail.
    let height = s.band("listing", "detail").1["height"].as_f64().unwrap();
    s.drag(&format!("svg.bands [data-edge=\"{detail}\"]"), (0.0, 40.0));
    s.until("the band's edge did not make it taller", move |s| (s.band("listing", "detail").1["height"].as_f64().unwrap() - (height + 40.0)).abs() <= 1.0);
    let (x, y) = s.center(&format!("svg.bands [data-band=\"{detail}\"] > .area"));
    let count = s.band("listing", "detail").1["elements"].as_array().unwrap().len();
    s.page
        .eval(&format!("(() => {{ const d = new DataTransfer(); document.querySelector('.prail [data-pel=barcode]').dispatchEvent(new DragEvent('dragstart', {{ dataTransfer: d, bubbles: true }})); const at = {{ dataTransfer: d, bubbles: true, cancelable: true, clientX: {x}, clientY: {y} }}; const e = document.elementFromPoint({x}, {y}); e.dispatchEvent(new DragEvent('dragover', at)); e.dispatchEvent(new DragEvent('drop', at)); }})()"))
        .unwrap();
    s.until("the barcode was not dropped", move |s| s.band("listing", "detail").1["elements"].as_array().unwrap().len() == count + 1);
    s.shot("barcode");

    // The answer to a change comes while the next drag is under way: the surface is drawn again under it, and the drag
    // goes on there, from the height that change left.
    s.page.eval("window.soon = window.fetch").unwrap();
    s.page.eval(LATE).unwrap();
    let height = s.band("listing", "detail").1["height"].as_f64().unwrap();
    let edge = format!("svg.bands [data-edge=\"{detail}\"]");
    s.drag(&edge, (0.0, 20.0));
    let from = s.at(&edge);
    s.page.eval("document.querySelector('svg.bands').dataset.old = '1'").unwrap();
    s.mouse("mousePressed", from, 1);
    s.mouse("mouseMoved", (from.0, from.1 + 8.0), 1);
    s.until("the surface was not drawn again", |s| s.page.eval("!document.querySelector('svg.bands').dataset.old").unwrap() == true);
    s.mouse("mouseMoved", (from.0, from.1 + 20.0), 1);
    s.mouse("mouseReleased", (from.0, from.1 + 20.0), 0);
    s.until("the second drag did not go on from the first", move |s| (s.band("listing", "detail").1["height"].as_f64().unwrap() - (height + 40.0)).abs() <= 1.0);
    s.page.eval("window.fetch = window.soon; true").unwrap();

    // A chart put under the template's own in the report footer, whose band grows for it, and its type chosen.
    let footer = s.band("listing", "reportFooter").0;
    s.click(&format!(".prail [data-pband=\"{footer}\"]"));
    s.click(".prail [data-pel=chart]");
    let chart = |s: &Studio| s.band("listing", "reportFooter").1["elements"].as_array().unwrap().iter().filter(|e| !e["what"]["chart"].is_null()).nth(1).cloned();
    s.until("the chart was not added", move |s| chart(s).is_some());
    s.set("chart", "bar");
    s.until("the chart's type did not change", move |s| chart(s).is_some_and(|c| c["what"]["chart"]["type"] == "bar"));
    s.until("the chart is not drawn as bars", |s| s.page.eval("document.querySelectorAll('svg.bands .el.on rect[fill=\"#2563eb\"]').length").unwrap() == 4);
    s.shot("chart");

    // The + menu adds a page, its name changes and it is removed.
    s.click("[data-tool=addpage]");
    s.click("[data-addpage=tpl_blank]");
    s.until("the blank page was not added", |s| !s.paper("blank").is_null());
    s.set("page_name", "Labels");
    s.until("the page was not renamed", |s| s.page.eval("document.querySelector('.pg.on')?.textContent").unwrap() == "Labels");
    // A sheet of its own size: the width and the height come in place of the orientation, and the page is drawn at them.
    s.set("sheet_size", "custom");
    for (what, side, value) in [("sheet_width", "width", 100.0), ("sheet_height", "height", 150.0)] {
        s.set(what, &value.to_string());
        s.until("the sheet did not take its size", |s| s.paper("blank")["sheet"]["size"]["custom"][side] == value);
    }
    s.until("the sheet's size was not kept", |s| s.paper("blank")["sheet"]["size"] == json!({ "custom": { "width": 100.0, "height": 150.0, "unit": "mm" } }));
    assert_eq!(s.page.eval("!!document.querySelector('.fmt-body [data-pp=orientation]')").unwrap(), false);
    s.shot("blank");
    s.click(".fmt-body [data-pp=page_remove]");
    s.until("the page was not removed", |s| s.paper("blank").is_null() && s.page.eval("document.querySelector('.pg.on')?.textContent !== 'Labels'").unwrap() == true);

    // A page with its own text shows its sheets in Preview.
    s.click("[data-tool=addpage]");
    s.click("[data-addpage=tpl_terms]");
    s.until("the terms were not added", |s| !s.paper("terms").is_null() && s.page.eval("!!document.querySelector('svg.bands')").unwrap() == true);
    // How many clauses there are of each: a chart of rows the page keeps needs no Backend.
    let header = s.band("terms", "reportHeader").0;
    s.click(&format!(".prail [data-pband=\"{header}\"]"));
    s.click(".prail [data-pel=chart]");
    s.until("the chart was not added to the terms", |s| s.page.eval("document.querySelector('.fmt-body [data-pp=chart_sort], [data-pp=marks]') != null").unwrap() == true);
    s.shot("terms");
    s.click("[data-mode=preview]");
    s.until("Preview did not show the sheets", |s| s.page.eval("document.querySelector('.canvas')?.textContent.includes('Page 1 of 1')").unwrap() == true);
    assert_eq!(s.page.eval("!!document.querySelector('svg.bands')").unwrap(), false);
    assert_eq!(s.page.eval("document.querySelectorAll('.canvas svg rect[fill=\"#2563eb\"]').length").unwrap(), 4, "a column for each clause");
    s.shot("preview");

    assert_eq!(s.page.eval("JSON.stringify(window.refused)").unwrap(), "[]", "the page's policy refused something");
    drop(s);
    let _ = std::fs::remove_dir_all(&tmp);
    println!("Band designer in Chrome: {title} dragged from the page header to the detail, resized, nudged, renamed, removed and brought back; a band made taller; a barcode dropped; pages added, renamed, removed and previewed; {:.1} s", started.elapsed().as_secs_f64());
}
