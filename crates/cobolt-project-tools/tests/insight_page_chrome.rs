// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T62 (plan §10 C2): an insight's standalone page, end to end in Chrome. A Web project made from the
//! template lists the example's insight and publishes version 1 as the IDE does; the real Web Build makes the
//! insight's form and its page; the Preview's server serves both, as the installed site does. `/insights/<id>` is
//! sent to `/insights/<id>/`, which is the application's page started on that form: one Viewer showing version 1,
//! vouched for by the Backend, in its sandboxed frame.
//!
//! Then the draft takes the example's real model, which restricts rows by region and hides cost and margin from a
//! group (§10). The page must now ask who is reading it: with no sign-in form the Build is refused, naming the insight;
//! with one, a signed-out reader is shown the application's sign-in form, and the Backend is never asked about the
//! insight. (The sign-in itself and the way back to the protected form are the player's, proven for every protected
//! form by `acceptance_sign_in_route_chrome`.) Archived, the page is gone and says so.

#[path = "../../cobolt-web-bundle/tests/support/cdp.rs"]
#[allow(dead_code)]
mod cdp;
#[path = "../../cobolt-web-bundle/tests/support/backend.rs"]
#[allow(dead_code)]
mod backend;

use std::path::Path;
use std::sync::{Arc, Mutex};

use cobolt_insight::state::Actor;
use cobolt_project_tools::insight::{self, PublishOptions};
use cobolt_project_tools::web::devserver::{self, ServeOptions};
use cobolt_project_tools::web::generator::GeneratorBackend;
use cobolt_project_tools::web::{self, WebBuildRequest};
use cobolt_project_tools::{HeadlessHost, ProjectRoot, ProjectTools};
use serde_json::{json, Value};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights/insights");
const ID: &str = "sales-performance-2026";
const SOURCES: [&str; 4] = ["LEDGER", "CUSTMAST", "TICKETS", "TARGETS"];

/// The `INSIGHT-QUERY` a call carries, wherever the frame holds it.
fn query_of(v: &Value) -> Option<&serde_json::Map<String, Value>> {
    match v {
        Value::Object(o) if o.contains_key("IQ-VISUAL") => Some(o),
        Value::Object(o) => o.values().find_map(query_of),
        Value::Array(a) => a.iter().find_map(query_of),
        _ => None,
    }
}

/// What this test's Backend answers: the manifest request as `INSIGHT-SERVICE` answers it over the project's own
/// published versions (P13), and every visual "no data".
fn insight_service(root: &Path, call: &Value) -> Value {
    use cobolt_insight::service::{answer_run, Drafts, MANIFEST_VISUAL, QUERY_LAYOUT};
    let Some(q) = query_of(call) else { return json!("pong") };
    let mut record = Vec::new();
    for (name, width) in QUERY_LAYOUT {
        let mut b = match q.get(name) {
            Some(Value::String(t)) => t.clone().into_bytes(),
            Some(other) => other.to_string().into_bytes(),
            None => Vec::new(),
        };
        b.resize(width, b' ');
        record.extend(b);
    }
    let (status, message, json) = if q.get("IQ-VISUAL").and_then(Value::as_str) == Some(MANIFEST_VISUAL) {
        let (a, run) = answer_run(root, &record, &|_| String::new(), &[], "", 0, Drafts::Refused);
        let json = run.and_then(|r| r.answer(16000).ok()).map(|(j, _)| j).unwrap_or_default();
        (a.status.to_string(), a.message, json)
    } else {
        ("90".to_string(), "This test's Backend has no data.".to_string(), String::new())
    };
    json!({ "IA-STATUS": status, "IA-MESSAGE": message, "IA-TRUNCATED": "N", "IA-JSON-LEN": json.len(), "IA-JSON": json })
}

/// `text` with `lines` added at the start of its `[section]`, which it must have.
fn in_section(text: &str, section: &str, lines: &str) -> String {
    let head = format!("[{section}]\n");
    let at = text.find(&head).unwrap_or_else(|| panic!("the manifest has no [{section}]:\n{text}")) + head.len();
    format!("{}{lines}{}", &text[..at], &text[at..])
}

/// The standalone page's Viewer, as the player holds it (the snapshot names properties in lower case).
const VIEWER: &str = r#"PowerRustCOBOL.mount(document.getElementById('pr-app')).then(a => {
  const s = JSON.parse(a.player.snapshot());
  const inst = Object.values(s).find(i => i.controls && i.controls['VWR-INSIGHT']);
  if (!inst) return null;
  const c = inst.controls['VWR-INSIGHT'];
  const root = document.getElementById('pr-app').shadowRoot;
  return JSON.stringify({ form: inst.form, format: c.format || '', version: c.insightversion || '', error: c.lasterror || '', page: c.page || '',
    frames: [...root.querySelectorAll('iframe[data-pr-insight]')].map(f => f.getAttribute('src')), path: location.pathname, title: document.title });
})"#;

fn viewer(page: &mut cdp::Page) -> Value {
    page.eval(VIEWER).ok().and_then(|v| v.as_str().map(str::to_owned)).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null)
}

#[test]
fn insight_page_chrome_the_standalone_page_shows_the_live_version_on_a_form_of_its_own() {
    let Some(exe) = cdp::find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let started = std::time::Instant::now();
    let base = std::env::temp_dir().join(format!("prc-insight-page-chrome-{}", std::process::id()));
    if base.exists() {
        cobolt_insight::version::make_writable(&base);
        std::fs::remove_dir_all(&base).unwrap();
    }
    let folder = base.join("Dash");
    let mut tools = ProjectTools::new(HeadlessHost::new(base.clone(), "test"));
    let made = tools.call("create_project", &json!({"folder": folder.to_string_lossy(), "name": "Dash", "template": "web"})).unwrap();
    let manifest = folder.join(made["project"].as_str().unwrap());

    // The example's insight, its model and its four sources, listed as the IDE lists them.
    let copy = |rel: &str| {
        let to = folder.join("insights").join(rel);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(Path::new(EXAMPLE).join(rel), to).unwrap_or_else(|e| panic!("{rel}: {e}"));
    };
    copy(&format!("{ID}/insight.cins"));
    copy("models/sales.csem");
    // First without the model's security, so the page is open to anyone the site lets in.
    let model_path = folder.join("insights/models/sales.csem");
    let restricted_model = std::fs::read_to_string(&model_path).unwrap();
    let open_model = restricted_model.split("[[row_policies]]").next().unwrap().to_string();
    assert!(!open_model.contains("_policies"), "the example's policies come last in its model:\n{restricted_model}");
    std::fs::write(&model_path, &open_model).unwrap();
    for s in SOURCES {
        copy(&format!("datasources/{s}.cdsrc"));
    }
    // And what the sources read beside the project's own files.
    for rel in ["indexed/custmast.cidx", "data/tickets-2026.csv", "data/targets-2026.csv"] {
        let to = folder.join(rel);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(Path::new(EXAMPLE).join("..").join(rel), to).unwrap_or_else(|e| panic!("{rel}: {e}"));
    }
    let calls = Arc::new(Mutex::new(Vec::new()));
    let project = folder.clone();
    let backend = backend::Backend::start_answering(0, 0, calls.clone(), Arc::new(move |call| insight_service(&project, call)));
    let listed = format!(
        "insights = [\"insights/{ID}/insight.cins\"]\ndatasources = [{}]\nmodels = [\"insights/models/sales.csem\"]\n",
        SOURCES.iter().map(|s| format!("\"insights/datasources/{s}.cdsrc\"")).collect::<Vec<_>>().join(", ")
    );
    let text = std::fs::read_to_string(&manifest).unwrap();
    let text = in_section(&text, "files", &listed);
    // The template names no Backend yet: this test's is the one the page calls.
    let text = text.replacen("backend_url = \"\"", &format!("backend_url = \"{}\"", backend.url()), 1);
    assert!(text.contains(&backend.url()), "the template's manifest has no `backend_url` to set:\n{text}");
    std::fs::write(&manifest, &text).unwrap();

    // Version 1, published as the IDE publishes it: live on Development.
    let mut host = HeadlessHost::new(&folder, "test");
    let root = ProjectRoot::open(&folder).unwrap();
    let ana = Actor { who: "ana", when: "2026-12-14T12:00:00Z" };
    insight::publish(&mut host, &root, ID, &ana, &PublishOptions::default()).unwrap_or_else(|e| panic!("publish: {e:?}"));

    tools.call("open_project", &json!({"path": manifest.to_string_lossy()})).unwrap();
    web::link(Arc::new(GeneratorBackend));
    let built = tools.call("build", &json!({})).unwrap();
    assert_eq!(built["status"], "built", "{built}\nmanifest:\n{text}");
    let req = WebBuildRequest::from_manifest(&manifest).unwrap();
    let bundle = folder.join(built["bundle"].as_str().unwrap());
    let shell = std::fs::read_to_string(bundle.join(format!("insights/{ID}/index.html"))).unwrap_or_else(|e| panic!("the Build wrote no page for the insight: {e}"));
    assert!(shell.contains("<base href=\"../../\">") && shell.contains("data-pr-start=\"PR-INSIGHT-1\"") && shell.contains("base-uri 'self'"), "{shell}");
    let index = std::fs::read_to_string(bundle.join("index.html")).unwrap();
    assert!(index.contains("base-uri 'none'") && !index.contains("<base "), "the application's own page keeps its policy");

    let mut server = devserver::start(&bundle, &ServeOptions { port: 0, isolation: req.web.isolation, live_reload: false }).unwrap();
    server.set_insights(Some(folder.clone()));
    let chrome = cdp::Chrome::launch(&exe).unwrap_or_else(|e| panic!("{e}"));
    let mut page = chrome.new_page().unwrap_or_else(|e| panic!("{e}"));
    page.resize(1100, 700).unwrap();
    // Without its slash: sent to the page.
    page.navigate(&format!("{}insights/{ID}", server.url())).unwrap_or_else(|e| panic!("{e}"));
    page.wait_through_navigation("!!window.PowerRustCOBOL && !!document.getElementById('pr-app')", 40).unwrap_or_else(|e| panic!("the page did not load: {e}; console {:?}; exceptions {:?}", page.console, page.exceptions));
    let shown = format!("({VIEWER}).then(t => {{ const s = t && JSON.parse(t); return !!s && (s.version === '1' || s.error !== ''); }})");
    page.wait_for(&shown, 60).unwrap_or_else(|e| panic!("the Viewer did not settle: {e}; {}; console {:?}; exceptions {:?}", viewer(&mut page), page.console, page.exceptions));
    let s = viewer(&mut page);
    assert_eq!((s["form"].as_str(), s["format"].as_str(), s["version"].as_str(), s["error"].as_str()), (Some("PR-INSIGHT-1"), Some("Insight"), Some("1"), Some("")), "{s}");
    assert_eq!(s["frames"], json!([format!("insights/{ID}/v0001/index.html")]), "{s}");
    assert_eq!(s["path"].as_str(), Some(format!("/insights/{ID}/").as_str()), "{s}");
    let name = cobolt_insight::model::insight::Insight::from_json(&std::fs::read_to_string(folder.join("insights").join(ID).join("insight.cins")).unwrap()).unwrap().name;
    assert!(s["title"].as_str().unwrap_or("").starts_with(&format!("{name} — ")), "the page is titled with the insight: {s}");
    // The Viewer fills the window.
    let fill: Value = page
        .eval("(() => { const f = document.getElementById('pr-app').shadowRoot.querySelector('iframe[data-pr-insight]').getBoundingClientRect(); return { w: f.width, h: f.height, vw: innerWidth, vh: innerHeight }; })()")
        .unwrap();
    assert!(fill["w"].as_f64().unwrap() > 0.9 * fill["vw"].as_f64().unwrap() && fill["h"].as_f64().unwrap() > 0.8 * fill["vh"].as_f64().unwrap(), "the frame fills the window: {fill}");

    // The version was vouched for, and the page asked for its visuals' data through the host.
    let target = {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let frames = chrome.frames().unwrap();
            if let Some(f) = frames.iter().find(|f| f["url"].as_str().is_some_and(|u| u.ends_with("/v0001/index.html"))) {
                break f.clone();
            }
            assert!(std::time::Instant::now() < deadline, "the page's frame is not a target: {frames:#?}");
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    };
    let mut frame = chrome.attach(target["webSocketDebuggerUrl"].as_str().unwrap()).unwrap();
    frame
        .wait_for("(() => { const m = [...document.querySelectorAll('.pr-insight-message')].map(p => p.textContent); return m.length > 0 && m.every(t => t.includes('has no data')); })()", 30)
        .unwrap_or_else(|e| panic!("the visuals did not show the Backend's answer: {e}; frame console {:?}", frame.console));
    let asked: Vec<Value> = calls.lock().unwrap().iter().map(|c| serde_json::from_str(c).unwrap()).collect();
    assert_eq!(asked.iter().filter_map(query_of).filter(|q| q.get("IQ-VISUAL").and_then(Value::as_str) == Some("@manifest")).count(), 1, "{asked:#?}");
    assert!(page.exceptions.is_empty() && frame.exceptions.is_empty(), "{:#?} {:#?}", page.exceptions, frame.exceptions);
    drop(frame);

    // The draft takes the real model: rows by region, cost and margin hidden from a group. Its page asks for a sign-in,
    // and the project has no sign-in form: the Build says which insight, and why.
    std::fs::write(&model_path, &restricted_model).unwrap();
    let refused = tools.call("build", &json!({})).unwrap();
    let said = refused.to_string();
    assert!(
        refused["status"] != "built" && said.contains(&format!("the insight {ID} has row or column policies")) && said.contains("no sign-in form"),
        "a restricted insight's page with no sign-in form: {refused}"
    );
    // With a sign-in form, the Build makes the page protected.
    std::fs::write(
        folder.join("webforms/sign-in.wcfrm"),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Form name=\"SIGN-IN\" title=\"Sign in\" width=\"640\" height=\"560\" responsive=\"true\">\n  <Control id=\"AUTH-1\" type=\"Authentication\" x=\"120\" y=\"20\" w=\"400\" h=\"520\"></Control>\n</Form>\n",
    )
    .unwrap();
    let text = std::fs::read_to_string(&manifest).unwrap();
    let text = text.replacen("forms = [\"webforms/", "forms = [\"webforms/sign-in.wcfrm\", \"webforms/", 1);
    assert!(text.contains("webforms/sign-in.wcfrm"), "the template's manifest lists no forms:\n{text}");
    std::fs::write(&manifest, &text).unwrap();
    tools.call("open_project", &json!({"path": manifest.to_string_lossy()})).unwrap();
    let rebuilt = tools.call("build", &json!({})).unwrap();
    assert_eq!(rebuilt["status"], "built", "{rebuilt}");
    // Signed out, the reader is shown the application's sign-in form, and nothing about the insight is asked.
    let manifests_before = calls.lock().unwrap().len();
    page.navigate(&format!("{}insights/{ID}/", server.url())).unwrap();
    page.wait_through_navigation("!!window.PowerRustCOBOL && !!document.getElementById('pr-app')", 40).unwrap();
    const SIGN_IN: &str = "PowerRustCOBOL.mount(document.getElementById('pr-app')).then(a => { const s = JSON.parse(a.player.snapshot()); \
        return JSON.stringify(Object.values(s).map(i => ({ form: i.form, auth: !!(i.controls && i.controls['AUTH-1']), viewer: !!(i.controls && i.controls['VWR-INSIGHT']) }))); })";
    page.wait_for(&format!("({SIGN_IN}).then(t => JSON.parse(t).some(i => i.auth))"), 30)
        .unwrap_or_else(|e| panic!("the sign-in form did not show: {e}; {:?}; console {:?}", page.eval(SIGN_IN), page.console));
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let open: Value = serde_json::from_str(page.eval(SIGN_IN).unwrap().as_str().unwrap()).unwrap();
    assert!(open.as_array().unwrap().iter().all(|i| i["viewer"] == json!(false)), "the insight's form is not opened signed out: {open}");
    let frames: Value = page.eval("document.getElementById('pr-app').shadowRoot.querySelectorAll('iframe[data-pr-insight]').length").unwrap();
    assert_eq!(frames, json!(0), "no insight frame signed out");
    assert_eq!(calls.lock().unwrap().len(), manifests_before, "the Backend is not asked about the insight signed out");

    // The application's own page is still the application's.
    page.navigate(&server.url()).unwrap();
    page.wait_through_navigation("!!window.PowerRustCOBOL && !!document.getElementById('pr-app')", 40).unwrap();
    page.wait_for("PowerRustCOBOL.mount(document.getElementById('pr-app')).then(a => Object.values(JSON.parse(a.player.snapshot())).some(i => i.form !== 'PR-INSIGHT-1'))", 30)
        .unwrap_or_else(|e| panic!("the application's page did not start on its own form: {e}"));

    // Archived: the page is gone, and says so.
    insight::archive(&root, ID, &Actor { who: "ana", when: "2026-12-14T12:05:00Z" }, None).unwrap();
    page.navigate(&format!("{}insights/{ID}/", server.url())).unwrap();
    page.wait_for(&format!("document.body && document.body.innerText.trim() === {}", json!(cobolt_web_bundle::csp::ARCHIVED_TEXT)), 20)
        .unwrap_or_else(|e| panic!("the archived insight's page: {e}"));
    drop(page);
    server.stop();
    backend.kill();
    cobolt_insight::version::make_writable(&base);
    let _ = std::fs::remove_dir_all(&base);
    println!(
        "T62 in Chrome: /insights/{ID} -> /insights/{ID}/, the application's page on PR-INSIGHT-1, its Viewer showing v1 (vouched) and filling the window; with the model's policies, refused without a sign-in form and, with one, the sign-in form shown signed out and nothing asked; archived, 410 \"{}\"; {:.1} s",
        cobolt_web_bundle::csp::ARCHIVED_TEXT,
        started.elapsed().as_secs_f64()
    );
}
