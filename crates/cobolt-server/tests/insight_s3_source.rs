// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 M9 (T71): files on S3 as data sources, in a new project: a CSV file and an Excel workbook are looked at and added
//! as the IDE's window does it, and a chart then answers their rows on each engine. The store is a small server of the
//! test's own, named by `AWS_ENDPOINT_URL_S3`.

#[allow(dead_code)] // the example's own helpers are not needed here
mod insight_support;

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use cobolt_insight::model::{ColumnType, DataSource, SourceKind};
use cobolt_insight::state::Actor;
use cobolt_project_tools::insight_draft::{self as draft, History};
use cobolt_project_tools::insight_source::{self as src, Place, Ticked};
use cobolt_project_tools::{insight, insight_flow, HeadlessHost, ProjectRoot};
use cobolt_server::backend::Backend;
use cobolt_server::engine::Engine;
use insight_support::ask;
use serde_json::json;

const ORDERS: &str = "no;region;total\n00017;South;1250.5\n00018;North;300\n";
const KEYS: &str = "KEYID:s3cret-key";
const VARIABLE: &str = "COBOLT_CONNECTION_KEY_STORE";

/// A store of the test's own: answers each request with what `reply` makes of its text, and counts them.
fn service(reply: impl Fn(&str) -> (u16, String) + Send + 'static) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = count.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut text = String::new();
            let mut lines = BufReader::new(stream.try_clone().unwrap());
            while lines.read_line(&mut text).unwrap_or(0) > 2 {}
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let (code, body) = reply(&text);
            let _ = write!(stream, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    (at, count)
}

#[test]
fn a_file_on_s3_is_a_data_source_on_both_engines() {
    let answer = Arc::new(Mutex::new((200u16, ORDERS.to_string())));
    let now = answer.clone();
    let (at, asked) = service(move |text| {
        if !text.contains("Credential=KEYID/") || !text.contains("/sa-east-1/s3/aws4_request") {
            return (403, "<Error><Code>InvalidAccessKeyId</Code></Error>".into());
        }
        match text.split(' ').nth(1) {
            Some("/sales-2026/eu/orders.csv") => now.lock().unwrap().clone(),
            Some("/sales-2026/rates.json") => (200, r#"{"rates": [{"code": "USD", "rate": 5.4}]}"#.into()),
            _ => (404, "<Error><Code>NoSuchKey</Code></Error>".into()),
        }
    });
    let count = || asked.load(Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("prc-117-m9-s3-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    cobolt_project_tools::create::create_project(&dir, "Shop").unwrap();
    let root = ProjectRoot::open(&dir).unwrap();
    let manifest = std::fs::read_to_string(root.manifest()).unwrap().replace("aws_connections = []\n", "");
    std::fs::write(root.manifest(), format!("{manifest}\n[[integrations.aws_connections]]\nid = \"store\"\nname = \"Store\"\nprofile = \"team\"\nregion = \"sa-east-1\"\n")).unwrap();
    let root = ProjectRoot::open(root.dir()).unwrap();
    let mut host = HeadlessHost::new(&dir, "test");
    let keys = |name: &str| match name {
        VARIABLE => Some(KEYS.to_string()),
        "AWS_ENDPOINT_URL_S3" => Some(at.clone()),
        _ => None,
    };

    // The Guide's own `.cdsrc` is one, and its program can be written.
    let guide = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/developers-guide-en.md")).unwrap();
    let from = &guide[guide.find("**A file on Amazon S3 as a data source.**").expect("the Guide's section")..];
    let example = DataSource::from_toml(from.split("```toml\n").nth(1).unwrap().split("```").next().unwrap()).unwrap();
    let connections = cobolt_compiler::project_connections(root.manifest()).aws;
    assert!(cobolt_codegen::insights::s3_data_program(&example, &connections).unwrap().contains("keep: 3600"));

    // Looked at: one request for the table, the columns and the first rows, and one more for a second separator.
    assert_eq!(src::aws_connections(&root), ["Store"]);
    let store = |path: &str| Place::S3 { connection: "Store".into(), path: path.into() };
    let orders = store("s3://sales-2026/eu/orders.csv");
    assert_eq!(orders.tables(&root, &keys).unwrap(), ["s3://sales-2026/eu/orders.csv"]);
    let look = src::read_table(&root, &orders, "s3://sales-2026/eu/orders.csv", (';', true), &keys).unwrap();
    let columns: Vec<_> = look.picks.iter().map(|p| (p.found.name.as_str(), p.found.kind)).collect();
    assert_eq!(columns[1..], [("region", ColumnType::Text), ("total", ColumnType::Decimal)]);
    assert_eq!((count(), look.preview.rows.len()), (1, 2));
    assert_eq!(store("s3://sales-2026/rates.json").tables(&root, &keys).unwrap(), ["$.rates"]);
    for (path, says) in [("s3://sales-2026/gone.csv", "no such file"), ("s3://sales-2026/notes.pdf", "its name ends in .csv"), ("data/orders.csv", "s3://bucket/folder/file")] {
        let e = store(path).tables(&root, &keys).unwrap_err();
        assert!(e.contains(says) && !e.contains("s3cret"), "{path}: {e}");
    }

    // Added; the project holds no key.
    let ticked = vec![Ticked { table: "s3://sales-2026/eu/orders.csv".into(), ..Default::default() }];
    let mut ds = src::sources_of(&root, &orders, ticked, (';', true), &keys, &[]).unwrap().remove(0);
    assert_eq!((ds.name.as_str(), ds.kind, ds.connection.as_deref(), ds.path.as_deref()), ("ORDERS", SourceKind::Csv, Some("Store"), Some("s3://sales-2026/eu/orders.csv")));
    assert!(orders.read_by(&ds, "s3://sales-2026/eu/orders.csv") && !store("s3://sales-2026/a.csv").read_by(&ds, "s3://sales-2026/a.csv"));
    ds.cache_seconds = Some(0);
    let added = src::add_source(&mut host, &root, &ds).unwrap();
    assert_eq!(DataSource::from_toml(&std::fs::read_to_string(dir.join(&added.rel)).unwrap()).unwrap(), ds);

    let ana = Actor { who: "ana", when: "2026-12-24T10:00:00Z" };
    let id = draft::create(&mut host, &root, "Shop", "Page 1").unwrap();
    let mut history = History::default();
    insight_flow::create_from_source(&mut host, &root, "orders_q", "orders_q", "ORDERS").unwrap();
    draft::use_query(&mut host, &root, &id, &ana, "orders_q", true, &mut history).unwrap();
    let chart = json!([{ "op": "add", "path": "/pages/0/visuals/-", "value": {
        "id": "v-1", "type": "column", "query": "q-orders-q", "title": "Orders", "dim": "region", "measure": "total",
        "layout": { "desktop": { "x": 0, "y": 0, "w": 6, "h": 4 } } } }]);
    draft::apply_patch(&mut host, &root, &id, &ana, draft::Target::Draft, &chart, &mut history).unwrap();
    let checked = insight::validate(&host, &root, &id).unwrap();
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);
    cobolt_compiler::backend_build::regenerate_insights(&dir).unwrap();
    let program = std::fs::read_to_string(dir.join("backend/generated/insights/ds-orders.cbl")).unwrap();
    assert!(program.contains(VARIABLE) && !program.contains("s3cret"));

    cobolt_forms::assets::set_base(&dir);
    std::env::set_var(VARIABLE, KEYS);
    std::env::set_var("AWS_ENDPOINT_URL_S3", &at);
    let backend = Backend::load(&dir.join("backend")).unwrap_or_else(|e| panic!("{e:#?}"));
    let compiled = cobolt_compiler::backend_module::generate(&backend, &[]).unwrap_or_else(|r| panic!("{r:#?}"));
    let module = cobolt_backend_runner::engine::WasmEngine::start(&compiled.wasm, None, &cobolt_backend_runner::provided()).unwrap();
    let call = json!({ "IQ-CONTRACT": 3, "IQ-INSIGHT": id, "IQ-VERSION": "draft", "IQ-PAGE": "page-1", "IQ-VISUAL": "v-1", "IQ-FILTERS-LEN": 0, "IQ-FILTERS": "" });
    for (which, engine) in [("interpreter", &cobolt_server::exec::InterpreterEngine as &dyn Engine), ("module", &module as &dyn Engine)] {
        let rows = || {
            let a = ask(engine, &backend, &call, true);
            let mut rows: Vec<String> = a.json["rows"].as_array().into_iter().flatten().map(|r| r.to_string()).collect();
            rows.sort();
            (a.status.clone(), rows, a.message.clone())
        };
        *answer.lock().unwrap() = (200, ORDERS.into());
        let before = count();
        let (status, got, message) = rows();
        assert_eq!((status.as_str(), got), ("00", vec![r#"["North",300]"#.to_string(), r#"["South",1250.5]"#.to_string()]), "{which}: {message}");
        assert_eq!(count(), before + 1, "{which}");
        // The bucket refuses: the visual says so, names neither bucket nor key, and shows nothing stale.
        *answer.lock().unwrap() = (403, "<Error><Code>AccessDenied</Code></Error>".into());
        let (status, got, message) = rows();
        assert_eq!((status.as_str(), got.len()), ("90", 0), "{which}");
        assert!(message.contains("S3: it refused the request") && !message.contains("sales-2026") && !message.contains("s3cret"), "{which}: {message}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
