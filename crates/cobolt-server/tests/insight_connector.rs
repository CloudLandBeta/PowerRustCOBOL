// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 118 AC6 (R21–R24, T20, T22): a tier 3 step against a stand-in service on this machine, end to end and over
//! HTTP, on the interpreter and on the Backend as a module: refused without a purpose, each company sent once per
//! expiry, the key in its header and nowhere else, no redirect followed, and never asked for a page.

#[allow(dead_code)] // the example's own helpers are not needed here
mod insight_support;

use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use cobolt_insight::service::RefreshJob;
use cobolt_insight::state::Actor;
use cobolt_project_tools::insight_draft::{self as draft, History};
use cobolt_project_tools::insight_source::{add_source, sources_of, Place, Ticked};
use cobolt_project_tools::{insight_flow, insight_reference, HeadlessHost, ProjectRoot};
use cobolt_server::backend::Backend;
use cobolt_server::engine::Engine;
use insight_support::ask;
use serde_json::json;

const KEY: &str = "s3cret-of-the-operator";
const KEY_ENV: &str = "PRC_TEST_118_RATINGS";

/// What the stand-in received: each request's path, and whether it carried the key.
type Seen = Arc<Mutex<Vec<(String, bool)>>>;

/// A service that rates companies: 401 without the key, a redirect to itself when `moved`.
fn stand_in(moved: Arc<AtomicBool>) -> (u16, Seen) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Seen = Arc::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut r = BufReader::new(stream);
            let (mut first, mut key, mut length) = (String::new(), false, 0usize);
            if r.read_line(&mut first).unwrap_or(0) == 0 {
                continue;
            }
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                key |= line.trim() == format!("X-Api-Key: {KEY}");
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap_or(0);
                }
            }
            let _ = r.read_exact(&mut vec![0; length]);
            let path = first.split(' ').nth(1).unwrap_or_default().to_string();
            log.lock().unwrap().push((path.clone(), key));
            let (head, body) = if moved.load(Ordering::SeqCst) {
                (format!("302 Found\r\nLocation: http://127.0.0.1:{port}/elsewhere"), String::new())
            } else if !key {
                ("401 Unauthorized".to_string(), String::new())
            } else {
                let ids = path.split("ids=").nth(1).unwrap_or_default();
                let rows: Vec<_> = ids.split(',').filter(|i| *i != "C9").map(|i| json!({ "id": i, "rating": if i == "C1" { "A" } else { "B" } })).collect();
                ("200 OK".to_string(), json!({ "data": rows }).to_string())
            };
            let _ = write!(r.into_inner(), "HTTP/1.1 {head}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    (port, seen)
}

/// Whether any file under `dir` holds `text`.
fn anywhere(dir: &std::path::Path, text: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if e.path().is_dir() {
            out.extend(anywhere(&e.path(), text));
        } else if std::fs::read(e.path()).unwrap().windows(text.len()).any(|w| w == text.as_bytes()) {
            out.push(e.path());
        }
    }
    out
}

#[test]
fn a_company_is_sent_once_per_expiry_with_a_purpose_and_the_key_stays_in_the_backend() {
    let moved = Arc::new(AtomicBool::new(false));
    let (port, seen) = stand_in(moved.clone());
    std::env::set_var(KEY_ENV, KEY);
    let dir: PathBuf = std::env::temp_dir().join(format!("prc-118-ac6-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    cobolt_project_tools::create::create_project(&dir, "Buyers").unwrap();
    let root = ProjectRoot::open(&dir).unwrap();
    let mut host = HeadlessHost::new(&dir, "test");
    std::fs::create_dir_all(dir.join("data")).unwrap();
    // Three companies in five sales, one row without its company.
    std::fs::write(dir.join("data/sales.csv"), "company,amount\nC1,10\nC2,5\nC1,20\nC9,1\nC2,4\n,3\n").unwrap();
    let csv = "data/sales.csv".to_string();
    let found = sources_of(&root, &Place::Csv(csv.clone()), vec![Ticked { table: csv, ..Ticked::default() }], (',', true), &|_| None, &[]).unwrap();
    add_source(&mut host, &root, &found[0]).unwrap();
    insight_reference::add_connector(
        &mut host,
        &root,
        &format!(
            "format = 1\nname = \"ratings\"\nsends_to = \"Acme Ratings\"\nattribution = \"Ratings © Acme\"\n[request]\nurl = \"http://127.0.0.1:{port}/v1?ids={{id}}\"\nbatch = 2\nper_minute = 6000\n\
             auth = {{ env = \"{KEY_ENV}\", header = \"X-Api-Key\" }}\n[[inputs]]\nname = \"id\"\n[response]\nitems = \"/data\"\nabout = \"/id\"\n[[outputs]]\nname = \"rating\"\nfrom = \"/rating\"\nsensitivity = \"none\"\n"
        ),
    )
    .unwrap();

    let ana = Actor { who: "ana", when: "2026-12-22T10:00:00Z" };
    let id = draft::create(&mut host, &root, "Buyers", "Page 1").unwrap();
    insight_flow::create(&mut host, &root, "rated", "Rated").unwrap();
    let mut history = History::default();
    let nodes = json!([
        { "id": "s", "kind": "source", "source": found[0].name },
        { "id": "r", "kind": "enrich", "inputs": ["s"], "provider": "web.ratings", "map": { "id": "company" }, "add": { "rating": "rating" }, "expiry_days": 7 },
        { "id": "out", "kind": "output", "inputs": ["r"], "fields": [
            { "column": "rating", "label": "Rating", "role": "dimension" },
            { "column": "amount", "label": "Amount", "role": "measure", "agg": "sum" }] }
    ]);
    let patch = json!([{ "op": "add", "path": "/nodes", "value": nodes }, { "op": "add", "path": "/refresh", "value": { "mode": "materialized", "every_minutes": 60 } }]);
    insight_flow::apply_patch(&mut host, &root, "rated", &patch, &mut history).unwrap();
    draft::use_query(&mut host, &root, &id, &ana, "rated", true, &mut history).unwrap();
    let chart = json!([{ "op": "add", "path": "/pages/0/visuals/-", "value": {
        "id": "v-column", "type": "column", "query": "q-rated", "title": "Amount by Rating", "dim": "rating", "measure": "amount",
        "layout": { "desktop": { "x": 0, "y": 0, "w": 6, "h": 4 } } } }]);
    draft::apply_patch(&mut host, &root, &id, &ana, draft::Target::Draft, &chart, &mut history).unwrap();

    cobolt_compiler::backend_build::regenerate_insights(&dir).unwrap();
    cobolt_forms::assets::set_base(&dir);
    let job = RefreshJob { insight: id.clone(), version: "draft".into(), flow: "rated".into() };
    let refresh = |engine: &dyn Engine, backend: &Backend| cobolt_server::refresh::refresh(engine, backend, &job, true, Arc::new(AtomicBool::new(false)));

    // Without a purpose nothing is sent (R22).
    let backend = Backend::load(&dir.join("backend")).unwrap_or_else(|e| panic!("{e:#?}"));
    let interpreter = cobolt_server::exec::InterpreterEngine;
    refresh(&interpreter, &backend).expect_err("a step without a purpose does not run");
    assert_eq!(seen.lock().unwrap().len(), 0);

    let purpose = json!([{ "op": "add", "path": "/nodes/1/purpose", "value": "Rate our buyers" }]);
    insight_flow::apply_patch(&mut host, &root, "rated", &purpose, &mut history).unwrap();
    cobolt_compiler::backend_build::regenerate_insights(&dir).unwrap();
    let backend = Backend::load(&dir.join("backend")).unwrap_or_else(|e| panic!("{e:#?}"));
    let compiled = cobolt_compiler::backend_module::generate(&backend, &[]).unwrap_or_else(|r| panic!("{r:#?}"));
    let module = cobolt_backend_runner::engine::WasmEngine::start(&compiled.wasm, None, &cobolt_backend_runner::provided()).unwrap();
    let call = json!({ "IQ-CONTRACT": 3, "IQ-INSIGHT": id, "IQ-VERSION": "draft", "IQ-PAGE": "page-1", "IQ-VISUAL": "v-column", "IQ-FILTERS-LEN": 0, "IQ-FILTERS": "" });

    for (which, engine) in [("interpreter", &interpreter as &dyn Engine), ("module", &module as &dyn Engine)] {
        cobolt_insight::enrich::connector::clear(&dir, None).unwrap();
        let _ = std::fs::remove_dir_all(dir.join(cobolt_insight::extract::EXTRACTS_DIR));
        seen.lock().unwrap().clear();

        // A page's call, before any refresh: refused, and the service is not asked.
        assert_eq!(ask(engine, &backend, &call, true).status, "90", "{which}");
        assert!(seen.lock().unwrap().is_empty(), "{which}: a page never asks the service");

        // The service moved: it is not followed, so neither the values nor the key go elsewhere.
        moved.store(true, Ordering::SeqCst);
        let e = refresh(engine, &backend).unwrap_err();
        moved.store(false, Ordering::SeqCst);
        assert!(e.contains("Acme Ratings answered HTTP 302") && !e.contains("C1") && !e.contains(KEY) && !e.contains("127.0.0.1"), "{which}: {e}");
        assert!(seen.lock().unwrap().iter().all(|(p, _)| p != "/elsewhere"), "{which}");
        seen.lock().unwrap().clear();

        // Each company once, two to a request, with the key; the row without one is not sent.
        assert_eq!(refresh(engine, &backend).unwrap_or_else(|e| panic!("{which}: {e}")).rows, 6, "{which}");
        assert_eq!(*seen.lock().unwrap(), [("/v1?ids=C1,C2".to_string(), true), ("/v1?ids=C9".to_string(), true)], "{which}");
        // Refreshed again within the expiry: nothing is sent.
        refresh(engine, &backend).unwrap();
        assert_eq!(seen.lock().unwrap().len(), 2, "{which}: kept");

        let a = ask(engine, &backend, &call, true);
        assert_eq!(a.status, "00", "{which}: {}", a.message);
        let mut rows = a.json["rows"].as_array().unwrap().clone();
        rows.sort_by_key(|r| r[0].as_str().unwrap_or_default().to_string());
        assert_eq!(json!(rows), json!([[null, 4], ["A", 30], ["B", 9]]), "{which}");
        assert_eq!(seen.lock().unwrap().len(), 2, "{which}: a page is answered from the extract");
        assert_eq!(a.json["credits"], json!(["Ratings © Acme"]), "{which}: what must be shown travels with the answer");
        assert!(!a.json.to_string().contains(KEY) && !a.message.contains(KEY));
    }

    // The key is in no file of the project, generated, kept or extracted, and not in what the Studio is given.
    assert_eq!(anywhere(&dir, KEY), Vec::<PathBuf>::new());
    let studio = insight_flow::open(&root, "rated").unwrap().to_string();
    assert!(studio.contains("Acme Ratings") && !studio.contains(KEY) && !studio.contains(KEY_ENV), "{studio}");

    // The Backend without its key says which variable to set.
    std::env::remove_var(KEY_ENV);
    cobolt_insight::enrich::connector::clear(&dir, Some("ratings")).unwrap();
    let e = refresh(&interpreter, &backend).unwrap_err();
    assert!(e.contains(KEY_ENV), "{e}");

    // On command, the key comes from the service's environment file; neither line says it.
    let env = dir.join("backend.env");
    std::fs::write(&env, format!("{KEY_ENV}={KEY}\n")).unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&env, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    let open = |folder: &std::path::Path| -> Result<cobolt_server::refresh::Opened, String> {
        let backend = Backend::load(&folder.join("backend")).map_err(|e| e.join("\n"))?;
        Ok(cobolt_server::refresh::Opened { backend, engine: Arc::new(cobolt_server::exec::InterpreterEngine), drafts: true })
    };
    let args: Vec<String> = ["rated", "--env-file", env.to_str().unwrap()].iter().map(|s| s.to_string()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = cobolt_server::refresh::command("backend", Some(&dir), &args, "ana", &open, &mut out, &mut err);
    let said = String::from_utf8_lossy(&[out, err].concat()).into_owned();
    assert!(code == 0 && said.contains("rated: 6 rows written") && !said.contains(KEY), "{code}: {said}");
    std::env::remove_var(KEY_ENV);

    // `insight clear-cache` forgets the answers and is audited.
    let cli = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = cobolt_insight::operate::cli("backend", Some(&dir), &args, "ana", &mut out, &mut err);
        (code, String::from_utf8_lossy(&[out, err].concat()).into_owned())
    };
    assert_eq!(cli(&["clear-cache"]).0, 2, "names one, or --all");
    let (code, said) = cli(&["clear-cache", "ratings", "--reason", "new contract"]);
    assert!(code == 0 && said.contains("web.ratings"), "{code}: {said}");
    assert!(cli(&["clear-cache", "--all"]).1.contains("nothing changed"));
    let audit = std::fs::read_to_string(dir.join(cobolt_insight::operate::AUDIT_FILE)).unwrap();
    assert!(audit.contains("\"action\":\"clear-cache\"") && audit.contains("new contract") && !audit.contains(KEY), "{audit}");
    let _ = std::fs::remove_dir_all(&dir);
}
