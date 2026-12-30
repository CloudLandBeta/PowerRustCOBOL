// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The Studio's Publish button, in Chrome** (spec 117 §9.1).
//!
//! The built Studio (`assets/insight-studio`) is served on a copy of `examples/PowerInsights` that was never published.
//! *Publish* checks the draft, takes a label and notes, publishes version 1 and says each step; the title bar then says
//! Published, a change after it says Edited, and with nothing changed there is nothing to publish. An insight with an
//! error keeps the button off.
//! With no Chrome on the machine (`CHROME` names one) the test says it was skipped, and why.

#[path = "../../cobolt-web-bundle/tests/support/cdp.rs"]
#[allow(dead_code)]
mod cdp;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use base64::Engine;
use cobolt_project_tools::insight_studio::{start, studio_dir, HostFactory, StudioProject, StudioTexts};
use cobolt_project_tools::{FileList, HeadlessHost, NoProject, ProjectHost, ProjectRoot};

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

/// A host that keeps what it was told was written, as the IDE does to refresh its project tree.
struct Told(HeadlessHost, Arc<Mutex<Vec<PathBuf>>>);

impl ProjectHost for Told {
    fn project(&self) -> Result<ProjectRoot, NoProject> {
        self.0.project()
    }
    fn record(&mut self, rel: &str, list: FileList) -> Result<(), String> {
        self.0.record(rel, list)
    }
    fn written(&mut self, abs: &[PathBuf]) {
        self.1.lock().unwrap().extend_from_slice(abs);
    }
    fn external_crates(&self) -> Vec<String> {
        self.0.external_crates()
    }
    fn version(&self) -> String {
        self.0.version()
    }
}

const PANEL: &str = "(document.querySelector('#publish-pop:not([hidden])') || {}).innerText || ''";
const HEAD: &str = "document.querySelector('header').innerText";

fn click(page: &mut cdp::Page, what: &str) {
    page.click_at(&format!("(() => {{ const b = document.querySelector({what:?}); if (!b) return null; const r = b.getBoundingClientRect(); return {{ x: r.x, y: r.y, width: r.width, height: r.height }}; }})()")).unwrap();
}

fn wait(page: &mut cdp::Page, read: &str, what: &str, ok: impl Fn(&str) -> bool) -> String {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let now = page.eval(read).unwrap().as_str().unwrap_or("").to_string();
        if ok(&now) {
            return now;
        }
        assert!(std::time::Instant::now() < deadline, "{what}: {now:?}");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

fn shot(page: &mut cdp::Page, name: &str) {
    if let Ok(folder) = std::env::var("PRC_STUDIO_SHOTS") {
        let r = page.call("Page.captureScreenshot", serde_json::json!({"format": "png"})).unwrap();
        std::fs::write(Path::new(&folder).join(name), base64::engine::general_purpose::STANDARD.decode(r["data"].as_str().unwrap()).unwrap()).unwrap();
    }
}

#[test]
fn publish_checks_publishes_and_says_what_it_did() {
    let Some(exe) = cdp::find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let tmp = std::env::temp_dir().join(format!("prc-studio-publish-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let proj = tmp.join("PowerInsights");
    copy(&example(), &proj);
    let folder = proj.join("insights").join(ID);
    let told: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
    let host: HostFactory = {
        let (dir, told) = (proj.clone(), told.clone());
        Arc::new(move || Box::new(Told(HeadlessHost::new(&dir, "test"), told.clone())) as Box<dyn ProjectHost + Send>)
    };
    let project = StudioProject { dir: proj.clone(), name: "PowerInsights".into(), lang: "en".into(), insights: vec![format!("insights/{ID}/insight.cins")] };
    let texts = StudioTexts { not_launched: "Start it from the IDE.".into(), no_data: "No backend.".into() };
    let server = start(&studio_dir().unwrap(), project, texts, host).unwrap();
    let chrome = cdp::Chrome::launch(&exe).unwrap_or_else(|e| panic!("{e}"));
    let mut page = chrome.new_page().unwrap_or_else(|e| panic!("{e}"));
    page.resize(1440, 900).unwrap();
    page.navigate(&server.launch_url(Some(ID)).unwrap()).unwrap();
    page.wait_for("document.querySelectorAll('.canvas .pr-insight-card').length > 0", 20).unwrap();
    wait(&mut page, HEAD, "a new insight", |t| t.contains("Created"));

    // What it takes, on the screen whatever the window's width, over the panes.
    click(&mut page, "[data-tool=publish]");
    wait(&mut page, PANEL, "ready to publish", |t| t.contains("Version label") && t.contains("goes live in Development"));
    let inside = "(() => { const r = document.querySelector('#publish-pop').getBoundingClientRect(); const e = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2); const ok = r.x >= 0 && r.y >= 0 && r.right <= innerWidth && r.bottom <= innerHeight && !!e && !!e.closest('#publish-pop'); return ok ? '' : [r.x, r.y, r.right, r.bottom].join(' '); })()";
    for width in [1100, 700, 1440] {
        page.resize(width, 900).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(page.eval(inside).unwrap(), "", "the panel is on the screen, {width} px wide");
    }
    for (field, text) in [("label", "First edition"), ("notes", "What <b>readers</b> asked for"), ("reason", "Board meeting")] {
        click(&mut page, &format!("#publish-pop [data-pub={field}]"));
        page.call("Input.insertText", serde_json::json!({ "text": text })).unwrap();
    }
    shot(&mut page, "studio-publish.png");

    click(&mut page, "#publish-pop [data-action=publish]");
    let done = wait(&mut page, PANEL, "published", |t| t.contains("is published"));
    for part in ["Version 1 is published and live in Development.", "Checked", "Backend programs generated", "Web bundle built", "Version saved", "the next time it runs"] {
        assert!(done.contains(part), "{part}: {done}");
    }
    shot(&mut page, "studio-published.png");
    let head = wait(&mut page, HEAD, "the badges after publishing", |t| t.contains("Published") && t.contains("live v1"));
    assert!(!head.contains("Created"), "{head}");
    let record = std::fs::read_to_string(folder.join("versions/v0001/version.toml")).unwrap();
    assert!(record.contains("First edition") && record.contains("What <b>readers</b> asked for"), "{record}");
    assert!(std::fs::read_to_string(folder.join("state.toml")).unwrap().contains("Board meeting"));
    assert!(told.lock().unwrap().contains(&folder.canonicalize().unwrap().join("state.toml")) || told.lock().unwrap().contains(&folder.join("state.toml")), "the IDE is told: {told:?}");

    // Nothing changed since: nothing to publish. Escape closes the panel.
    let escape = "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))";
    page.eval(escape).unwrap();
    wait(&mut page, PANEL, "Escape did not close it", str::is_empty);
    click(&mut page, "[data-tool=publish]");
    let same = wait(&mut page, PANEL, "nothing to publish", |t| t.contains("Nothing changed since version 1"));
    assert!(!same.contains("Version label"), "{same}");
    page.eval(escape).unwrap();
    // Published by an earlier product, whose page was another: the same draft can be published again.
    let script = folder.join("versions/v0001/bundle/index.js");
    let own = std::fs::read(&script).unwrap();
    cobolt_insight::version::make_writable(&folder.join("versions"));
    std::fs::write(&script, "// an earlier page").unwrap();
    click(&mut page, "[data-tool=publish]");
    wait(&mut page, PANEL, "a newer page to publish", |t| t.contains("Version label"));
    std::fs::write(&script, own).unwrap();
    page.eval(escape).unwrap();

    // A change in the Studio: the title bar says so, and there is something to publish.
    page.eval("document.querySelector('.canvas .pr-insight-card').click()").unwrap();
    page.eval("document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Delete', bubbles: true }))").unwrap();
    wait(&mut page, HEAD, "the badge after a change", |t| t.contains("Edited") && t.contains("live v1"));
    click(&mut page, "[data-tool=publish]");
    wait(&mut page, PANEL, "ready again", |t| t.contains("Version label"));
    page.eval(escape).unwrap();

    // An error keeps it off, and says what to fix.
    let draft = folder.join("insight.cins");
    let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&draft).unwrap()).unwrap();
    v["pages"][0]["visuals"][0]["query"] = "q-not-there".into();
    std::fs::write(&draft, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    click(&mut page, "[data-tool=publish]");
    let stopped = wait(&mut page, PANEL, "stopped", |t| t.contains("Fix these before publishing:"));
    assert!(stopped.contains("q-not-there"), "{stopped}");
    assert_eq!(page.eval("document.querySelector('#publish-pop [data-action=publish]').disabled").unwrap(), true);
    shot(&mut page, "studio-publish-stopped.png");
    assert!(!folder.join("versions/v0002").exists());

    drop(page);
    drop(server);
    cobolt_insight::version::make_writable(&tmp);
    let _ = std::fs::remove_dir_all(&tmp);
}
