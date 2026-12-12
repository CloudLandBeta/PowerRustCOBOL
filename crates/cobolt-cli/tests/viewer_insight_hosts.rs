// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T39 (R19): **a Viewer shows an insight on every host that runs a form** —
//! `rcrun run-form`, a child form loaded into an application shell's ContentPane, a binary built on
//! the Cargo path (the interpreter inside it, `run_form_app`) and one built on the WebAssembly path
//! (the runner, `viewer_door` through its port).
//!
//! The project has the insight `sales-performance-2026` published twice; version 2 is live. One form
//! with a Viewer, a button, an event list and four labels. The button's handler, written as the spec
//! writes it:
//!
//! ```cobol
//!            SET VWR-1::Source TO "insight:sales-performance-2026"
//!            INVOKE VWR-1::InsightGoToPage( "regions" )
//!            INVOKE VWR-1::InsightSetFilter( "region" "South" )
//!            MOVE VWR-1::InsightVersion TO LBL-VER::Caption
//!            …
//! ```
//!
//! Every host must read the same: version 2, page 2, format `Insight`, the filter, and the events
//! `onLoaded` and `onInsightFilterChanged` in that order. One result block lists the hosts that
//! passed (the parity skill).
//!
//! The two built binaries take minutes: they are in the `--ignored` test, which runs all four.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use cobolt_forms::model::FormFormat;
use cobolt_forms::{Control, ControlType, EventBinding, Form, PropValue, Rect};
use serde_json::{json, Value};

const ID: &str = "sales-performance-2026";
const FORM: &str = "viewer-insight";

struct Project {
    root: PathBuf,
}

impl Drop for Project {
    fn drop(&mut self) {
        cobolt_insight::version::make_writable(&self.root);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn rcrun() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_rcrun"))
}

fn handler(statements: &[&str]) -> String {
    let body = statements.iter().map(|s| format!("           {s}")).collect::<Vec<_>>().join("\n");
    format!("       ENVIRONMENT DIVISION.\n       DATA DIVISION.\n       PROCEDURE DIVISION.\n{body}\n")
}

fn control(form: &mut Form, id: &str, kind: ControlType, rect: (i32, i32, i32, i32), props: &[(&str, &str)]) {
    let mut c = Control::new(id, kind, rect.0, rect.1);
    c.rect = Rect::new(rect.0, rect.1, rect.2, rect.3);
    for (k, v) in props {
        c.set_prop(*k, PropValue::String((*v).into()));
    }
    form.controls.push(c);
}

fn on(form: &mut Form, id: &str, event: &str, statements: &[&str]) {
    let c = form.controls.iter_mut().find(|c| c.id == id).expect("a control of the fixture");
    c.events.push(EventBinding { event: event.into(), paragraph: format!("{id}--{}", event.to_ascii_uppercase()), code: handler(statements) });
}

fn demo_form() -> Form {
    let mut f = Form::new("VIEWER-INSIGHT", "Viewer insight", 720, 420);
    f.form_format = FormFormat::Both;
    f.responsive = true;
    control(&mut f, "VWR-1", ControlType::Viewer, (20, 20, 420, 300), &[]);
    control(&mut f, "LST-EV", ControlType::ListBox, (460, 20, 240, 150), &[]);
    for (i, id) in ["LBL-VER", "LBL-PAGE", "LBL-FMT", "LBL-FILTER"].iter().enumerate() {
        control(&mut f, id, ControlType::Label, (460, 180 + 32 * i as i32, 240, 28), &[("Caption", "")]);
    }
    control(&mut f, "BTN-RUN", ControlType::Button, (20, 340, 200, 32), &[("Caption", "Show the insight")]);
    on(&mut f, "VWR-1", "onLoaded", &["INVOKE LST-EV \"AddItem\" USING \"loaded\""]);
    on(&mut f, "VWR-1", "onError", &["INVOKE LST-EV \"AddItem\" USING VWR-1::LastError"]);
    on(&mut f, "VWR-1", "onInsightFilterChanged", &["INVOKE LST-EV \"AddItem\" USING \"filter changed\""]);
    on(
        &mut f,
        "BTN-RUN",
        "onClick",
        &[
            &format!("SET VWR-1::Source TO \"insight:{ID}\""),
            "INVOKE VWR-1::InsightGoToPage( \"regions\" )",
            "INVOKE VWR-1::InsightSetFilter( \"region\" \"South\" )",
            "MOVE VWR-1::InsightVersion TO LBL-VER::Caption",
            "MOVE VWR-1::Page TO LBL-PAGE::Caption",
            "MOVE VWR-1::Format TO LBL-FMT::Caption",
            "MOVE VWR-1::InsightFilters TO LBL-FILTER::Caption",
        ],
    );
    f
}

fn definition(name: &str) -> String {
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../cobolt-insight/tests/fixtures/sales-performance-2026.cins")).unwrap();
    text.replacen("\"name\": \"Sales performance 2026\"", &format!("\"name\": \"{name}\""), 1)
}

fn project(tag: &str) -> Project {
    // The two tests run at once: each project has a folder of its own.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("prc-t39-hosts-{tag}-{}-{n}", std::process::id()));
    if root.exists() {
        cobolt_insight::version::make_writable(&root);
        let _ = std::fs::remove_dir_all(&root);
    }
    for d in ["forms", "generated", "src", "data"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    cobolt_insight::version::testing::publish(&root, ID, &[&definition("Sales performance 2026"), &definition("Sales performance 2026 (Q4)")]).unwrap();
    let form = demo_form();
    let path = root.join(format!("forms/{FORM}.cfrm"));
    cobolt_forms::save_form(&form, &path).unwrap();
    let form = cobolt_forms::load_form(&path).unwrap();
    std::fs::write(root.join(format!("generated/{FORM}.cbl")), cobolt_codegen::generate(&form)).unwrap();
    // The shell the embedded run loads it into: any application shell works, so borrow the AWS demos'.
    let shell = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/cobol/aws/forms");
    for file in ["aws-shell.cfrm", "SideMenu-1.menu.yaml"] {
        std::fs::copy(shell.join(file), root.join("forms").join(file)).unwrap();
    }
    let shell_form = cobolt_forms::load_form(&root.join("forms/aws-shell.cfrm")).unwrap();
    std::fs::write(root.join("generated/aws-shell.cbl"), cobolt_codegen::generate(&shell_form)).unwrap();
    std::fs::write(root.join("src/main.cbl"), "       IDENTIFICATION DIVISION.\n       PROGRAM-ID. MAIN.\n       PROCEDURE DIVISION.\n           GOBACK.\n").unwrap();
    std::fs::write(
        root.join("viewerinsight.project.toml"),
        format!(
            "[project]\nname = \"ViewerInsight\"\nversion = \"1.0.0\"\nmain = \"src/main.cbl\"\n\n\
             [files]\nsources = [\"src/main.cbl\"]\nforms = [\"forms/{FORM}.cfrm\", \"forms/aws-shell.cfrm\"]\n\
             generated = [\"generated/{FORM}.cbl\", \"generated/aws-shell.cbl\"]\n"
        ),
    )
    .unwrap();
    Project { root }
}

const READ: [(&str, &str); 5] =
    [("LBL-VER", "Caption"), ("LBL-PAGE", "Caption"), ("LBL-FMT", "Caption"), ("LBL-FILTER", "Caption"), ("LST-EV", "Items")];

fn steps(open: Option<&str>) -> Value {
    let mut s = Vec::new();
    if let Some(form) = open {
        s.push(json!({"open_form": form}));
    }
    s.push(json!({"event": {"control": "BTN-RUN", "name": "onClick"}}));
    s.push(json!({"wait_ms": 1500}));
    for (control, property) in READ {
        s.push(json!({"read": {"control": control, "property": property}}));
    }
    Value::Array(s)
}

fn readings(stdout: &str) -> Vec<String> {
    let report: Value = stdout
        .lines()
        .find_map(|l| l.strip_prefix("@RUN-FORM-RESULT "))
        .and_then(|j| serde_json::from_str(j).ok())
        .unwrap_or_else(|| panic!("no result line in:\n{stdout}"));
    report["steps"]
        .as_array()
        .map(|steps| steps.iter().filter_map(|st| st["value"].as_str().map(|v| v.trim().to_owned())).collect())
        .unwrap_or_default()
}

fn run_form(p: &Project, form: &str, program: &str, script: &Value) -> String {
    let script_path = p.root.join(format!("steps-{}.json", form.replace('/', "-")));
    std::fs::write(&script_path, script.to_string()).unwrap();
    let out = Command::new(rcrun())
        .args(["run-form", form, program, "--designer", "--headless", script_path.to_str().unwrap(), "--headless-limit", "60"])
        .current_dir(&p.root)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "rcrun run-form {form} failed:\n{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
    stdout
}

/// Run a built program with `script`, from the project's folder.
fn run_binary(p: &Project, exe: &Path, script: &Value) -> String {
    let path = p.root.join("bin-steps.json");
    std::fs::write(&path, script.to_string()).unwrap();
    let out = Command::new(exe)
        .env("PRC_HEADLESS_SCRIPT", &path)
        .env("PRC_HEADLESS_LIMIT", "60")
        .env("PRC_RUNNER_CACHE", p.root.join("runner-cache"))
        .current_dir(&p.root)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
    stdout
}

/// Version 2, page 2, `Insight`, the filter, and the two events in order.
fn judge(host: &str, got: &[String]) -> bool {
    let want = ["2", "2", "Insight", r#"{"slicers":[{"field":"region","values":["South"]}]}"#, "loaded\nfilter changed"];
    let ok = got.iter().map(String::as_str).eq(want.iter().copied());
    println!("    {host:<40} {:<70} {}", got.join(" | ").replace('\n', " / "), if ok { "pass" } else { "DIFFERS" });
    ok
}

fn live_hosts(passed: &mut Vec<String>, failed: &mut Vec<String>) {
    let t = Instant::now();
    let p = project("rf");
    let got = readings(&run_form(&p, &format!("forms/{FORM}.cfrm"), &format!("generated/{FORM}.cbl"), &steps(None)));
    let host = format!("rcrun run-form ({} ms)", t.elapsed().as_millis());
    if judge(&host, &got) { &mut *passed } else { &mut *failed }.push("rcrun run-form".into());

    let t = Instant::now();
    let p = project("emb");
    let got = readings(&run_form(&p, "forms/aws-shell.cfrm", "generated/aws-shell.cbl", &steps(Some(FORM))));
    let host = format!("embedded child form ({} ms)", t.elapsed().as_millis());
    if judge(&host, &got) { &mut *passed } else { &mut *failed }.push("embedded child form".into());
}

fn result(passed: &[String], failed: &[String], t0: Instant) {
    println!("  HOSTS PASSED   : {}", passed.join(", "));
    println!("  HOSTS FAILED   : {}", if failed.is_empty() { "none".to_string() } else { failed.join(", ") });
    println!("  ELAPSED        : {} ms", t0.elapsed().as_millis());
    println!("  OVERALL RESULT : {}\n", if failed.is_empty() { "PASS" } else { "FAIL" });
}

/// The two hosts that run a form live: `rcrun run-form` and an embedded child form.
#[test]
fn a_viewer_shows_an_insight_on_the_live_hosts() {
    let t0 = Instant::now();
    println!("\n  117 T39 - a Viewer shows an insight: Source, InsightGoToPage, InsightSetFilter, InsightVersion");
    let (mut passed, mut failed) = (Vec::new(), Vec::new());
    live_hosts(&mut passed, &mut failed);
    result(&passed, &failed, t0);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// All four hosts, the two built binaries included. Builds them: `--ignored`.
#[test]
#[ignore = "builds two binaries; run with --ignored"]
fn a_viewer_shows_an_insight_on_every_host() {
    let t0 = Instant::now();
    println!("\n  117 T39 - a Viewer shows an insight, on every host");
    let (mut passed, mut failed) = (Vec::new(), Vec::new());
    live_hosts(&mut passed, &mut failed);

    // ── The Cargo path: the interpreter inside the binary (`run_form_app`) ──
    let t = Instant::now();
    let p = project("cargo");
    let ws = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    let opts = cobolt_compiler::BuildOptions { verbose: false, workspace_root: Some(ws.clone()), debug: true, ..Default::default() };
    let built = cobolt_compiler::build_project(&p.root.join("viewerinsight.project.toml"), &opts).unwrap_or_else(|e| panic!("the Cargo build failed: {e}"));
    let got = readings(&run_binary(&p, &built.binary_path, &steps(Some(FORM))));
    let host = format!("built binary, Cargo path ({} ms)", t.elapsed().as_millis());
    if judge(&host, &got) { &mut passed } else { &mut failed }.push("built binary (Cargo path)".into());

    // ── The WebAssembly path: the runner, `viewer_door` through its port ──
    let t = Instant::now();
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let status = Command::new(&cargo).current_dir(&ws).args(["build", "-q", "-p", "cobolt-runner", "--bin", "prc-runner"]).status().expect("run cargo");
    assert!(status.success(), "cargo build -p cobolt-runner --bin prc-runner failed");
    let p = project("wasm");
    let out = Command::new(rcrun())
        .arg("build")
        .arg(p.root.join("viewerinsight.project.toml"))
        .arg("--quiet")
        .env(cobolt_compiler::BUILD_DIR_ENV, p.root.join("builds"))
        .env("PRC_RUNNER_CACHE", p.root.join("runner-cache"))
        .env_remove(cobolt_compiler::RUNNER_ENV)
        .output()
        .expect("run rcrun build");
    let build_out = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "rcrun build failed:\n{build_out}\n{}", String::from_utf8_lossy(&out.stderr));
    assert!(build_out.lines().any(|l| l.trim() == "Path   : WebAssembly"), "the Build took the WebAssembly path:\n{build_out}");
    let exe = p.root.join("bin").join(format!("viewerinsight{}", std::env::consts::EXE_SUFFIX));
    let got = readings(&run_binary(&p, &exe, &steps(Some(FORM))));
    let host = format!("built binary, WebAssembly path ({} ms)", t.elapsed().as_millis());
    if judge(&host, &got) { &mut passed } else { &mut failed }.push("built binary (WebAssembly path)".into());

    result(&passed, &failed, t0);
    assert!(failed.is_empty(), "failed: {failed:?}");
}
