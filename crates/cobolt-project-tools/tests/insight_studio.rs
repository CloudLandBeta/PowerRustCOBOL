// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T32, A3: the Studio's server answers only the browser the IDE launched.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};

use cobolt_project_tools::insight_studio::{start, HostFactory, ModelAsk, StudioProject, StudioTexts, COOKIE};
use cobolt_project_tools::HeadlessHost;

struct Answer {
    status: u16,
    head: String,
    body: String,
}

fn raw(port: u16, text: &str) -> Answer {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.write_all(text.as_bytes()).unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).unwrap();
    let out = String::from_utf8_lossy(&out).into_owned();
    let (head, body) = out.split_once("\r\n\r\n").unwrap_or((&out, ""));
    let status = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    Answer { status, head: head.to_owned(), body: body.to_owned() }
}

fn get(port: u16, path: &str, cookie: Option<&str>) -> Answer {
    let cookie = cookie.map(|c| format!("Cookie: {c}\r\n")).unwrap_or_default();
    raw(port, &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{cookie}\r\n"))
}

fn header<'a>(a: &'a Answer, name: &str) -> Option<&'a str> {
    a.head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

fn studio_files(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("index.html"), "<!doctype html><title>Studio</title>").unwrap();
    std::fs::write(dir.join("index.js"), "init()").unwrap();
    std::fs::write(dir.join("studio-build.json"), "{}").unwrap();
}

fn headless(dir: &Path) -> HostFactory {
    let dir = dir.to_path_buf();
    std::sync::Arc::new(move || Box::new(HeadlessHost::new(&dir, "test")) as Box<dyn cobolt_project_tools::ProjectHost + Send>)
}

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/PowerInsights")
}

#[test]
fn the_studio_answers_only_the_browser_the_ide_launched() {
    let tmp = std::env::temp_dir().join(format!("studio-srv-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    studio_files(&tmp.join("studio"));
    std::fs::write(tmp.join("secret.txt"), "outside").unwrap();
    let project = StudioProject {
        dir: example(),
        name: "PowerInsights".into(),
        lang: "pt".into(),
        insights: vec!["insights/sales-performance-2026/insight.cins".into()],
    };
    let texts = StudioTexts { not_launched: "Inicie o Visual Insight Studio pelo IDE <PowerRustCOBOL>.".into(), no_data: "Sem dados.".into() };
    let server = start(&tmp.join("studio"), project, texts, headless(&example())).unwrap();
    let p = server.port();

    // Without the launch: the page that says to start it from the IDE, escaped, in the IDE's language.
    for path in ["/", "/index.js", "/api/session"] {
        let a = get(p, path, None);
        assert_eq!(a.status, 403, "{path}");
        assert!(a.body.contains("Inicie o Visual Insight Studio pelo IDE &lt;PowerRustCOBOL&gt;.") && a.body.contains("lang=\"pt\""), "{}", a.body);
    }
    // A made-up cookie is no session.
    assert_eq!(get(p, "/", Some(&format!("{COOKIE}=00"))).status, 403);
    // A made-up launch token opens nothing.
    assert_eq!(get(p, &format!("/launch/{}", "0".repeat(64)), None).status, 403);

    // The launch: once, for the cookie, and redirected to the insight.
    let url = server.launch_url(Some("sales-performance-2026")).unwrap();
    let path = url.strip_prefix(&format!("http://127.0.0.1:{p}")).unwrap().to_owned();
    assert!(path.starts_with("/launch/") && path.ends_with("?insight=sales-performance-2026"), "{path}");
    // From another site's name (DNS rebinding): refused before the token is looked at, so it stays good.
    let rebound = raw(p, &format!("GET {path} HTTP/1.1\r\nHost: evil.example:{p}\r\n\r\n"));
    assert_eq!(rebound.status, 421);
    let first = get(p, &path, None);
    assert_eq!(first.status, 303, "{}", first.head);
    assert_eq!(header(&first, "Location"), Some("/#insight=sales-performance-2026"));
    let set = header(&first, "Set-Cookie").unwrap().to_owned();
    assert!(set.contains("HttpOnly") && set.contains("SameSite=Strict") && set.contains("Path=/"), "{set}");
    let cookie = set.split(';').next().unwrap().to_owned();
    assert_eq!(get(p, &path, None).status, 403, "a launch URL is good once");

    // With the session: the Studio's files, under a strict content policy, and nothing outside its folder.
    let page = get(p, "/", Some(&cookie));
    assert_eq!(page.status, 200);
    assert!(page.body.contains("<title>Studio</title>"));
    let csp = header(&page, "Content-Security-Policy").unwrap();
    assert!(csp.contains("default-src 'none'") && csp.contains("connect-src 'self'") && csp.contains("frame-ancestors 'none'"), "{csp}");
    assert_eq!(header(&page, "Cache-Control"), Some("no-store"));
    assert_eq!(header(&get(p, "/index.js", Some(&cookie)), "Content-Type"), Some("text/javascript; charset=utf-8"));
    assert_eq!(get(p, "/studio-build.json", Some(&cookie)).status, 404, "the build record is not served");
    for escape in ["/../secret.txt", "/%2e%2e/secret.txt", "/..%2fsecret.txt"] {
        let a = get(p, escape, Some(&cookie));
        assert!(a.status == 403 || a.status == 404, "{escape}: {}", a.status);
        assert!(!a.body.contains("outside"), "{escape}");
    }
    assert_eq!(raw(p, &format!("POST /api/session HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\nCookie: {cookie}\r\nContent-Length: 0\r\n\r\n")).status, 405);

    // The session: the project, the language, the insight asked for and the project's insights.
    let s: serde_json::Value = serde_json::from_str(&get(p, "/api/session?insight=sales-performance-2026", Some(&cookie)).body).unwrap();
    assert_eq!(s["project"], "PowerInsights");
    assert_eq!(s["lang"], "pt");
    assert_eq!(s["insight"]["id"], "sales-performance-2026");
    assert!(s["insight"]["state"].is_string(), "{s}");
    assert_eq!(s["insights"].as_array().unwrap().len(), 1);
    let none: serde_json::Value = serde_json::from_str(&get(p, "/api/session?insight=nope", Some(&cookie)).body).unwrap();
    assert!(none["insight"].is_null());
    assert_eq!(get(p, "/api/draft", Some(&cookie)).status, 404);

    // Another project, then the IDE stops the server: nothing answers.
    server.set_project(StudioProject { lang: "fr".into(), ..server.project() });
    let fr: serde_json::Value = serde_json::from_str(&get(p, "/api/session", Some(&cookie)).body).unwrap();
    assert_eq!(fr["lang"], "fr");
    drop(server);
    std::thread::sleep(std::time::Duration::from_millis(100));
    let after = TcpStream::connect(("127.0.0.1", p)).and_then(|mut s| {
        s.write_all(format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n").as_bytes())?;
        let mut out = String::new();
        s.read_to_string(&mut out).map(|_| out)
    });
    assert!(after.map(|o| o.is_empty()).unwrap_or(true), "a stopped Studio answers nothing");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// For a look in a real browser: serves the built Studio (`assets/insight-studio`) on the example and
/// prints two launch URLs (three with `PRC_STUDIO_LOOK_FLOW`), for `PRC_STUDIO_LOOK_SECS` seconds. `cargo test --test insight_studio -- --ignored --nocapture`.
#[test]
#[ignore = "serves the built Studio for a person to look at"]
fn serve_the_built_studio_for_a_look() {
    let dir = cobolt_project_tools::insight_studio::studio_dir().unwrap();
    // A copy, to try the edits without changing the example.
    let proj = std::env::var_os("PRC_STUDIO_LOOK_PROJECT").map(PathBuf::from).unwrap_or_else(example);
    let project = StudioProject {
        dir: proj.clone(),
        name: "PowerInsights".into(),
        lang: std::env::var("PRC_STUDIO_LOOK_LANG").unwrap_or_else(|_| "en".into()),
        // The project's own list, so a copy with more insights shows them all.
        insights: std::fs::read_dir(&proj)
            .ok()
            .and_then(|mut d| d.find_map(|e| e.ok().filter(|e| e.file_name().to_string_lossy().ends_with(".project.toml"))))
            .and_then(|e| cobolt_compiler::project_manifest_view(&e.path()).ok())
            .map(|v| v.insights)
            .unwrap_or_else(|| vec!["insights/sales-performance-2026/insight.cins".into()]),
    };
    let server = start(&dir, project, StudioTexts { not_launched: "Start Visual Insight Studio from the PowerRustCOBOL IDE.".into(), no_data: "The project's Backend is not running.".into() }, headless(&proj)).unwrap();
    // `PRC_STUDIO_LOOK_RCRUN`: the canvas's data from the project's development Backend, relayed by `rcrun backend run
    // --relay` with the line protocol the IDE speaks (`cobolt-ide/src/backend_run.rs`).
    let _backend = std::env::var_os("PRC_STUDIO_LOOK_RCRUN").map(|rcrun| relay_backend(&server, &PathBuf::from(rcrun), &proj));
    println!("LAUNCH {}", server.launch_url(Some("sales-performance-2026")).unwrap());
    println!("LAUNCH {}", server.launch_url(None).unwrap());
    // `PRC_STUDIO_LOOK_FLOW`: the Data mode on that flow alone (spec 118 R11).
    if let Ok(flow) = std::env::var("PRC_STUDIO_LOOK_FLOW") {
        println!("LAUNCH {}", server.launch_url_at(None, Some(&flow)).unwrap());
    }
    let secs = std::env::var("PRC_STUDIO_LOOK_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(300);
    std::thread::sleep(std::time::Duration::from_secs(secs));
    if let Some(mut backend) = _backend {
        let _ = backend.kill();
    }
}

/// The look's development Backend: `rcrun backend run --relay` as a child, its replies routed to the Studio's calls.
fn relay_backend(server: &cobolt_project_tools::insight_studio::StudioServer, rcrun: &Path, proj: &Path) -> std::process::Child {
    use std::io::{BufRead, Write};
    use std::sync::mpsc::Sender;
    use std::sync::{Arc, Mutex};
    type Waiting = Arc<Mutex<std::collections::HashMap<u64, Sender<Result<String, String>>>>>;
    let mut child = std::process::Command::new(rcrun)
        .args(["backend", "run"])
        .arg(proj)
        .arg("--relay")
        .current_dir(proj)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    println!("BACKEND-PID {}", child.id());
    let stdin = Arc::new(Mutex::new(child.stdin.take().unwrap()));
    let waiting: Waiting = Arc::default();
    let routed = waiting.clone();
    let out = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            match line.strip_prefix("relay-reply ") {
                Some(reply) => {
                    let v: serde_json::Value = serde_json::from_str(reply).unwrap();
                    if let Some(tx) = routed.lock().unwrap().remove(&v["id"].as_u64().unwrap()) {
                        let _ = tx.send(v["returning"].as_str().map(String::from).ok_or_else(|| v["error"].as_str().unwrap_or("?").to_string()));
                    }
                }
                None => println!("backend: {line}"),
            }
        }
    });
    let next = Arc::new(std::sync::atomic::AtomicU64::new(1));
    server.set_caller(Some(Arc::new(move |c: &cobolt_project_tools::insight_studio::DataCall| {
        let id = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (tx, rx) = std::sync::mpsc::channel();
        waiting.lock().unwrap().insert(id, tx);
        writeln!(stdin.lock().unwrap(), "{}", serde_json::json!({"id": id, "claims": c.claims, "frame": c.frame})).map_err(|e| e.to_string())?;
        rx.recv_timeout(std::time::Duration::from_secs(60)).map_err(|e| e.to_string())?
    })));
    child
}

fn post(port: u16, path: &str, cookie: &str, origin: Option<&str>, content_type: &str, body: &str) -> Answer {
    let origin = origin.map(|o| format!("Origin: {o}\r\n")).unwrap_or_default();
    raw(
        port,
        &format!("POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: {cookie}\r\n{origin}Content-Type: {content_type}\r\nContent-Length: {}\r\n\r\n{body}", body.len()),
    )
}

/// T33 over the Studio's API: open, patch, undo and redo; a write only from the Studio's page.
#[test]
fn the_studio_changes_the_draft_through_its_api() {
    let tmp = std::env::temp_dir().join(format!("studio-api-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    studio_files(&tmp.join("studio"));
    // The player's part, where the shipped assets keep it beside the Studio (T35).
    let part_dir = tmp.join("web-player/parts/insight");
    std::fs::create_dir_all(&part_dir).unwrap();
    std::fs::write(part_dir.join("insight.js"), "export default function init() {}").unwrap();
    // A copy of the example: this test writes.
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
    let proj = tmp.join("PowerInsights");
    copy(&example(), &proj);
    let project = StudioProject { dir: proj.clone(), name: "PowerInsights".into(), lang: "en".into(), insights: vec!["insights/sales-performance-2026/insight.cins".into()] };
    let server = start(&tmp.join("studio"), project, StudioTexts { not_launched: "Start it from the IDE.".into(), no_data: "No backend.".into() }, headless(&proj)).unwrap();
    let p = server.port();
    let url = server.launch_url(None).unwrap();
    let launch = get(p, url.strip_prefix(&format!("http://127.0.0.1:{p}")).unwrap(), None);
    let cookie = header(&launch, "Set-Cookie").unwrap().split(';').next().unwrap().to_owned();
    let ours = format!("http://127.0.0.1:{p}");
    let json = "application/json";
    let id = "sales-performance-2026";
    let draft = proj.join("insights").join(id).join("insight.cins");

    let opened: serde_json::Value = serde_json::from_str(&get(p, &format!("/api/insight?id={id}"), Some(&cookie)).body).unwrap();
    assert_eq!(opened["insight"]["id"], id);
    assert!(opened["readOnly"].is_null() && opened["errors"].as_array().unwrap().is_empty(), "{opened}");
    assert_eq!(get(p, &format!("/api/insight?id={id}"), None).status, 403, "behind the cookie");
    assert_eq!(get(p, &format!("/api/insight?id={id}&version=x"), Some(&cookie)).status, 400);
    assert_eq!(get(p, "/api/insight?id=..%2Fsecrets", Some(&cookie)).status, 400, "an id is a name, never a path");

    // T34: the catalog the Studio checks queries against: the insight's model, every source in the project's order.
    let catalog: serde_json::Value = serde_json::from_str(&get(p, &format!("/api/catalog?id={id}"), Some(&cookie)).body).unwrap();
    assert_eq!(catalog["model"]["name"], "sales", "{catalog}");
    let names: Vec<&str> = catalog["sources"].as_array().unwrap().iter().map(|s| s["source"]["name"].as_str().unwrap()).collect();
    assert_eq!(names.first(), Some(&"LEDGER"), "the first is the Default: {names:?}");
    assert!(names.len() >= 4 && catalog["problems"].as_array().unwrap().is_empty(), "{catalog}");
    assert_eq!(catalog["maxRows"], 50_000);
    assert_eq!(get(p, &format!("/api/catalog?id={id}"), None).status, 403, "behind the cookie");
    assert_eq!(get(p, "/api/catalog?id=..%2Fsecrets", Some(&cookie)).status, 400, "an id is a name, never a path");

    let patch = format!(r#"{{"id":"{id}","patch":[{{"op":"replace","path":"/name","value":"Renamed in the Studio"}}]}}"#);
    // A write from another page, without its Origin, or not as JSON: refused, nothing written.
    let before = std::fs::read_to_string(&draft).unwrap();
    for (origin, ct) in [(Some("http://evil.example"), json), (None, json), (Some(ours.as_str()), "text/plain")] {
        assert_eq!(post(p, "/api/patch", &cookie, origin, ct, &patch).status, 403, "{origin:?} {ct}");
    }
    assert_eq!(get(p, "/api/patch", Some(&cookie)).status, 405, "a write is a POST");
    assert_eq!(std::fs::read_to_string(&draft).unwrap(), before);
    // Publish, too, is the Studio's page's alone; what it checks first is read (the rest: `insight_studio_publish_chrome`).
    let this = format!(r#"{{"id":"{id}"}}"#);
    assert_eq!(post(p, "/api/publish", &cookie, Some("http://evil.example"), json, &this).status, 403);
    assert_eq!(get(p, "/api/publish", Some(&cookie)).status, 405, "publishing is a POST");
    assert!(!draft.with_file_name("versions").exists());
    let checked: serde_json::Value = serde_json::from_str(&get(p, &format!("/api/validate?id={id}"), Some(&cookie)).body).unwrap();
    assert_eq!((checked["ok"].as_bool(), checked["unchanged"].is_null()), (Some(true), true), "{checked}");

    let a = post(p, "/api/patch", &cookie, Some(&ours), json, &patch);
    assert_eq!(a.status, 200, "{}", a.body);
    let v: serde_json::Value = serde_json::from_str(&a.body).unwrap();
    assert_eq!((v["changed"].as_bool(), v["undo"].as_u64(), v["state"].as_str()), (Some(true), Some(1), Some("edited")));
    assert!(std::fs::read_to_string(&draft).unwrap().contains("Renamed in the Studio"));

    let bad = post(p, "/api/patch", &cookie, Some(&ours), json, &format!(r#"{{"id":"{id}","patch":[{{"op":"remove","path":"/pages"}}]}}"#));
    assert_eq!(bad.status, 422, "{}", bad.body);
    assert!(bad.body.contains("pages"), "{}", bad.body);
    assert_eq!(post(p, "/api/patch", &cookie, Some(&ours), json, "{").status, 400);

    let reopened: serde_json::Value = serde_json::from_str(&get(p, &format!("/api/insight?id={id}"), Some(&cookie)).body).unwrap();
    assert_eq!((reopened["undo"].as_u64(), reopened["redo"].as_u64()), (Some(1), Some(0)), "a reloaded page keeps its undo");
    let u = post(p, "/api/undo", &cookie, Some(&ours), json, &format!(r#"{{"id":"{id}"}}"#));
    assert_eq!(u.status, 200, "{}", u.body);
    assert_eq!(std::fs::read_to_string(&draft).unwrap(), before);
    assert_eq!(post(p, "/api/redo", &cookie, Some(&ours), json, &format!(r#"{{"id":"{id}"}}"#)).status, 200);
    assert!(std::fs::read_to_string(&draft).unwrap().contains("Renamed in the Studio"));

    // T86: a question goes to the IDE's model, which is told the fields' names, and answered with a visual of them. What
    // is no visual of this insight is asked once more. Nothing is written: the page adds the visual.
    let before_asking = std::fs::read_to_string(&draft).unwrap();
    let ask = |question: &str| post(p, "/api/ask", &cookie, Some(&ours), json, &serde_json::json!({"id": id, "question": question}).to_string());
    let without = ask("revenue by channel");
    assert_eq!(without.status, 503, "no model: {}", without.body);
    let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::<ModelAsk>::new()));
    let kept = told.clone();
    server.set_model(Some(std::sync::Arc::new(move |ask: &ModelAsk| {
        let mut told = kept.lock().unwrap();
        told.push(ask.clone());
        Ok(match (told.len(), ask.turns.len()) {
            (1, _) => r#"{"type": "bar", "query": "q-ledger-pg", "title": "Revenue by channel", "dim": "nowhere", "measure": "revenue"}"#,
            (2, _) => "```json\n{\"type\": \"bar\", \"query\": \"q-ledger-pg\", \"title\": \"Revenue by channel\", \"dim\": \"channel\", \"measure\": \"revenue\"}\n```",
            _ => r#"{"cannot": "This insight has no weather."}"#,
        }
        .to_string())
    })));
    let answered = ask("revenue by channel");
    assert_eq!(answered.status, 200, "{}", answered.body);
    let v: serde_json::Value = serde_json::from_str(&answered.body).unwrap();
    assert_eq!((v["plan"]["dim"].as_str(), v["plan"]["measure"].as_str()), (Some("channel"), Some("revenue")), "{v}");
    {
        let told = told.lock().unwrap();
        assert_eq!((told.len(), told[1].turns.len()), (2, 3), "asked once more, with what was wrong");
        assert!(told[1].turns[2].1.contains("nowhere") && told[0].turns[0].1.contains("revenue by channel"), "{told:?}");
        assert!(!format!("{told:?}").contains("SELECT"), "no statement goes to a model: {told:?}");
    }
    let v: serde_json::Value = serde_json::from_str(&ask("will it rain?").body).unwrap();
    assert_eq!(v["cannot"], "This insight has no weather.");
    assert_eq!(ask("  ").status, 400, "a question has words");
    assert_eq!(post(p, "/api/ask", &cookie, Some("http://evil.example"), json, "{}").status, 403, "only the Studio's page asks");
    assert_eq!(std::fs::read_to_string(&draft).unwrap(), before_asking);

    // T52: no statement reaches the browser. Each query comes as its dataset, with no text.
    let answered = get(p, &format!("/api/insight?id={id}"), Some(&cookie)).body;
    let shown: serde_json::Value = serde_json::from_str(&answered).unwrap();
    for q in shown["insight"]["queries"].as_array().unwrap() {
        assert!(q.get("text").is_none() && q["dataset"]["tables"].is_array(), "{q}");
    }
    assert!(!answered.contains("SELECT") && shown["queryProblems"].as_object().unwrap().is_empty(), "{answered}");
    let ledger = shown["insight"]["queries"].as_array().unwrap().iter().position(|q| q["id"] == "q-ledger-pg").unwrap();
    // A patch that names a query's text is refused, and nothing is written.
    let before = std::fs::read_to_string(&draft).unwrap();
    for op in [
        serde_json::json!({"op": "replace", "path": format!("/queries/{ledger}/text"), "value": "SELECT l.month FROM ledger AS l"}),
        serde_json::json!({"op": "add", "path": "/queries/-", "value": {"id": "q-x", "name": "X", "source": "ledger", "lang": "sql", "text": "SELECT * FROM ledger"}}),
        serde_json::json!({"op": "replace", "path": "/queries", "value": [{"id": "q-x", "name": "X", "source": "ledger", "lang": "sql", "text": "SELECT * FROM ledger"}]}),
    ] {
        let r = post(p, "/api/patch", &cookie, Some(&ours), json, &serde_json::json!({"id": id, "patch": [op]}).to_string());
        assert_eq!(r.status, 400, "{}", r.body);
        assert!(r.body.contains("as its dataset"), "{}", r.body);
    }
    assert_eq!(std::fs::read_to_string(&draft).unwrap(), before);
    // A dataset is stored as the query's text, and answered back as a dataset.
    let dataset = serde_json::json!({
        "tables": [{"table": "ledger", "alias": "l"}],
        "fields": [{"table": "l", "column": "month"}, {"table": "l", "column": "revenue", "as": "Net revenue"}],
        "filters": [{"table": "l", "column": "channel", "values": [{"text": "Web"}]}],
    });
    let ops = serde_json::json!([
        {"op": "test", "path": format!("/queries/{ledger}/id"), "value": "q-ledger-pg"},
        {"op": "replace", "path": format!("/queries/{ledger}/dataset"), "value": dataset},
    ]);
    let r = post(p, "/api/patch", &cookie, Some(&ours), json, &serde_json::json!({"id": id, "patch": ops}).to_string());
    assert_eq!(r.status, 200, "{}", r.body);
    assert!(!r.body.contains("SELECT"), "the answer holds no statement: {}", r.body);
    let v: serde_json::Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(v["insight"]["queries"][ledger]["dataset"], dataset, "{v}");
    let stored = std::fs::read_to_string(&draft).unwrap();
    assert!(!stored.contains("\"dataset\""), "stored as text: {stored}");
    let stored: serde_json::Value = serde_json::from_str(&stored).unwrap();
    let text = stored["queries"][ledger]["text"].as_str().unwrap();
    assert!(text.contains("l.revenue AS \"Net revenue\"") && text.contains("l.channel = 'Web'"), "{text}");
    // A dataset that is no query says why, by the query's place.
    let r = post(p, "/api/patch", &cookie, Some(&ours), json, &serde_json::json!({"id": id, "patch": [{"op": "add", "path": format!("/queries/{ledger}/dataset"), "value": {"tables": []}}]}).to_string());
    assert_eq!(r.status, 422, "{}", r.body);
    assert!(r.body.contains(&format!("queries[{ledger}]")) && r.body.contains("at least one table"), "{}", r.body);
    assert_eq!(post(p, "/api/undo", &cookie, Some(&ours), json, &format!(r#"{{"id":"{id}"}}"#)).status, 200);

    // T52: a table's first rows, read by the IDE through the source's own reader.
    let rows = get(p, "/api/sample?table=targets", Some(&cookie));
    assert_eq!(rows.status, 200, "{}", rows.body);
    let rows: serde_json::Value = serde_json::from_str(&rows.body).unwrap();
    assert_eq!(rows["source"], "TARGETS");
    assert!(rows["columns"].as_array().unwrap().iter().any(|c| c == "region") && !rows["rows"].as_array().unwrap().is_empty(), "{rows}");
    assert_eq!(get(p, "/api/sample?table=targets", None).status, 403, "behind the cookie");
    assert_eq!(get(p, "/api/sample?table=nowhere", Some(&cookie)).status, 400);
    assert_eq!(get(p, "/api/sample?table=..%2Fx", Some(&cookie)).status, 400, "a table is a name");

    // Archived: the rule, as a conflict.
    let ana = cobolt_insight::state::Actor { who: "ana", when: "2026-12-10T10:00:00Z" };
    let root = cobolt_project_tools::ProjectRoot::open(&proj).unwrap();
    let mut host = HeadlessHost::new(&proj, "test");
    cobolt_project_tools::insight::publish(&mut host, &root, id, &ana, &Default::default()).unwrap();

    // M15: the versions, and what differs between one and the draft; a query differs as its dataset, never as a statement.
    let listed: serde_json::Value = serde_json::from_str(&get(p, &format!("/api/versions?id={id}"), Some(&cookie)).body).unwrap();
    assert_eq!((listed["versions"].as_array().unwrap().len(), &listed["versions"][0]["number"], &listed["versions"][0]["author"]), (1, &serde_json::json!(1), &serde_json::json!("ana")), "{listed}");
    assert_eq!((&listed["versions"][0]["live"], listed["versions"][0]["problem"].is_null()), (&serde_json::json!(["development"]), true), "{listed}");
    let compare = |from: &str, to: &str| get(p, &format!("/api/compare?id={id}&from={from}&to={to}"), Some(&cookie));
    let same: serde_json::Value = serde_json::from_str(&compare("1", "draft").body).unwrap();
    assert_eq!((same["same"].as_bool(), same["differences"].as_array().map(Vec::len)), (Some(true), Some(0)), "{same}");
    let r = post(p, "/api/patch", &cookie, Some(&ours), json, &serde_json::json!({"id": id, "patch": [
        {"op": "replace", "path": "/name", "value": "Compared"},
        {"op": "replace", "path": format!("/queries/{ledger}/dataset"), "value": dataset},
    ]}).to_string());
    assert_eq!(r.status, 200, "{}", r.body);
    let answer = compare("1", "draft");
    assert!(answer.status == 200 && !answer.body.contains("SELECT"), "{}", answer.body);
    let differs: serde_json::Value = serde_json::from_str(&answer.body).unwrap();
    let what: Vec<&str> = differs["differences"].as_array().unwrap().iter().map(|d| d["what"].as_str().unwrap()).collect();
    assert_eq!(what, ["insight", "insight query"], "{differs}");
    assert!(differs["differences"][0]["fields"].as_array().unwrap().iter().any(|f| f["field"] == "name" && f["to"] == "Compared"), "{differs}");
    assert!(differs["differences"][1]["fields"].as_array().unwrap().iter().all(|f| f["field"].as_str().unwrap().starts_with("dataset")), "{differs}");
    for (from, to) in [("x", "draft"), ("1", ""), ("draft", "-1")] {
        assert_eq!(compare(from, to).status, 400, "{from} {to}");
    }
    assert_ne!(compare("1", "7").status, 200, "a version that is not there");
    assert_eq!(get(p, &format!("/api/versions?id={id}"), None).status, 403, "behind the cookie");
    assert_eq!(get(p, &format!("/api/compare?id={id}&from=1&to=draft"), None).status, 403, "behind the cookie");

    cobolt_project_tools::insight::archive(&root, id, &ana, None).unwrap();
    let r = post(p, "/api/patch", &cookie, Some(&ours), json, &patch);
    assert_eq!(r.status, 409, "{}", r.body);
    let r: serde_json::Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(r["rule"], cobolt_insight::state::rules::EDIT_READ_ONLY);
    let v1: serde_json::Value = serde_json::from_str(&get(p, &format!("/api/insight?id={id}&version=1"), Some(&cookie)).body).unwrap();
    assert_eq!(v1["readOnly"], cobolt_project_tools::insight_draft::VERSION_READ_ONLY);

    // T35: the canvas's renderer is the player's own part, beside the Studio's folder.
    let part = get(p, "/part/insight.js", Some(&cookie));
    assert_eq!((part.status, part.body.as_str()), (200, "export default function init() {}"));
    assert_eq!(get(p, "/part/insight.js", None).status, 403, "behind the cookie");
    assert_eq!(get(p, "/part/../studio/index.html", Some(&cookie)).status, 403, "inside the part's folder only");
    let css = get(p, "/part/insight.css", Some(&cookie));
    assert_eq!(css.status, 200);
    assert_eq!(css.body, cobolt_web_bundle::insight::page::insight_css(), "the published page's own stylesheet");

    // T35: a visual's data. Without the IDE's caller the canvas is told why; with it, the answer comes back.
    let frame = cobolt_insight::player::call_frame(&serde_json::json!({"IQ-INSIGHT": id, "IQ-VISUAL": "v-line"}));
    let body = serde_json::json!({"id": id, "frame": frame}).to_string();
    let none = post(p, "/api/call", &cookie, Some(&ours), json, &body);
    assert_eq!(none.status, 503, "{}", none.body);
    assert!(none.body.contains("No backend."), "the IDE's text: {}", none.body);
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    server.set_caller(Some(std::sync::Arc::new(move |c: &cobolt_project_tools::insight_studio::DataCall| {
        assert_eq!(c.claims.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>(), [("regions", "*")], "the developer, as the canvas runs");
        log.lock().unwrap().push(c.frame.clone());
        Ok(r#"{"IA-STATUS":"00","IA-JSON":"{\"columns\":[\"n\"],\"rows\":[[1]]}"}"#.to_string())
    })));
    let ok = post(p, "/api/call", &cookie, Some(&ours), json, &body);
    assert_eq!(ok.status, 200, "{}", ok.body);
    let ok: serde_json::Value = serde_json::from_str(&ok.body).unwrap();
    assert!(ok["returning"].as_str().unwrap().contains("IA-STATUS"));
    assert_eq!(seen.lock().unwrap().as_slice(), std::slice::from_ref(&frame), "the frame is relayed as the part built it");
    // Only INSIGHT-SERVICE, only from the Studio's page, only as JSON, only by POST.
    let other = serde_json::json!({"id": id, "frame": r#"{"program":"PAYROLL","args":[],"returning":true}"#}).to_string();
    assert_eq!(post(p, "/api/call", &cookie, Some(&ours), json, &other).status, 400);
    let elsewhere = cobolt_insight::player::call_frame(&serde_json::json!({"IQ-INSIGHT": "another-insight", "IQ-VISUAL": "v-line"}));
    let elsewhere = post(p, "/api/call", &cookie, Some(&ours), json, &serde_json::json!({"id": id, "frame": elsewhere}).to_string());
    assert_eq!(elsewhere.status, 400, "a frame for another insight: {}", elsewhere.body);
    assert_eq!(post(p, "/api/call", &cookie, Some("http://evil.example"), json, &body).status, 403);
    assert_eq!(post(p, "/api/call", &cookie, Some(&ours), "text/plain", &body).status, 403);
    assert_eq!(get(p, "/api/call", Some(&cookie)).status, 405);
    assert_eq!(seen.lock().unwrap().len(), 1, "none of the refused calls reached the caller");
    server.set_caller(Some(std::sync::Arc::new(|_: &cobolt_project_tools::insight_studio::DataCall| Err("the Backend stopped".to_string()))));
    let failed = post(p, "/api/call", &cookie, Some(&ours), json, &body);
    assert_eq!(failed.status, 503);
    assert!(failed.body.contains("the Backend stopped"));
    drop(server);
    cobolt_insight::version::make_writable(&tmp);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Spec 118 T14 over the Studio's API: a flow made, changed, undone and previewed; a write only from the Studio's page.
#[test]
fn the_studio_makes_and_previews_a_flow_through_its_api() {
    let tmp = std::env::temp_dir().join(format!("studio-flow-api-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    studio_files(&tmp.join("studio"));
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
    let proj = tmp.join("PowerInsights");
    copy(&example(), &proj);
    let project = StudioProject { dir: proj.clone(), name: "PowerInsights".into(), lang: "en".into(), insights: vec![] };
    let server = start(&tmp.join("studio"), project, StudioTexts { not_launched: "Start it from the IDE.".into(), no_data: "No backend.".into() }, headless(&proj)).unwrap();
    let p = server.port();
    let url = server.launch_url(None).unwrap();
    let launch = get(p, url.strip_prefix(&format!("http://127.0.0.1:{p}")).unwrap(), None);
    let cookie = header(&launch, "Set-Cookie").unwrap().split(';').next().unwrap().to_owned();
    let ours = format!("http://127.0.0.1:{p}");
    let json = "application/json";
    let body = |a: &Answer| -> serde_json::Value { serde_json::from_str(&a.body).unwrap_or_else(|e| panic!("{e}: {}", a.body)) };

    assert_eq!(body(&get(p, "/api/flows", Some(&cookie)))["flows"], serde_json::json!([]));
    assert_eq!(get(p, "/api/flows", None).status, 403, "behind the cookie");
    let create = r#"{"name":"east_targets","label":"East targets"}"#;
    assert_eq!(post(p, "/api/flow/create", &cookie, Some("http://evil.example"), json, create).status, 403, "only the Studio's page writes");
    assert!(!proj.join("insights/flows/east_targets.cflow").exists());
    let made = post(p, "/api/flow/create", &cookie, Some(&ours), json, create);
    assert_eq!(made.status, 200, "{}", made.body);
    assert_eq!(post(p, "/api/flow/create", &cookie, Some(&ours), json, r#"{"name":"../x"}"#).status, 400, "a name, never a path");

    let nodes = serde_json::json!([
        {"op": "add", "path": "/nodes/-", "value": {"id": "t", "kind": "source", "source": "TARGETS"}},
        {"op": "add", "path": "/nodes/-", "value": {"id": "east", "kind": "filter", "inputs": ["t"], "formula": "[region] = \"East\""}},
        {"op": "add", "path": "/nodes/-", "value": {"id": "out", "kind": "output", "inputs": ["east"], "fields": [
            {"column": "month", "label": "Month", "role": "dimension"}, {"column": "target", "label": "Target", "role": "measure", "agg": "sum"}]}},
    ]);
    let changed = post(p, "/api/flow/patch", &cookie, Some(&ours), json, &serde_json::json!({"name": "east_targets", "patch": nodes}).to_string());
    assert_eq!(changed.status, 200, "{}", changed.body);
    let v = body(&changed);
    assert!(v["analysis"]["problems"].as_array().unwrap().is_empty(), "{v}");
    assert_eq!((v["undo"].as_u64(), v["changed"].as_bool()), (Some(1), Some(true)));
    let bad = post(p, "/api/flow/patch", &cookie, Some(&ours), json, r#"{"name":"east_targets","patch":[{"op":"replace","path":"/format","value":9}]}"#);
    assert_eq!(bad.status, 422, "{}", bad.body);

    let reopened = body(&get(p, "/api/flow?name=east_targets", Some(&cookie)));
    assert_eq!((reopened["undo"].as_u64(), reopened["redo"].as_u64()), (Some(1), Some(0)), "a reloaded page keeps its undo");
    let preview = get(p, "/api/flow/preview?name=east_targets&node=east", Some(&cookie));
    assert_eq!(preview.status, 200, "{}", preview.body);
    let rows = body(&preview)["rows"].as_array().unwrap().clone();
    assert!(!rows.is_empty() && rows.iter().all(|r| r[0] == "East"), "{rows:?}");
    assert!(!preview.body.contains("SELECT") && !preview.body.contains("targets-2026.csv"), "values only: {}", preview.body);
    assert_eq!(get(p, "/api/flow/preview?name=east_targets&node=..%2Fx", Some(&cookie)).status, 400);

    let u = post(p, "/api/flow/undo", &cookie, Some(&ours), json, r#"{"name":"east_targets"}"#);
    assert_eq!(u.status, 200, "{}", u.body);
    assert_eq!(body(&u)["flow"]["nodes"], serde_json::json!([]));
    assert_eq!(post(p, "/api/flow/redo", &cookie, Some(&ours), json, r#"{"name":"east_targets"}"#).status, 200);
    let listed = body(&get(p, "/api/flows", Some(&cookie)));
    assert_eq!(listed["flows"][0]["problems"], 0, "{listed}");
    drop(server);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Spec 118 R11: a launch on a flow opens the Data mode on it, with or without an insight; the session names it when
/// the project has it, and lists the project's flows for the Studio's list. A name that is not a flow's is left out
/// of the launch.
#[test]
fn a_launch_on_a_flow_opens_its_data_mode() {
    let tmp = std::env::temp_dir().join(format!("studio-flow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    studio_files(&tmp.join("studio"));
    let proj = tmp.join("project");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(proj.join("Flows.project.toml"), "[project]\nname = \"Flows\"\nversion = \"1.0.0\"\nstructure = 1\nmain = \"\"\n\n[files]\nsources = []\n").unwrap();
    let root = cobolt_project_tools::ProjectRoot::open(&proj).unwrap();
    let mut host = HeadlessHost::new(&proj, "test");
    cobolt_project_tools::insight_flow::create(&mut host, &root, "clean_sales", "Clean sales").unwrap();
    let project = StudioProject { dir: proj.clone(), name: "Flows".into(), lang: "en".into(), insights: vec![] };
    let texts = StudioTexts { not_launched: "Start it from the IDE.".into(), no_data: "No data.".into() };
    let server = start(&tmp.join("studio"), project, texts, headless(&proj)).unwrap();
    let p = server.port();

    let url = server.launch_url_at(None, Some("clean_sales")).unwrap();
    let path = url.strip_prefix(&format!("http://127.0.0.1:{p}")).unwrap().to_owned();
    assert!(path.ends_with("?flow=clean_sales"), "{path}");
    let first = get(p, &path, None);
    assert_eq!(header(&first, "Location"), Some("/#flow=clean_sales"));
    let cookie = header(&first, "Set-Cookie").unwrap().split(';').next().unwrap().to_owned();
    let both = server.launch_url_at(Some("sales-2026"), Some("clean_sales")).unwrap();
    assert!(both.ends_with("?insight=sales-2026&flow=clean_sales"), "{both}");
    let bad = server.launch_url_at(None, Some("../x")).unwrap();
    assert!(!bad.contains('?'), "not a query's name: left out, {bad}");

    let s: serde_json::Value = serde_json::from_str(&get(p, "/api/session?flow=clean_sales", Some(&cookie)).body).unwrap();
    assert_eq!(s["flow"], "clean_sales");
    assert!(s["insight"].is_null());
    assert_eq!(s["flows"], serde_json::json!([{"name": "clean_sales", "label": "Clean sales"}]));
    let other: serde_json::Value = serde_json::from_str(&get(p, "/api/session?flow=nowhere", Some(&cookie)).body).unwrap();
    assert!(other["flow"].is_null(), "a query the project does not have is not opened: {other}");
    server.stop();
    std::fs::remove_dir_all(&tmp).ok();
}

/// Spec 124 T6, AC6: **Add data source** in the Studio's Sources step writes the `.cdsrc` the IDE's window would, over the
/// same code; it reads only what the project lists, and only from the Studio's own page.
#[test]
fn the_sources_step_adds_a_data_source_through_its_api() {
    use cobolt_project_tools::insight_source::{self as src, Place, Ticked};
    let tmp = std::env::temp_dir().join(format!("studio-sources-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    studio_files(&tmp.join("studio"));
    fn copy(src: &Path, dst: &Path) {
        std::fs::create_dir_all(dst).unwrap();
        for e in std::fs::read_dir(src).unwrap().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if ["dist", "bin", "debug", "temp", "Knowledge Base", "versions", "state.toml"].contains(&n.as_str()) || n.ends_with(".lck") {
                continue;
            }
            if e.path().is_dir() {
                copy(&e.path(), &dst.join(&n));
            } else {
                std::fs::copy(e.path(), dst.join(&n)).unwrap();
            }
        }
    }
    let proj = tmp.join("PowerInsights");
    copy(&example(), &proj);
    {
        let target = cobolt_runtime::esql::catalog::Target::Sqlite { path: proj.join("data/ledger.db"), create: false };
        let mut db = cobolt_runtime::esql::backend::open_target(&target).unwrap();
        for sql in [
            "CREATE TABLE orders (line INTEGER, order_id INTEGER, email TEXT, amount NUMERIC, PRIMARY KEY (order_id, line))",
            "INSERT INTO orders VALUES (1, 10, 'ana@example.com', 99.5)",
        ] {
            db.execute(sql, &[]).unwrap();
        }
    }
    let project = StudioProject { dir: proj.clone(), name: "PowerInsights".into(), lang: "en".into(), insights: vec!["insights/sales-performance-2026/insight.cins".into()] };
    let server = start(&tmp.join("studio"), project, StudioTexts { not_launched: "Start it from the IDE.".into(), no_data: "No backend.".into() }, headless(&proj)).unwrap();
    let p = server.port();
    let url = server.launch_url(None).unwrap();
    let launch = get(p, url.strip_prefix(&format!("http://127.0.0.1:{p}")).unwrap(), None);
    let cookie = header(&launch, "Set-Cookie").unwrap().split(';').next().unwrap().to_owned();
    let ours = format!("http://127.0.0.1:{p}");
    let ask = |path: &str, body: serde_json::Value| {
        let a = post(p, path, &cookie, Some(&ours), "application/json", &body.to_string());
        (a.status, serde_json::from_str::<serde_json::Value>(&a.body).unwrap_or_else(|_| panic!("{path}: {}", a.body)))
    };
    use serde_json::json;

    // The places: names only.
    assert_eq!(get(p, "/api/places", None).status, 403, "behind the cookie");
    let places: serde_json::Value = serde_json::from_str(&get(p, "/api/places", Some(&cookie)).body).unwrap();
    assert!(places["connections"].as_array().unwrap().contains(&json!("LEDGER")), "{places}");
    assert!(places["connections"].as_array().unwrap().iter().all(|c| c.is_string()), "a connection is its name alone: {places}");
    assert_eq!(places["indexed"], json!(["indexed/custmast.cidx"]));
    assert!(places["csv"].as_array().unwrap().contains(&json!("data/targets-2026.csv")), "{places}");

    // A data program of the Backend (117 M9): one record, looked at and offered by the program's name; one that does not
    // parse says why.
    assert_eq!((&places["programs"], &places["unread"]), (&json!([]), &json!([])));
    let guide = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/developers-guide-en.md")).unwrap();
    let from = &guide[guide.find("**A COBOL program as a data source.**").unwrap()..];
    let program = from.split("```cobol\n").nth(1).unwrap().split("```").next().unwrap();
    std::fs::write(proj.join("backend/src/receivables.cbl"), program).unwrap();
    std::fs::write(proj.join("backend/src/broken.cbl"), program.replace("PROGRAM-ID. RECEIVABLES.", "PROGRAM-ID. OTHER.")).unwrap();
    std::fs::write(proj.join("data/invoices.txt"), "ACME      000012550 000\n").unwrap();
    let places: serde_json::Value = serde_json::from_str(&get(p, "/api/places", Some(&cookie)).body).unwrap();
    assert_eq!(places["programs"], json!(["RECEIVABLES"]));
    assert!(places["unread"][0].as_str().unwrap().contains("broken.cbl"), "{places}");
    let (status, records) = ask("/api/source/tables", json!({"kind": "program", "name": "RECEIVABLES"}));
    assert_eq!((status, &records["tables"]), (200, &json!([{"name": "INVOICE-LINE", "readBy": null}, {"name": "RECEIVABLE", "readBy": null}])));
    let (status, look) = ask("/api/source/look", json!({"kind": "program", "name": "RECEIVABLES", "table": "RECEIVABLE"}));
    assert_eq!((status, &look["rows"]), (200, &json!([["ACME", "Not due", "125.50"]])), "{look}");
    let (status, added) = ask("/api/source/add", json!({"kind": "program", "name": "RECEIVABLES", "tables": ["RECEIVABLE"]}));
    assert_eq!((status, added["added"][0]["name"].as_str()), (200, Some("RECEIVABLES")), "{added}");
    assert_eq!(ask("/api/source/tables", json!({"kind": "program", "name": "HEALTH"})).0, 400, "not a data program");

    // A workbook (117 M9): its sheets, one looked at and added; a file the project does not list is not read.
    assert_eq!(places["files"], json!([]));
    std::fs::write(proj.join("data/branches.xlsx"), include_bytes!("../../cobolt-insight-files/tests/fixtures/orders.xlsx")).unwrap();
    let places: serde_json::Value = serde_json::from_str(&get(p, "/api/places", Some(&cookie)).body).unwrap();
    assert_eq!(places["files"], json!(["data/branches.xlsx"]));
    let (status, sheets) = ask("/api/source/tables", json!({"kind": "file", "name": "data/branches.xlsx"}));
    assert_eq!((status, &sheets["tables"][1]["name"]), (200, &json!("Sheet2")), "{sheets}");
    let (status, look) = ask("/api/source/look", json!({"kind": "file", "name": "data/branches.xlsx", "table": "Sheet2", "header": false}));
    assert_eq!((status, &look["rows"]), (200, &json!([["Code", "Name"], ["S", "South"]])), "{look}");
    let (status, added) = ask("/api/source/add", json!({"kind": "file", "name": "data/branches.xlsx", "tables": ["Sheet2"]}));
    assert_eq!((status, &added["added"][0]["from"]), (200, &json!("Sheet2")), "{added}");
    assert_eq!(ask("/api/source/tables", json!({"kind": "file", "name": "../branches.xlsx"})).0, 400);

    // A web service (117 M9): the project's REST connections by name, asked only through them.
    assert_eq!((&places["rest"], &places["s3"]), (&json!([]), &json!([])));
    assert_eq!(ask("/api/source/tables", json!({"kind": "s3", "name": "Store", "path": "s3://sales-2026/a.csv"})).0, 400);
    let service = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let manifest = cobolt_project_tools::ProjectRoot::open(&proj).unwrap().manifest().to_path_buf();
    let kept = std::fs::read_to_string(&manifest).unwrap().replace("rest_connections = []\n", "");
    std::fs::write(&manifest, format!("{kept}\n[[integrations.rest_connections]]\nid = \"rates\"\nname = \"Rates\"\nbase_url = \"http://{}\"\n", service.local_addr().unwrap())).unwrap();
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        for stream in service.incoming() {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let body = r#"[{"code": "USD", "rate": 5.4}]"#;
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    let places: serde_json::Value = serde_json::from_str(&get(p, "/api/places", Some(&cookie)).body).unwrap();
    assert_eq!(places["rest"], json!(["Rates"]));
    let (status, look) = ask("/api/source/look", json!({"kind": "rest", "name": "Rates", "path": "/rates", "table": "$"}));
    assert_eq!((status, &look["rows"]), (200, &json!([["USD", "5.4"]])), "{look}");
    assert_eq!(ask("/api/source/tables", json!({"kind": "rest", "name": "http://127.0.0.1/", "path": "/rates"})).0, 400);
    let (status, added) = ask("/api/source/add", json!({"kind": "rest", "name": "Rates", "path": "/rates", "tables": ["$"]}));
    assert_eq!((status, &added["added"][0]["name"]), (200, &json!("RATES")), "{added}");

    // Its tables, and which a source reads already.
    let ledger = json!({"kind": "sql", "name": "LEDGER"});
    let (status, tables) = ask("/api/source/tables", ledger.clone());
    assert_eq!(status, 200, "{tables}");
    let row = |n: &str| tables["tables"].as_array().unwrap().iter().find(|t| t["name"] == n).cloned().unwrap_or_else(|| panic!("no {n}: {tables}"));
    assert_eq!(row("ledger")["readBy"], "LEDGER");
    assert!(row("orders")["readBy"].is_null());

    // A look: the columns with the declared key, the classifier's word on them, and the rows.
    let (status, look) = ask("/api/source/look", json!({"kind": "sql", "name": "LEDGER", "table": "orders"}));
    assert_eq!(status, 200, "{look}");
    let keys: Vec<&str> = look["columns"].as_array().unwrap().iter().filter(|c| c["key"] == true).map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(keys, ["line", "order_id"]);
    let email = look["columns"].as_array().unwrap().iter().find(|c| c["name"] == "email").unwrap().clone();
    assert!(email["sensitivity"] == "personal" && email["why"].is_string(), "{email}");
    assert_eq!(look["rows"].as_array().unwrap().len(), 1);

    // Refused: a place the project does not list, a table the database has not, another page's request.
    for bad in [json!({"kind": "sql", "name": "postgres://u:p@h/db"}), json!({"kind": "csv", "name": "../../../etc/passwd"}), json!({"kind": "file", "name": "LEDGER"})] {
        assert_eq!(ask("/api/source/tables", bad.clone()).0, 400, "{bad}");
    }
    assert_eq!(ask("/api/source/add", json!({"kind": "sql", "name": "LEDGER", "tables": ["nope"]})).0, 422);
    assert_eq!(ask("/api/source/add", json!({"kind": "sql", "name": "LEDGER", "tables": []})).0, 400);
    assert_eq!(ask("/api/source/add", json!({"kind": "csv", "name": "data/targets-2026.csv", "tables": ["data/other.csv"]})).0, 400);
    let add = json!({"kind": "sql", "name": "LEDGER", "tables": ["orders", "orders"]});
    assert_eq!(post(p, "/api/source/add", &cookie, Some("http://evil.example"), "application/json", &add.to_string()).status, 403);
    assert!(!proj.join("insights/datasources/ORDERS.cdsrc").exists());

    // What the IDE's window would make of it, before it is written.
    let root = cobolt_project_tools::ProjectRoot::open(&proj).unwrap();
    let (existing, _) = cobolt_project_tools::insight_model::project_sources(&root).unwrap();
    let window = src::sources_of(&root, &Place::Sql("LEDGER".into()), vec![Ticked { table: "orders".into(), ..Default::default() }], (',', true), &|_| None, &existing).unwrap();

    // Add: one source, as the window makes it, recorded in the project and in the catalog.
    let (status, added) = ask("/api/source/add", add);
    assert_eq!(status, 200, "{added}");
    assert_eq!(added, json!({"added": [{"name": "ORDERS", "table": "orders", "file": "insights/datasources/ORDERS.cdsrc", "from": "orders"}], "problems": []}));
    let text = std::fs::read_to_string(proj.join("insights/datasources/ORDERS.cdsrc")).unwrap();
    assert_eq!(cobolt_insight::model::DataSource::from_toml(&text).unwrap(), window[0]);
    assert!(!text.to_ascii_lowercase().contains("password ="), "{text}");
    assert!(std::fs::read_to_string(root.manifest()).unwrap().contains("insights/datasources/ORDERS.cdsrc"));
    let catalog: serde_json::Value = serde_json::from_str(&get(p, "/api/catalog?id=sales-performance-2026", Some(&cookie)).body).unwrap();
    assert!(catalog["sources"].as_array().unwrap().iter().any(|s| s["source"]["name"] == "ORDERS"), "{catalog}");
    let (_, after) = ask("/api/source/tables", ledger);
    assert!(after["tables"].as_array().unwrap().iter().any(|t| t["name"] == "orders" && t["readBy"] == "ORDERS"), "{after}");

    // A second source over the same CSV gets a free name.
    let (status, again) = ask("/api/source/add", json!({"kind": "csv", "name": "data/targets-2026.csv", "tables": ["data/targets-2026.csv"], "delimiter": ",", "header": true}));
    assert_eq!(status, 200, "{again}");
    assert_eq!(again["added"][0]["name"], "TARGETS-2026");

    drop(server);
    let _ = std::fs::remove_dir_all(&tmp);
}
