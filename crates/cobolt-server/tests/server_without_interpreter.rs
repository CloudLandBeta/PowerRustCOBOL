// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The packaged Backend runner builds this crate without the interpreter (`--no-default-features --features server`). A
//! build of the whole workspace turns the interpreter on for everyone, so only this test, or that build alone, notices a
//! module of the server that names it.

#[test]
fn only_the_interpreters_engine_and_the_client_name_the_interpreter() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut naming: Vec<String> = Vec::new();
    let mut dirs = vec![src.clone()];
    while let Some(dir) = dirs.pop() {
        for e in std::fs::read_dir(dir).unwrap() {
            let path = e.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            if text.lines().any(|l| !l.trim_start().starts_with("//") && l.contains("cobolt_runtime::")) {
                naming.push(path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    naming.sort();
    // `lib.rs` builds each of these only with a feature that brings the interpreter.
    assert_eq!(naming, ["client.rs", "exec.rs"], "a module of the server alone names the interpreter");
}
