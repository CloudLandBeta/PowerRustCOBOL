// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T62 (plan §10 C2): an insight's standalone page, end to end in Chrome. A Web project made from the
//! template lists the example's insight and publishes version 1 as the IDE does; the real Web Build makes the
//! insight's form and its page; the Preview's server serves both, as the installed site does.
//!
//! The Backend reads an insight's data only for a signed-in user (operator, 2026-12-18), and this test's Backend (the
//! mock's sign-in, with `INSIGHT-SERVICE` refusing a caller who has not signed in) does the same. So every page that
//! shows an insight asks who is reading it: the Build is refused with no sign-in form, naming the insight; for a form
//! of the developer's that shows it without `RequiresSignIn`, naming the form; and with `auth.own_sessions`, which
//! accepts no token. Built, `/insights/<id>` is sent to `/insights/<id>/`, where a signed-out reader is shown the
//! application's sign-in form and the Backend is asked nothing. Signed in, the page is the application's started on
//! the insight's form: one Viewer showing version 1, vouched for by the Backend, in its sandboxed frame, every call
//! signed in. The draft then takes the example's real model, with row and column policies, and still builds.
//! Archived, the page is gone and says so.

#[path = "../../cobolt-web-bundle/tests/support/cdp.rs"]
#[allow(dead_code)]
mod cdp;
#[path = "../../cobolt-web-bundle/examples/mock_backend.rs"]
#[allow(dead_code)]
mod mock;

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

/// The Authentication control, wherever its form is, and what it shows (as `acceptance_sign_in_route_chrome` drives it).
const SIGN_IN_HELPERS: &str = r#"
window.__s = {
  auth() { const c = document.getElementById('pr-app').shadowRoot.querySelector('[data-name="AUTH-1"]'); return c && (c.matches('.pr-auth') ? c : c.querySelector('.pr-auth')); },
  screen() { const a = this.auth(); return a ? a.dataset.authScreen : null; },
  rect(e) { const b = e.getBoundingClientRect(); return { x: b.x, y: b.y, width: b.width, height: b.height }; },
};
true
"#;

/// Sign `ana` in through the page's Authentication control, as a reader types it.
fn sign_in(page: &mut cdp::Page) -> Result<(), String> {
    for (field, text) in [("user", "ana"), ("password", "s3cret!")] {
        page.click_at(&format!("(() => {{ const e = __s.auth().querySelector('input[name={field}]'); return e && __s.rect(e); }})()"))?;
        page.eval(&format!("(() => {{ const i = __s.auth().querySelector('input[name={field}]'); i.select(); return true; }})()"))?;
        page.type_text(text)?;
    }
    page.call("Input.dispatchKeyEvent", json!({"type": "keyDown", "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13, "nativeVirtualKeyCode": 13, "text": "\r"}))?;
    page.call("Input.dispatchKeyEvent", json!({"type": "keyUp", "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13, "nativeVirtualKeyCode": 13}))?;
    page.wait_for("__s.screen() === 'SignedIn' || !__s.auth()", 15).map(|_| ())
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
    // A theme on the insight, another on its first visual, and that one off the grid (spec 125).
    let draft = folder.join("insights").join(ID).join("insight.cins");
    let mut dressed: Value = serde_json::from_str(&std::fs::read_to_string(&draft).unwrap()).unwrap();
    dressed["theme"] = json!({"look": "glass"});
    let first = &mut dressed["pages"][0]["visuals"][0];
    first["style"] = json!({"theme": "neon", "radius": 21});
    let free = json!({"x": 40, "y": 30, "w": 50, "h": 300});
    first["free"] = json!({"desktop": free, "tablet": free, "phone": free});
    let first = first["id"].as_str().unwrap().to_string();
    std::fs::write(&draft, serde_json::to_string_pretty(&dressed).unwrap()).unwrap();
    // First without the model's security.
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
    // The Backend: the mock's sign-in (`ana`), and INSIGHT-SERVICE answered for a signed-in caller only, as the real
    // Backend answers a program that is not public.
    *mock::LOG.lock().unwrap() = Some(Vec::new());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let project = folder.clone();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let backend_url = format!("ws://127.0.0.1:{}/ws", listener.local_addr().unwrap().port());
    let answering = mock::Answering { answer: Arc::new(move |call: &Value| insight_service(&project, call)), calls: calls.clone() };
    std::thread::spawn(move || mock::serve_answering(listener, 3600, None, Some(answering)));
    let listed = format!(
        "insights = [\"insights/{ID}/insight.cins\"]\ndatasources = [{}]\nmodels = [\"insights/models/sales.csem\"]\n",
        SOURCES.iter().map(|s| format!("\"insights/datasources/{s}.cdsrc\"")).collect::<Vec<_>>().join(", ")
    );
    let text = std::fs::read_to_string(&manifest).unwrap();
    let text = in_section(&text, "files", &listed);
    // The template names no Backend yet: this test's is the one the page calls.
    let text = text.replacen("backend_url = \"\"", &format!("backend_url = \"{}\"", backend_url), 1);
    assert!(text.contains(&backend_url), "the template's manifest has no `backend_url` to set:\n{text}");
    std::fs::write(&manifest, &text).unwrap();

    // Version 1, published as the IDE publishes it: live on Development.
    let mut host = HeadlessHost::new(&folder, "test");
    let root = ProjectRoot::open(&folder).unwrap();
    let ana = Actor { who: "ana", when: "2026-12-14T12:00:00Z" };
    insight::publish(&mut host, &root, ID, &ana, &PublishOptions::default()).unwrap_or_else(|e| panic!("publish: {e:?}"));

    tools.call("open_project", &json!({"path": manifest.to_string_lossy()})).unwrap();
    web::link(Arc::new(GeneratorBackend));
    // The Backend reads an insight's data only for a signed-in user, so the insight's own page asks who is reading it
    // (operator, 2026-12-18): with no sign-in form, the Build is refused, naming the insight.
    let refused = tools.call("build", &json!({})).unwrap();
    let said = refused.to_string();
    assert!(
        refused["status"] != "built" && said.contains(&format!("the insight {ID} has a page of its own")) && said.contains("no sign-in form"),
        "an insight's page with no sign-in form: {refused}"
    );
    std::fs::write(
        folder.join("webforms/sign-in.wcfrm"),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Form name=\"SIGN-IN\" title=\"Sign in\" width=\"640\" height=\"560\" responsive=\"true\">\n  <Control id=\"AUTH-1\" type=\"Authentication\" x=\"120\" y=\"20\" w=\"400\" h=\"520\"></Control>\n</Form>\n",
    )
    .unwrap();
    // A form of the developer's that shows the insight asks too.
    let report = |protected: bool| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Form name=\"REPORT\" title=\"Report\" width=\"960\" height=\"700\" responsive=\"true\"{}>\n  <Control id=\"VWR-1\" type=\"Viewer\" x=\"8\" y=\"8\" w=\"940\" h=\"680\"><Property name=\"Source\">insight:{ID}</Property></Control>\n</Form>\n",
            if protected { " requires-sign-in=\"true\"" } else { "" }
        )
    };
    std::fs::write(folder.join("webforms/report.wcfrm"), report(false)).unwrap();
    let text = std::fs::read_to_string(&manifest).unwrap();
    let text = text.replacen("forms = [\"webforms/", "forms = [\"webforms/sign-in.wcfrm\", \"webforms/report.wcfrm\", \"webforms/", 1);
    assert!(text.contains("webforms/sign-in.wcfrm"), "the template's manifest lists no forms:\n{text}");
    std::fs::write(&manifest, &text).unwrap();
    tools.call("open_project", &json!({"path": manifest.to_string_lossy()})).unwrap();
    let refused = tools.call("build", &json!({})).unwrap();
    let said = refused.to_string();
    assert!(
        refused["status"] != "built" && said.contains(&format!("the form `REPORT` shows the insight {ID}")) && said.contains("RequiresSignIn") && said.contains("report.wcfrm"),
        "a form showing an insight without RequiresSignIn: {refused}"
    );
    std::fs::write(folder.join("webforms/report.wcfrm"), report(true)).unwrap();
    // An application that checks its own sessions accepts no token, so it cannot show insights.
    let toml_path = folder.join("backend/backend.toml");
    let backend_toml = std::fs::read_to_string(&toml_path).unwrap_or_default();
    assert!(!backend_toml.lines().any(|l| l.trim() == "[auth]"), "the template's backend.toml has an [auth] table:\n{backend_toml}");
    std::fs::write(&toml_path, format!("{backend_toml}\n[auth]\nown_sessions = true\n")).unwrap();
    let refused = tools.call("build", &json!({})).unwrap();
    assert!(refused["status"] != "built" && refused.to_string().contains("auth.own_sessions = true"), "own sessions with insights: {refused}");
    std::fs::write(&toml_path, &backend_toml).unwrap();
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

    // Signed out, the reader is shown the application's sign-in form, and nothing about the insight is asked.
    const SIGN_IN: &str = "PowerRustCOBOL.mount(document.getElementById('pr-app')).then(a => { const s = JSON.parse(a.player.snapshot()); \
        return JSON.stringify(Object.values(s).map(i => ({ form: i.form, auth: !!(i.controls && i.controls['AUTH-1']), viewer: !!(i.controls && i.controls['VWR-INSIGHT']) }))); })";
    page.wait_for(&format!("({SIGN_IN}).then(t => JSON.parse(t).some(i => i.auth))"), 30)
        .unwrap_or_else(|e| panic!("the sign-in form did not show: {e}; {:?}; console {:?}", page.eval(SIGN_IN), page.console));
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let open: Value = serde_json::from_str(page.eval(SIGN_IN).unwrap().as_str().unwrap()).unwrap();
    assert!(open.as_array().unwrap().iter().all(|i| i["viewer"] == json!(false)), "the insight's form is not opened signed out: {open}");
    let frames: Value = page.eval("document.getElementById('pr-app').shadowRoot.querySelectorAll('iframe[data-pr-insight]').length").unwrap();
    assert_eq!(frames, json!(0), "no insight frame signed out");
    let program_calls = || mock::LOG.lock().unwrap().clone().unwrap_or_default().into_iter().filter(|l| l.starts_with("call:")).collect::<Vec<_>>();
    assert!(program_calls().is_empty(), "the Backend is not asked about the insight signed out: {:?}", program_calls());

    // Signed in, the page opens its form, whose Viewer shows the live version.
    page.eval(SIGN_IN_HELPERS).unwrap();
    sign_in(&mut page).unwrap_or_else(|e| panic!("sign-in: {e}"));
    let shown = format!("({VIEWER}).then(t => {{ const s = t && JSON.parse(t); return !!s && (s.version === '1' || s.error !== ''); }})");
    page.wait_for(&shown, 60).unwrap_or_else(|e| panic!("the Viewer did not settle after the sign-in: {e}; {}; {:?}; console {:?}; exceptions {:?}", viewer(&mut page), page.eval(SIGN_IN), page.console, page.exceptions));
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

    // The version was vouched for, and the page asked for its visuals' data through the host, signed in.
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
    // Published, it wears what the Studio showed: the page's own policy takes the styles.
    let worn = frame
        .eval(&format!(
            "(() => {{ const c = [...document.querySelectorAll('.pr-insight-card')]; const f = c.find((x) => x.dataset.visual === {first:?}); const o = c.find((x) => x !== f); const s = getComputedStyle(f); const p = document.querySelector('.pr-insight-page');
            return JSON.stringify({{ radius: s.borderRadius, at: s.position, wide: Math.round(100 * f.offsetWidth / p.offsetWidth), glow: s.boxShadow.includes('76, 201, 240'), others: getComputedStyle(o).backdropFilter, moving: document.querySelectorAll('.pr-insight-page > .pr-bd-aurora svg').length }}); }})()"
        ))
        .unwrap();
    let worn: Value = serde_json::from_str(worn.as_str().unwrap()).unwrap();
    assert!((49..=50).contains(&worn["wide"].as_i64().unwrap()), "{worn}");
    assert_eq!((&worn["radius"], &worn["at"], &worn["glow"], &worn["others"], &worn["moving"]), (&json!("21px"), &json!("absolute"), &json!(true), &json!("blur(16px)"), &json!(4)), "{worn}");
    let asked: Vec<Value> = calls.lock().unwrap().iter().map(|c| serde_json::from_str(c).unwrap()).collect();
    assert_eq!(asked.iter().filter_map(query_of).filter(|q| q.get("IQ-VISUAL").and_then(Value::as_str) == Some("@manifest")).count(), 1, "{asked:#?}");
    let said = program_calls();
    assert!(!said.is_empty() && said.iter().all(|l| l.ends_with("(signed in)")), "every call came signed in: {said:?}");
    assert!(page.exceptions.is_empty() && frame.exceptions.is_empty(), "{:#?} {:#?}", page.exceptions, frame.exceptions);
    drop(frame);

    // The draft takes the real model, with rows by region and cost and margin hidden from a group: still built.
    std::fs::write(&model_path, &restricted_model).unwrap();
    let rebuilt = tools.call("build", &json!({})).unwrap();
    assert_eq!(rebuilt["status"], "built", "{rebuilt}");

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
    cobolt_insight::version::make_writable(&base);
    let _ = std::fs::remove_dir_all(&base);
    println!(
        "T62 in Chrome: refused without a sign-in form, for a form showing the insight without RequiresSignIn, and with auth.own_sessions; /insights/{ID} -> /insights/{ID}/, the sign-in form signed out and nothing asked; signed in, the application's page on PR-INSIGHT-1, its Viewer showing v1 (vouched) and filling the window, every call signed in; archived, 410 \"{}\"; {:.1} s",
        cobolt_web_bundle::csp::ARCHIVED_TEXT,
        started.elapsed().as_secs_f64()
    );
}
