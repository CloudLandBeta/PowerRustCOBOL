// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 M12, end to end on the iOS simulator: an iPhone project whose form shows an insight is built by the `build`
//! tool — its Web bundle, which carries the insight's live version, then the simulator application — and started there.
//! The Viewer's page is in the package, framed from the shell's own address; this test's Backend vouches for its
//! manifest and is asked for its visuals' data, which only a page that loaded, ran and reached its host can do.
//!
//! It runs real tools and compiles the shell for the simulator, minutes the first time, so it is `#[ignore]`d:
//! `cargo test -p cobolt-project-tools --test insight_ios -- --ignored --nocapture`.
//! `PRC_IOS_SIMULATOR` names a simulator, and `PRC_IOS_SCREENSHOT` a folder for the picture (as `ios_package`).

#[path = "../../cobolt-web-bundle/examples/mock_backend.rs"]
#[allow(dead_code)]
mod mock;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cobolt_insight::state::Actor;
use cobolt_project_tools::insight::{self, PublishOptions};
use cobolt_project_tools::web::{self, generator::GeneratorBackend};
use cobolt_project_tools::{HeadlessHost, ProjectRoot, ProjectTools};
use serde_json::{json, Value};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights/insights");
const ID: &str = "sales-performance-2026";
const SOURCES: [&str; 4] = ["LEDGER", "CUSTMAST", "TICKETS", "TARGETS"];

fn xcrun(args: &[&str]) -> Result<String, String> {
    let out = Command::new("xcrun").args(args).output().map_err(|e| format!("xcrun: {e}"))?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(format!("xcrun {} failed ({}): {}", args.join(" "), out.status, text.trim()))
    }
}

/// The simulator to run on: `PRC_IOS_SIMULATOR`, else the newest iPhone.
fn simulator() -> Result<(String, String, bool), String> {
    let list: Value = serde_json::from_str(&xcrun(&["simctl", "list", "devices", "available", "-j"])?).map_err(|e| e.to_string())?;
    let wanted = std::env::var("PRC_IOS_SIMULATOR").ok();
    let mut runtimes: Vec<(&String, &Value)> = list["devices"].as_object().ok_or("no device list")?.iter().collect();
    runtimes.sort_by(|a, b| b.0.cmp(a.0));
    // The newest runtime's phones (`iPhone 18 Pro`, not the two-screen `iPhone Duo`), one already running first.
    let mut found: Vec<(String, String, bool)> = Vec::new();
    for (_, devices) in runtimes {
        for d in devices.as_array().into_iter().flatten() {
            let (name, udid) = (d["name"].as_str().unwrap_or(""), d["udid"].as_str().unwrap_or(""));
            let hit = match &wanted {
                Some(w) => w == name || w == udid,
                None => name.strip_prefix("iPhone ").is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit())),
            };
            if hit {
                found.push((name.to_owned(), udid.to_owned(), d["state"] == "Booted"));
            }
        }
    }
    found.iter().find(|f| f.2).or(found.first()).cloned().ok_or_else(|| "no iPhone simulator is installed".to_owned())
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
        ("90".to_string(), "The Backend answered on the phone.".to_string(), String::new())
    };
    json!({ "IA-STATUS": status, "IA-MESSAGE": message, "IA-TRUNCATED": "N", "IA-JSON-LEN": json.len(), "IA-JSON": json })
}

/// Signs the mock Backend's user in once the form shows, as a person would: the two fields, then the button.
const SIGN_IN: &str = r#"(() => {
  const all = (root, out = []) => {
    for (const e of root.querySelectorAll('*')) { out.push(e); if (e.shadowRoot) all(e.shadowRoot, out); }
    return out;
  };
  const timer = setInterval(() => {
    const seen = all(document);
    const field = name => seen.find(e => e.localName === 'input' && e.name === name);
    const [user, password] = [field('user'), field('password')];
    if (!user || !password) return;
    clearInterval(timer);
    for (const [input, text] of [[user, 'ana'], [password, 's3cret!']]) {
      input.focus();
      input.value = text;
      input.dispatchEvent(new Event('input', { bubbles: true, composed: true }));
    }
    seen.find(e => e.localName === 'button' && e.textContent.trim() === 'Sign in').click();
  }, 300);
})();
"#;

/// `text` with `lines` added at the start of its `[section]`, which it must have.
fn in_section(text: &str, section: &str, lines: &str) -> String {
    let head = format!("[{section}]\n");
    let at = text.find(&head).unwrap_or_else(|| panic!("the manifest has no [{section}]:\n{text}")) + head.len();
    format!("{}{lines}{}", &text[..at], &text[at..])
}

#[test]
#[ignore = "needs Xcode 16+, XcodeGen, libimobiledevice, CocoaPods, tauri-cli 2.12.4, the aarch64-apple-ios-sim target and an iOS simulator; compiles for minutes the first time"]
fn an_iphone_form_shows_the_insight_its_application_carries() {
    web::link(Arc::new(GeneratorBackend));
    // Kept between runs, so a second run compiles only what changed.
    let folder = std::env::temp_dir().join("prc-insight-ios").join("Pocket");
    if folder.exists() {
        cobolt_insight::version::make_writable(&folder);
        std::fs::remove_dir_all(&folder).unwrap();
    }
    let mut tools = ProjectTools::new(HeadlessHost::new(std::env::temp_dir().join("prc-insight-ios-nothing-here"), "test"));
    let made = tools.call("create_project", &json!({"folder": folder.to_string_lossy(), "name": "Pocket", "template": "iphone"})).unwrap_or_else(|e| panic!("{e}"));
    let manifest = folder.join(made["project"].as_str().unwrap());

    // The example's insight with its model and sources, without the model's policies.
    let copy = |from: PathBuf, to: PathBuf| {
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(&from, to).unwrap_or_else(|e| panic!("{}: {e}", from.display()));
    };
    let example = Path::new(EXAMPLE);
    copy(example.join(ID).join("insight.cins"), folder.join("insights").join(ID).join("insight.cins"));
    let model = std::fs::read_to_string(example.join("models/sales.csem")).unwrap();
    std::fs::create_dir_all(folder.join("insights/models")).unwrap();
    std::fs::write(folder.join("insights/models/sales.csem"), model.split("[[row_policies]]").next().unwrap()).unwrap();
    for s in SOURCES {
        copy(example.join(format!("datasources/{s}.cdsrc")), folder.join(format!("insights/datasources/{s}.cdsrc")));
    }
    for rel in ["indexed/custmast.cidx", "data/tickets-2026.csv", "data/targets-2026.csv"] {
        copy(example.join("..").join(rel), folder.join(rel));
    }

    // The Backend.
    *mock::LOG.lock().unwrap() = Some(Vec::new());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let project = folder.clone();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let backend_url = format!("ws://127.0.0.1:{}/ws", listener.local_addr().unwrap().port());
    let answering = mock::Answering { answer: Arc::new(move |call: &Value| insight_service(&project, call)), calls: calls.clone() };
    std::thread::spawn(move || mock::serve_answering(listener, 3600, None, Some(answering)));

    // The project's main form becomes the dashboard, beside a sign-in form.
    let mut text = std::fs::read_to_string(&manifest).unwrap();
    let main = text.split('"').find(|s| s.starts_with("mobileforms/") && s.ends_with(".mcfrm")).expect("the template has a mobile form").to_string();
    let was = std::fs::read_to_string(folder.join(&main)).unwrap();
    let name = was.split("<Form name=\"").nth(1).and_then(|r| r.split('"').next()).expect("the form's name").to_string();
    let dashboard = |attributes: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Form name=\"{name}\" title=\"Sales\" width=\"390\" height=\"760\" responsive=\"true\" main-form=\"true\"{attributes}>\n  <Control id=\"VWR-1\" type=\"Viewer\" x=\"0\" y=\"0\" w=\"390\" h=\"760\"><Property name=\"Source\">insight:{ID}</Property><Property name=\"Dock\">Fill</Property></Control>\n</Form>\n"
        )
    };
    let protected = " requires-sign-in=\"true\"";
    std::fs::write(folder.join(&main), dashboard(protected)).unwrap();
    std::fs::write(
        folder.join("mobileforms/sign-in.mcfrm"),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Form name=\"SIGN-IN\" title=\"Sign in\" width=\"390\" height=\"760\" responsive=\"true\">\n  <Control id=\"AUTH-1\" type=\"Authentication\" x=\"10\" y=\"60\" w=\"370\" h=\"520\"></Control>\n</Form>\n",
    )
    .unwrap();
    text = text.replacen(&format!("[\"{main}\""), &format!("[\"mobileforms/sign-in.mcfrm\", \"{main}\""), 1);
    text = in_section(
        &text,
        "files",
        &format!(
            "insights = [\"insights/{ID}/insight.cins\"]\ndatasources = [{}]\nmodels = [\"insights/models/sales.csem\"]\n",
            SOURCES.iter().map(|s| format!("\"insights/datasources/{s}.cdsrc\"")).collect::<Vec<_>>().join(", ")
        ),
    );
    text = text.replacen("backend_url = \"\"", &format!("backend_url = \"{backend_url}\""), 1);
    assert!(text.contains(&backend_url), "the template's manifest has no `backend_url` to set:\n{text}");
    std::fs::write(&manifest, &text).unwrap();
    let app_id = cobolt_compiler::project_manifest_view(&manifest).unwrap().mobile.expect("a Mobile project").app_id.trim().to_owned();

    let mut host = HeadlessHost::new(&folder, "test");
    let root = ProjectRoot::open(&folder).unwrap();
    insight::publish(&mut host, &root, ID, &Actor { who: "ana", when: "2026-12-24T12:00:00Z" }, &PublishOptions::default()).unwrap_or_else(|e| panic!("publish: {e:?}"));

    // As on the web, a form that shows an insight asks who is reading it.
    tools.call("open_project", &json!({"path": manifest.to_string_lossy()})).unwrap();
    std::fs::write(folder.join(&main), dashboard("")).unwrap();
    let refused = tools.call("build", &json!({})).unwrap();
    assert!(refused["status"] != "built" && refused.to_string().contains(&format!("the form `{name}` shows the insight {ID}")), "{refused}");
    std::fs::write(folder.join(&main), dashboard(protected)).unwrap();

    let started = Instant::now();
    let mut answer = tools.call("build", &json!({})).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(answer["status"], "built", "{answer}");
    let page = folder.join("dist/web/insights").join(ID);
    assert!(page.join("v0001/insight.wasm").is_file(), "the bundle carries the version's page");
    assert_eq!(std::fs::read_to_string(page.join("live.json")).unwrap().trim(), r#"{"archived":false,"version":1}"#);
    let index = std::fs::read_to_string(folder.join("dist/web/index.html")).unwrap();
    assert!(index.contains("frame-src prc-insight://localhost http://prc-insight.localhost 'self'"), "{index}");
    while answer["package"]["status"] == "running" {
        assert!(started.elapsed() < Duration::from_secs(40 * 60), "the package did not finish in 40 minutes: {answer}");
        answer = tools.call("build", &json!({})).unwrap_or_else(|e| panic!("{e}"));
    }
    assert_eq!(answer["package"]["built"], true, "{answer}");
    let app = folder.join(answer["package"]["app"].as_str().expect("the application's path"));

    // Nothing types on a simulator from here, and the application signs nobody in by itself: the package is made once
    // more, its page with a script that fills in the sign-in form.
    let web = folder.join("dist/web");
    std::fs::write(web.join("sign-in-test.js"), SIGN_IN).unwrap();
    std::fs::write(web.join("index.html"), index.replacen("</head>", "<script src=\"sign-in-test.js\" defer></script>\n</head>", 1)).unwrap();
    {
        use cobolt_compiler::mobile_build as mb;
        let staging = cobolt_compiler::build_staging_dir(None, &format!("{}-ios", mb::crate_name("Pocket")));
        let request = mb::PackageRequest::from_manifest(&manifest, staging, mb::Profile::Debug, mb::AndroidAbi::Aarch64).unwrap();
        let tools = mb::IosToolchain::detect().unwrap_or_else(|missing| panic!("{missing:?}"));
        let package = mb::build_ios(&request, &tools, &mut |_| ()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(package.path, app);
    }

    // On the simulator: the manifest is vouched for, and the page asks for its data.
    let (device, udid, was_booted) = simulator().unwrap_or_else(|e| panic!("{e}"));
    /// Shuts down a simulator the test booted, on every way out.
    struct Shutdown(Option<String>);
    impl Drop for Shutdown {
        fn drop(&mut self) {
            if let Some(udid) = &self.0 {
                let _ = xcrun(&["simctl", "shutdown", udid]);
            }
        }
    }
    let _shutdown = Shutdown((!was_booted).then(|| udid.clone()));
    if !was_booted {
        xcrun(&["simctl", "bootstatus", &udid, "-b"]).unwrap_or_else(|e| panic!("{e}"));
    }
    xcrun(&["simctl", "install", &udid, &app.to_string_lossy()]).unwrap_or_else(|e| panic!("{e}"));
    xcrun(&["simctl", "launch", "--terminate-running-process", &udid, &app_id]).unwrap_or_else(|e| panic!("{e}"));
    let asked = || -> (usize, usize) {
        let calls = calls.lock().unwrap();
        let visuals: Vec<String> = calls
            .iter()
            .filter_map(|c| serde_json::from_str::<Value>(c).ok())
            .filter_map(|v| query_of(&v).and_then(|q| q.get("IQ-VISUAL")?.as_str().map(|s| s.trim().to_owned())))
            .collect();
        let manifest = visuals.iter().filter(|v| *v == "@manifest").count();
        (manifest, visuals.len() - manifest)
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while asked().1 == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(500));
    }
    std::thread::sleep(Duration::from_secs(3));
    if let Some(d) = std::env::var_os("PRC_IOS_SCREENSHOT").map(PathBuf::from) {
        let _ = std::fs::create_dir_all(&d);
        xcrun(&["simctl", "io", &udid, "screenshot", &d.join("insight-simulator.png").to_string_lossy()]).unwrap_or_else(|e| panic!("{e}"));
    }
    let _ = xcrun(&["simctl", "terminate", &udid, &app_id]);
    let (manifests, visuals) = asked();
    println!("on {device}: {manifests} manifest vouched for, {visuals} visuals asked for; built in {} s", started.elapsed().as_secs());
    assert!(manifests == 1 && visuals > 0, "the page did not load and ask for its data; the Backend heard {:?}", mock::LOG.lock().unwrap());
}
