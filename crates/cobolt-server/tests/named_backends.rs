// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 M15: a Viewer's `InsightBackendConfig` names the Backend its insight reads, and the environment says where that
//! is. Two Backends over a real TLS loopback, one the application's own and one named `HEAD-OFFICE`: each call reaches the
//! one it should, with that Backend's token or the signed-in user's, and never with the application's token for the other.
//! A name the environment does not know, or something that is not a name, is refused before anything is sent.

use std::sync::{Arc, Mutex};

use cobolt_runtime::insight_call::{call, caller, Caller};
use cobolt_runtime::interpreter::remote;
use cobolt_server::testkit::*;
use serde_json::{json, Value};

const EXPORTS: &str = "[contract]\nversion = \"1.0.0\"\n\n[[export]]\nprogram = \"INSIGHT-SERVICE\"\n";

/// Answers which Backend it is and whom it was called by.
fn service(place: &str) -> String {
    format!(
        "IDENTIFICATION DIVISION.\nPROGRAM-ID. INSIGHT-SERVICE.\nDATA DIVISION.\nLINKAGE SECTION.\n01 LK-Q.\n    05 ASKED PIC X(10).\n01 LK-R.\n    05 PLACE PIC X(12).\n    05 CALLER PIC X(20).\nPROCEDURE DIVISION USING LK-Q RETURNING LK-R.\nMAIN.\n    MOVE \"{place}\" TO PLACE\n    COBOL::\"WS-CLAIM\" ( \"sub\" CALLER )\n    GOBACK.\n"
    )
}

fn backend(name: &str, place: &str) -> Rig {
    rig(backend_dir(name, EXPORTS, &[("insight-service.cbl", &service(place))]), "")
}

/// `(PLACE, CALLER)` of an answer.
fn said(answer: Result<String, String>) -> (String, String) {
    let v: Value = serde_json::from_str(&answer.expect("an answer")).unwrap();
    let text = |k: &str| v[k].as_str().unwrap_or_default().trim().to_string();
    (text("PLACE"), text("CALLER"))
}

#[test]
fn each_call_reaches_the_backend_named_and_carries_no_other_token() {
    let (own, office) = (backend("own", "OWN"), backend("office", "OFFICE"));
    let at = |r: &Rig| format!("wss://localhost:{}/ws", r.server.addr.port());
    let configure = |key: &str, r: &Rig, token: Option<String>| {
        let cert = r.dir.join("root.pem");
        std::fs::write(&cert, &r.cert.cert_pem).unwrap();
        std::env::set_var(format!("COBOLT_BACKEND_{key}URL"), at(r));
        std::env::set_var(format!("COBOLT_BACKEND_{key}CERT"), &cert);
        std::env::set_var(format!("COBOLT_BACKEND_{key}ORIGIN"), ORIGIN);
        if let Some(t) = token {
            std::env::set_var(format!("COBOLT_BACKEND_{key}TOKEN"), t);
        }
    };
    configure("", &own, Some(own.issuer.access("the-app", AUDIENCE, 3600, json!({}))));
    configure("HEAD_OFFICE_", &office, Some(office.issuer.access("the-branch", AUDIENCE, 3600, json!({}))));
    // The same Backend under a second name, given no token of its own.
    configure("NO_TOKEN_", &office, None);
    assert!(cobolt_server::client::install_default_from_env());

    let ask = |c: &Caller| call("{\"ASKED\":\"overview\"}", c);
    let to = |name: &str| caller(name, "", None).unwrap();
    assert_eq!(said(ask(&to(""))), ("OWN".into(), "the-app".into()));
    assert_eq!(said(ask(&to(" head-office "))), ("OFFICE".into(), "the-branch".into()));
    assert_eq!(said(ask(&to("HEAD_OFFICE"))), ("OFFICE".into(), "the-branch".into()), "`-` and `_` are the same name");
    assert_eq!(said(ask(&to(""))), ("OWN".into(), "the-app".into()), "the application's own is as it was");

    // The application's token is not lent to a Backend that was given none: the call is refused.
    let refused = ask(&to("no-token")).expect_err("no token, no answer");
    assert!(!refused.contains("the-app"), "{refused}");

    // A signed-in user's token is read at each call and goes in place of the Backend's own.
    let token = Arc::new(Mutex::new(office.issuer.access("ana", AUDIENCE, 3600, json!({}))));
    let read = token.clone();
    let reader: remote::IdentityToken = Arc::new(move || Some(read.lock().unwrap().clone()));
    let as_user = || {
        let mut t = remote::named_backends().unwrap().transport("HEAD_OFFICE", Some(("C-1/COG-1", reader.clone()))).unwrap();
        let request = cobolt_wire::call::CallRequest {
            program: "INSIGHT-SERVICE".into(),
            args: vec![cobolt_wire::call::ArgPayload { mode: cobolt_wire::call::ArgMode::Value, json: "{\"ASKED\":\"overview\"}".into() }],
            wants_returning: true,
            idempotency_key: None,
        };
        said(t.call(&request).map(|r| r.returning.unwrap()).map_err(|e| e.to_string()))
    };
    assert_eq!(as_user(), ("OFFICE".into(), "ana".into()));
    *token.lock().unwrap() = office.issuer.access("bea", AUDIENCE, 3600, json!({}));
    assert_eq!(as_user(), ("OFFICE".into(), "bea".into()));
    assert_eq!(said(ask(&to("HEAD-OFFICE"))), ("OFFICE".into(), "the-branch".into()), "the application's calls to it keep its token");

    // Refused before anything is sent.
    let unknown = caller("branch-9", "", None).unwrap_err();
    assert!(unknown.contains("COBOLT_BACKEND_BRANCH_9_URL is not set"), "{unknown}");
    for not_a_name in [at(&office).as_str(), "head office", "9th", "a.b"] {
        let e = caller(not_a_name, "", None).unwrap_err();
        assert!(e.contains("is the name of a Backend") && !e.contains(not_a_name), "{e}");
    }
    let _ = std::fs::remove_dir_all(&own.dir);
    let _ = std::fs::remove_dir_all(&office.dir);
}
