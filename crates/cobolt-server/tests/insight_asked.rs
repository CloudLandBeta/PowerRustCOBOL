// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **A question in words, answered by a Backend** (spec 117 M10), on the interpreter and on the Backend as a module.
//!
//! The example's insight takes questions, and the settings name a model that a stand-in on this machine plays. INSIGHT-SERVICE
//! sends the question there over HTTP, with the key and no data, and answers the visual it chose; the rows of that visual
//! are then read as a page reads them, under the reader's own row policy. A Backend that names no model says so.
mod insight_support;

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cobolt_server::backend::Backend;
use cobolt_server::config::{RunMode, ServerConfig};
use cobolt_server::engine::{Engine, ExecOptions};
use cobolt_server::outside::Questions;
use insight_support::{copy, EXAMPLE, ID};
use serde_json::{json, Value};

type Seen = Arc<Mutex<Vec<(String, Value)>>>;

/// Answers every request with the same plan, and keeps what it was sent: the head, and the body.
fn model(plan: Value) -> (u16, Seen) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Seen = Arc::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut r = BufReader::new(stream);
            let (mut head, mut length) = (String::new(), 0usize);
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                head.push_str(&line);
            }
            let mut body = vec![0; length];
            r.read_exact(&mut body).unwrap();
            log.lock().unwrap().push((head, serde_json::from_slice(&body).unwrap()));
            let said = json!({ "stop_reason": "end_turn", "content": [{ "type": "text", "text": plan.to_string() }] }).to_string();
            let _ = write!(r.into_inner(), "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{said}", said.len());
        }
    });
    (port, seen)
}

/// `body` sent to INSIGHT-SERVICE as `visual`: its status, its message and its JSON.
fn call(engine: &dyn Engine, backend: &Backend, visual: &str, body: &Value, regions: &str, questions: Option<&Questions>) -> (String, String, Value) {
    let text = body.to_string();
    let record = json!({ "IQ-CONTRACT": 3, "IQ-INSIGHT": ID, "IQ-VERSION": "draft", "IQ-PAGE": "overview", "IQ-VISUAL": visual, "IQ-FILTERS-LEN": text.len(), "IQ-FILTERS": text });
    let stop = Arc::new(AtomicBool::new(false));
    let mut opts = ExecOptions::plain(stop.clone(), Duration::from_secs(20));
    opts.drafts = true;
    opts.claims = [("regions", regions), ("sub", "lee")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    opts.roles = vec!["staff".into()];
    opts.outside = questions.map(|q| q.during(Duration::from_secs(20), stop));
    let r = engine.execute(backend.program("INSIGHT-SERVICE").unwrap(), &[record.to_string()], opts).unwrap_or_else(|e| panic!("{e:?}"));
    let a: Value = serde_json::from_str(r.returning.as_deref().unwrap()).unwrap();
    let field = |f: &str| a[f].as_str().unwrap_or_default().trim_end().to_string();
    (field("IA-STATUS"), field("IA-MESSAGE"), serde_json::from_str(&field("IA-JSON")).unwrap_or(Value::Null))
}

#[test]
fn a_question_is_answered_by_the_model_the_settings_name_on_both_engines() {
    let dir: PathBuf = std::env::temp_dir().join(format!("prc-117-asked-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy(Path::new(EXAMPLE), &dir);
    let cins = dir.join(format!("insights/{ID}/insight.cins"));
    let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(&cins).unwrap()).unwrap();
    doc["ask"] = json!(true);
    std::fs::write(&cins, serde_json::to_string_pretty(&doc).unwrap()).unwrap();
    let manifest = dir.join("PowerInsights.project.toml");
    cobolt_compiler::backend_build::regenerate_insights(&dir).unwrap();
    cobolt_forms::assets::set_base(&dir);
    let app = cobolt_compiler::project_manifest_view(&manifest).unwrap().name;
    cobolt_runtime::esql::catalog::install(cobolt_runtime::esql::catalog::SqlCatalog::from_project(&manifest, &app).unwrap());
    let backend = Backend::load(&dir.join("backend")).unwrap_or_else(|e| panic!("{e:#?}"));
    let compiled = cobolt_compiler::backend_module::generate(&backend, &[]).unwrap_or_else(|r| panic!("{r:#?}"));
    let module = cobolt_backend_runner::engine::WasmEngine::start(&compiled.wasm, None, &cobolt_backend_runner::provided()).unwrap();

    let plan = json!({ "type": "bar", "query": "q-sales-all-sources", "title": "Revenue by region", "dim": "region", "measure": "revenue", "sort": "desc", "limit": 0, "filters": [] });
    let (port, seen) = model(plan.clone());
    let settings = format!(
        "[server]\nlisten = \"127.0.0.1:8443\"\nallowed_origins = [\"https://app.example.test\"]\n[auth]\nissuer = [\"https://idp.example.test/pool\"]\naudiences = [\"prc-api\"]\n\
         [[configuration]]\nname = \"INSIGHT-ASK\"\nAgentAPI = \"anthropic\"\nAgentModel = \"stand-in\"\nAgentAPIKey = \"asked-k3y\"\nAgentURL = \"http://127.0.0.1:{port}/v1\"\n"
    );
    let configurations = ServerConfig::from_toml(&settings).unwrap().resolve(RunMode::Development, &dir).unwrap().configurations;
    let questions = Questions::of(&configurations).unwrap().expect("the settings name a model");
    let question = json!({ "question": "revenue by region, highest first" });

    for (which, engine) in [("interpreter", &cobolt_server::exec::InterpreterEngine as &dyn Engine), ("module", &module as &dyn Engine)] {
        let (status, message, reply) = call(engine, &backend, cobolt_insight::ask::ASK_VISUAL, &question, "*", Some(&questions));
        assert_eq!(status, "00", "{which}: {message}");
        assert_eq!((&reply["plan"]["dim"], &reply["plan"]["measure"]), (&json!("region"), &json!("revenue")), "{which}: {reply}");
        let (head, body) = seen.lock().unwrap().pop().expect("the model was asked");
        assert!(head.starts_with("POST /v1/messages ") && head.to_ascii_lowercase().contains("x-api-key: asked-k3y"), "{which}: {head}");
        let sent = body.to_string();
        assert!(sent.contains("revenue by region, highest first") && !sent.contains("SELECT") && !sent.contains("asked-k3y"), "{which}: {sent}");

        // Its rows, by the reader's own policy.
        let rows = |regions: &str| {
            let (status, message, a) = call(engine, &backend, cobolt_insight::ask::ASKED_VISUAL, &json!({ "plan": reply["plan"] }), regions, None);
            assert_eq!(status, "00", "{which}, {regions}: {message}");
            a["rows"].as_array().unwrap().len()
        };
        let (all, one) = (rows("*"), rows("East"));
        assert!(all > one && one > 0, "{which}: {all} regions, {one} of the reader's");

        let (status, message, _) = call(engine, &backend, cobolt_insight::ask::ASK_VISUAL, &question, "*", None);
        assert_ne!(status, "00", "{which}");
        assert!(message.contains("model"), "{which}: {message}");
        assert!(seen.lock().unwrap().is_empty(), "{which}: neither the rows nor a Backend with no model ask one");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
