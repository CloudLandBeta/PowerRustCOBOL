// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 §13: subscriptions, over a copy of `examples/PowerInsights` with a paper report page and one published
//! version: `insight deliver` and `insight subscriptions`, then a running release server that finds the runs its folder
//! owes. Each recipient's files have the rows its own claims let it see.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cobolt_insight::subscribe::{clock_text, Last, State, FILE};
use cobolt_server::backend::Backend;
use cobolt_server::config::{RunMode, ServerConfig};
use cobolt_server::log::{LogRecord, MemorySink};
use cobolt_server::refresh::Opened;
use cobolt_server::serve::Options;
use cobolt_server::subscribe::{command, local_minute};
use serde_json::{json, Value};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights");
const ID: &str = "sales-performance-2026";

fn copy(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if ["bin", "debug", "temp", "dist", "agentic_ai"].contains(&name.as_str()) || name.ends_with(".lck") {
            continue;
        }
        if e.path().is_dir() {
            copy(&e.path(), &dst.join(&name));
        } else {
            std::fs::copy(e.path(), dst.join(&name)).unwrap();
        }
    }
}

const GUIDE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/developers-guide-en.md");

/// The guide's own SEND-REPORT, sending to `address`.
fn sender(address: &str) -> String {
    let guide = std::fs::read_to_string(GUIDE).unwrap();
    let at = guide.find("PROGRAM-ID. SEND-REPORT.").unwrap();
    let block = &guide[guide[..at].rfind("```cobol\n").unwrap() + 9..];
    let program = &block[..block.find("```").unwrap()];
    assert!(program.contains("https://chat.example.com/hooks/reports"));
    program.replace("https://chat.example.com/hooks/reports", address)
}

/// A service that answers each post with the next of `answers`, and gives the bodies it was sent.
fn service(answers: &'static [&'static str]) -> (String, std::thread::JoinHandle<Vec<Value>>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/hooks/reports", listener.local_addr().unwrap());
    let served = std::thread::spawn(move || {
        let mut bodies = Vec::new();
        for answer in answers {
            let (mut c, _) = listener.accept().unwrap();
            let (mut all, mut part) = (Vec::new(), [0u8; 4096]);
            let body = loop {
                let n = c.read(&mut part).unwrap();
                all.extend_from_slice(&part[..n]);
                let text = String::from_utf8_lossy(&all).into_owned();
                let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                let length: usize = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap())).unwrap();
                if body.len() >= length || n == 0 {
                    break body.to_string();
                }
            };
            bodies.push(serde_json::from_str(body.trim()).unwrap_or_else(|e| panic!("{e}: {body}")));
            c.write_all(format!("HTTP/1.1 {answer}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
        }
        bodies
    });
    (address, served)
}

const SUBSCRIPTIONS: &str = r#"
[[subscription]]
name = "listing"
insight = "sales-performance-2026"
page = "Sales listing"
at = "daily HH:MM"
format = "csv"
[[subscription.recipient]]
name = "lee"
claims = { regions = "*" }
[[subscription.recipient]]
name = "ana@example.com"
groups = ["sales"]
claims = { regions = "South" }

[[subscription]]
name = "board"
insight = "sales-performance-2026"
page = "Overview"
at = "daily HH:MM"
[[subscription.recipient]]
name = "ana@example.com"
claims = { regions = "South" }

[[subscription]]
name = "high"
insight = "sales-performance-2026"
page = "listing"
at = "daily HH:MM"
format = "json"
when = { field = "revenue", above = 0 }
[[subscription.recipient]]
name = "lee"
claims = { regions = "*" }
[[subscription.recipient]]
name = "told"
claims = { regions = "*" }

[[subscription]]
name = "never"
insight = "sales-performance-2026"
page = "listing"
at = "daily HH:MM"
when = { field = "revenue", below = -1 }
[[subscription.recipient]]
name = "lee"
claims = { regions = "*" }

[[subscription]]
name = "mailed"
insight = "sales-performance-2026"
page = "listing"
at = "daily HH:MM"
format = "csv"
deliver = "send-report"
[[subscription.recipient]]
name = "ana@example.com"
claims = { regions = "South" }

[[subscription]]
name = "unsent"
insight = "sales-performance-2026"
page = "listing"
at = "daily HH:MM"
deliver = "INSIGHT-SERVICE"
[[subscription.recipient]]
name = "lee"

[[subscription]]
name = "broken"
insight = "sales-performance-2026"
page = "Nowhere"
at = "daily HH:MM"
[[subscription.recipient]]
name = "lee"
"#;

/// The files under `dir`, by their path in it.
fn files(dir: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(d) = open.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            if e.path().is_dir() { open.push(e.path()) } else { all.push(e.path()) }
        }
    }
    all.sort();
    all
}

/// The regions a CSV of the listing has rows of.
fn regions(csv: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(csv).unwrap();
    let mut lines = text.lines();
    let at = lines.next().unwrap().split(',').position(|c| c.trim_start_matches('\u{feff}') == "region").unwrap_or_else(|| panic!("{text}"));
    let mut found: Vec<String> = lines.map(|l| l.split(',').nth(at).unwrap().to_string()).collect();
    found.sort();
    found.dedup();
    found
}

#[test]
fn each_recipient_is_delivered_its_own_rows_on_command_and_on_time() {
    let dir = std::env::temp_dir().join(format!("prc-117-subscribe-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy(Path::new(EXAMPLE), &dir);
    let cins = dir.join(format!("insights/{ID}/insight.cins"));
    let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(&cins).unwrap()).unwrap();
    doc["queries"].as_array_mut().unwrap().push(json!({ "id": "q-print", "name": "Lines", "source": "LEDGER", "lang": "sql",
        "text": "SELECT l.month, l.channel, l.revenue, c.region\nFROM ledger AS l\nJOIN customers AS c ON c.cust_id = l.cust_id" }));
    let el = |id: &str, x: f64, field: &str| json!({ "id": id, "x": x, "y": 0.0, "w": 150.0, "h": 20.0, "what": { "field": { "field": field } } });
    doc["pages"].as_array_mut().unwrap().push(json!({ "id": "listing", "name": "Sales listing", "visuals": [], "paper": {
        "rows": { "query": "q-print" }, "bands": [{ "kind": "detail", "height": 20.0, "elements": [el("g", 0.0, "region"), el("m", 160.0, "month"), el("r", 320.0, "revenue")] }] } }));
    // A version holds its model and its data sources.
    let mut frozen = vec![("model.csem".to_string(), std::fs::read(dir.join("insights/models/sales.csem")).unwrap())];
    for e in std::fs::read_dir(dir.join("insights/datasources")).unwrap().flatten() {
        frozen.push((format!("datasources/{}", e.file_name().to_string_lossy()), std::fs::read(e.path()).unwrap()));
    }
    cobolt_insight::version::testing::publish_with(&dir, ID, &[&doc.to_string()], &frozen).unwrap();
    cobolt_compiler::backend_build::regenerate_insights(&dir).unwrap();
    let (address, served) = service(&["200 OK", "503 Service Unavailable"]);
    std::fs::write(dir.join("backend/src/send-report.cbl"), sender(&address)).unwrap();
    let exports = dir.join("backend/exports.toml");
    std::fs::write(&exports, std::fs::read_to_string(&exports).unwrap() + "\n[[export]]\nprogram = \"SEND-REPORT\"\ninternal = true\n").unwrap();
    cobolt_forms::assets::set_base(&dir);
    let manifest = dir.join("PowerInsights.project.toml");
    let app = cobolt_compiler::project_manifest_view(&manifest).unwrap().name;
    cobolt_runtime::esql::catalog::install(cobolt_runtime::esql::catalog::SqlCatalog::from_project(&manifest, &app).unwrap());
    let load = || Backend::load(&dir.join("backend")).unwrap_or_else(|e| panic!("{e:#?}"));

    let run = |verb: &str, args: &[&str]| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let open = |_: &Path| Ok(Opened { backend: load(), engine: Arc::new(cobolt_server::exec::InterpreterEngine), drafts: false });
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let code = command("backend", Some(&dir), verb, &args, "operator", &|_| "en-US".into(), &open, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    };
    let (code, said, _) = run("subscriptions", &[]);
    assert!(code == 0 && said.contains(FILE), "none yet: {said}");
    std::fs::create_dir_all(dir.join("data/insights")).unwrap();
    // Every day, six hours ago: nothing comes due while this runs, whatever the time is.
    let at = clock_text(local_minute() - 6 * 60);
    std::fs::write(dir.join(FILE), SUBSCRIPTIONS.replace("HH:MM", &at[11..])).unwrap();
    let (code, said, err) = run("subscriptions", &[]);
    assert!(code == 0 && said.contains("listing: Sales listing of sales-performance-2026, next ") && said.contains("  ana@example.com: no run yet"), "{said}{err}");

    // On command: a file each, with the rows of each.
    let sent = dir.join("data/deliveries");
    let (code, said, err) = run("deliver", &["listing", "--reason", "month end"]);
    assert_eq!(code, 0, "{said}{err}");
    let made = files(&sent);
    assert!(made.len() == 2 && made.iter().all(|f| f.ends_with("listing.csv") && said.contains(&f.display().to_string())), "{made:?} {said}");
    assert!(made[0].starts_with(sent.join("listing/ana@example.com")) && made[1].starts_with(sent.join("listing/lee")), "{made:?}");
    assert_eq!(regions(&made[0]), ["South"]);
    assert!(regions(&made[1]).len() > 1);
    let audit = std::fs::read_to_string(dir.join(cobolt_insight::operate::AUDIT_FILE)).unwrap();
    let line: Value = serde_json::from_str(audit.lines().last().unwrap()).unwrap();
    assert_eq!((&line["action"], &line["subscription"], &line["as"], &line["reason"], &line["claims"], &line["files"]), (&json!("deliver"), &json!("listing"), &json!("ana@example.com"), &json!("month end"), &json!(["regions"]), &json!(1)));
    assert!(!audit.contains("South"), "a claim's value may be personal: {audit}");

    // One of them, as PDF.
    let (code, said, err) = run("deliver", &["Board", "--to", "ana@example.com"]);
    let pdf = files(&sent.join("board"));
    assert!(code == 0 && pdf.len() == 1 && std::fs::read(&pdf[0]).unwrap().starts_with(b"%PDF-"), "{pdf:?} {said}{err}");
    // Sent by the developer's program, then refused by the service it uses.
    let (code, said, err) = run("deliver", &["mailed"]);
    assert!(code == 0 && said.contains("1 file, sent by SEND-REPORT."), "{said}{err}");
    let (code, _, err) = run("deliver", &["mailed"]);
    assert!(code == 1 && err.contains("SEND-REPORT: The message was not accepted."), "{err}");
    // An alert that holds, and one that does not.
    let (code, said, err) = run("deliver", &["high", "--to", "lee"]);
    let kept: Value = serde_json::from_str(&std::fs::read_to_string(&files(&sent.join("high"))[0]).unwrap()).unwrap();
    assert!(code == 0 && kept.to_string().contains("South"), "{said}{err}");
    let (code, said, _) = run("deliver", &["never"]);
    assert!(code == 0 && said.contains("does not hold") && !sent.join("never").exists(), "{said}");
    for (args, code, why) in [
        (vec!["broken"], 1, "has no page Nowhere"),
        (vec!["nobody"], 1, "There are listing, board, high, never, mailed, unsent, broken."),
        (vec!["unsent"], 1, "INSIGHT-SERVICE is not a program this Backend can deliver with"),
        (vec!["board", "--to", "lee"], 1, "is not a recipient"),
        (vec![], 2, "Name the subscription"),
        (vec!["board", "--when", "now"], 2, "is not what insight deliver takes"),
    ] {
        let (got, _, err) = run("deliver", &args);
        assert!(got == code && err.contains(why), "{args:?}: {got} {err}");
    }
    assert!(!State::read(&dir).unwrap().subscriptions.contains_key("listing"), "a run on command is not the schedule's");

    // The developer's program sends: what the service accepted is delivered, what it refused is not.
    let bodies = served.join().unwrap();
    assert!(bodies.len() == 2 && bodies.iter().all(|b| b["to"] == "ana@example.com" && b["text"].as_str().unwrap().starts_with("Sales listing, 20")), "{bodies:?}");
    let backend = load();
    assert!(backend.program("SEND-REPORT").is_none() && backend.interface.program("SEND-REPORT").is_none(), "no page can name it");
    assert!(backend.internal_program("send-report").is_some());

    // On time: a server that was off since the day before yesterday makes each run it owes, once.
    std::fs::remove_dir_all(&sent).unwrap();
    let mut state = State::default();
    let old = clock_text(local_minute() - 2 * 24 * 60);
    for (s, r, held) in [("listing", "lee", false), ("listing", "ana@example.com", false), ("high", "lee", false), ("high", "told", true), ("never", "lee", true), ("broken", "lee", false)] {
        state.set(s, r, Last { slot: old.clone(), held, outcome: String::new() });
    }
    state.write(&dir).unwrap();
    let start = || {
        let config = "[server]\nlisten = \"127.0.0.1:0\"\nallow_missing_origin = true\n[auth]\nlocal_os_user = true\n";
        let resolved = ServerConfig::from_toml(config).unwrap().resolve(RunMode::Release, &dir).unwrap_or_else(|e| panic!("{e:?}"));
        let sink = MemorySink::new();
        let options = Options { sink: Some(Arc::new(sink.clone())), fetcher: None, identity_http: None, engine: Some(Arc::new(cobolt_server::exec::InterpreterEngine)), insights_root: Some(dir.clone()) };
        (cobolt_server::start(resolved, load(), options).unwrap(), sink)
    };
    let made = |sink: &MemorySink| sink.records().into_iter().filter(|r| r.event == "delivery").collect::<Vec<LogRecord>>();
    let (server, sink) = start();
    let from = Instant::now();
    while made(&sink).len() < 6 && from.elapsed() < Duration::from_secs(120) {
        std::thread::sleep(Duration::from_millis(100));
    }
    let said: Vec<String> = made(&sink).iter().map(|r| format!("{} {} {}: {}", r.subscription.as_deref().unwrap_or("?"), r.subject.as_deref().unwrap_or("?"), r.outcome.as_deref().unwrap_or("?"), r.note.as_deref().unwrap_or("?"))).collect();
    assert_eq!(said[..5], ["listing lee ok: 1 file", "listing ana@example.com ok: 1 file", "high lee ok: 1 file", "high told ok: nothing to say", "never lee ok: nothing to say"], "{said:#?}");
    assert!(said.len() == 6 && said[5].starts_with("broken lee error: ") && said[5].contains("Nowhere"), "{said:#?}");
    let made_files = files(&sent);
    assert_eq!(made_files.len(), 3, "{made_files:?}: the board's recipient is new, so its last time is not owed");
    assert_eq!(regions(&made_files[1]), ["South"], "{made_files:?}");
    // The record precedes the state it leaves.
    std::thread::sleep(Duration::from_millis(500));
    let state = State::read(&dir).unwrap();
    let last = |s: &str, r: &str| state.of(s, r).cloned().unwrap();
    assert!(last("listing", "lee").slot > old && last("listing", "lee").outcome.starts_with("delivered, for "));
    assert!(last("high", "told").held && last("high", "lee").held && !last("never", "lee").held);
    assert!(last("broken", "lee").slot == old && last("broken", "lee").outcome.starts_with("failed, for "), "a failed run is still owed");
    assert!(state.of("board", "ana@example.com").is_some_and(|l| l.outcome.is_empty()));
    let (_, listed, _) = run("subscriptions", &[]);
    assert!(listed.contains("  lee: failed, for "), "{listed}");

    // Another server on the same folder delivers nothing while this one runs.
    let (second, its) = start();
    std::thread::sleep(Duration::from_secs(2));
    assert!(made(&its).is_empty(), "{:?}", made(&its));
    drop((second, server));
    let _ = std::fs::remove_dir_all(&dir);
}
