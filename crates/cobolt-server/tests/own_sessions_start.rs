// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The configuration's rules (WASM-003 R5, R9-R17; WASM-013 R11): what stops a
//! start, what only warns in development, and that a secret never prints.
//! Spec 121 R3, through the Backend's own start: `--check` with `[auth] own_sessions = true` accepts a Backend whose
//! exports are all public and refuses, exit 2, one with a program that is not.

use cobolt_server::backend::Backend;
use cobolt_server::standalone::{main_with, Loaded};
use cobolt_server::testkit::backend_dir;

fn program(name: &str) -> String {
    format!(
        "       IDENTIFICATION DIVISION.\n       PROGRAM-ID. {name}.\n       DATA DIVISION.\n       LINKAGE SECTION.\n       01 LK-STATUS PIC X(8).\n       PROCEDURE DIVISION USING LK-STATUS.\n           MOVE \"OK\" TO LK-STATUS\n           GOBACK.\n"
    )
}

fn check(tag: &str, menu_public: bool) -> i32 {
    let exports = format!(
        "[contract]\nversion = \"1.0.0\"\n\n[[export]]\nprogram = \"HEALTH\"\npublic = true\n\n[[export]]\nprogram = \"CNDMENU\"\n{}",
        if menu_public { "public = true\n" } else { "" }
    );
    let dir = backend_dir(tag, &exports, &[("health.cbl", &program("HEALTH")), ("menu.cbl", &program("CNDMENU"))]);
    let config = dir.join("backend.toml");
    std::fs::write(&config, "[server]\nlisten = \"127.0.0.1:8443\"\nallowed_origins = [\"https://app.example.test\"]\n\n[auth]\nown_sessions = true\n").unwrap();
    let load = || Backend::load(&dir).map(|backend| Loaded { backend, engine: None, notice: None });
    let code = main_with(&load, vec!["--check".into(), "--config".into(), config.to_string_lossy().into_owned()]);
    let _ = std::fs::remove_dir_all(&dir);
    code
}

#[test]
fn check_accepts_own_sessions_with_every_export_public_and_refuses_a_closed_one() {
    let started = std::time::Instant::now();
    assert_eq!(check("own-open", true), 0, "every export public: configuration ok");
    assert_eq!(check("own-closed", false), 2, "CNDMENU not public: refused");
    println!("own_sessions --check: 2 Backends (all public: exit 0; one closed: exit 2) in {} ms", started.elapsed().as_millis());
}
