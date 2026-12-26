// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Ask for a visual in words, in Chrome** (spec 117 T86).
//!
//! The built Studio (`assets/insight-studio`) is served on a copy of `examples/PowerInsights`, with a stand-in for the
//! IDE's model. A question typed under ✦ adds the visual, selected, as one step of Undo; a question the insight cannot
//! answer leaves the page as it was and says why. With no Chrome on the machine (`CHROME` names one) the test says it was
//! skipped, and why.

#[path = "../../cobolt-web-bundle/tests/support/cdp.rs"]
#[allow(dead_code)]
mod cdp;

use std::path::{Path, PathBuf};

use base64::Engine;
use cobolt_project_tools::insight_studio::{start, studio_dir, HostFactory, ModelAsk, StudioProject, StudioTexts};
use cobolt_project_tools::HeadlessHost;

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

/// Opens the box and asks, with Enter.
fn ask(page: &mut cdp::Page, question: &str) {
    page.click_at("(() => { const r = document.querySelector('[data-tool=ask]').getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height }; })()").unwrap();
    page.wait_for("!document.querySelector('#tool-ask-pop').hidden && document.activeElement.matches('#tool-ask-pop textarea')", 5).unwrap();
    page.eval(&format!("(() => {{ const b = document.querySelector('#tool-ask-pop textarea'); b.value = {question:?}; b.dispatchEvent(new KeyboardEvent('keydown', {{ key: 'Enter', bubbles: true, cancelable: true }})); }})()")).unwrap();
}

#[test]
fn a_question_adds_a_visual_that_undo_removes() {
    let Some(exe) = cdp::find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let tmp = std::env::temp_dir().join(format!("prc-studio-ask-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let proj = tmp.join("PowerInsights");
    copy(&example(), &proj);
    let host: HostFactory = {
        let dir = proj.clone();
        std::sync::Arc::new(move || Box::new(HeadlessHost::new(&dir, "test")) as Box<dyn cobolt_project_tools::ProjectHost + Send>)
    };
    let project = StudioProject { dir: proj.clone(), name: "PowerInsights".into(), lang: "en".into(), insights: vec![format!("insights/{ID}/insight.cins")] };
    let texts = StudioTexts { not_launched: "Start it from the IDE.".into(), no_data: "No backend.".into() };
    let server = start(&studio_dir().unwrap(), project, texts, host).unwrap();
    server.set_model(Some(std::sync::Arc::new(|ask: &ModelAsk| {
        Ok(match ask.turns[0].1.contains("weather") {
            true => r#"{"cannot": "This insight has no weather."}"#,
            false => r#"{"type": "bar", "query": "q-ledger-pg", "title": "Asked for", "dim": "channel", "measure": "revenue", "sort": "desc"}"#,
        }
        .to_string())
    })));
    let chrome = cdp::Chrome::launch(&exe).unwrap_or_else(|e| panic!("{e}"));
    let mut page = chrome.new_page().unwrap_or_else(|e| panic!("{e}"));
    page.resize(1440, 900).unwrap();
    page.navigate(&server.launch_url(Some(ID)).unwrap()).unwrap();
    page.wait_for("document.querySelectorAll('.canvas .pr-insight-card').length > 0", 20).unwrap();
    let cards = "document.querySelectorAll('.canvas .pr-insight-card').length";
    let before = page.eval(cards).unwrap().as_u64().unwrap();

    ask(&mut page, "weather by month");
    page.wait_for("document.querySelector('#tool-ask-pop [role=status]').textContent === 'This insight has no weather.'", 15).unwrap();
    assert_eq!(page.eval(cards).unwrap(), before, "nothing is added");
    if let Ok(folder) = std::env::var("PRC_STUDIO_SHOTS") {
        let r = page.call("Page.captureScreenshot", serde_json::json!({"format": "png"})).unwrap();
        std::fs::write(Path::new(&folder).join("studio-ask.png"), base64::engine::general_purpose::STANDARD.decode(r["data"].as_str().unwrap()).unwrap()).unwrap();
    }
    page.eval("document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))").unwrap();
    assert_eq!(page.eval("document.querySelector('#tool-ask-pop').hidden").unwrap(), true, "Escape closes the box");

    ask(&mut page, "revenue by channel, highest first");
    page.wait_for(&format!("{cards} === {} && document.querySelector('.canvas').textContent.includes('Asked for')", before + 1), 15).unwrap();
    assert_eq!(page.eval("document.querySelector('#tool-ask-pop').hidden").unwrap(), true, "the box closes on the visual");
    page.eval("document.querySelector('[data-action=undo]').click()").unwrap();
    page.wait_for(&format!("{cards} === {before}"), 15).unwrap();

    drop(page);
    drop(server);
    let _ = std::fs::remove_dir_all(&tmp);
}
