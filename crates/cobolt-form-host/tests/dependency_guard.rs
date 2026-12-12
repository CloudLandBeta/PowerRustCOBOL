// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! What the insight view adds to a built Desktop application (spec 117 T40, risk "linking a web
//! view into built Desktop apps"), read from the closures `cargo` computes for the form host with
//! and without the `insight-view` feature:
//!
//! * **nothing by default** — without the feature no target links wry, so a form that shows no
//!   insight builds as it did before T40;
//! * **nothing on Linux** — with the feature the Linux closure is the default one (the Viewer
//!   keeps the page's summary until a Runner proves WebKitGTK);
//! * **on macOS and Windows, wry and the system engine's bindings only** — no TLS stack and no C
//!   crypto among the packages the feature adds (the form host's own system TLS, `native-tls`, is
//!   there with or without it), and every one of them under a permissive licence.

use std::collections::BTreeSet;
use std::process::Command;

const ALLOWED_LICENCES: &[&str] = &[
    "MIT",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "Unicode-3.0",
    "Unicode-DFS-2016",
    "MPL-2.0",
    "CC0-1.0",
    "0BSD",
    "BSL-1.0",
    "Unlicense",
    "LLVM-exception",
];

const NEVER: &[&str] = &["ring", "aws-lc-rs", "aws-lc-sys", "openssl", "openssl-sys", "native-tls", "rustls", "rustls-webpki", "hyper-rustls", "hyper-tls"];

/// Where the web view is built, and the engine binding each links.
const WEB_VIEW_TARGETS: &[(&str, &str)] = &[("aarch64-apple-darwin", "objc2-web-kit"), ("x86_64-pc-windows-msvc", "webview2-com")];
const LINUX: &str = "x86_64-unknown-linux-gnu";

fn licence_ok(expr: &str) -> bool {
    if expr.trim().is_empty() {
        return false;
    }
    let normalised = expr.replace(['(', ')'], " ").replace('/', " OR ");
    normalised.split(" OR ").any(|alt| {
        alt.split(" AND ").all(|term| {
            term.split(" WITH ").all(|t| {
                let t = t.trim().trim_end_matches('+');
                t.is_empty() || ALLOWED_LICENCES.contains(&t)
            })
        })
    })
}

fn manifest() -> String {
    format!("{}/Cargo.toml", env!("CARGO_MANIFEST_DIR"))
}

fn cargo() -> Command {
    Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
}

/// The `name version` entries of the normal-dependency closure for `target`.
fn closure(target: &str, insight_view: bool) -> BTreeSet<String> {
    let manifest = manifest();
    let mut args = vec!["tree", "--locked", "--manifest-path", manifest.as_str(), "--target", target, "-e", "normal", "--prefix", "none"];
    if insight_view {
        args.extend(["--features", "insight-view"]);
    }
    let out = cargo().args(&args).output().expect("cargo tree runs");
    assert!(out.status.success(), "cargo tree failed: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            Some(format!("{} {}", w.next()?, w.next()?))
        })
        .collect()
}

fn names(c: &BTreeSet<String>) -> BTreeSet<&str> {
    c.iter().filter_map(|e| e.split(' ').next()).collect()
}

#[test]
fn without_the_feature_no_target_links_a_web_view() {
    for target in WEB_VIEW_TARGETS.iter().map(|(t, _)| *t).chain([LINUX]) {
        let c = closure(target, false);
        assert!(!names(&c).contains("wry"), "{target}: the form host links wry without `insight-view`");
        println!("{target}: {} packages by default, no wry", c.len());
    }
}

#[test]
fn on_linux_the_feature_adds_nothing() {
    let plain = closure(LINUX, false);
    let with = closure(LINUX, true);
    let added: Vec<&String> = with.difference(&plain).collect();
    assert!(added.is_empty(), "{LINUX}: `insight-view` adds {added:?}");
    println!("{LINUX}: `insight-view` adds nothing ({} packages either way)", plain.len());
}

#[test]
fn on_macos_and_windows_the_feature_adds_wry_and_the_engine_binding_only() {
    for (target, engine) in WEB_VIEW_TARGETS {
        let plain = closure(target, false);
        let with = closure(target, true);
        let added: BTreeSet<String> = with.difference(&plain).cloned().collect();
        let added_names = names(&added);
        assert!(added_names.contains("wry"), "{target}: `insight-view` links wry");
        assert!(names(&with).contains(engine), "{target}: the system engine's binding `{engine}` is linked");
        // The form host already reaches the system's TLS (native-tls, for the runtime's HTTP); the
        // web view must bring no TLS stack or crypto of its own.
        let banned: Vec<&&str> = NEVER.iter().filter(|n| added_names.contains(**n)).collect();
        assert!(banned.is_empty(), "{target}: `insight-view` brings {banned:?}");

        // Every package the feature adds is under a permissive licence.
        let out = cargo()
            .args(["metadata", "--locked", "--format-version", "1", "--manifest-path", &manifest(), "--filter-platform", target, "--features", "insight-view"])
            .output()
            .expect("cargo metadata runs");
        assert!(out.status.success(), "cargo metadata failed: {}", String::from_utf8_lossy(&out.stderr));
        let meta: serde_json::Value = serde_json::from_slice(&out.stdout).expect("metadata is JSON");
        let mut problems = Vec::new();
        let mut checked = 0;
        for p in meta["packages"].as_array().into_iter().flatten() {
            let entry = format!("{} v{}", p["name"].as_str().unwrap_or_default(), p["version"].as_str().unwrap_or_default());
            if !added.contains(&entry) {
                continue;
            }
            checked += 1;
            let licence = p["license"].as_str().unwrap_or_default();
            if !licence_ok(licence) {
                problems.push(format!("{entry}: licence '{licence}'"));
            }
        }
        assert_eq!(checked, added.len(), "{target}: every added package is in the metadata");
        assert!(problems.is_empty(), "{target}: {}", problems.join("; "));
        println!("{target}: `insight-view` adds {} packages (wry, {engine} …), none banned, every licence permissive", added.len());
    }
}
