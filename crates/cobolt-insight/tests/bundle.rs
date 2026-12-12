// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T40 (A20): a host reads a version's bundle verified, into memory, or is told why not.

use std::path::{Path, PathBuf};

use cobolt_insight::bundle::{read, BundleError};
use cobolt_insight::version::{make_writable, publish_snapshot, sha256_hex, VersionInfo, VERSION_FORMAT};
use serde_json::json;

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        make_writable(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn info() -> VersionInfo {
    VersionInfo {
        format: VERSION_FORMAT,
        insight: "sales".into(),
        number: 1,
        label: "v1".into(),
        notes: String::new(),
        author: "test".into(),
        time: "2026-12-12T00:00:00Z".into(),
        draft_hash: "sha256:0".into(),
        player: "1.0.0".into(),
        contract: 3,
    }
}

/// The bundle's files, with a manifest of their hashes naming `document` and `contract`.
fn bundle(document: u32, contract: u32) -> Vec<(String, Vec<u8>)> {
    let files: Vec<(&str, &[u8])> = vec![("index.html", b"<!doctype html>"), ("insight.json", b"{}"), ("insight.wasm", b"\0asm")];
    let hashes: serde_json::Map<String, serde_json::Value> = files.iter().map(|(p, b)| (p.to_string(), json!(sha256_hex(b)))).collect();
    let manifest = json!({ "format": 1, "document": document, "contract": contract, "files": hashes });
    let mut out: Vec<(String, Vec<u8>)> = files.into_iter().map(|(p, b)| (format!("bundle/{p}"), b.to_vec())).collect();
    out.push(("bundle/manifest.json".into(), manifest.to_string().into_bytes()));
    out
}

fn publish(tag: &str, files: &[(String, Vec<u8>)]) -> (Dir, PathBuf) {
    let root = std::env::temp_dir().join(format!("prc-insight-bundle-{tag}-{}", std::process::id()));
    if root.exists() {
        make_writable(&root);
        std::fs::remove_dir_all(&root).unwrap();
    }
    let mut all = vec![("insight.cins".to_string(), b"{}".to_vec())];
    all.extend(files.iter().cloned());
    let dir = publish_snapshot(&root, &info(), &all).unwrap();
    (Dir(root), dir)
}

#[test]
fn a_published_bundle_is_read_into_memory_verified() {
    let (_keep, dir) = publish("ok", &bundle(2, 3));
    let b = read(&dir).unwrap();
    assert_eq!(b.files.keys().map(String::as_str).collect::<Vec<_>>(), ["index.html", "insight.json", "insight.wasm", "manifest.json"]);
    assert_eq!(b.file("insight.wasm"), Some(&b"\0asm"[..]));
    assert_eq!(b.info.number, 1);
}

#[test]
fn a_changed_missing_or_older_bundle_is_refused_with_its_reason() {
    // Changed after it was published: the version's own sums catch it, naming the file.
    let (_keep, dir) = publish("changed", &bundle(2, 3));
    let f = dir.join("bundle/index.html");
    make_writable(&dir);
    std::fs::write(&f, b"<script>steal()</script>").unwrap();
    let e = read(&dir).unwrap_err();
    assert!(matches!(e, BundleError::Version(_)) && e.to_string().contains("bundle/index.html"), "{e}");

    // A file planted beside it.
    let (_keep2, dir) = publish("planted", &bundle(2, 3));
    make_writable(&dir);
    std::fs::write(dir.join("bundle/evil.js"), b"x").unwrap();
    let e = read(&dir).unwrap_err();
    assert!(e.to_string().contains("bundle/evil.js"), "{e}");

    // No bundle: a version holding its definition only.
    let (_keep3, dir) = publish("none", &[]);
    assert_eq!(read(&dir).unwrap_err(), BundleError::NoBundle);
    assert_eq!(BundleError::NoBundle.to_string(), "the version has no bundle: publish the insight again");

    // A bundle whose manifest does not match its files, though the version's sums do.
    let mut lying = bundle(2, 3);
    lying[0].1 = b"<!doctype html><p>other".to_vec();
    let (_keep4, dir) = publish("lying", &lying);
    let e = read(&dir).unwrap_err();
    assert_eq!(e, BundleError::Mismatch("file index.html does not match its manifest".into()), "{e}");

    // Published for the page that built statements (format 1, contract 2).
    let (_keep5, dir) = publish("older", &bundle(1, 2));
    let e = read(&dir).unwrap_err();
    assert_eq!(e, BundleError::Older { document: 1, contract: 2 });
    assert!(e.to_string().ends_with("publish the insight again"), "{e}");
}

#[test]
fn nothing_outside_the_version_folder_is_read() {
    let (_keep, dir) = publish("scope", &bundle(2, 3));
    let b = read(&dir).unwrap();
    assert!(b.files.keys().all(|p| !p.contains("..") && !Path::new(p).is_absolute()));
    assert!(!b.files.contains_key("SHA256SUMS") && !b.files.contains_key("version.toml"));
}
