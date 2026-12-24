// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 M9 (T70): a web service as a data source, in a new project. It is looked at and added as the IDE's window does,
//! and a chart then answers its rows on each engine. The service is a small server of the test's own.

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

const ORDERS: &str = r#"{"page": 1, "items": [{"no": "00017", "shop": {"region": "South"}, "total": 1250.5}, {"no": "00018", "shop": {"region": "North"}, "total": 300}]}"#;
const KEY: &str = "s3cret-key";
const VARIABLE: &str = "COBOLT_CONNECTION_KEY_SHOP_API";

/// A web service of the test's own: answers each request with what `reply` makes of its text, and counts them.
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
fn a_rest_service_is_a_data_source_on_both_engines() {
    let answer = Arc::new(Mutex::new((200u16, ORDERS.to_string())));
    let now = answer.clone();
    let (at, asked) = service(move |text| {
        if !text.contains(&format!("Authorization: Bearer {KEY}")) {
            return (401, "{}".into());
        }
        if text.starts_with("GET /v2/orders?status=open ") { now.lock().unwrap().clone() } else { (404, "{}".into()) }
    });
    let count = || asked.load(Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("prc-117-m9-rest-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    cobolt_project_tools::create::create_project(&dir, "Shop").unwrap();
    let root = ProjectRoot::open(&dir).unwrap();
    let manifest = std::fs::read_to_string(root.manifest()).unwrap().replace("rest_connections = []\n", "");
    std::fs::write(root.manifest(), format!("{manifest}\n[[integrations.rest_connections]]\nid = \"shop-api\"\nname = \"Shop API\"\nbase_url = \"{at}/v2\"\nauth_type = \"Bearer\"\n")).unwrap();
    let root = ProjectRoot::open(root.dir()).unwrap();
    let mut host = HeadlessHost::new(&dir, "test");
    let env = |name: &str| (name == VARIABLE).then(|| KEY.to_string());

    // The Guide's own `.cdsrc` is one, and its program can be written.
    let guide = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/developers-guide-en.md")).unwrap();
    let from = &guide[guide.find("**A web service as a data source.**").expect("the Guide's section")..];
    let example = DataSource::from_toml(from.split("```toml\n").nth(1).unwrap().split("```").next().unwrap()).unwrap();
    let connections = cobolt_compiler::project_connections(root.manifest()).rest;
    assert!(cobolt_codegen::insights::rest_data_program(&example, &connections).unwrap().contains("keep: 600"));

    // Looked at: one request for the tables, the columns and the first rows.
    assert_eq!(src::rest_connections(&root), ["Shop API"]);
    let shop = Place::Rest { connection: "Shop API".into(), path: "/orders?status=open".into() };
    assert_eq!(shop.tables(&root, &env).unwrap(), ["$.items"]);
    let look = src::read_table(&root, &shop, "$.items", (',', true), &env).unwrap();
    let columns: Vec<_> = look.picks.iter().map(|p| (p.found.name.as_str(), p.found.from.as_str(), p.found.kind)).collect();
    assert_eq!(columns, [("no", "no", ColumnType::Text), ("shop_region", "shop.region", ColumnType::Text), ("total", "total", ColumnType::Decimal)]);
    assert_eq!(count(), 1);
    assert!(src::document_files(&dir).is_empty(), "the answer kept is not offered as a file");
    let e = Place::Rest { connection: "Shop API".into(), path: "/nope".into() }.tables(&root, &env).unwrap_err();
    assert!(e.starts_with("Shop API: ") && e.contains("HTTP 404") && !e.contains(KEY), "{e}");
    let e = Place::Rest { connection: "Shop API".into(), path: "/other".into() }.tables(&root, &|_| None).unwrap_err();
    assert!(e.contains(VARIABLE), "no key: {e}");
    assert_eq!(count(), 2, "with no key nothing is asked");

    // Added; the project holds no key.
    let ticked = vec![Ticked { table: "$.items".into(), ..Default::default() }];
    let mut ds = src::sources_of(&root, &shop, ticked, (',', true), &env, &[]).unwrap().remove(0);
    assert_eq!((ds.name.as_str(), ds.kind, ds.connection.as_deref(), ds.path.as_deref()), ("ITEMS", SourceKind::Rest, Some("Shop API"), Some("/orders?status=open")));
    assert!(shop.read_by(&ds, "$.items") && !shop.read_by(&ds, "$"));
    ds.cache_seconds = Some(0);
    let added = src::add_source(&mut host, &root, &ds).unwrap();
    assert_eq!(DataSource::from_toml(&std::fs::read_to_string(dir.join(&added.rel)).unwrap()).unwrap(), ds);

    let ana = Actor { who: "ana", when: "2026-12-24T10:00:00Z" };
    let id = draft::create(&mut host, &root, "Shop", "Page 1").unwrap();
    let mut history = History::default();
    insight_flow::create_from_source(&mut host, &root, "items_q", "items_q", "ITEMS").unwrap();
    draft::use_query(&mut host, &root, &id, &ana, "items_q", true, &mut history).unwrap();
    let chart = json!([{ "op": "add", "path": "/pages/0/visuals/-", "value": {
        "id": "v-1", "type": "column", "query": "q-items-q", "title": "Orders", "dim": "shop_region", "measure": "total",
        "layout": { "desktop": { "x": 0, "y": 0, "w": 6, "h": 4 } } } }]);
    draft::apply_patch(&mut host, &root, &id, &ana, draft::Target::Draft, &chart, &mut history).unwrap();
    let checked = insight::validate(&host, &root, &id).unwrap();
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);
    cobolt_compiler::backend_build::regenerate_insights(&dir).unwrap();
    let program = std::fs::read_to_string(dir.join("backend/generated/insights/ds-items.cbl")).unwrap();
    assert!(program.contains(VARIABLE) && !program.contains(KEY));

    cobolt_forms::assets::set_base(&dir);
    std::env::set_var(VARIABLE, KEY);
    let backend = Backend::load(&dir.join("backend")).unwrap_or_else(|e| panic!("{e:#?}"));
    let compiled = cobolt_compiler::backend_module::generate(&backend, &[]).unwrap_or_else(|r| panic!("{r:#?}"));
    let module = cobolt_backend_runner::engine::WasmEngine::start(&compiled.wasm, None, &cobolt_backend_runner::provided()).unwrap();
    let engines = [("interpreter", &cobolt_server::exec::InterpreterEngine as &dyn Engine), ("module", &module as &dyn Engine)];
    let call = json!({ "IQ-CONTRACT": 3, "IQ-INSIGHT": id, "IQ-VERSION": "draft", "IQ-PAGE": "page-1", "IQ-VISUAL": "v-1", "IQ-FILTERS-LEN": 0, "IQ-FILTERS": "" });
    let rows = |engine: &dyn Engine| {
        let a = ask(engine, &backend, &call, true);
        let mut rows: Vec<String> = a.json["rows"].as_array().into_iter().flatten().map(|r| r.to_string()).collect();
        rows.sort();
        (a.status.clone(), rows, a.message.clone())
    };
    for (which, engine) in engines {
        *answer.lock().unwrap() = (200, ORDERS.into());
        let before = count();
        let (status, got, message) = rows(engine);
        assert_eq!((status.as_str(), got), ("00", vec![r#"["North",300]"#.to_string(), r#"["South",1250.5]"#.to_string()]), "{which}: {message}");
        assert_eq!(count(), before + 1, "{which}");
        // `cache_seconds = 0`: the next answer is the service's own.
        *answer.lock().unwrap() = (200, ORDERS.replace("1250.5", "10"));
        assert_eq!(rows(engine).1[1], r#"["South",10]"#, "{which}");
        // The service fails: the answer says so, with no key, and nothing stale is passed off as new.
        *answer.lock().unwrap() = (503, "{}".into());
        let (status, got, message) = rows(engine);
        assert_eq!((status.as_str(), got.len()), ("90", 0), "{which}");
        assert!(message.contains("HTTP 503") && !message.contains(KEY), "{which}: {message}");
    }

    // Kept for a time: one request serves them all, the other engine's included, and a failure meanwhile is not seen.
    ds.cache_seconds = None;
    std::fs::write(dir.join(&added.rel), ds.to_toml()).unwrap();
    cobolt_compiler::backend_build::regenerate_insights(&dir).unwrap();
    let backend = Backend::load(&dir.join("backend")).unwrap();
    let compiled = cobolt_compiler::backend_module::generate(&backend, &[]).unwrap_or_else(|r| panic!("{r:#?}"));
    let module = cobolt_backend_runner::engine::WasmEngine::start(&compiled.wasm, None, &cobolt_backend_runner::provided()).unwrap();
    *answer.lock().unwrap() = (200, ORDERS.into());
    let before = count();
    for engine in [&cobolt_server::exec::InterpreterEngine as &dyn Engine, &module as &dyn Engine] {
        let a = ask(engine, &backend, &call, true);
        assert_eq!((a.status.as_str(), a.json["rows"].as_array().map(Vec::len)), ("00", Some(2)), "{}", a.message);
        *answer.lock().unwrap() = (503, "{}".into());
    }
    assert_eq!(count(), before + 1);
    let _ = std::fs::remove_dir_all(&dir);
}
