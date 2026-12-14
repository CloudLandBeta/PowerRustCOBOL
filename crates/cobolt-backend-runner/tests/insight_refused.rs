// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T16d (§7, correction 4): a request `COBOL::"INSIGHT-SQL-PARSE"` refuses writes one
//! `refused` record to the server's log — the call, the program, the caller's subject, code 90 and
//! a note from a fixed vocabulary — and never what was asked (since T39b, the filters' names and
//! values). The runtime writes it, on the
//! interpreter and on a Backend module alike, so a service (generated or written by hand) cannot
//! leave it out, and it is written even when the program then fails the call.
//!
//! T65 (plan §10 C4): beside each `refused` record, an `audit` record with the same call, subject,
//! code and note, and the insight, version, page and visual the request named. A name that is not
//! a plain name is written `?`; the filters are in neither record.
//!
//! ```text
//! cargo test -p cobolt-backend-runner --test insight_refused -- --nocapture
//! ```

use std::sync::Arc;

use cobolt_backend_runner::engine::WasmEngine;
use cobolt_insight::service::refusal;
use cobolt_server::backend::Backend;
use cobolt_server::dev::mint_dev_token;
use cobolt_server::engine::Engine;
use cobolt_server::exec::InterpreterEngine;
use cobolt_server::testkit::*;
use serde_json::Value;

const EXPORTS: &str = "[contract]\nversion = \"1.0.0\"\n\n[[export]]\nprogram = \"INSIGHT-PROBE\"\n";

/// Sends one `INSIGHT-QUERY` built from its request, and fails the call afterwards when asked to.
const PROBE: &str = r#"
IDENTIFICATION DIVISION.
PROGRAM-ID. INSIGHT-PROBE.
DATA DIVISION.
WORKING-STORAGE SECTION.
01 INSIGHT-QUERY.
    05 IQ-CONTRACT        PIC 9(3).
    05 IQ-INSIGHT         PIC X(64).
    05 IQ-VERSION         PIC X(16).
    05 IQ-PAGE            PIC X(64).
    05 IQ-VISUAL          PIC X(64).
    05 IQ-FILTERS-LEN     PIC 9(6).
    05 IQ-FILTERS         PIC X(16000).
01 WS-STATEMENT PIC X(4000).
LINKAGE SECTION.
01 LK.
    05 CONTRACT    PIC 9(3).
    05 INSIGHT     PIC X(64).
    05 FILTERS-IN  PIC X(200).
    05 PAGE-IN     PIC X(64).
    05 ROOT-IN     PIC X(256).
    05 VISUAL-IN   PIC X(64).
    05 FAIL-AFTER  PIC X.
    05 STATUS-OUT  PIC X(2).
    05 MESSAGE-OUT PIC X(256).
PROCEDURE DIVISION USING LK.
MAIN-PARA.
    MOVE CONTRACT TO IQ-CONTRACT
    MOVE INSIGHT TO IQ-INSIGHT
    MOVE "1" TO IQ-VERSION
    MOVE PAGE-IN TO IQ-PAGE
    MOVE VISUAL-IN TO IQ-VISUAL
    MOVE FILTERS-IN TO IQ-FILTERS
    MOVE FUNCTION LENGTH(FUNCTION TRIM(FILTERS-IN)) TO IQ-FILTERS-LEN
    COBOL::"INSIGHT-SQL-PARSE" ( INSIGHT-QUERY ROOT-IN 50000 "roles" STATUS-OUT MESSAGE-OUT WS-STATEMENT )
    IF FAIL-AFTER = "Y"
        COBOL::"WS-FAIL" ( 4001 "the service gave up" )
    END-IF
    GOBACK.
"#;

const DEV_SECRET: &str = "dev-only-secret-for-the-insight-refusals-0123";
/// A name that must never reach the log: it is only in the filters.
const CANARY: &str = "CANARY_TABLE_Q7";

struct Case {
    contract: u32,
    insight: &'static str,
    /// A player's manifest request (P13) instead of a visual's.
    manifest: bool,
    fail_after: bool,
    note: &'static str,
    /// The insight as the `audit` record names it.
    audited: &'static str,
}

const CASES: [Case; 6] = [
    // Contract 1 is the data programs' record, not the page's.
    Case { contract: 1, insight: "sales", manifest: false, fail_after: false, note: refusal::REQUEST, audited: "sales" },
    // Contract 2 carried a statement from the page; none is taken since T39b.
    Case { contract: 2, insight: "sales", manifest: false, fail_after: false, note: refusal::REQUEST, audited: "sales" },
    // No such insight under the Backend's folder.
    Case { contract: 3, insight: "nowhere", manifest: false, fail_after: false, note: refusal::VERSION, audited: "nowhere" },
    // The same, and the program then fails the call: the refusal is still on record.
    Case { contract: 3, insight: "nowhere", manifest: false, fail_after: true, note: refusal::VERSION, audited: "nowhere" },
    // A name that is no folder name: refused as a request, and audited as `?`, not as written.
    Case { contract: 3, insight: "../etc/passwd x", manifest: false, fail_after: false, note: refusal::REQUEST, audited: "?" },
    // P13: a manifest other than the published version's, as a web server that was tampered with would give it.
    Case { contract: 3, insight: PUBLISHED, manifest: true, fail_after: false, note: refusal::MANIFEST, audited: PUBLISHED },
];

/// The insight published in the Backend's folder (version 1, its bundle's manifest only).
const PUBLISHED: &str = "published";

fn engine_of(dir: &std::path::Path, module: bool) -> Arc<dyn Engine> {
    if !module {
        return Arc::new(InterpreterEngine);
    }
    let backend = Backend::load(dir).unwrap_or_else(|e| panic!("the Backend does not load: {e:#?}"));
    let compiled = cobolt_compiler::backend_module::generate(&backend, &[]).unwrap_or_else(|r| panic!("the generator refuses the Backend: {r:#?}"));
    Arc::new(WasmEngine::start(&compiled.wasm, None, &cobolt_backend_runner::provided()).unwrap_or_else(|e| panic!("the runner refuses the module: {e}")))
}

async fn on(module: bool) {
    let which = if module { "module" } else { "interpreter" };
    let dir = backend_dir(&format!("insight-refused-{which}"), EXPORTS, &[("insight-probe.cbl", PROBE)]);
    let info = cobolt_insight::version::VersionInfo { format: 1, insight: PUBLISHED.into(), number: 1, label: "v1".into(), notes: String::new(), author: "ana".into(), time: "2026-12-14T12:00:00Z".into(), draft_hash: "sha256:00".into(), player: "2.1.0".into(), contract: 3 };
    cobolt_insight::version::publish_snapshot(&dir.join("insights").join(PUBLISHED).join("versions"), &info, &[("bundle/manifest.json".into(), b"{}".to_vec())]).unwrap();
    let engine = engine_of(&dir, module);
    assert_eq!(engine.name(), if module { "wasm" } else { "interpreter" });
    let root = dir.to_string_lossy().into_owned();
    let rig = rig_dev_on(engine, dir, DEV_SECRET);
    let token = mint_dev_token(DEV_SECRET, "ana", &[], 600);
    let mut c = Raw::connect(&rig, Some(ORIGIN)).await.expect("connect");
    assert_eq!(c.hello("1.0.0").await["accepted"], "ok");
    assert_eq!(c.auth(&token).await["t"], "auth-ok");

    let filters = format!(r#"{{"slicers":[{{"field":"{CANARY}","values":["x"]}}]}}"#);
    for (i, case) in CASES.iter().enumerate() {
        let (page, visual, sent) = if case.manifest { ("", refusal_visual(), format!(r#"{{"sha256":"{}"}}"#, "0".repeat(64))) } else { ("overview", "v-donut", filters.clone()) };
        let req = serde_json::json!({
            "CONTRACT": case.contract, "INSIGHT": case.insight, "FILTERS-IN": sent, "PAGE-IN": page, "VISUAL-IN": visual, "ROOT-IN": root, "FAIL-AFTER": if case.fail_after { "Y" } else { "N" },
            "STATUS-OUT": "", "MESSAGE-OUT": "",
        })
        .to_string();
        let r = c.call(i as u64 + 1, "INSIGHT-PROBE", &[("ref", &req)], false).await;
        if case.fail_after {
            assert_eq!((r["t"].as_str(), r["code"].as_u64()), (Some("error"), Some(4001)), "{which}: the program failed the call: {r}");
        } else {
            assert_eq!(r["t"], "reply", "{which}: {r}");
            let out: Value = r["args"][0].clone();
            assert_eq!(out["STATUS-OUT"].as_str().map(str::trim_end), Some("90"), "{which}: {out}");
        }
    }

    let records: Vec<Value> = rig.sink.lines().iter().map(|l| serde_json::from_str(l).unwrap()).collect();
    let refused: Vec<&Value> = records.iter().filter(|r| r["event"] == "refused").collect();
    assert_eq!(refused.len(), CASES.len(), "{which}: one refused record per refusal: {records:#?}");
    for (r, case) in refused.iter().zip(CASES.iter()) {
        assert_eq!(r["program"], "INSIGHT-PROBE", "{which}: {r}");
        assert_eq!(r["subject"], "ana", "{which}: {r}");
        assert_eq!(r["code"], 90, "{which}: {r}");
        assert_eq!(r["note"], case.note, "{which}: {r}");
        assert!(r["call"].as_u64().is_some() && r["connection"].as_u64().is_some(), "{which}: the record names its call: {r}");
        assert!(refusal::ALL.contains(&r["note"].as_str().unwrap()), "{which}: the note is one of the fixed words: {r}");
    }
    // T65: an `audit` record beside each `refused` one, naming what was asked for.
    let audit: Vec<&Value> = records.iter().filter(|r| r["event"] == "audit").collect();
    assert_eq!(audit.len(), CASES.len(), "{which}: one audit record per refusal: {records:#?}");
    for ((a, r), case) in audit.iter().zip(refused.iter()).zip(CASES.iter()) {
        for key in ["call", "connection", "program", "subject", "code", "note"] {
            assert_eq!(a[key], r[key], "{which}: the audit record has the refused record's {key}: {a}");
        }
        // A manifest request names no page; the record leaves an empty name out.
        let (page, visual) = if case.manifest { ("", refusal_visual()) } else { ("overview", "v-donut") };
        assert_eq!((a["insight"].as_str(), a["version"].as_str(), a["page"].as_str().unwrap_or_default(), a["visual"].as_str()), (Some(case.audited), Some("1"), page, Some(visual)), "{which}: {a}");
    }
    let log = rig.sink.lines().join("\n");
    assert!(!log.contains(CANARY) && !log.contains("SELECT") && !log.contains("passwd"), "{which}: what was asked never reaches the log:\n{log}");
    println!(
        "T16d/T65 ({which}): {} refusals, {} refused and {} audit records with the call, the subject, code 90, a fixed note and the names asked for; the filters are in none of {} records",
        CASES.len(),
        refused.len(),
        audit.len(),
        records.len()
    );
    rig.server.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_insight_statement_leaves_one_refused_record_on_both_engines() {
    on(false).await;
    on(true).await;
}

/// The visual a manifest request names (P13).
fn refusal_visual() -> &'static str {
    cobolt_insight::service::MANIFEST_VISUAL
}
