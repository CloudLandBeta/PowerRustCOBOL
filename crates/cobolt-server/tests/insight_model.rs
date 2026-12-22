// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 118 T21: the AI step over the Backend's own HTTP, against a stand-in for the Messages API on this machine: what
//! arrives there, and what the answer becomes. How a refresh runs a connector is `insight_connector.rs`.

use std::io::{BufRead, BufReader, Read, Write};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use cobolt_insight::enrich::connector::{Connector, Live};
use cobolt_insight::flow::{Provider, Step};
use cobolt_insight::formula::Value;
use cobolt_server::outside::Http;
use serde_json::{json, Value as Json};

/// Each request's first line, headers and body.
type Seen = Arc<Mutex<Vec<(String, Vec<String>, Json)>>>;

fn stand_in() -> (u16, Seen) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Seen = Arc::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut r = BufReader::new(stream);
            let (mut first, mut headers, mut length) = (String::new(), Vec::new(), 0usize);
            r.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                headers.push(line.trim().to_ascii_lowercase());
            }
            let mut body = vec![0; length];
            r.read_exact(&mut body).unwrap();
            let body: Json = serde_json::from_slice(&body).unwrap();
            let sent: Json = serde_json::from_str(body["messages"][0]["content"].as_str().unwrap()).unwrap();
            let rows: Vec<Json> = sent["rows"].as_array().unwrap().iter().map(|r| {
                let late = r["values"]["message"].as_str().unwrap().contains("não chegou");
                json!({ "row": r["row"], "values": { "topic": if late { "delivery" } else { "praise" }, "unhappy": late } })
            }).collect();
            log.lock().unwrap().push((first.trim().to_string(), headers, body));
            let said = json!({ "stop_reason": "end_turn", "content": [{ "type": "text", "text": json!({ "rows": rows }).to_string() }] }).to_string();
            let _ = write!(r.into_inner(), "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{said}", said.len());
        }
    });
    (port, seen)
}

#[test]
fn a_model_fills_in_columns_over_http() {
    let (port, seen) = stand_in();
    // The file the product writes, asked at the stand-in.
    let text = cobolt_project_tools::insight_connector::preset("claude_model").unwrap().text.replace("https://api.anthropic.com", &format!("http://127.0.0.1:{port}")).replace("ANTHROPIC_API_KEY", "PRC_TEST_118_MODEL");
    std::env::set_var("PRC_TEST_118_MODEL", "s3cret");
    let root = std::env::temp_dir().join(format!("prc-118-t21-http-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let live = Live { connector: Connector::from_toml(&text).unwrap(), outside: Arc::new(Http::new(Arc::new(AtomicBool::new(false))).unwrap()), root: root.clone() };
    let rows: Vec<Vec<Value>> = ["O pedido não chegou “ainda”", "Adorei!"].iter().map(|t| vec![Value::Text((*t).into())]).collect();
    for _ in 0..2 {
        let got = live.lookup_all(&rows, &Step::default()).unwrap();
        assert_eq!(got, [[Value::Text("delivery".into()), Value::Boolean(true)], [Value::Text("praise".into()), Value::Boolean(false)]]);
    }
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1, "both rows in one request, and once");
    let (first, headers, body) = &seen[0];
    assert_eq!(first, "POST /v1/messages HTTP/1.1");
    for h in ["x-api-key: s3cret", "content-type: application/json", "anthropic-version: 2023-06-01"] {
        assert!(headers.iter().any(|x| x == h), "{h}: {headers:?}");
    }
    assert_eq!((body["model"].as_str(), body["output_config"]["format"]["type"].as_str()), (Some("claude-opus-5-6"), Some("json_schema")));
    let kept = std::fs::read_to_string(root.join("data/insights/enrichment/ai.claude_model.json")).unwrap();
    assert!(!kept.contains("pedido") && !kept.contains("s3cret"), "the kept answers list neither what was sent nor the key");
    std::fs::remove_dir_all(&root).unwrap();
}
