// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 M15 (§9.4): a published version of an insight goes to another project as one signed file. It is exported from
//! a copy of `examples/PowerInsights`, read back, tampered with, and imported into a new project.

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use cobolt_insight::state::{Action, Actor, State, DEVELOPMENT};
use cobolt_insight::version;
use cobolt_project_tools::insight::{self, PublishOptions};
use cobolt_project_tools::insight_package::{self as package, Package};
use cobolt_project_tools::{insight_convert, insight_draft, FileList, HeadlessHost, ProjectHost, ProjectRoot, ProjectTools};
use serde_json::json;

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights");
const ID: &str = "sales-performance-2026";
const KEY: [u8; 32] = [7; 32];
const ANA: Actor = Actor { who: "ana", when: "2026-12-24T10:00:00Z" };
const RUI: Actor = Actor { who: "rui", when: "2026-12-24T11:00:00Z" };

/// A folder of this test, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("prc-117-m15-{name}-{}", std::process::id()));
        remove(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        remove(&self.0);
    }
}

fn remove(dir: &Path) {
    version::make_writable(dir);
    let _ = std::fs::remove_dir_all(dir);
}

fn copy(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if ["dist", "bin", "debug", "temp", "Knowledge Base", "versions", "state.toml"].contains(&n.as_str()) {
            continue;
        }
        if e.path().is_dir() {
            copy(&e.path(), &dst.join(&n));
        } else {
            std::fs::copy(e.path(), dst.join(&n)).unwrap();
        }
    }
}

/// The example with its insight published twice, and version 2 exported.
fn exported(at: &Folder) -> (ProjectRoot, Vec<u8>) {
    let dir = at.0.join("from");
    copy(Path::new(EXAMPLE), &dir);
    let root = ProjectRoot::open(&dir).unwrap();
    let mut host = HeadlessHost::new(&dir, "test");
    insight::publish(&mut host, &root, ID, &ANA, &PublishOptions::default()).unwrap();
    insight::rename(&mut host, &root, ID, &ANA, "Sales, second edition").unwrap();
    let options = PublishOptions { notes: "Second".into(), ..PublishOptions::default() };
    insight::publish(&mut host, &root, ID, &ANA, &options).unwrap();
    let bytes = package::export(&root, ID, 2, &KEY).unwrap();
    (root, bytes)
}

/// A new Desktop project, with no insight and no Backend.
fn empty_project(at: &Folder) -> (ProjectRoot, HeadlessHost) {
    let dir = at.0.join("to");
    let mut tools = ProjectTools::new(HeadlessHost::new(at.0.join("nothing-here"), "test"));
    tools.call("create_project", &json!({"folder": dir.to_string_lossy(), "name": "Receiver"})).unwrap_or_else(|e| panic!("{e}"));
    (ProjectRoot::open(&dir).unwrap(), HeadlessHost::new(&dir, "test"))
}

fn message<T: std::fmt::Debug>(r: Result<T, insight::InsightError>) -> String {
    r.expect_err("refused").to_string()
}

/// The package's files, changed by `change` and zipped again.
fn altered(bytes: &[u8], change: impl Fn(&mut Vec<(String, Vec<u8>)>)) -> Vec<u8> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut files = Vec::new();
    for i in 0..zip.len() {
        let mut e = zip.by_index(i).unwrap();
        let name = e.name().unwrap().to_string();
        let mut content = Vec::new();
        e.read_to_end(&mut content).unwrap();
        files.push((name, content));
    }
    change(&mut files);
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in files {
        out.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        out.write_all(&content).unwrap();
    }
    out.finish().unwrap().into_inner()
}

fn files_under(base: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if e.path().is_dir() {
            files_under(base, &e.path(), out);
        } else {
            out.push((e.path().strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/"), std::fs::read(e.path()).unwrap()));
        }
    }
    out.sort();
}

/// §13: what a version is made of, as one document to read. JSON and XML say the same.
#[test]
fn a_versions_definition_is_one_json_or_xml_document() {
    use cobolt_project_tools::insight_definition::{file_name, text, Format};
    let at = Folder::new("definition");
    let (root, _) = exported(&at);
    assert_eq!(file_name(ID, 2), "sales-performance-2026-v2.json");
    let doc: serde_json::Value = serde_json::from_str(&text(&root, ID, 2, Format::Json).unwrap()).unwrap();
    assert_eq!((&doc["insight"], &doc["version"]["number"], &doc["version"]["author"], &doc["version"]["notes"]), (&json!(ID), &json!(2), &json!("ana"), &json!("Second")));
    let own = std::fs::read_to_string(at.0.join(format!("from/insights/{ID}/versions/v0002/insight.cins"))).unwrap();
    assert_eq!(doc["definition"], serde_json::from_str::<serde_json::Value>(&own).unwrap(), "the version's own definition, whole");
    assert!(doc["model"].is_object() && doc["datasources"].as_object().is_some_and(|d| !d.is_empty()), "{doc:#}");
    let folder = at.0.to_string_lossy().into_owned();
    let xml = text(&root, ID, 2, Format::Xml).unwrap();
    assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<insight-definition type=\"group\">\n") && xml.ends_with("</insight-definition>\n"), "{xml}");
    assert!(xml.contains(&format!("\n  <insight>{ID}</insight>\n")) && xml.contains("\n    <number type=\"number\">2</number>\n"), "{xml}");
    for (what, said) in [("JSON", doc.to_string()), ("XML", xml)] {
        assert!(!said.contains(&folder) && !said.contains("PROGRAM-ID"), "{what}: no path of this computer, no program");
    }
    assert!(message(text(&root, ID, 9, Format::Json)).contains('9'));
    // A version somebody changed is not what was published.
    let file = at.0.join(format!("from/insights/{ID}/versions/v0002/model.csem"));
    version::make_writable(file.parent().unwrap());
    std::fs::write(&file, "changed").unwrap();
    message(text(&root, ID, 2, Format::Json));
}

#[test]
fn a_version_goes_to_another_project_as_it_was_published() {
    let at = Folder::new("import");
    let (from, bytes) = exported(&at);
    assert_eq!(package::file_name(ID, 2), "sales-performance-2026-v2.cinsx");
    let read: Package = package::read(&bytes).unwrap();
    assert_eq!((read.insight.as_str(), read.name.as_str(), read.info.number, read.info.notes.as_str()), (ID, "Sales, second edition", 2, "Second"));
    assert_eq!(read.signer, package::fingerprint_of(&KEY));
    assert_eq!(read.signer.len(), 24, "five groups of four: {}", read.signer);

    let (to, mut host) = empty_project(&at);
    let done = package::import(&mut host, &to, &read, &RUI).unwrap();
    println!("notes: {:#?}\nwritten: {:#?}", done.notes, done.outcome.written);

    // The version, byte for byte and read-only, with its number; the draft is its definition.
    let folder = |root: &ProjectRoot| root.dir().join("insights").join(ID);
    let (mut sent, mut got) = (Vec::new(), Vec::new());
    files_under(&folder(&from).join("versions/v0002"), &folder(&from).join("versions/v0002"), &mut sent);
    files_under(&folder(&to).join("versions/v0002"), &folder(&to).join("versions/v0002"), &mut got);
    assert!(sent == got && sent.len() > 10, "{} files sent, {} installed", sent.len(), got.len());
    assert!(std::fs::metadata(folder(&to).join("versions/v0002/insight.cins")).unwrap().permissions().readonly());
    assert_eq!(std::fs::read_dir(folder(&to).join("versions")).unwrap().count(), 1, "version 1 stayed where it was");
    let state = insight::read_state(&to, ID).unwrap().unwrap();
    assert_eq!((state.state, state.last_version, state.live.get(DEVELOPMENT), state.owner.as_str()), (State::Published, 2, Some(&2), "rui"));
    assert_eq!(state.history.len(), 1);
    assert_eq!(state.history[0].action, Action::Import);
    assert!(state.history[0].reason.as_deref().unwrap().contains(&read.signer));

    // What it reads joined the project, which gained the Backend an insight needs.
    let view = cobolt_compiler::project_manifest_view(to.manifest()).unwrap();
    assert_eq!(view.insights, [format!("insights/{ID}/insight.cins")]);
    assert!(!view.datasources.is_empty());
    for r in view.datasources.iter().chain(&view.models).chain(&view.flows).chain(&view.references) {
        assert!(to.dir().join(r).is_file(), "{r}");
    }
    assert!(to.dir().join("backend/exports.toml").is_file());
    // The files its sources read stay with the sender, and the receiver is told.
    assert!(done.notes.iter().any(|n| n.contains("data/targets-2026.csv")), "{:?}", done.notes);
    assert!(done.notes.last().unwrap().contains("at the next build"), "{:?}", done.notes);

    // With those files in place it is an insight like any other: the next version is 3.
    for rel in ["indexed/custmast.cidx", "data/tickets-2026.csv", "data/targets-2026.csv"] {
        let p = to.dir().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::copy(from.dir().join(rel), p).unwrap();
    }
    insight::rename(&mut host, &to, ID, &RUI, "Ours").unwrap();
    let next = insight::publish(&mut host, &to, ID, &RUI, &PublishOptions::default()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(next.version, Some(3));

    // A second import is refused, and changes nothing.
    let why = message(package::import(&mut host, &to, &read, &RUI));
    assert!(why.contains("already has the insight"), "{why}");
    assert_eq!(insight::read_state(&to, ID).unwrap().unwrap().last_version, 3);
}

/// A version freezes every query and data source of its project; only what the insight reads is brought.
#[test]
fn only_what_the_insight_reads_is_brought() {
    let at = Folder::new("queries");
    let dir = at.0.join("from");
    copy(Path::new(EXAMPLE), &dir);
    let from = ProjectRoot::open(&dir).unwrap();
    let mut host = HeadlessHost::new(&dir, "test");
    let mut history = insight_draft::History::default();
    insight_convert::to_queries(&mut host, &from, ID, &ANA, &mut history).unwrap();
    // A data source and a query on it that this insight has nothing to do with.
    let other = std::fs::read_to_string(dir.join("insights/datasources/TARGETS.cdsrc")).unwrap();
    let other = other.replace("\"TARGETS\"", "\"PAYROLL\"").replace("name = \"targets\"", "name = \"payroll\"");
    std::fs::write(dir.join("insights/datasources/PAYROLL.cdsrc"), other).unwrap();
    host.record("insights/datasources/PAYROLL.cdsrc", FileList::Datasources).unwrap();
    insight::publish(&mut host, &from, ID, &ANA, &PublishOptions::default()).unwrap_or_else(|e| panic!("{e}"));
    assert!(dir.join(format!("insights/{ID}/versions/v0001/datasources/PAYROLL.cdsrc")).is_file(), "the version freezes it");

    let (to, mut host) = empty_project(&at);
    let read = package::read(&package::export(&from, ID, 1, &KEY).unwrap()).unwrap();
    package::import(&mut host, &to, &read, &RUI).unwrap();
    let view = cobolt_compiler::project_manifest_view(to.manifest()).unwrap();
    assert!(!view.flows.is_empty() && view.models.is_empty(), "queries {:?}, models {:?}", view.flows, view.models);
    assert!(!view.datasources.is_empty() && !view.datasources.iter().any(|d| d.contains("PAYROLL")), "{:?}", view.datasources);
    assert!(!to.dir().join("insights/datasources/PAYROLL.cdsrc").exists());
}

/// A file of the project that differs from the package's is the project's: it is kept, and said.
#[test]
fn a_file_the_project_has_is_kept() {
    let at = Folder::new("kept");
    let (_, bytes) = exported(&at);
    let (to, mut host) = empty_project(&at);
    let mine = to.dir().join("insights/datasources/TARGETS.cdsrc");
    std::fs::create_dir_all(mine.parent().unwrap()).unwrap();
    let text = std::fs::read_to_string(Path::new(EXAMPLE).join("insights/datasources/TARGETS.cdsrc")).unwrap() + "\n# mine\n";
    std::fs::write(&mine, &text).unwrap();
    let done = package::import(&mut host, &to, &package::read(&bytes).unwrap(), &RUI).unwrap();
    assert_eq!(std::fs::read_to_string(&mine).unwrap(), text);
    assert!(done.notes.iter().any(|n| n.contains("TARGETS.cdsrc is already in the project and differs")), "{:?}", done.notes);
    assert!(!done.outcome.written.iter().any(|w| w.ends_with("TARGETS.cdsrc")));
}

/// Whatever is changed in a package, it is refused before anything is written.
#[test]
fn a_changed_package_is_refused() {
    let at = Folder::new("changed");
    let (_, bytes) = exported(&at);
    let set = |name: &'static str, content: &'static [u8]| {
        move |files: &mut Vec<(String, Vec<u8>)>| {
            files.iter_mut().find(|(n, _)| n == name).unwrap_or_else(|| panic!("{name}")).1 = content.to_vec();
        }
    };
    let why = |b: Vec<u8>| message(package::read(&b));
    assert!(why(altered(&bytes, set("version/insight.cins", b"{}"))).contains("insight.cins was modified"));
    assert!(why(altered(&bytes, set("version/SHA256SUMS", b""))).contains("changed after it was signed"));
    assert!(why(altered(&bytes, set("SIGNATURE", &[b'0'; 128]))).contains("changed after it was signed"));
    assert!(why(altered(&bytes, |f| f.retain(|(n, _)| n != "SIGNATURE"))).contains("not signed"));
    assert!(why(altered(&bytes, |f| f.push(("version/more.txt".into(), b"x".to_vec())))).contains("more.txt was added"));
    assert!(why(altered(&bytes, |f| f.push(("../out.txt".into(), b"x".to_vec())))).contains("does not belong"));
    // The signer's name cannot be swapped for another's, nor the version's number changed.
    let manifest = |from: String, to: String| {
        altered(&bytes, move |f| {
            let m = &mut f.iter_mut().find(|(n, _)| n == "package.toml").unwrap().1;
            let text = String::from_utf8(m.clone()).unwrap();
            assert!(text.contains(&from), "{text}");
            *m = text.replace(&from, &to).into_bytes();
        })
    };
    assert!(why(manifest("version = 2".into(), "version = 9".into())).contains("changed after it was signed"));
    assert!(why(manifest("format = 1".into(), "format = 2".into())).contains("Update PowerRustCOBOL AI"));
    assert!(why(b"not a zip".to_vec()).contains("not an insight package"));
}

/// The key is made once, for this person only, and a damaged one is never replaced.
#[test]
fn the_signing_key_is_made_once() {
    let at = Folder::new("key");
    let folder = at.0.join("settings");
    let key = package::signing_key(&folder).unwrap();
    assert_eq!(package::signing_key(&folder).unwrap(), key);
    let file = std::fs::read_dir(&folder).unwrap().flatten().next().unwrap().path();
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&file).unwrap().permissions()) & 0o777, 0o600);
    std::fs::write(&file, "damaged").unwrap();
    assert!(message(package::signing_key(&folder)).contains("does not hold a signing key"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "damaged");
}
