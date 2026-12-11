// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T35: the development relay. The IDE's Visual Insight Studio asks the project's development Backend for a
//! visual's data as a simulated identity, through `rcrun backend run --relay`. Here the example's Backend runs as a
//! development server, and every visual of its draft is asked for through the relay: the claims decide the rows, as the
//! model's row policy says, the calls are logged as the server logs a browser's, more calls at once than one connection
//! may carry all come back, and what is not a call or not an allowed claim is refused without a call.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cobolt_insight::cross::Filters;
use cobolt_insight::fields::Catalog;
use cobolt_insight::model::{DataSource, Insight, SemanticModel};
use cobolt_insight::player::{call_frame, Answered, PlayerDoc};
use cobolt_server::dev::{DevOptions, DevServer, RELAY_SUBJECT};
use serde_json::{json, Value};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights");
const ID: &str = "sales-performance-2026";

fn copy(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if ["bin", "debug", "temp", "dist", "versions"].contains(&name.as_str()) || name.ends_with(".lck") {
            continue;
        }
        if e.path().is_dir() {
            copy(&e.path(), &dst.join(&name));
        } else {
            std::fs::copy(e.path(), dst.join(&name)).unwrap();
        }
    }
}

fn claims(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

fn answered(returning: &str) -> Answered {
    Answered::read(&serde_json::from_str::<Value>(returning).unwrap()).unwrap()
}

#[test]
fn the_studio_asks_the_development_backend_as_a_simulated_identity() {
    let dir: PathBuf = std::env::temp_dir().join(format!("prc-117-t35-relay-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy(Path::new(EXAMPLE), &dir);
    let manifest = dir.join("PowerInsights.project.toml");

    // As `rcrun backend run` prepares it: the generated folder, the anchor, the SQL connection.
    cobolt_compiler::backend_build::regenerate_insights(&dir).unwrap();
    cobolt_forms::assets::set_base(&dir);
    let app = cobolt_compiler::project_manifest_view(&manifest).unwrap().name;
    cobolt_runtime::esql::catalog::install(cobolt_runtime::esql::catalog::SqlCatalog::from_project(&manifest, &app).unwrap());
    // Only a page from this origin may connect; the relay, which sends none, is the IDE's own client.
    let opts = DevOptions { backend_dir: dir.join("backend"), listen: Some("127.0.0.1:0".into()), state: Default::default(), echo: false, page_origin: Some("http://127.0.0.1:9".into()) };
    let server = DevServer::start(&opts).unwrap_or_else(|e| panic!("the example's Backend does not start: {e:#?}"));
    let relay = Arc::new(server.relay());

    // Every visual of the draft, as the Studio's canvas asks for it.
    let read = |rel: &str| std::fs::read_to_string(dir.join(rel)).unwrap();
    let insight = Insight::from_json(&read(&format!("insights/{ID}/insight.cins"))).unwrap();
    let model = SemanticModel::from_toml(&read("insights/models/sales.csem")).unwrap();
    let sources: Vec<DataSource> = ["LEDGER", "CUSTMAST", "TICKETS", "TARGETS"].iter().map(|n| DataSource::from_toml(&read(&format!("insights/datasources/{n}.cdsrc"))).unwrap()).collect();
    let doc = PlayerDoc::freeze(&insight, &Catalog::new(&sources, Some(&model)).unwrap()).unwrap();
    let frames: Vec<(String, String)> = doc
        .insight
        .pages
        .iter()
        .flat_map(|p| p.visuals.iter().map(move |v| (p, v)))
        .map(|(p, v)| (v.id.clone(), call_frame(&doc.query_record(p, v, "draft", &doc.statement(p, v, &Filters::default()).unwrap().sent.to_string()))))
        .collect();
    assert!(frames.len() > 8, "more visuals than one connection carries at once: {}", frames.len());

    // The developer, as the Studio's Query tab sees them: the row policy's value for every row (§4.3, an Owner).
    let developer = claims(&[("regions", "*")]);
    let answers: Vec<(String, Result<String, String>)> = std::thread::scope(|s| {
        let calls: Vec<_> = frames.iter().map(|(v, f)| (v.clone(), s.spawn(|| relay.call(&developer, f)))).collect();
        calls.into_iter().map(|(v, h)| (v, h.join().unwrap())).collect()
    });
    for (visual, a) in &answers {
        let a = answered(a.as_ref().unwrap_or_else(|e| panic!("{visual}: {e}")));
        assert_eq!(a.status, "00", "{visual}: {}", a.message);
        assert!(!a.rows.is_empty(), "{visual}: rows");
    }
    let kpi = &answers.iter().find(|(v, _)| v == "v-kpi-rev").unwrap().1;
    assert_eq!(answered(kpi.as_ref().unwrap()).rows[0][0], json!(72225), "revenue over the 36 ledger rows");

    // Another identity: one region only, then none (the row policy leaves no rows; nothing is run).
    let line = &frames.iter().find(|(v, _)| v == "v-kpi-rev").unwrap().1;
    let north = answered(&relay.call(&claims(&[("regions", "North")]), line).unwrap());
    assert_eq!(north.status, "00", "{}", north.message);
    let north_revenue = north.rows[0][0].as_f64().unwrap();
    assert!(north_revenue > 0.0 && north_revenue < 72225.0, "one region's revenue: {north_revenue}");
    let nobody = answered(&relay.call(&BTreeMap::new(), line).unwrap());
    assert_ne!(nobody.status, "00");
    assert!(nobody.message.contains("regions"), "{}", nobody.message);

    // The calls reached the server as a browser's do: checked and logged, from the developer.
    let logged: Vec<Value> = server.log_lines().iter().filter_map(|l| serde_json::from_str(l).ok()).filter(|r: &Value| r["event"] == "call").collect();
    assert!(logged.len() >= frames.len() + 2, "{} call records", logged.len());
    assert!(logged.iter().all(|r| r["subject"] == RELAY_SUBJECT && r["program"] == "INSIGHT-SERVICE"), "{logged:?}");
    assert!(server.log_lines().iter().all(|l| !l.contains("eyJ")), "no token in the log");

    // Refused before a call: reserved claims, a frame that is not one, a line that is not a request.
    for reserved in ["sub", "roles", "exp", "iss"] {
        let e = relay.call(&claims(&[(reserved, "x")]), line).unwrap_err();
        assert!(e.contains(reserved), "{e}");
    }
    assert!(relay.call(&developer, "{}").unwrap_err().contains("program"));
    assert!(relay.call(&developer, r#"{"program":"INSIGHT-SERVICE","args":[{"mode":"out","json":1}]}"#).unwrap_err().contains("mode"));
    let before = server.log_lines().len();
    let not_json: Value = serde_json::from_str(&relay.answer_line("hello")).unwrap();
    assert!(not_json["error"].as_str().unwrap().contains("not a relay request"));
    let not_text: Value = serde_json::from_str(&relay.answer_line(r#"{"id":4,"claims":{"regions":7},"frame":"{}"}"#)).unwrap();
    assert_eq!((not_text["id"].as_u64(), not_text["error"].as_str().map(|e| e.contains("regions"))), (Some(4), Some(true)));
    assert_eq!(server.log_lines().len(), before, "nothing refused here reached the server");

    // A program the Backend does not export: the server's own refusal, through the line protocol.
    let unknown = relay.answer_line(&json!({"id": 7, "claims": {"regions": "*"}, "frame": r#"{"program":"PAYROLL","args":[],"returning":true}"#}).to_string());
    let unknown: Value = serde_json::from_str(&unknown).unwrap();
    assert_eq!(unknown["id"], 7);
    assert!(unknown["error"].as_str().unwrap().contains("no such program"), "{unknown}");
    let ok: Value = serde_json::from_str(&relay.answer_line(&json!({"id": 8, "claims": developer, "frame": line}).to_string())).unwrap();
    assert_eq!(answered(ok["returning"].as_str().unwrap()).status, "00");

    server.stop();
    let _ = std::fs::remove_dir_all(&dir);
}
