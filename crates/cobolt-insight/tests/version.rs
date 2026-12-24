// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Versions (spec 117 T7; R6, R7, R8, A6, A8), on real folders under the system's temp folder.

use std::path::{Path, PathBuf};

use cobolt_insight::state::{Actor, StateFile, DEVELOPMENT};
use cobolt_insight::version::{folder_name, install_snapshot, publish_snapshot, sha256_hex, sha256sums, verify, make_writable, VersionError, VersionInfo};

const INSIGHT: &str = include_str!("fixtures/sales-performance-2026.cins");
const MODEL: &str = include_str!("fixtures/sales.csem");
const LEDGER: &str = include_str!("fixtures/LEDGER-PG.cdsrc");
const ANA: Actor = Actor { who: "ana", when: "2026-12-09T15:00:00Z" };

/// A project folder with one insight's draft, its model and a data source, removed on drop.
struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Project {
        let root = std::env::temp_dir().join(format!("cobolt-insight-t7-{name}-{}", std::process::id()));
        if root.exists() {
            make_writable(&root);
            std::fs::remove_dir_all(&root).unwrap();
        }
        let p = Project(root);
        p.write("insights/sales-performance-2026/insight.cins", INSIGHT);
        p.write("insights/models/sales.csem", MODEL);
        p.write("insights/datasources/LEDGER-PG.cdsrc", LEDGER);
        p
    }
    fn path(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }
    fn write(&self, rel: &str, text: &str) {
        let p = self.path(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    fn read(&self, rel: &str) -> Vec<u8> {
        std::fs::read(self.path(rel)).unwrap()
    }
    fn versions(&self) -> PathBuf {
        self.path("insights/sales-performance-2026/versions")
    }

    /// What Publish freezes (§9.2), with a stand-in bundle and backend; the real ones are T25's
    /// and M3's.
    fn publish(&self, number: u32) -> PathBuf {
        let draft = self.read("insights/sales-performance-2026/insight.cins");
        let info = VersionInfo {
            format: 1,
            insight: "sales-performance-2026".into(),
            number,
            label: format!("v{number}"),
            notes: String::new(),
            author: "ana".into(),
            time: ANA.when.into(),
            draft_hash: format!("sha256:{}", sha256_hex(&draft)),
            player: "2.1.0".into(),
            contract: 1,
        };
        let files = vec![
            ("insight.cins".to_string(), draft.clone()),
            ("model.csem".to_string(), self.read("insights/models/sales.csem")),
            ("datasources/LEDGER-PG.cdsrc".to_string(), self.read("insights/datasources/LEDGER-PG.cdsrc")),
            ("backend/INSIGHT-SERVICE.cbl".to_string(), b"      * generated\n".to_vec()),
            ("bundle/insight.json".to_string(), draft),
            ("bundle/index.html".to_string(), b"<!doctype html>\n".to_vec()),
        ];
        publish_snapshot(&self.versions(), &info, &files).unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        make_writable(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Every file under `dir` with its bytes, for before/after comparisons.
fn tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(root: &Path, d: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(root, &p, out)
            } else {
                out.push((p.strip_prefix(root).unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

#[test]
fn version_editing_the_draft_and_its_sources_changes_no_published_version() {
    let p = Project::new("a6");
    let v1 = p.publish(1);
    assert_eq!(v1.file_name().unwrap(), "v0001");
    let before = tree(&v1);
    assert_eq!(before.len(), 8, "six files, version.toml and SHA256SUMS");

    // After publishing: the draft, the model and the data source all change.
    p.write("insights/sales-performance-2026/insight.cins", &INSIGHT.replace("Sales performance 2026", "Sales 2026 (draft)"));
    p.write("insights/models/sales.csem", &MODEL.replace("label    = \"Revenue\"", "label    = \"Net revenue\""));
    p.write("insights/datasources/LEDGER-PG.cdsrc", &LEDGER.replace("public.ledger", "public.ledger_v2"));
    assert_eq!(tree(&v1), before, "v1 is untouched by edits to the draft, the model and the sources (A6)");
    assert_eq!(verify(&v1).unwrap().number, 1);

    let v2 = p.publish(2);
    assert_eq!(tree(&v1), before, "publishing v2 leaves v1 as it was");
    let v2_insight = std::fs::read_to_string(v2.join("insight.cins")).unwrap();
    assert!(v2_insight.contains("Sales 2026 (draft)"));
    assert!(std::fs::read_to_string(v2.join("datasources/LEDGER-PG.cdsrc")).unwrap().contains("public.ledger_v2"));
    let info = verify(&v2).unwrap();
    assert_eq!((info.number, info.label.as_str()), (2, "v2"));
    assert_ne!(info.draft_hash, verify(&v1).unwrap().draft_hash);
}

#[test]
fn version_one_changed_byte_is_refused_with_the_file_named() {
    let p = Project::new("a8");
    let v1 = p.publish(1);
    make_writable(&v1);

    let file = v1.join("bundle/insight.json");
    let mut bytes = std::fs::read(&file).unwrap();
    bytes[100] ^= 0x01;
    std::fs::write(&file, &bytes).unwrap();
    let e = verify(&v1).unwrap_err();
    assert!(matches!(&e, VersionError::Changed(f) if f == "bundle/insight.json"), "{e}");
    assert_eq!(e.to_string(), "bundle/insight.json was modified after the version was published; this version will not deploy or load");
    bytes[100] ^= 0x01;
    std::fs::write(&file, &bytes).unwrap();
    assert!(verify(&v1).is_ok(), "the original bytes verify again");

    std::fs::remove_file(v1.join("model.csem")).unwrap();
    assert!(matches!(verify(&v1).unwrap_err(), VersionError::Missing(f) if f == "model.csem"));
    std::fs::write(v1.join("model.csem"), MODEL).unwrap();

    std::fs::write(v1.join("bundle/extra.js"), "alert(1)").unwrap();
    assert!(matches!(verify(&v1).unwrap_err(), VersionError::NotListed(f) if f == "bundle/extra.js"));
    std::fs::remove_file(v1.join("bundle/extra.js")).unwrap();

    std::fs::write(v1.join("SHA256SUMS"), "not a list\n").unwrap();
    assert!(matches!(verify(&v1).unwrap_err(), VersionError::BadSums(_)));
}

#[test]
fn version_files_are_read_only_and_a_number_is_never_reused() {
    let p = Project::new("ro");
    let v1 = p.publish(1);
    for (rel, _) in tree(&v1) {
        let meta = std::fs::metadata(v1.join(&rel)).unwrap();
        assert!(meta.permissions().readonly(), "{rel} must be read-only");
    }
    assert!(std::fs::write(v1.join("insight.cins"), "{}").is_err(), "writing into a version fails");
    let info = verify(&v1).unwrap();
    let again = publish_snapshot(&p.versions(), &info, &[("insight.cins".into(), b"{}".to_vec())]);
    assert!(matches!(again, Err(VersionError::Exists(_))));
    // A path that would leave the folder, or replace the version's own files, is refused.
    for bad in ["../x", "/etc/x", "a//b", "version.toml", "SHA256SUMS", "a\\b"] {
        let r = publish_snapshot(&p.versions(), &VersionInfo { number: 9, ..info.clone() }, &[(bad.into(), vec![])]);
        assert!(matches!(r, Err(VersionError::BadPath(_))), "{bad}");
    }
    assert!(!p.versions().join(folder_name(9)).exists());
}

#[test]
fn version_restore_moves_the_live_pointer_and_changes_state_toml_only() {
    let p = Project::new("restore");
    let state = StateFile::create("sales-performance-2026", &ANA).edit(&ANA).unwrap().publish(&ANA, None).unwrap();
    p.publish(state.last_version);
    let state = state.edit(&ANA).unwrap().publish(&ANA, None).unwrap();
    p.publish(state.last_version);
    let state_path = "insights/sales-performance-2026/state.toml";
    p.write(state_path, &state.to_toml());

    let versions_before = tree(&p.versions());
    let draft_before = p.read("insights/sales-performance-2026/insight.cins");
    let restored = state.restore_live(&ANA, DEVELOPMENT, 1, Some("rollback")).unwrap();
    p.write(state_path, &restored.to_toml());

    assert_eq!(tree(&p.versions()), versions_before, "no version folder changes");
    assert_eq!(p.read("insights/sales-performance-2026/insight.cins"), draft_before, "the draft is untouched");
    let read = StateFile::from_toml(&String::from_utf8(p.read(state_path)).unwrap()).unwrap();
    assert!(!read.edited);
    assert_eq!((read.file.live[DEVELOPMENT], read.file.last_version), (1, 2));
}

#[test]
fn version_sha256sums_is_sorted_in_the_release_format() {
    let files = vec![("b.txt".to_string(), b"abc".to_vec()), ("a/z.txt".to_string(), Vec::new())];
    assert_eq!(
        sha256sums(&files),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  a/z.txt\n\
         ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  b.txt\n"
    );
}

/// A version installed from memory (M15) is the published one byte for byte, keeps its number and is read-only; one that
/// was changed, or that names a file outside its folder, is refused before anything is written.
#[test]
fn version_a_version_installs_elsewhere_as_it_was_published() {
    let p = Project::new("install");
    let from = p.publish(3);
    let mut files = std::collections::BTreeMap::new();
    for line in std::fs::read_to_string(from.join("SHA256SUMS")).unwrap().lines() {
        let path = line.split_once("  ").unwrap().1;
        files.insert(path.to_string(), std::fs::read(from.join(path)).unwrap());
    }
    files.insert("SHA256SUMS".to_string(), std::fs::read(from.join("SHA256SUMS")).unwrap());

    let there = p.path("elsewhere/versions");
    let to = install_snapshot(&there, &files).unwrap();
    assert_eq!(to, there.join(folder_name(3)));
    assert_eq!(verify(&to).unwrap(), verify(&from).unwrap());
    for (path, bytes) in &files {
        assert_eq!(&std::fs::read(to.join(path)).unwrap(), bytes, "{path}");
        assert!(std::fs::metadata(to.join(path)).unwrap().permissions().readonly(), "{path}");
    }
    assert!(matches!(install_snapshot(&there, &files), Err(VersionError::Exists(_))), "a number is never reused");

    let elsewhere = p.path("refused/versions");
    let mut changed = files.clone();
    changed.insert("model.csem".into(), b"format = 1\n".to_vec());
    assert!(matches!(install_snapshot(&elsewhere, &changed), Err(VersionError::Changed(f)) if f == "model.csem"));
    let mut more = files.clone();
    more.insert("extra.txt".into(), Vec::new());
    assert!(matches!(install_snapshot(&elsewhere, &more), Err(VersionError::NotListed(f)) if f == "extra.txt"));
    for bad in ["../out.txt", "/out.txt", "C:out.txt", "a\\..\\out.txt"] {
        let mut out = files.clone();
        out.insert(bad.into(), b"x".to_vec());
        let sums = format!("{}{}  {bad}\n", String::from_utf8_lossy(&files["SHA256SUMS"]), sha256_hex(b"x"));
        out.insert("SHA256SUMS".into(), sums.into_bytes());
        assert!(matches!(install_snapshot(&elsewhere, &out), Err(VersionError::BadSums(_))), "{bad}");
    }
    assert!(!elsewhere.exists(), "nothing was written");
}
