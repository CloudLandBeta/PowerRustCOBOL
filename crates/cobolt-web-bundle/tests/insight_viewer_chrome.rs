// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T61: **a Viewer of a web form shows a published insight, in a real browser.** The Build's bundle around the
//! fixture program, with the player built from this tree, a main form that gains three Viewers, and the example's real
//! insight version deployed beside it as the web package lays it out (`insights/<id>/live.json`, `insights/<id>/vNNNN/`):
//!
//! - `insight:sales-performance-2026` resolves `@Live` to version 3, whose files are checked against its manifest; the
//!   control reports it as the desktop does (`Format`, `InsightVersion`, `Page`, the page count), and the page runs in
//!   an `<iframe sandbox="allow-scripts allow-modals">`. The page takes its host from the player, asks for each visual's data
//!   through it, and shows the answer, here the transport's refusal (the bundle has no Backend). The form's `Page`,
//!   `InsightMode` and `InsightFormFactor` reach the page; a tab the reader clicks in the page becomes the form's `Page`.
//! - a version whose `insight.json` changed after it was published is refused, with `LastError`, and no frame is drawn;
//! - an archived insight is refused, with `LastError`.
//!
//! With no Chrome on the machine (`CHROME` names one) the test says it was skipped, and why.

mod support;

use std::path::Path;

use cobolt_insight::fields::Catalog;
use cobolt_insight::model::{DataSource, Insight, SemanticModel};
use cobolt_insight::player::PlayerDoc;
use cobolt_wasm_abi::fixture::standard::MAIN_FORM;
use cobolt_web_bundle::devserver::{serve, ServeOptions};
use cobolt_web_bundle::insight::{assemble_insight_bundle, InsightBundleInput};
use cobolt_web_bundle::{assemble_bundle, BundleOptions, Isolation, PlayerInput};
use serde_json::{json, Value};
use support::backend::Backend;
use support::cdp::{find_chrome, Chrome, Page};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const ID: &str = "sales-performance-2026";

fn read(rel: &str) -> String {
    std::fs::read_to_string(format!("{ROOT}/{rel}")).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The example's insight as version `version` of a deployed application: its page's files and its manifest.
fn version_files(version: u32) -> Vec<(String, Vec<u8>)> {
    let sources: Vec<DataSource> = ["LEDGER", "CUSTMAST", "TICKETS", "TARGETS"].iter().map(|n| DataSource::from_toml(&read(&format!("examples/PowerInsights/insights/datasources/{n}.cdsrc"))).unwrap()).collect();
    let model = SemanticModel::from_toml(&read("examples/PowerInsights/insights/models/sales.csem")).unwrap();
    let mut insight = Insight::from_json(&read(&format!("examples/PowerInsights/insights/{ID}/insight.cins"))).unwrap();
    // The insight's own filters, for the page's bar (spec 124 T7).
    insight.filters = serde_json::from_value(json!([
        { "id": "f-region", "field": "region", "label": "Sales region", "kind": "values" },
        { "id": "f-revenue", "field": "revenue", "label": "Revenue", "kind": "range", "default": { "from": "5" } }])).unwrap();
    // Version 3 says nothing of where they go, as an insight made before the panel; version 4 has the panel.
    insight.filters_at = (version == 4).then_some(cobolt_insight::model::insight::FiltersAt::Panel);
    insight.notes = true;
    insight.ask = true;
    insight.export = vec!["JSON".into(), "XML".into()];
    let doc = PlayerDoc::freeze(&insight, &Catalog::new(&sources, Some(&model)).unwrap()).unwrap();
    let dir = format!("{ROOT}/assets/web-player");
    let (js, wasm) = (std::fs::read(format!("{dir}/parts/insight/insight.js")).unwrap(), std::fs::read(format!("{dir}/parts/insight/insight_bg.wasm")).unwrap());
    let b = assemble_insight_bundle(&InsightBundleInput { doc: &doc, sources: &sources, queries: &insight.queries, version, player: "2.1.0", part_js: &js, part_wasm: &wasm, entropy_len: 0 }).unwrap();
    b.files.iter().map(|f| (f.path.clone(), f.bytes.clone())).collect()
}

/// The Backend's folder: the same version published as the IDE publishes it, its bundle under `bundle/` and every file
/// in its `SHA256SUMS` (P13: what the Backend vouches for).
fn publish_for_backend(root: &Path, version: u32, bundle: &[(String, Vec<u8>)]) {
    use cobolt_insight::version::{publish_snapshot, VersionInfo};
    let mut insight = Insight::from_json(&read(&format!("examples/PowerInsights/insights/{ID}/insight.cins"))).unwrap();
    insight.notes = true;
    insight.ask = true;
    let mut files = vec![
        ("insight.cins".to_string(), insight.to_json().into_bytes()),
        ("model.csem".to_string(), read("examples/PowerInsights/insights/models/sales.csem").into_bytes()),
    ];
    for n in ["LEDGER", "CUSTMAST", "TICKETS", "TARGETS"] {
        files.push((format!("datasources/{n}.cdsrc"), read(&format!("examples/PowerInsights/insights/datasources/{n}.cdsrc")).into_bytes()));
    }
    files.extend(bundle.iter().map(|(p, b)| (format!("bundle/{p}"), b.clone())));
    let info = VersionInfo { format: 1, insight: ID.into(), number: version, label: format!("v{version}"), notes: String::new(), author: "ana".into(), time: "2026-12-14T12:00:00Z".into(), draft_hash: "sha256:00".into(), player: "2.1.0".into(), contract: 3 };
    publish_snapshot(&root.join("insights").join(ID).join("versions"), &info, &files).unwrap();
}

/// The `INSIGHT-QUERY` a call carries, wherever the frame holds it.
fn query_of(v: &Value) -> Option<&serde_json::Map<String, Value>> {
    match v {
        Value::Object(o) if o.contains_key("IQ-VISUAL") => Some(o),
        Value::Object(o) => o.values().find_map(query_of),
        Value::Array(a) => a.iter().find_map(query_of),
        _ => None,
    }
}

/// What this test's Backend answers: the manifest request as `INSIGHT-SERVICE` answers it (the shared engine, over the
/// published folder), and every visual "no data".
fn insight_service(root: &Path, call: &Value) -> Value {
    use cobolt_insight::service::{answer_run, Drafts, QUERY_LAYOUT};
    let Some(q) = query_of(call) else { return json!("pong") };
    let mut record = Vec::new();
    for (name, width) in QUERY_LAYOUT {
        let mut b = match &q.get(name) {
            Some(Value::String(t)) => t.clone().into_bytes(),
            Some(other) => other.to_string().into_bytes(),
            None => Vec::new(),
        };
        b.resize(width, b' ');
        record.extend(b);
    }
    let (status, message, json) = if q.get("IQ-VISUAL").and_then(Value::as_str) == Some(cobolt_insight::service::MANIFEST_VISUAL) {
        let (a, run) = answer_run(root, &record, &|_| String::new(), &[], "", 0, Drafts::Refused);
        let json = run.and_then(|r| r.answer(16000).ok()).map(|(j, _)| j).unwrap_or_default();
        (a.status.to_string(), a.message, json)
    } else if q.get("IQ-VISUAL").and_then(Value::as_str) == Some(cobolt_insight::notes::NOTES_VISUAL) {
        // The notes (M10), kept by the shared engine for the reader this Backend signed in.
        let claim = |c: &str| match c { "sub" => "u1", "name" => "Ana Lima", "regions" => "*", _ => "" }.to_string();
        let (a, run) = answer_run(root, &record, &claim, &[], "", 0, Drafts::Refused);
        (a.status.to_string(), a.message, run.map(|r| r.answer(262_144).unwrap().0).unwrap_or_default())
    } else if q.get("IQ-VISUAL").and_then(Value::as_str) == Some(cobolt_insight::ask::ASK_VISUAL) {
        // A question (M10): what a model would say.
        let weather = q["IQ-FILTERS"].as_str().unwrap().contains("weather");
        let plan = json!({ "type": "bar", "query": "q-ledger-pg", "title": "Best <b>channels</b>", "dim": "channel", "measure": "revenue", "sort": "desc" });
        ("00".to_string(), String::new(), if weather { json!({ "cannot": "There is no weather here." }) } else { json!({ "plan": plan }) }.to_string())
    } else if q.get("IQ-VISUAL").and_then(Value::as_str) == Some(cobolt_insight::ask::ASKED_VISUAL) {
        ("00".to_string(), String::new(), json!({ "columns": ["channel", "revenue"], "rows": [["Web", 1250.5], ["Store", 80]] }).to_string())
    } else if q.get("IQ-VISUAL").and_then(Value::as_str) == Some(cobolt_insight::service::VALUES_VISUAL) {
        ("00".to_string(), String::new(), json!({ "columns": ["region"], "rows": [["South"], ["North"]] }).to_string())
    } else {
        ("90".to_string(), "This test's Backend has no data.".to_string(), String::new())
    };
    json!({ "IA-STATUS": status, "IA-MESSAGE": message, "IA-TRUNCATED": "N", "IA-JSON-LEN": json.len(), "IA-JSON": json })
}

fn write(dir: &Path, rel: &str, bytes: &[u8]) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

fn viewer(id: &str, y: i32, source: &str) -> String {
    format!("  <Control id=\"{id}\" type=\"Viewer\" x=\"8\" y=\"{y}\" w=\"960\" h=\"640\"><Property name=\"ShowToolbar\">false</Property><Property name=\"Source\">{source}</Property></Control>\n")
}

/// The Viewers' properties, as the player holds them.
const PROPS: &str = r#"__pr.handle().then(a => {
  const s = JSON.parse(a.player.snapshot());
  const inst = Object.values(s).find(i => i.form === 'main-form');
  if (!inst) return null;
  // The snapshot names properties in lower case.
  const pick = (n) => { const c = inst.controls[n] || {}; return { format: c.format || '', version: c.insightversion || '', page: c.page || '', pages: c._pagecount || '', error: c.lasterror || '', loaded: c._loadedsource || '', archivedmark: c._insightarchived || '', filters: c.insightfilters || '' }; };
  return JSON.stringify({ live: pick('VWR-LIVE'), tampered: pick('VWR-TAMPERED'), archived: pick('VWR-ARCHIVED'), frames: [...__pr.root().querySelectorAll('iframe[data-pr-insight]')].map(f => ({ src: f.getAttribute('src'), sandbox: f.getAttribute('sandbox') })) });
})"#;

const HELPERS: &str = r#"
window.__pr = {
  app() { return document.getElementById('pr-app'); },
  root() { const a = this.app(); return a && a.shadowRoot; },
  handle() { return PowerRustCOBOL.mount(this.app()); },
  // Write a property of the live Viewer as the program would.
  set(prop, value) {
    return this.handle().then(a => {
      const s = JSON.parse(a.player.snapshot());
      const inst = Number(Object.entries(s).find(([, i]) => i.form === 'main-form')[0]);
      return a.player.invoke(inst, 'VWR-LIVE', 'SetProperty', [prop, value]);
    });
  },
  // Call a method of the live Viewer as the program would.
  invoke(method, args) {
    return this.handle().then(a => {
      const s = JSON.parse(a.player.snapshot());
      const inst = Number(Object.entries(s).find(([, i]) => i.form === 'main-form')[0]);
      return a.player.invoke(inst, 'VWR-LIVE', method, args);
    });
  },
};
true
"#;

fn props(p: &mut Page) -> Value {
    p.eval(PROPS).ok().and_then(|v| v.as_str().map(str::to_owned)).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null)
}

/// Evaluate `expr` in the page's frame until it is truthy.
fn frame_wait(f: &mut Page, expr: &str, secs: u64, what: &str) -> Value {
    f.wait_for(expr, secs).unwrap_or_else(|e| panic!("{what}: {e}\nframe console: {:#?}\nexceptions: {:#?}", f.console, f.exceptions))
}

#[test]
fn insight_viewer_chrome_a_web_forms_viewer_shows_a_verified_version_in_a_sandboxed_frame() {
    let Some(exe) = find_chrome() else {
        println!("SKIPPED: no Chrome was found (set CHROME to a Chrome or Chromium executable to run this test)");
        return;
    };
    let started = std::time::Instant::now();
    let player_out = support::built_player();
    // The Backend, with version 3 published in its folder: it vouches for that version's manifest (P13).
    let files = version_files(3);
    // Version 4, published since: `InsightRefresh` finds it once live.json names it (T63).
    let files_v4 = version_files(4);
    let backend_root = tempfile::tempdir().unwrap();
    publish_for_backend(backend_root.path(), 3, &files);
    publish_for_backend(backend_root.path(), 4, &files_v4);
    let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let root = backend_root.path().to_path_buf();
    // A file to replace the moment the Backend is asked to vouch: after the player has read and checked the version's
    // files, before the frame loads its page (the frame fetches `index.html` itself).
    let swap_on_vouch: std::sync::Arc<std::sync::Mutex<Option<(std::path::PathBuf, Vec<u8>)>>> = Default::default();
    let swap = swap_on_vouch.clone();
    // Whether the Backend has data for the channels' donut: only once the test comes to the export.
    let has_data = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let answers = has_data.clone();
    let backend = Backend::start_answering(
        0,
        0,
        calls.clone(),
        std::sync::Arc::new(move |call| {
            if query_of(call).and_then(|q| q.get("IQ-VISUAL")).and_then(Value::as_str) == Some(cobolt_insight::service::MANIFEST_VISUAL) {
                if let Some((path, bytes)) = swap.lock().unwrap().take() {
                    std::fs::write(path, bytes).unwrap();
                }
            }
            if answers.load(std::sync::atomic::Ordering::Relaxed) && query_of(call).is_some_and(|q| q["IQ-VISUAL"] == "v-donut") {
                let json = json!({ "columns": ["channel", "revenue"], "rows": [["Web", 1250.5], ["Store, north", 80]] }).to_string();
                return json!({ "IA-STATUS": "00", "IA-MESSAGE": "", "IA-TRUNCATED": "N", "IA-JSON-LEN": json.len(), "IA-JSON": json });
            }
            insight_service(&root, call)
        }),
    );
    let mut input = support::input_with(
        PlayerInput { plain: Some(support::player_variant(&player_out, "plain")), parts: support::player_parts(&player_out), ..Default::default() },
        BundleOptions { isolation: Isolation::RequireCorp, insights: true, backend_origins: vec![backend.url()], ..Default::default() },
    );
    for f in input.forms.iter_mut().filter(|f| f.name == MAIN_FORM) {
        let viewers = viewer("VWR-LIVE", 420, &format!("insight:{ID}")) + &viewer("VWR-TAMPERED", 1100, &format!("insight:{ID}@5")) + &viewer("VWR-ARCHIVED", 1780, "insight:gone");
        f.cfrm = f.cfrm.replace("</Form>", &format!("{viewers}</Form>"));
    }
    let out = assemble_bundle(&input).unwrap_or_else(|e| panic!("{e}"));
    let dir = tempfile::tempdir().unwrap();
    support::write_bundle(&out, dir.path());

    // As the web package deploys them: the live pointer, version 3, a version 5 whose document changed after it was
    // published (its manifest still lists the old hash), and an archived insight.
    write(dir.path(), &format!("insights/{ID}/live.json"), br#"{"version":3,"archived":false}"#);
    for (path, bytes) in &files {
        write(dir.path(), &format!("insights/{ID}/v0003/{path}"), bytes);
        let bytes = match path.as_str() {
            "manifest.json" => {
                let mut m: Value = serde_json::from_slice(bytes).unwrap();
                m["version"] = json!(5);
                serde_json::to_vec(&m).unwrap()
            }
            "insight.json" => [bytes.as_slice(), b" "].concat(),
            _ => bytes.clone(),
        };
        write(dir.path(), &format!("insights/{ID}/v0005/{path}"), &bytes);
    }
    for (path, bytes) in &files_v4 {
        write(dir.path(), &format!("insights/{ID}/v0004/{path}"), bytes);
    }
    write(dir.path(), "insights/gone/live.json", br#"{"version":1,"archived":true}"#);

    let server = serve(dir.path(), "127.0.0.1:0", ServeOptions { isolation: Isolation::RequireCorp, ..Default::default() }).unwrap();
    let chrome = Chrome::launch(&exe).unwrap_or_else(|e| panic!("{e}"));
    let mut page = chrome.new_page().unwrap_or_else(|e| panic!("{e}"));
    page.resize(1280, 900).unwrap();
    page.navigate(&format!("{}/index.html", server.url())).unwrap();
    page.wait_through_navigation("!!window.PowerRustCOBOL && !!document.getElementById('pr-app')", 40).unwrap_or_else(|e| panic!("the page did not load: {e}"));
    page.eval(HELPERS).unwrap();
    let settled = "(" .to_owned() + PROPS + ").then(t => { if (!t) return false; const s = JSON.parse(t); return s.live.version === '3' && s.tampered.error !== '' && s.archived.error !== ''; })";
    if let Err(e) = page.wait_for(&settled, 60) {
        panic!("the Viewers did not settle: {e}\n{}\nconsole: {:#?}\nexceptions: {:#?}\nlog: {:#?}", props(&mut page), page.console, page.exceptions, page.browser_log);
    }
    let s = props(&mut page);
    // The live version, reported as the desktop reports it, in a sandboxed frame of its own page.
    assert_eq!((s["live"]["format"].as_str(), s["live"]["page"].as_str(), s["live"]["error"].as_str()), (Some("Insight"), Some("1"), Some("")), "{s}");
    assert!(s["live"]["pages"].as_str().unwrap().parse::<u32>().unwrap() >= 2, "the example has pages to move between: {s}");
    assert_eq!(s["frames"], json!([{ "src": format!("insights/{ID}/v0003/index.html"), "sandbox": "allow-scripts allow-modals" }]), "one frame, the verified version's, sandboxed: {s}");
    // The frame fills the Viewer's content box (960 x 640, no toolbar, less the Viewer's own padding and border).
    let fit: Value = page
        .eval("(() => { const r = __pr.root(); const e = r.querySelector('[data-pr-form=\"main-form\"] [data-name=\"VWR-LIVE\"]'), v = e.getBoundingClientRect(), s = getComputedStyle(e); const f = r.querySelector('iframe[data-pr-insight]').getBoundingClientRect(); const edge = (side) => parseFloat(s['padding' + side]) + parseFloat(s['border' + side + 'Width']); return { cw: v.width - edge('Left') - edge('Right'), ch: v.height - edge('Top') - edge('Bottom'), fw: f.width, fh: f.height }; })()")
        .unwrap();
    let close = |a: &str, b: &str| (fit[a].as_f64().unwrap() - fit[b].as_f64().unwrap()).abs() <= 1.0;
    assert!(close("cw", "fw") && close("ch", "fh") && fit["fw"].as_f64().unwrap() > 900.0, "the frame fills the Viewer's content box: {fit}");
    // The tampered version and the archived insight: refused, with a reason, and no frame.
    let tampered = s["tampered"]["error"].as_str().unwrap();
    assert!(tampered.contains("insight.json does not match its manifest") && tampered.contains("Version 5"), "{tampered}");
    assert!(s["archived"]["error"].as_str().unwrap().contains("archived"), "{s}");
    assert_eq!((s["tampered"]["format"].as_str(), s["tampered"]["loaded"].as_str()), (Some(""), Some("")), "nothing of a refused version is shown: {s}");

    // The Backend was asked to vouch for the manifest, once, before the page was shown.
    let asked: Vec<Value> = calls.lock().unwrap().iter().map(|c| serde_json::from_str(c).unwrap()).collect();
    let manifests = asked.iter().filter(|c| query_of(c).and_then(|q| q.get("IQ-VISUAL")).and_then(Value::as_str) == Some("@manifest")).count();
    assert_eq!(manifests, 1, "one manifest request for the one version shown: {asked:#?}");

    // Inside the frame: its own origin is opaque; it took its host, asked for its visuals' data through it, and shows
    // the Backend's answer.
    let target = {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let frames = chrome.frames().unwrap();
            if let Some(f) = frames.iter().find(|f| f["url"].as_str().is_some_and(|u| u.ends_with("/v0003/index.html"))) {
                break f.clone();
            }
            assert!(std::time::Instant::now() < deadline, "the page's frame is not a target: {frames:#?}");
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    };
    let mut frame = chrome.attach(target["webSocketDebuggerUrl"].as_str().unwrap()).unwrap();
    let refused = frame_wait(
        &mut frame,
        "(() => { const m = [...document.querySelectorAll('.pr-insight-message')].map(p => p.textContent); return m.length > 0 && m.every(t => t.includes('has no data')) ? m.length : 0; })()",
        30,
        "each visual shows its call's refusal",
    );
    let inside: Value = serde_json::from_str(
        frame
            .eval("JSON.stringify({ origin: self.origin, rules: [...document.styleSheets].reduce((n, s) => n + s.cssRules.length, 0), notice: document.querySelector('.pr-insight-notice').hidden, tabs: [...document.querySelectorAll('.pr-insight-tabs button')].map(b => b.dataset.page), current: document.querySelector('.pr-insight-tabs button[aria-current=\"page\"]')?.dataset.page })")
            .unwrap()
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(inside["origin"], "null", "{inside}");
    assert!(inside["rules"].as_u64().unwrap_or(0) > 10 && inside["notice"] == true, "laid out with its stylesheet, no notice: {inside}");
    let tabs: Vec<String> = inside["tabs"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_owned()).collect();
    assert_eq!(inside["current"].as_str(), Some(tabs[0].as_str()), "{inside}");

    // The golden pictures of Phase 1, drawn through the browser host: the shared golden cases drawn by the page's own
    // insight.wasm, in its sandboxed frame, before any selection, equal the golden files byte for byte.
    let golden_dir = Path::new(ROOT).join("crates/cobolt-web-player/parts/insight/tests/golden");
    let cases: Value = serde_json::from_str(&std::fs::read_to_string(golden_dir.join("cases.json")).unwrap()).unwrap();
    let drawn_in_chrome: Value = serde_json::from_str(
        frame
            .eval(&format!(
                "import(new URL('insight.js', location.href).href).then(m => JSON.stringify(Object.fromEntries({}.map(c => [c.file, JSON.parse(m.draw(JSON.stringify(c))).markup]))))",
                cases["cases"]
            ))
            .unwrap_or_else(|e| panic!("the page's part did not draw the golden cases: {e}; frame console {:?}", frame.console))
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let mut goldens = 0;
    for c in cases["cases"].as_array().unwrap() {
        let file = c["file"].as_str().unwrap();
        let want = std::fs::read_to_string(golden_dir.join(file)).unwrap();
        let got = drawn_in_chrome[file].as_str().unwrap_or_default();
        assert_eq!(got, want.trim_end(), "{file}, drawn by the shipped insight.wasm in the browser host's frame, is not its golden picture");
        goldens += 1;
    }

    // Spec 124 T7 (R12, R16): the insight's filters are a bar of the page. Opening the list asks the Backend for its
    // values, through the same gate as every call; ticking one asks the visuals with its field again, carrying it; the
    // choice stays on the next page and goes with its ×.
    let bar = |frame: &mut Page, expr: &str| frame.eval(&format!("(() => {{ const bar = document.querySelector('.pr-insight-bar'); return {expr}; }})()")).unwrap();
    assert_eq!(bar(&mut frame, "[...bar.querySelectorAll('[data-filter]')].map(f => f.dataset.filter).join()"), "f-region,f-revenue");
    assert_eq!(bar(&mut frame, "bar.querySelector('[data-end=from]').value"), "5", "the range starts at its default");
    bar(&mut frame, "bar.querySelector('summary').click()");
    frame_wait(&mut frame, "document.querySelectorAll('.pr-insight-bar details[open] input[type=checkbox]').length === 2", 10, "the list shows the values the Backend answered");
    assert_eq!(bar(&mut frame, "[...bar.querySelectorAll('input[type=checkbox]')].map(i => i.value).join()"), "North,South");
    let carried = |calls: &std::sync::Mutex<Vec<String>>, what: &str| {
        let calls: Vec<Value> = calls.lock().unwrap().iter().map(|c| serde_json::from_str(c).unwrap()).collect();
        calls.iter().filter_map(query_of).filter(|q| q["IQ-FILTERS"].as_str().is_some_and(|f| f.contains(what))).count()
    };
    assert!(carried(&calls, r#"{"field":"revenue","from":"5"}"#) > 0, "the first calls carry the default");
    assert_eq!(carried(&calls, "South"), 0);
    bar(&mut frame, "bar.querySelector('input[value=South]').click()");
    frame_wait(&mut frame, "document.querySelector('.pr-insight-bar summary').textContent.includes('South')", 10, "the filter shows what it keeps");
    page.wait_for("new Promise(r => setTimeout(() => r(true), 300))", 5).unwrap();
    assert!(carried(&calls, r#"{"field":"region","values":["South"]}"#) > 0, "the visuals with a region are asked again");
    frame.eval(&format!("document.querySelector('.pr-insight-tabs button[data-page={}]').click(), true", json!(tabs[1]))).unwrap();
    frame_wait(&mut frame, &format!("document.querySelector('.pr-insight-tabs button[aria-current=\"page\"]')?.dataset.page === {} && document.querySelector('.pr-insight-bar summary').textContent.includes('South')", json!(tabs[1])), 10, "the filter stays on the next page");
    bar(&mut frame, "bar.querySelector('button[data-clear=region]').click()");
    frame_wait(&mut frame, "!document.querySelector('.pr-insight-bar button[data-clear=region]')", 10, "its × clears it");
    frame.eval(&format!("document.querySelector('.pr-insight-tabs button[data-page={}]').click(), true", json!(tabs[0]))).unwrap();

    // The form's Page reaches the page; the reader's tab reaches the form's Page.
    page.eval("__pr.set('Page', '2')").unwrap();
    frame_wait(&mut frame, &format!("document.querySelector('.pr-insight-tabs button[aria-current=\"page\"]')?.dataset.page === {}", json!(tabs[1])), 10, "the form's Page 2 shows the second page");
    frame.eval(&format!("document.querySelector('.pr-insight-tabs button[data-page={}]').click(), true", json!(tabs[0]))).unwrap();
    page.wait_for(&("(".to_owned() + PROPS + ").then(t => JSON.parse(t).live.page === '1')"), 10).unwrap_or_else(|e| panic!("the reader's tab did not become the form's Page: {e}; {}", props(&mut page)));
    // The notes (M10): shown once the form allows them, written about the insight, a page or a visual, and kept by the
    // Backend under the name it knows. What a person writes is text, whatever it looks like.
    assert_eq!(frame.eval("document.querySelector('.pr-insight-notes-open').hidden && !document.querySelector('.pr-insight-mark')").unwrap(), true, "the form does not allow notes yet");
    page.eval("__pr.set('InsightAllowNotes', 'true')").unwrap();
    frame_wait(&mut frame, "!document.querySelector('.pr-insight-notes-open').hidden && document.querySelectorAll('.pr-insight-mark').length > 0", 10, "InsightAllowNotes shows the notes");
    frame.eval("document.querySelector('.pr-insight-mark').click(), true").unwrap();
    frame_wait(&mut frame, "document.activeElement?.tagName === 'TEXTAREA'", 10, "a visual's mark opens the panel to write");
    let on_visual = frame.eval("document.querySelector('.pr-insight-new select').selectedOptions[0].textContent === document.querySelector('.pr-insight-card .pr-insight-title').textContent").unwrap();
    assert_eq!(on_visual, true, "the note is about that visual");
    let write_note = |frame: &mut Page, area: &str, text: &str| frame.eval(&format!("(() => {{ const a = document.querySelector('{area} textarea'); a.value = {}; a.parentElement.querySelector('.pr-insight-put').click(); return true; }})()", json!(text))).unwrap();
    write_note(&mut frame, ".pr-insight-new", "<img src=x onerror=alert(1)> why, @ana.lima?");
    frame_wait(&mut frame, "document.querySelectorAll('.pr-insight-thread').length === 1 && document.querySelector('.pr-insight-notes-open').textContent === 'Notes (1)'", 10, "the note is there");
    let noted: Value = serde_json::from_str(frame.eval("JSON.stringify({ text: document.querySelector('.pr-insight-said').textContent, images: document.querySelectorAll('.pr-insight-notes img').length, by: document.querySelector('.pr-insight-by b').textContent, named: document.querySelector('.pr-insight-said b').textContent, me: !!document.querySelector('.pr-insight-said-by.pr-insight-named'), mark: document.querySelector('.pr-insight-mark').textContent, left: document.querySelector('.pr-insight-new textarea').value })").unwrap().as_str().unwrap()).unwrap();
    assert_eq!(noted, json!({ "text": "<img src=x onerror=alert(1)> why, @ana.lima?", "images": 0, "by": "Ana Lima", "named": "@ana.lima", "me": true, "mark": "✎ 1", "left": "" }));
    let does = |frame: &mut Page, label: &str| frame.eval(&format!("[...document.querySelectorAll('.pr-insight-thread .pr-insight-do')].find(b => b.textContent === {}).click(), true", json!(label))).unwrap();
    does(&mut frame, "Answer");
    write_note(&mut frame, ".pr-insight-thread", "A strike.");
    frame_wait(&mut frame, "document.querySelectorAll('.pr-insight-thread .pr-insight-said').length === 2", 10, "the answer is in its conversation");
    // A refusal is said, and what was written is kept.
    write_note(&mut frame, ".pr-insight-new", "\u{7}no");
    frame_wait(&mut frame, "document.querySelector('.pr-insight-problem')?.textContent.includes('plain text') && document.querySelector('.pr-insight-new textarea').value.endsWith('no')", 10, "a refused note stays to be corrected");
    does(&mut frame, "Resolve");
    frame_wait(&mut frame, "document.querySelectorAll('.pr-insight-thread').length === 0 && document.querySelector('.pr-insight-notes-open').textContent === 'Notes'", 10, "a resolved note is out of the way");
    frame.eval("document.querySelector('.pr-insight-notes input[type=checkbox]').click(), true").unwrap();
    frame_wait(&mut frame, "document.querySelector('.pr-insight-thread')?.textContent.includes('Resolved by Ana Lima')", 10, "and is shown on demand");
    frame.eval("document.querySelector('.pr-insight-close').click(), true").unwrap();
    // Export (§13): the formats the form allows, or the insight's own list; the files hold what the page shows, and the
    // player saves them, as the sandboxed frame may not. The downloads are kept here instead of written to a disk.
    page.eval("window.__saved = []; { const blobs = new Map(), make = URL.createObjectURL.bind(URL); URL.createObjectURL = b => { const u = make(b); blobs.set(u, b.text()); return u; }; const click = HTMLAnchorElement.prototype.click; HTMLAnchorElement.prototype.click = function () { if (!this.download) return click.call(this); const name = this.download; blobs.get(this.href).then(text => __saved.push({ name, text })); }; } true").unwrap();
    let offers = |frame: &mut Page| frame.eval("(() => { const e = document.querySelector('.pr-insight-export'); return e.hidden ? 'hidden' : [...e.querySelectorAll('button')].map(b => b.textContent).join(); })()").unwrap();
    assert_eq!(offers(&mut frame), "hidden", "the form allows no export yet");
    has_data.store(true, std::sync::atomic::Ordering::Relaxed);
    // Without the range every visual with a revenue is asked again.
    bar(&mut frame, "bar.querySelector('button[data-clear=revenue]').click()");
    frame_wait(&mut frame, "!document.querySelector('[data-visual=\"v-donut\"] .pr-insight-message')", 10, "the donut has its data");
    page.eval("__pr.set('InsightAllowExport', 'CSV, PDF')").unwrap();
    frame_wait(&mut frame, "!document.querySelector('.pr-insight-export').hidden", 10, "InsightAllowExport shows the button");
    assert_eq!(offers(&mut frame), "CSV", "the formats of data the form lists");
    let save = |frame: &mut Page, page: &mut Page, n: usize| {
        frame.eval("document.querySelector('.pr-insight-export summary').click(), document.querySelector('.pr-insight-export button').click(), true").unwrap();
        page.wait_for(&format!("__saved.length === {n}"), 10).unwrap_or_else(|e| panic!("nothing was saved: {e}\nframe: {:#?}", frame.console));
        page.eval(&format!("JSON.stringify(__saved[{}])", n - 1)).unwrap().as_str().map(|s| serde_json::from_str::<Value>(s).unwrap()).unwrap()
    };
    assert_eq!(save(&mut frame, &mut page, 1), json!({ "name": format!("{ID}-overview.csv"), "text": "channel,revenue\r\nWeb,1250.5\r\n\"Store, north\",80\r\n" }));
    assert!(frame.eval("document.querySelector('.pr-insight-export').open").unwrap() == false, "the list closes");
    page.eval("__pr.set('InsightAllowExport', 'Insight')").unwrap();
    frame_wait(&mut frame, "document.querySelectorAll('.pr-insight-export button').length === 2", 10, "the insight's own list");
    assert_eq!(offers(&mut frame), "JSON,XML");
    let json_file = save(&mut frame, &mut page, 2);
    assert!(json_file["name"] == format!("{ID}-overview.json") && serde_json::from_str::<Value>(json_file["text"].as_str().unwrap()).unwrap().to_string().contains("Store, north"), "{json_file}");
    // Explain (§13): each card with an answer offers it; the panel's sentences cite their rows, as text, and follow the
    // data while it is open.
    assert_eq!(frame.eval("[...document.querySelectorAll('.pr-insight-why')].map(b => b.closest('[data-visual]').dataset.visual).join()").unwrap(), "v-donut", "only a visual with data has something to explain");
    frame.eval("document.querySelector('.pr-insight-why').click(), true").unwrap();
    let explained = |frame: &mut Page| frame.eval("(() => { const e = document.querySelector('.pr-insight-explained'); return e.hidden ? 'hidden' : [...e.querySelectorAll('li > p, .pr-insight-quiet')].map(p => p.textContent).join('|'); })()").unwrap().as_str().unwrap().to_owned();
    let said = explained(&mut frame);
    assert!(said.contains("|Web has the highest ") && said.contains(": 1,250.5, 94% of the total.|Store, north has the lowest "), "{said}");
    assert_eq!(frame.eval("(() => { const d = document.querySelectorAll('.pr-insight-explained details')[1]; d.open = true; return [d.querySelector('summary').textContent, ...[...d.querySelectorAll('td')].map(t => t.textContent)].join('|'); })()").unwrap(), "The row used|Web|1,250.5");
    assert_eq!(frame.eval("document.activeElement.className").unwrap(), "pr-insight-close");
    frame.eval("document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })), true").unwrap();
    assert_eq!(explained(&mut frame), "hidden");
    assert_eq!(frame.eval("document.activeElement.className").unwrap(), "pr-insight-why", "the focus goes back to the button");
    // The form took it back: the button goes.
    page.eval("__pr.set('InsightAllowExport', '')").unwrap();
    frame_wait(&mut frame, "document.querySelector('.pr-insight-export').hidden", 10, "an empty InsightAllowExport hides the button");
    has_data.store(false, std::sync::atomic::Ordering::Relaxed);
    // Asking in words (M10): the bar is there once the form allows it; the visual a model chose is shown above the
    // page's own, its title as text; the form is told, and may ask too.
    assert_eq!(frame.eval("document.querySelector('.pr-insight-ask').hidden").unwrap(), true, "the form does not allow questions yet");
    page.eval("__pr.invoke('InsightAsk', ['Best channels?'])").unwrap();
    page.wait_for(&("(".to_owned() + PROPS + ").then(t => JSON.parse(t).live.error.includes('InsightAskBar'))"), 10).unwrap_or_else(|e| panic!("InsightAsk without the bar: {e}; {}", props(&mut page)));
    page.eval("__pr.set('InsightAskBar', 'true')").unwrap();
    frame_wait(&mut frame, "!document.querySelector('.pr-insight-ask').hidden", 10, "InsightAskBar shows the bar");
    let put = |frame: &mut Page, q: &str| frame.eval(&format!("(() => {{ const i = document.querySelector('.pr-insight-ask input'); i.value = {}; i.dispatchEvent(new KeyboardEvent('keydown', {{ key: 'Enter' }})); return true; }})()", json!(q))).unwrap();
    put(&mut frame, "Best channels?");
    frame_wait(&mut frame, "!!document.querySelector('.pr-insight-asked .pr-insight-card svg')", 10, "the visual that answers is drawn");
    let shown: Value = serde_json::from_str(frame.eval("JSON.stringify({ title: document.querySelector('.pr-insight-asked .pr-insight-title').textContent, bold: document.querySelectorAll('.pr-insight-asked b').length, shows: document.querySelector('.pr-insight-shows').textContent, left: document.querySelector('.pr-insight-ask input').value })").unwrap().as_str().unwrap()).unwrap();
    assert_eq!((shown["title"].as_str(), shown["bold"].as_u64(), shown["left"].as_str()), (Some("Best <b>channels</b>"), Some(0), Some("")), "{shown}");
    assert!(shown["shows"].as_str().unwrap().contains("by Channel"), "{shown}");
    put(&mut frame, "What is the weather?");
    frame_wait(&mut frame, "document.querySelector('.pr-insight-ask p').textContent === 'There is no weather here.' && document.querySelectorAll('.pr-insight-asked .pr-insight-card').length === 1", 10, "a question it cannot answer says why");
    page.eval("__pr.invoke('InsightAsk', ['Best channels?'])").unwrap();
    frame_wait(&mut frame, "document.querySelectorAll('.pr-insight-asked .pr-insight-card').length === 2", 10, "InsightAsk asks in the page");
    // A filter of the page reaches them.
    let before = carried(&calls, "South");
    bar(&mut frame, "bar.querySelector('details').open || bar.querySelector('summary').click()");
    frame_wait(&mut frame, "!!document.querySelector('.pr-insight-bar input[value=South]')", 10, "the filter's list");
    bar(&mut frame, "bar.querySelector('input[value=South]').click()");
    page.wait_for("new Promise(r => setTimeout(() => r(true), 400))", 5).unwrap();
    assert!(carried(&calls, "South") > before);
    bar(&mut frame, "bar.querySelector('button[data-clear=region]').click()");
    frame.eval("document.querySelectorAll('.pr-insight-asked-drop').forEach(b => b.click()), true").unwrap();
    frame_wait(&mut frame, "document.querySelector('.pr-insight-asked').hidden", 10, "each × removes its visual");
    // The mode reaches the page.
    page.eval("__pr.set('InsightMode', 'ReadOnly')").unwrap();
    frame_wait(&mut frame, "document.querySelector('[data-mode]')?.dataset.mode === 'readonly'", 10, "InsightMode ReadOnly reaches the page");
    assert_eq!(bar(&mut frame, "bar.inert"), true, "the filters are not the reader's to set in ReadOnly");

    // T63: the methods, as the program calls them. InsightGoToPage moves the form's Page and the page with it.
    page.eval(&format!("__pr.invoke('InsightGoToPage', [{}])", json!(tabs[1]))).unwrap();
    frame_wait(&mut frame, &format!("document.querySelector('.pr-insight-tabs button[aria-current=\"page\"]')?.dataset.page === {}", json!(tabs[1])), 10, "InsightGoToPage shows the second page");
    assert_eq!(props(&mut page)["live"]["page"], "2");
    page.eval("__pr.invoke('InsightGoToPage', ['no-such-page'])").unwrap();
    page.wait_for(&("(".to_owned() + PROPS + ").then(t => JSON.parse(t).live.error.includes('no-such-page'))"), 10).unwrap_or_else(|e| panic!("a page it does not have: {e}; {}", props(&mut page)));
    assert!(page.exceptions.is_empty(), "the player threw: {:#?}", page.exceptions);
    assert!(frame.exceptions.is_empty(), "the page threw: {:#?}", frame.exceptions);
    drop(frame);

    // InsightRefresh with version 4 live: read, checked and vouched for as at the start, then shown in a frame of its
    // own on the page the reader was on.
    write(dir.path(), &format!("insights/{ID}/live.json"), br#"{"version":4,"archived":false}"#);
    page.eval("__pr.invoke('InsightRefresh', [])").unwrap();
    let to_v4 = "(".to_owned() + PROPS + &format!(").then(t => {{ const s = t && JSON.parse(t); return !!s && s.live.version === '4' && s.frames.length === 1 && s.frames[0].src === 'insights/{ID}/v0004/index.html'; }})");
    page.wait_for(&to_v4, 30).unwrap_or_else(|e| panic!("InsightRefresh did not show version 4: {e}; {}", props(&mut page)));
    let s4 = props(&mut page);
    assert_eq!(s4["live"]["page"], "2", "the reader stays on the page they were on: {s4}");
    let asked: Vec<Value> = calls.lock().unwrap().iter().map(|c| serde_json::from_str(c).unwrap()).collect();
    let vouched: Vec<&str> = asked.iter().filter_map(query_of).filter(|q| q.get("IQ-VISUAL").and_then(Value::as_str) == Some("@manifest")).filter_map(|q| q.get("IQ-VERSION").and_then(Value::as_str)).collect();
    assert_eq!(vouched.iter().map(|v| v.trim()).collect::<Vec<_>>(), ["3", "4"], "version 4 was vouched for before it was shown");
    // Version 4 has its filters in the panel: the bar's controls are in it, and folding it gives the page its width.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let v4 = loop {
        let frames = chrome.frames().unwrap();
        if let Some(f) = frames.iter().find(|f| f["url"].as_str().is_some_and(|u| u.ends_with("/v0004/index.html"))) {
            break f.clone();
        }
        assert!(std::time::Instant::now() < until, "version 4's frame is not a target: {frames:#?}");
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    let mut frame = chrome.attach(v4["webSocketDebuggerUrl"].as_str().unwrap()).unwrap();
    frame_wait(&mut frame, "document.querySelectorAll('.pr-insight-side .pr-insight-bar [data-filter]').length === 2", 10, "the filters are not in the panel");
    let now = |frame: &mut Page, expr: &str| frame.eval(&format!("(() => {{ const side = document.querySelector('.pr-insight-side'), main = document.querySelector('.pr-insight-main'); return {expr}; }})()")).unwrap();
    if now(&mut frame, "side.classList.contains('pr-sheet')") == true {
        // The Viewer is narrow: the panel is a sheet over the page.
        now(&mut frame, "document.querySelector('.pr-insight-filters-open').click()");
        frame_wait(&mut frame, "getComputedStyle(document.querySelector('.pr-insight-side')).visibility === 'visible'", 10, "the sheet does not open");
        now(&mut frame, "side.querySelector('[data-fold]').click()");
        frame_wait(&mut frame, "getComputedStyle(document.querySelector('.pr-insight-side')).visibility === 'hidden'", 10, "the sheet does not close");
    } else {
        let open = now(&mut frame, "main.offsetWidth").as_f64().unwrap();
        now(&mut frame, "side.querySelector('[data-fold]').click()");
        assert!(now(&mut frame, "main.offsetWidth").as_f64().unwrap() > open + 200.0, "folding the panel gives the page its width");
        now(&mut frame, "side.querySelector('[data-unfold]').click()");
        assert_eq!(now(&mut frame, "main.offsetWidth").as_f64().unwrap(), open);
    }
    assert!(frame.exceptions.is_empty(), "the page threw: {:#?}", frame.exceptions);
    drop(frame);
    // Archived since: raised once, and the page stays.
    write(dir.path(), &format!("insights/{ID}/live.json"), br#"{"version":4,"archived":true}"#);
    page.eval("__pr.invoke('InsightRefresh', [])").unwrap();
    page.wait_for(&("(".to_owned() + PROPS + ").then(t => JSON.parse(t).live.archivedmark === '1')"), 20).unwrap_or_else(|e| panic!("InsightRefresh did not find it archived: {e}; {}", props(&mut page)));
    let archived = props(&mut page);
    assert_eq!((archived["live"]["version"].as_str(), archived["frames"].as_array().map(Vec::len)), (Some("4"), Some(1)), "the page stays: {archived}");
    write(dir.path(), &format!("insights/{ID}/live.json"), br#"{"version":3,"archived":false}"#);
    assert!(page.exceptions.is_empty(), "the player threw: {:#?}", page.exceptions);

    // P13: the web folder's manifest replaced by another that still lists every file's hash (here the same manifest,
    // written compactly). The player's own checks pass; the Backend does not vouch for it, so nothing is shown.
    let kept = dir.path().join(format!("insights/{ID}/v0003/manifest.json"));
    let m: Value = serde_json::from_slice(&std::fs::read(&kept).unwrap()).unwrap();
    std::fs::write(&kept, serde_json::to_vec(&m).unwrap()).unwrap();
    page.navigate(&format!("{}/index.html", server.url())).unwrap();
    page.wait_through_navigation("!!window.PowerRustCOBOL && !!document.getElementById('pr-app')", 40).unwrap();
    page.eval(HELPERS).unwrap();
    let refused_live = "(".to_owned() + PROPS + ").then(t => t && JSON.parse(t).live.error !== '')";
    page.wait_for(&refused_live, 60).unwrap_or_else(|e| panic!("the forged manifest was not refused: {e}; {}", props(&mut page)));
    let forged = props(&mut page);
    let why = forged["live"]["error"].as_str().unwrap().to_owned();
    assert_eq!(why, format!("Version 3 of the insight \"{ID}\" was not shown: the Backend did not vouch for its manifest (The manifest.json the web server gave for version 3 of {ID} is not the published one.)"));
    assert_eq!((forged["live"]["format"].as_str(), forged["frames"].clone()), (Some(""), json!([])), "nothing of it is shown: {forged}");
    assert!(page.exceptions.is_empty(), "the player threw: {:#?}", page.exceptions);

    // A page that never says hello (its `index.html` checked by the player, then served to the frame as something else): the
    // Viewer does not stay blank and untold. Past the deadline its frame goes and the form is told.
    let original = files.iter().find(|(p, _)| p == "manifest.json").unwrap().1.clone();
    std::fs::write(&kept, &original).unwrap();
    let index = dir.path().join(format!("insights/{ID}/v0003/index.html"));
    let page_html = std::fs::read(&index).unwrap();
    *swap_on_vouch.lock().unwrap() = Some((index.clone(), b"<!doctype html><html><body>silent</body></html>".to_vec()));
    page.navigate(&format!("{}/index.html", server.url())).unwrap();
    page.wait_through_navigation("!!window.PowerRustCOBOL && !!document.getElementById('pr-app')", 40).unwrap();
    page.eval(HELPERS).unwrap();
    let silent_shown = "(".to_owned() + PROPS + ").then(t => { const s = t && JSON.parse(t); return !!s && s.frames.length === 1; })";
    page.wait_for(&silent_shown, 40).unwrap_or_else(|e| panic!("the silent page's frame was not drawn: {e}; {}", props(&mut page)));
    let told = "(".to_owned() + PROPS + ").then(t => t && JSON.parse(t).live.error !== '')";
    page.wait_for(&told, 40).unwrap_or_else(|e| panic!("a page that never said hello was not reported: {e}; {}", props(&mut page)));
    let silent = props(&mut page);
    assert_eq!(silent["live"]["error"].as_str(), Some(format!("Version 3 of the insight \"{ID}\" was not shown: its page did not start within 20 seconds").as_str()), "{silent}");
    assert_eq!(silent["frames"], json!([]), "its frame went: {silent}");
    std::fs::write(&index, page_html).unwrap();
    assert!(page.exceptions.is_empty(), "the player threw: {:#?}", page.exceptions);
    drop(page);
    server.stop();
    backend.kill();
    println!(
        "T61 in Chrome: insight:{ID} resolved to v3 and verified, shown in a sandboxed frame ({} visuals asked through the host and showed its answer; the {goldens} golden pictures drawn there by the shipped insight.wasm); Page both ways and InsightMode reached the page; InsightGoToPage moved it, and InsightRefresh showed v4 (vouched) on the same page, then found it archived; a changed insight.json was refused (`{tampered}`), an archived insight too; a manifest the Backend did not vouch for was refused (`{why}`); a page that never said hello was reported; {:.1} s",
        refused,
        started.elapsed().as_secs_f64()
    );
}
