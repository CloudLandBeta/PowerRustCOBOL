// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T40, on this Mac: a running form's Viewer shows a published insight in a child web view,
//! its data from the application's Backend.
//!
//! The PowerInsights example is copied and its insight published (with its bundle), the example's
//! development Backend is started in this process with a token whose `regions` claim is `*`, and
//! `rcrun run-form` runs a form whose Viewer shows the insight. The test takes pictures of the screen
//! while the form runs (`screencapture`), then reads the Backend's log: every call the page made is
//! an `INSIGHT-SERVICE` call, and every one was answered. Look at the pictures: the page's visuals
//! drawn with data inside the Viewer, and the form's list saying `loaded`.
//!
//! ```text
//! cargo build -p cobolt-cli --bin rcrun
//! PRC_T40_OUT=/some/folder cargo test -p cobolt-cli --test viewer_insight_desktop -- --ignored --nocapture
//! ```
//!
//! For the checks by hand (T44: a real click, brushing, `ReadOnly` and `Kiosk`), `PRC_T40_HOLD=<seconds>` keeps
//! the form open that long, or until its window is closed, and `PRC_T40_MODE=ReadOnly|Kiosk` sets the Viewer's
//! `InsightMode`. The label at the top says the last click (`onInsightVisualClick`), and the list each selection as it is heard.
//!
//! `PRC_T40_PROJECT=<folder>` copies that project instead of the example in this tree (a clean copy of the
//! committed example, say, while the tree's has edits), and `PRC_T40_FORM=<name>` runs that project's own form
//! (`forms/<name>.cfrm`, `SalesDashboard` for the Developer's Guide picture) instead of the test's.
//!
//! The second test does the same with the application a Build makes of the example (BUG-020), its main form
//! holding the Viewer and no program of it calling the Backend: the built page asks for its data all the same.
//! `PRC_RUNNER=<prc-runner>` builds it on the WebAssembly path with that runner. Without it the test compiles a debug
//! application with Cargo, which takes minutes the first time; `POWERRUSTCOBOL_BUILD_DIR` keeps it elsewhere.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use cobolt_forms::model::FormFormat;
use cobolt_forms::{Control, ControlType, EventBinding, Form, PropValue, Rect};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights");
const ID: &str = "sales-performance-2026";
const FORM: &str = "insight-desk";

fn copy(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if ["dist", "bin", "debug", "temp", "Knowledge Base", "versions", "state.toml"].contains(&n.as_str()) || n.ends_with(".lck") {
            continue;
        }
        let to = dst.join(&n);
        if e.path().is_dir() {
            copy(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), to).unwrap();
        }
    }
}

fn control(form: &mut Form, id: &str, kind: ControlType, rect: (i32, i32, i32, i32), props: &[(&str, &str)]) {
    let mut c = Control::new(id, kind, rect.0, rect.1);
    c.rect = Rect::new(rect.0, rect.1, rect.2, rect.3);
    for (k, v) in props {
        c.set_prop(*k, PropValue::String((*v).into()));
    }
    form.controls.push(c);
}

fn handler(statements: &[&str]) -> String {
    let body = statements.iter().map(|s| format!("           {s}")).collect::<Vec<_>>().join("\n");
    format!("       ENVIRONMENT DIVISION.\n       DATA DIVISION.\n       PROCEDURE DIVISION.\n{body}\n")
}

fn on(form: &mut Form, id: &str, event: &str, statements: &[&str]) {
    let c = form.controls.iter_mut().find(|c| c.id == id).unwrap();
    c.events.push(EventBinding { event: event.into(), paragraph: format!("{id}--{}", event.to_ascii_uppercase()), code: handler(statements) });
}

/// A Viewer showing the insight, a list of what the form heard, and a ComboBox whose list opens
/// over the Viewer.
fn form() -> Form {
    let mut f = Form::new("INSIGHT-DESK", "Insight on the desktop", 1100, 720);
    f.form_format = FormFormat::Both;
    f.responsive = true;
    let mode = std::env::var("PRC_T40_MODE").unwrap_or_default();
    let mut viewer = vec![("Source", format!("insight:{ID}")), ("Layout", "Web".into()), ("ShowToolbar", "false".into())];
    if !mode.is_empty() {
        viewer.push(("InsightMode", mode));
    }
    let viewer: Vec<(&str, &str)> = viewer.iter().map(|(k, v)| (*k, v.as_str())).collect();
    control(&mut f, "VWR-1", ControlType::Viewer, (16, 56, 800, 640), &viewer);
    control(&mut f, "LST-EV", ControlType::ListBox, (832, 56, 252, 500), &[]);
    control(&mut f, "CMB-1", ControlType::ComboBox, (16, 12, 300, 32), &[("Items", "One|Two|Three|Four|Five|Six|Seven|Eight")]);
    control(&mut f, "LBL-CLICK", ControlType::Label, (548, 12, 536, 32), &[("Caption", "No click yet")]);
    control(&mut f, "BTN-WEB", ControlType::Button, (332, 12, 200, 32), &[("Caption", "Filter: channel Web")]);
    on(&mut f, "VWR-1", "onLoaded", &["INVOKE LST-EV \"AddItem\" USING \"loaded\""]);
    on(&mut f, "VWR-1", "onError", &["INVOKE LST-EV \"AddItem\" USING VWR-1::LastError"]);
    on(&mut f, "VWR-1", "onInsightSelectionChanged", &["INVOKE LST-EV \"AddItem\" USING VWR-1::InsightSelection"]);
    on(&mut f, "VWR-1", "onInsightVisualClick", &["STRING \"Clicked \" VWR-1::ClickedVisual \" at \" VWR-1::ClickedValue INTO LBL-CLICK::Caption"]);
    on(&mut f, "VWR-1", "onInsightFilterChanged", &["INVOKE LST-EV \"AddItem\" USING VWR-1::InsightFilters"]);
    on(&mut f, "BTN-WEB", "onClick", &["INVOKE VWR-1::InsightSetFilter( \"channel\" \"Web\" )"]);
    f
}

fn screencapture(path: &Path) {
    let ok = Command::new("screencapture").arg("-x").arg(path).status().map(|s| s.success()).unwrap_or(false);
    println!("  picture {} {}", path.display(), if ok { "taken" } else { "NOT taken (screen recording not allowed?)" });
}

/// The project: the example, its insight published (version 1, with its bundle).
fn published_project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("prc-117-t40-{name}-{}", std::process::id()));
    if dir.exists() {
        cobolt_insight::version::make_writable(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
    }
    let example = std::env::var_os("PRC_T40_PROJECT").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(EXAMPLE));
    copy(&example, &dir);
    let root = cobolt_project_tools::ProjectRoot::open(&dir).unwrap();
    let mut host = cobolt_project_tools::HeadlessHost::new(&dir, "test");
    let actor = cobolt_insight::state::Actor { who: "developer", when: "2026-12-12T00:00:00Z" };
    let published = cobolt_project_tools::insight::publish(&mut host, &root, ID, &actor, &Default::default()).unwrap();
    println!("published: {}", published.to_json());
    dir
}

/// The Backend, as the IDE's Run starts it, and a token signed in with every region.
fn backend(dir: &Path) -> (cobolt_server::dev::DevServer, String) {
    cobolt_forms::assets::set_base(dir.canonicalize().unwrap());
    let manifest = cobolt_compiler::find_project_manifest(dir).unwrap();
    let app = cobolt_compiler::project_manifest_view(&manifest).map(|v| v.name).unwrap_or_default();
    cobolt_runtime::esql::catalog::install(cobolt_runtime::esql::catalog::SqlCatalog::from_project(&manifest, &app).unwrap());
    cobolt_compiler::backend_build::regenerate_insights(dir).unwrap();
    // A free port: the example's own may be taken by a Backend the developer is running.
    std::fs::write(dir.join("backend/backend.toml"), "[server]\nlisten = \"127.0.0.1:0\"\n").unwrap();
    let opts = cobolt_server::dev::DevOptions { backend_dir: dir.join("backend"), listen: None, state: Default::default(), echo: false, page_origin: None };
    let server = cobolt_server::dev::DevServer::start(&opts).unwrap();
    let claims = BTreeMap::from([("regions".to_string(), "*".to_string())]);
    let token = server.dev_token_with("developer", &["user", "admin"], &claims).unwrap();
    (server, token)
}

/// What the application asked its Backend for: its visuals, every call answered.
fn ended(dir: &Path, server: cobolt_server::dev::DevServer) {
    let log = server.log_lines();
    let calls: Vec<&String> = log.iter().filter(|l| l.contains("INSIGHT-SERVICE")).collect();
    println!("the Backend's log: {} lines, {} INSIGHT-SERVICE", log.len(), calls.len());
    for l in log.iter().take(12) {
        println!("  {l}");
    }
    server.stop();
    cobolt_insight::version::make_writable(dir);
    let _ = std::fs::remove_dir_all(dir);
    assert!(!calls.is_empty(), "the page asked the Backend for its visuals");
    let refused: Vec<&&String> = calls.iter().filter(|l| !l.contains("\"outcome\":\"ok\"")).collect();
    assert!(refused.is_empty(), "every call answered, none over the connection's limit: {refused:?}");
}

#[test]
#[ignore = "opens a window on this Mac and takes pictures of the screen: cargo build -p cobolt-cli --bin rcrun first"]
fn a_running_forms_viewer_shows_a_published_insight_in_a_web_view() {
    // `PRC_T40_RCRUN`: another rcrun, for example a copy inside an app bundle, so a tool that drives apps by
    // their bundle can be let into the form's window.
    let rcrun = std::env::var_os("PRC_T40_RCRUN").map(PathBuf::from).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/rcrun"));
    assert!(rcrun.is_file(), "build rcrun first");
    let out = std::env::var_os("PRC_T40_OUT").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("prc-t40-out"));
    std::fs::create_dir_all(&out).unwrap();

    let dir = published_project("desk");
    let own = std::env::var("PRC_T40_FORM").ok().filter(|f| !f.is_empty());
    let name = own.clone().unwrap_or_else(|| FORM.to_string());
    let cfrm = dir.join(format!("forms/{name}.cfrm"));
    if own.is_none() {
        std::fs::create_dir_all(cfrm.parent().unwrap()).unwrap();
        cobolt_forms::save_form(&form(), &cfrm).unwrap();
    }
    let form = cobolt_forms::load_form(&cfrm).unwrap();
    let cbl = dir.join(format!("generated/{name}.cbl"));
    std::fs::create_dir_all(cbl.parent().unwrap()).unwrap();
    std::fs::write(&cbl, cobolt_codegen::generate(&form)).unwrap();

    let (server, token) = backend(&dir);

    // The form, in a window of its own.
    let mut child = Command::new(&rcrun)
        .args(["run-form", cfrm.to_str().unwrap(), cbl.to_str().unwrap(), "--designer"])
        .current_dir(&dir)
        .env("COBOLT_BACKEND_URL", &server.url)
        .env("COBOLT_BACKEND_TOKEN", &token)
        .spawn()
        .unwrap();
    if let Some(hold) = std::env::var("PRC_T40_HOLD").ok().and_then(|s| s.parse::<u64>().ok()) {
        println!("HOLD form pid {} for {hold} s (close its window to end sooner)", child.id());
        let until = std::time::Instant::now() + Duration::from_secs(hold);
        while std::time::Instant::now() < until && child.try_wait().ok().flatten().is_none() {
            std::thread::sleep(Duration::from_millis(500));
        }
    } else {
        std::thread::sleep(Duration::from_secs(12));
        screencapture(&out.join("t40-1-insight.png"));
        std::thread::sleep(Duration::from_secs(4));
        screencapture(&out.join("t40-2-later.png"));
    }
    let _ = child.kill();
    let _ = child.wait();

    ended(&dir, server);
}

#[test]
#[ignore = "builds the example, then opens its window on this Mac"]
fn a_built_applications_viewer_reads_the_insights_data() {
    let dir = published_project("built");
    let manifest = cobolt_compiler::find_project_manifest(&dir).unwrap();
    let runner = std::env::var_os("PRC_RUNNER").map(PathBuf::from);
    let opts = cobolt_compiler::BuildOptions { workspace_root: Some(Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap().to_path_buf()), debug: runner.is_none(), wasm_only: runner.is_some(), runner, ..Default::default() };
    let t = std::time::Instant::now();
    let built = cobolt_compiler::build_project(&manifest, &opts).unwrap_or_else(|e| panic!("build failed: {e}"));
    println!("built {} on the {} path in {:.0} s", built.binary_path.display(), built.path.name(), t.elapsed().as_secs_f32());
    let (server, token) = backend(&dir);
    let mut child = Command::new(&built.binary_path).current_dir(&dir).env("COBOLT_BACKEND_URL", &server.url).env("COBOLT_BACKEND_TOKEN", &token).spawn().unwrap();
    let until = std::time::Instant::now() + Duration::from_secs(40);
    let asked = |server: &cobolt_server::dev::DevServer| server.log_lines().iter().filter(|l| l.contains("INSIGHT-SERVICE")).count();
    while std::time::Instant::now() < until && asked(&server) == 0 && child.try_wait().ok().flatten().is_none() {
        std::thread::sleep(Duration::from_millis(250));
    }
    std::thread::sleep(Duration::from_secs(4));
    if let Some(out) = std::env::var_os("PRC_T40_OUT").map(PathBuf::from) {
        std::fs::create_dir_all(&out).unwrap();
        screencapture(&out.join("t40-built.png"));
    }
    let _ = child.kill();
    let _ = child.wait();
    ended(&dir, server);
}
