// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The shipped Studio (`assets/insight-studio/`) is exactly what `build_studio` wrote from the source that is
//! here (spec 117 T32), as the player's own freshness test holds for the player.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use cobolt_insight_studio::fingerprint::{file_digest, source_fingerprint};

const REBUILD: &str = "cargo run --manifest-path crates/cobolt-web-player/studio/Cargo.toml --example build_studio -- --out assets/insight-studio";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap()
}

fn record() -> serde_json::Value {
    let p = root().join("assets/insight-studio/studio-build.json");
    let text = std::fs::read_to_string(&p).unwrap_or_else(|_| panic!("no shipped Studio ({} is missing): build it with\n  {REBUILD}", p.display()));
    serde_json::from_str(&text).expect("studio-build.json is JSON")
}

#[test]
fn the_shipped_studio_was_built_from_the_source_that_is_here() {
    let recorded = record()["source_hash"].as_str().expect("a source_hash").to_owned();
    let now = source_fingerprint(&root());
    assert_eq!(recorded, now, "the Studio's source changed since assets/insight-studio was built.\nRebuild and commit it:\n  {REBUILD}");
}

#[test]
fn every_shipped_file_is_what_the_build_wrote_and_nothing_else_is_there() {
    let rec = record();
    let dir = root().join("assets/insight-studio");
    let mut listed = BTreeSet::new();
    for f in rec["files"].as_array().expect("a file list") {
        let path = f["path"].as_str().unwrap();
        listed.insert(path.to_owned());
        let p = dir.join(path);
        assert!(p.is_file(), "{path} is in the record but not shipped: rebuild with\n  {REBUILD}");
        assert_eq!(file_digest(&p), f["sha256"].as_str().unwrap(), "{path} is not the file the build wrote; rebuild with\n  {REBUILD}");
    }
    for must in ["index.html", "index.js", "studio.css", "studio.js", "studio_bg.wasm"] {
        assert!(listed.contains(must), "{must} is not in the shipped Studio");
    }
    let on_disk: BTreeSet<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with('.') && n != "studio-build.json")
        .collect();
    assert_eq!(on_disk, listed, "the folder holds files the build did not write");
}

/// The page names only files the build writes, by relative URLs, so it works under the launch's path.
#[test]
fn the_page_loads_only_what_is_shipped_by_relative_urls() {
    let html = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("web/index.html")).unwrap();
    for wanted in ["href=\"studio.css\"", "src=\"index.js\""] {
        assert!(html.contains(wanted), "{wanted}");
    }
    assert!(!html.contains("http:") && !html.contains("https:") && !html.contains("=\"/"), "an absolute URL in the page");
    let js = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("web/index.js")).unwrap();
    assert!(js.contains("from './studio.js'") && js.contains("fetch('api/session'"));
}

/// No file shipped to a reader says where it was built: the builder's home folder names a person.
#[test]
fn no_shipped_file_holds_a_folder_of_the_machine_that_built_it() {
    fn walk(dir: &Path, bad: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, bad);
                continue;
            }
            let bytes = std::fs::read(&p).unwrap();
            for place in ["/Users/", "/private/tmp/", "/.cargo/", "/.rustup/", "\\Users\\"] {
                if bytes.windows(place.len()).any(|w| w == place.as_bytes()) {
                    bad.push(format!("{} holds {place}", p.display()));
                }
            }
        }
    }
    let mut bad = Vec::new();
    walk(&root().join("assets/insight-studio"), &mut bad);
    assert!(bad.is_empty(), "{bad:#?}");
}
