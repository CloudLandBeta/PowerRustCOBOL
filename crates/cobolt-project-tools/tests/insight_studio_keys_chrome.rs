// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The Studio's keys on the canvas, in Chrome** (spec 117; operator, 2026-12-19).
//!
//! The built Studio (`assets/insight-studio`) is served on a copy of `examples/PowerInsights` and driven as a developer
//! drives it: a visual is clicked, then
//!
//! * Delete removes it, from the canvas and from the draft on disk, and ⌘Z / Ctrl+Z brings it back;
//! * ⌘X / Ctrl+X cuts it, and ⌘V / Ctrl+V pastes it back, with its own id;
//! * ⌘C / Ctrl+C copies it, and ⌘V / Ctrl+V pastes a copy with a new id;
//! * Backspace while a field of the Visuals card has the keyboard edits the field and removes nothing.
//!
//! The cut and its paste are sent with ⌘ (Meta), the rest with Ctrl: the Studio takes either on every system. With no Chrome on the machine (`CHROME`
//! names one) the test says it was skipped, and why.

#[path = "../../cobolt-web-bundle/tests/support/cdp.rs"]
#[allow(dead_code)]
mod cdp;

use std::path::{Path, PathBuf};

use cobolt_project_tools::insight_studio::{start, studio_dir, HostFactory, StudioProject, StudioTexts};
use cobolt_project_tools::HeadlessHost;
use serde_json::{json, Value};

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

/// The modifiers of a key: none, Ctrl, or ⌘ (Meta), as CDP numbers them.
const NONE: u32 = 0;
const CTRL: u32 = 2;
const CMD: u32 = 4;

/// A key with `modifiers`, as a keyboard sends it.
fn key(page: &mut cdp::Page, key: &str, code: &str, vk: u32, modifiers: u32) {
    let down = json!({"type": "rawKeyDown", "key": key, "code": code, "windowsVirtualKeyCode": vk, "nativeVirtualKeyCode": vk, "modifiers": modifiers});
    page.call("Input.dispatchKeyEvent", down).unwrap();
    page.call("Input.dispatchKeyEvent", json!({"type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": vk, "nativeVirtualKeyCode": vk, "modifiers": modifiers})).unwrap();
}

const CARDS: &str = "JSON.stringify([...document.querySelectorAll('.canvas .pr-insight-card')].map(c => c.dataset.visual))";

fn cards(page: &mut cdp::Page) -> Vec<String> {
    serde_json::from_str(page.eval(CARDS).unwrap().as_str().unwrap()).unwrap()
}

fn status(page: &mut cdp::Page) -> String {
    page.eval("(document.querySelector('#app .status') || {}).textContent || ''").unwrap().as_str().unwrap_or("").to_string()
}

/// The Studio's line comes to start with `start`. When it does not, what a key's meaning depends on is said: the text
/// selected in the page and what has the keyboard.
fn says(page: &mut cdp::Page, start: &str) {
    if let Err(e) = page.wait_for(&format!("document.querySelector('#app .status')?.textContent.startsWith({start:?})"), 5) {
        let at = page.eval("JSON.stringify({ selected: String(getSelection()), keyboard: document.activeElement?.outerHTML.slice(0, 80), focus: document.hasFocus(), happened: window.happened })");
        panic!("{e}: the line says {:?}; the canvas shows {:?}; {at:?}", status(page), cards(page));
    }
}

/// The keys, pastes and lines of the page in their order, for a failure to tell: whether the Studio took a key, and the
/// text selected and the visual selected when it came.
const HAPPENED: &str = "window.happened = []; addEventListener('DOMContentLoaded', () => {
    const tell = (what) => window.happened.push(Math.round(performance.now()) + ' ' + what);
    for (const kind of ['keydown', 'copy', 'cut', 'paste']) addEventListener(kind, (e) => tell([kind, e.key || '', e.ctrlKey ? 'ctrl' : '', e.metaKey ? 'meta' : '', e.defaultPrevented ? 'taken' : 'not taken', 'on ' + e.target.nodeName, 'text \"' + String(getSelection()).slice(0, 40) + '\"', 'visual ' + (document.querySelector('.canvas .selected')?.dataset.visual || 'none')].join(' ')));
    let line = '';
    new MutationObserver(() => { const now = document.querySelector('#app .status')?.textContent || ''; if (now !== line) tell('line ' + (line = now)); }).observe(document.body, { subtree: true, childList: true, characterData: true });
});";

fn select(page: &mut cdp::Page, visual: &str) {
    page.click_at(&format!(
        "(() => {{ const c = document.querySelector('.canvas .pr-insight-card[data-visual={visual:?}]'); if (!c) return null; const b = c.getBoundingClientRect(); return {{ x: b.x, y: b.y, width: Math.min(b.width, 40), height: Math.min(b.height, 30) }}; }})()"
    ))
    .unwrap();
    page.wait_for(&format!("!!document.querySelector('.canvas .pr-insight-card.selected[data-visual={visual:?}]')"), 10)
        .unwrap_or_else(|e| panic!("{visual} was not selected: {e}"));
}

/// The draft on disk, as the Studio's API writes it.
fn draft_visuals(draft: &Path) -> Vec<String> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(draft).unwrap()).unwrap();
    v["pages"].as_array().unwrap().iter().flat_map(|p| p["visuals"].as_array().unwrap().iter().map(|v| v["id"].as_str().unwrap().to_string())).collect()
}

fn wait_cards(page: &mut cdp::Page, what: &str, ok: impl Fn(&[String]) -> bool) -> Vec<String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let now = cards(page);
        if ok(&now) {
            return now;
        }
        assert!(std::time::Instant::now() < deadline, "{what}: the canvas shows {now:?}; status {:?}", status(page));
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[test]
fn the_studios_keys_remove_cut_copy_paste_and_undo_a_visual() {
    let Some(exe) = cdp::find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let started = std::time::Instant::now();
    let tmp = std::env::temp_dir().join(format!("prc-studio-keys-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let proj = tmp.join("PowerInsights");
    copy(&example(), &proj);
    let draft = proj.join("insights").join(ID).join("insight.cins");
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
    page.call("Page.addScriptToEvaluateOnNewDocument", json!({ "source": HAPPENED })).unwrap();
    page.navigate(&server.launch_url(Some(ID)).unwrap()).unwrap();
    let before = wait_cards(&mut page, "the canvas did not draw", |c| !c.is_empty());
    let first = before[0].clone();
    assert!(draft_visuals(&draft).contains(&first));

    // Delete removes the selected visual, from the canvas and the draft; ⌘Z / Ctrl+Z brings it back.
    select(&mut page, &first);
    key(&mut page, "Delete", "Delete", 46, NONE);
    wait_cards(&mut page, "Delete did not remove the visual", |c| c.len() == before.len() - 1 && !c.contains(&first));
    assert!(!draft_visuals(&draft).contains(&first), "removed from the draft on disk");
    says(&mut page, "Removed “");
    key(&mut page, "z", "KeyZ", 90, CTRL);
    wait_cards(&mut page, "Ctrl+Z did not bring it back", |c| c.len() == before.len() && c.contains(&first));
    assert!(draft_visuals(&draft).contains(&first));

    // ⌘X / Ctrl+X cuts it; ⌘V / Ctrl+V pastes it back with its own id.
    select(&mut page, &first);
    key(&mut page, "x", "KeyX", 88, CMD);
    wait_cards(&mut page, "⌘X did not cut the visual", |c| !c.contains(&first));
    says(&mut page, "Cut “");
    key(&mut page, "v", "KeyV", 86, CMD);
    wait_cards(&mut page, "⌘V did not paste the cut visual", |c| c.len() == before.len() && c.contains(&first));
    page.wait_for(&format!("!!document.querySelector('.canvas .pr-insight-card.selected[data-visual={first:?}]')"), 10).expect("the pasted visual comes up selected");
    assert!(draft_visuals(&draft).contains(&first));

    // ⌘C / Ctrl+C copies it; ⌘V / Ctrl+V pastes a copy with a new id.
    key(&mut page, "c", "KeyC", 67, CTRL);
    says(&mut page, "Copied “");
    key(&mut page, "v", "KeyV", 86, CTRL);
    let copied = format!("{first}-copy");
    wait_cards(&mut page, "Ctrl+V did not paste a copy", |c| c.len() == before.len() + 1 && c.contains(&copied));
    assert!(draft_visuals(&draft).contains(&copied));

    // The browser's paste event can come after the Studio has answered the key, on a busy computer: one key, one visual.
    // The next event is a paste of its own.
    let event = "(() => { const d = new DataTransfer(); d.setData('text/plain', window.clip); document.body.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true })); return true; })()";
    page.eval("window.clip = 'not a visual'; addEventListener('paste', (e) => { if (e.isTrusted) e.stopImmediatePropagation(); }, true)").unwrap();
    key(&mut page, "v", "KeyV", 86, CTRL);
    let once = wait_cards(&mut page, "Ctrl+V did not paste a second copy", |c| c.len() == before.len() + 2);
    says(&mut page, "Pasted “");
    page.eval(event).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(600));
    assert_eq!(cards(&mut page), once);
    says(&mut page, "Pasted “");
    page.eval(event).unwrap();
    says(&mut page, "The clipboard holds no visual");

    // Backspace in a field of the Visuals card is the field's.
    let n = cards(&mut page).len();
    page.click_at("(() => { const i = document.querySelector('.fmt input[type=text], .fmt input:not([type])'); if (!i) return null; i.scrollIntoView({ block: 'center' }); const b = i.getBoundingClientRect(); return { x: b.x, y: b.y, width: b.width, height: b.height }; })()")
        .expect("the visual's settings have a text field");
    page.wait_for("document.activeElement.matches('.fmt input')", 10).expect("the field has the keyboard");
    key(&mut page, "Backspace", "Backspace", 8, NONE);
    std::thread::sleep(std::time::Duration::from_millis(800));
    assert_eq!(cards(&mut page).len(), n, "Backspace in a field removes no visual");

    drop(page);
    let _ = std::fs::remove_dir_all(&tmp);
    println!(
        "Studio keys in Chrome: Delete removed {first} (canvas and draft), Ctrl+Z brought it back, ⌘X cut it, ⌘V pasted it back, Ctrl+C and Ctrl+V made {copied}, Backspace in a field removed nothing; {:.1} s",
        started.elapsed().as_secs_f64()
    );
}
