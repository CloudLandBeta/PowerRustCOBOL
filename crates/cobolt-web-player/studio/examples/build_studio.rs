// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The Studio's build** (spec 117 T32): the step that turns this crate into the files the IDE serves.
//!
//! ```text
//! cargo run --manifest-path crates/cobolt-web-player/studio/Cargo.toml --example build_studio -- --out assets/insight-studio
//! ```
//!
//! `cargo build --release --target wasm32-unknown-unknown` (the size-first profile of Cargo.toml) →
//! `wasm-bindgen --target web` (the CLI pinned to the crate's version) → `wasm-opt -Os`, then the page's
//! own files (`web/`) are copied beside `studio.js` and `studio_bg.wasm`. `studio-build.json` records the
//! tool versions, the source's fingerprint ([`fingerprint`]) and every file's size and SHA-256, which
//! `tests/freshness.rs` checks.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[path = "../../examples/support/paths.rs"]
mod paths;

use cobolt_insight_studio::fingerprint::{file_digest, source_fingerprint};

/// `wasm-bindgen`'s CLI must equal the crate's version exactly.
const WASM_BINDGEN: &str = "0.2.129";
/// The page's own files, copied as they are.
const PAGE: &[&str] = &["index.html", "index.js", "studio.css"];

fn run(cmd: &mut Command, what: &str) {
    eprintln!("== {what}");
    let status = cmd.status().unwrap_or_else(|e| panic!("{what}: cannot start: {e}"));
    assert!(status.success(), "{what} failed ({status})");
}

fn capture(cmd: &mut Command) -> String {
    let out = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).output().expect("tool runs");
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)).trim().to_owned()
}

fn main() {
    let mut out = PathBuf::from("assets/insight-studio");
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        match k.as_str() {
            "--out" => out = it.next().expect("--out <dir>").into(),
            other => panic!("unknown argument {other}"),
        }
    }
    let out = if out.is_absolute() { out } else { std::env::current_dir().unwrap().join(out) };
    let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = crate_dir.join("../../..").canonicalize().unwrap();
    let target = crate_dir.join("target");

    let bindgen_v = capture(Command::new("wasm-bindgen").arg("--version"));
    assert!(bindgen_v.contains(WASM_BINDGEN), "wasm-bindgen CLI is `{bindgen_v}`; the crate pins {WASM_BINDGEN}: install it with `cargo install wasm-bindgen-cli --version {WASM_BINDGEN}`");
    let wasm_opt_v = capture(Command::new("wasm-opt").arg("--version"));
    let rustc_v = capture(Command::new("rustc").arg("--version"));

    let mut cargo = Command::new("cargo");
    paths::without_paths(&mut cargo, &root, "");
    run(
        cargo
            .args(["build", "--release", "--lib", "--target", "wasm32-unknown-unknown", "--manifest-path"])
            .arg(crate_dir.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(&target),
        "cargo build (studio)",
    );
    let raw = target.join("wasm32-unknown-unknown/release/cobolt_insight_studio.wasm");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    run(
        Command::new("wasm-bindgen").args(["--target", "web", "--no-typescript", "--out-name", "studio", "--out-dir"]).arg(&out).arg(&raw),
        "wasm-bindgen (studio)",
    );
    let bg = out.join("studio_bg.wasm");
    let opt = out.join("studio_bg.opt.wasm");
    run(
        Command::new("wasm-opt")
            .args(["-Os", "--enable-bulk-memory", "--enable-sign-ext", "--enable-mutable-globals", "--enable-nontrapping-float-to-int", "--enable-reference-types", "--enable-multivalue"])
            .arg(&bg)
            .arg("-o")
            .arg(&opt),
        "wasm-opt (studio)",
    );
    std::fs::rename(&opt, &bg).unwrap();
    for f in PAGE {
        std::fs::copy(crate_dir.join("web").join(f), out.join(f)).unwrap_or_else(|e| panic!("web/{f}: {e}"));
    }

    let mut files: Vec<String> = std::fs::read_dir(&out).unwrap().flatten().filter(|e| e.path().is_file()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    files.sort();
    let listed: Vec<serde_json::Value> = files
        .iter()
        .map(|f| {
            let p: &Path = &out.join(f);
            serde_json::json!({"path": f, "bytes": std::fs::metadata(p).unwrap().len(), "sha256": file_digest(p)})
        })
        .collect();
    let record = serde_json::json!({
        "source_hash": source_fingerprint(&root),
        "tools": {"rustc": rustc_v, "wasm-bindgen": bindgen_v, "wasm-opt": wasm_opt_v},
        "files": listed,
    });
    std::fs::write(out.join("studio-build.json"), serde_json::to_string_pretty(&record).unwrap() + "\n").unwrap();
    println!("studio: {} files in {}", files.len() + 1, out.display());
}
