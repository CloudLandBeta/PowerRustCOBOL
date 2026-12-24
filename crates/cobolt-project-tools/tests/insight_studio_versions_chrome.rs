// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The Studio's Versions panel, in Chrome** (spec 117 M15).
//!
//! The built Studio (`assets/insight-studio`) is served on a copy of `examples/PowerInsights` with two published
//! versions and a changed draft. *Versions* opens on the newest version and the draft; another side is chosen; the
//! panel closes with Escape and with a click elsewhere, and a version published meanwhile is there when it opens again.
//! With no Chrome on the machine (`CHROME` names one) the test says it was skipped, and why.

#[path = "../../cobolt-web-bundle/tests/support/cdp.rs"]
#[allow(dead_code)]
mod cdp;

use std::path::{Path, PathBuf};

use base64::Engine;
use cobolt_insight::state::Actor;
use cobolt_project_tools::insight_studio::{start, studio_dir, HostFactory, StudioProject, StudioTexts};
use cobolt_project_tools::{HeadlessHost, ProjectRoot};
use serde_json::Value;

const ID: &str = "sales-performance-2026";

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/PowerInsights")
}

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

const PANEL: &str = "(document.querySelector('#versions-pop:not([hidden])') || {}).innerText || ''";

fn button(page: &mut cdp::Page) {
    page.click_at("(() => { const b = document.querySelector('[data-tool=versions]'); if (!b) return null; const r = b.getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height }; })()").unwrap();
}

fn choose(page: &mut cdp::Page, side: &str, value: &str) {
    page.eval(&format!("(() => {{ const s = document.querySelector('#versions-pop select[data-vside={side}]'); s.value = {value:?}; s.dispatchEvent(new Event('change', {{ bubbles: true }})); }})()")).unwrap();
}

fn wait_panel(page: &mut cdp::Page, what: &str, ok: impl Fn(&str) -> bool) -> String {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let now = page.eval(PANEL).unwrap().as_str().unwrap_or("").to_string();
        if ok(&now) {
            return now;
        }
        assert!(std::time::Instant::now() < deadline, "{what}: the panel shows {now:?}");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[test]
fn the_versions_panel_lists_and_compares_what_was_published() {
    let Some(exe) = cdp::find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let tmp = std::env::temp_dir().join(format!("prc-studio-versions-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let proj = tmp.join("PowerInsights");
    copy(&example(), &proj);
    let draft = proj.join("insights").join(ID).join("insight.cins");
    let rename = |name: &str| {
        let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&draft).unwrap()).unwrap();
        v["name"] = name.into();
        std::fs::write(&draft, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    };
    let root = ProjectRoot::open(&proj).unwrap();
    let publish = |when: &str| {
        let ana = Actor { who: "ana", when };
        cobolt_project_tools::insight::publish(&mut HeadlessHost::new(&proj, "test"), &root, ID, &ana, &Default::default()).unwrap();
    };
    rename("First name");
    publish("2026-12-22T09:30:00Z");
    rename("Second name");
    publish("2026-12-23T09:30:00Z");
    rename("Draft name");

    let host: HostFactory = {
        let dir = proj.clone();
        std::sync::Arc::new(move || Box::new(HeadlessHost::new(&dir, "test")) as Box<dyn cobolt_project_tools::ProjectHost + Send>)
    };
    let project = StudioProject { dir: proj.clone(), name: "PowerInsights".into(), lang: "en".into(), insights: vec![format!("insights/{ID}/insight.cins")] };
    let texts = StudioTexts { not_launched: "Start it from the IDE.".into(), no_data: "No backend.".into() };
    let server = start(&studio_dir().unwrap(), project, texts, host).unwrap();
    let chrome = cdp::Chrome::launch(&exe).unwrap_or_else(|e| panic!("{e}"));
    let mut page = chrome.new_page().unwrap_or_else(|e| panic!("{e}"));
    page.resize(1440, 900).unwrap();
    page.navigate(&server.launch_url(Some(ID)).unwrap()).unwrap();
    page.wait_for("document.querySelectorAll('.canvas .pr-insight-card').length > 0", 20).unwrap();

    // It opens on the newest version and the draft: what publishing now would change.
    button(&mut page);
    let shown = wait_panel(&mut page, "the comparison with the draft", |t| t.contains("Second name → Draft name"));
    assert!(shown.contains("v2 live") && shown.contains("v1") && shown.contains("ana · 2026-12-23 09:30:00"), "{shown}");
    assert_eq!(page.eval("document.querySelector('[data-tool=versions]').getAttribute('aria-expanded')").unwrap(), "true");
    if let Ok(folder) = std::env::var("PRC_STUDIO_SHOTS") {
        let r = page.call("Page.captureScreenshot", serde_json::json!({"format": "png"})).unwrap();
        std::fs::write(Path::new(&folder).join("studio-versions.png"), base64::engine::general_purpose::STANDARD.decode(r["data"].as_str().unwrap()).unwrap()).unwrap();
    }
    // Whole on the screen, and over the panes.
    let inside = "(() => { const r = document.querySelector('#versions-pop').getBoundingClientRect(); const e = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2); const ok = r.x >= 0 && r.y >= 0 && r.right <= innerWidth && r.bottom <= innerHeight && !!e && !!e.closest('#versions-pop'); return ok ? '' : [r.x, r.y, r.right, r.bottom, e && e.outerHTML.slice(0, 200)].join(' '); })()";
    // The title bar wraps as the window narrows, so its button moves from edge to edge.
    for width in [1440, 1100, 1900, 700] {
        page.resize(width, 900).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(page.eval(inside).unwrap(), "", "the panel is on the screen, over the panes, {width} px wide");
    }
    page.resize(1440, 900).unwrap();
    // Another side.
    choose(&mut page, "from", "1");
    wait_panel(&mut page, "v1 with the draft", |t| t.contains("First name → Draft name"));
    choose(&mut page, "to", "2");
    wait_panel(&mut page, "v1 with v2", |t| t.contains("First name → Second name"));
    choose(&mut page, "to", "1");
    wait_panel(&mut page, "a version with itself", |t| t.contains("Nothing differs."));

    // Escape closes it; so does a click elsewhere. A version published meanwhile is there when it opens again.
    page.eval("document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))").unwrap();
    wait_panel(&mut page, "Escape did not close it", str::is_empty);
    publish("2026-12-24T09:30:00Z");
    button(&mut page);
    wait_panel(&mut page, "the version published meanwhile", |t| t.contains("v3 live") && t.contains("Nothing differs."));
    page.eval("document.querySelector('.stage').click()").unwrap();
    wait_panel(&mut page, "a click elsewhere did not close it", str::is_empty);

    drop(page);
    drop(server);
    cobolt_insight::version::make_writable(&tmp);
    let _ = std::fs::remove_dir_all(&tmp);
}
