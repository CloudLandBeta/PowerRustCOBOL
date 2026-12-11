// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T33: the draft API — a patch changes the draft only, refused for a version (R8) and for an
//! Archived or Removed insight (T6), applied whole or not at all, with undo and redo; and New Insight.

use std::path::{Path, PathBuf};

use cobolt_insight::state::{rules, Actor, State, DEVELOPMENT};
use cobolt_insight::version;
use cobolt_project_tools::insight::{self, InsightError, PublishOptions};
use cobolt_project_tools::insight_draft::{self as draft, History, Target, VERSION_READ_ONLY};
use cobolt_project_tools::{HeadlessHost, ProjectRoot};
use serde_json::json;

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights");
const ID: &str = "sales-performance-2026";

fn project(name: &str) -> (PathBuf, ProjectRoot, HeadlessHost) {
    fn copy(src: &Path, dst: &Path) {
        std::fs::create_dir_all(dst).unwrap();
        for e in std::fs::read_dir(src).unwrap().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if ["dist", "bin", "debug", "temp", "Knowledge Base", "versions", "state.toml"].contains(&n.as_str()) {
                continue;
            }
            let to = dst.join(&n);
            if e.path().is_dir() {
                copy(&e.path(), &to);
            } else {
                std::fs::copy(e.path(), to).unwrap();
            }
        }
    }
    let dir = std::env::temp_dir().join(format!("prc-117-t33-{name}-{}", std::process::id()));
    if dir.exists() {
        version::make_writable(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
    }
    copy(Path::new(EXAMPLE), &dir);
    let root = ProjectRoot::open(&dir).unwrap();
    let host = HeadlessHost::new(&dir, "test");
    (dir, root, host)
}

fn clean(dir: &Path) {
    version::make_writable(dir);
    let _ = std::fs::remove_dir_all(dir);
}

fn draft_text(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("insights").join(ID).join("insight.cins")).unwrap()
}

fn refused<T: std::fmt::Debug>(r: Result<T, InsightError>, rule: &str) {
    match r {
        Err(InsightError::Refused(r)) => assert_eq!(r.rule, rule, "{r}"),
        other => panic!("expected the refusal “{rule}”, got {other:?}"),
    }
}

fn rename_patch(name: &str) -> serde_json::Value {
    json!([{"op": "test", "path": "/id", "value": ID}, {"op": "replace", "path": "/name", "value": name}])
}

/// T33's Verify: a patch to the draft, a patch to a version (refused), a patch to an Archived insight
/// (refused); and the rest of the contract.
#[test]
fn a_patch_changes_the_draft_only_and_can_be_undone() {
    let (dir, root, mut host) = project("patch");
    let ana = Actor { who: "ana", when: "2026-12-10T10:00:00Z" };
    let mut history = History::default();
    let original = draft_text(&dir);

    // Opened: the draft, changeable, with what validate finds (the example is valid).
    let opened = draft::open(&root, ID, Target::Draft).unwrap();
    assert_eq!(opened.read_only, None);
    assert_eq!(opened.insight["id"], ID);
    assert!(opened.errors.is_empty(), "{:?}", opened.errors);

    // A patch to the draft: written in canonical form, the insight becomes Edited, and undo counts it.
    let c = draft::apply_patch(&mut host, &root, ID, &ana, Target::Draft, &rename_patch("Sales 2026 (draft)"), &mut history).unwrap();
    assert!(c.changed);
    assert_eq!(c.opened.insight["name"], "Sales 2026 (draft)");
    assert_eq!(c.opened.state, State::Edited);
    assert_eq!((c.undo, c.redo), (1, 0));
    assert!(c.written.iter().any(|w| w.ends_with("insight.cins")) && c.written.iter().any(|w| w.ends_with("state.toml")), "{:?}", c.written);
    assert!(draft_text(&dir).contains("\"name\": \"Sales 2026 (draft)\""));

    // The same patch again changes nothing and records nothing.
    let same = draft::apply_patch(&mut host, &root, ID, &ana, Target::Draft, &rename_patch("Sales 2026 (draft)"), &mut history).unwrap();
    assert!(!same.changed);
    assert_eq!(same.undo, 1);

    // Whole or not at all: a failing operation after a good one leaves the draft as it was.
    let before = draft_text(&dir);
    let bad = json!([{"op": "replace", "path": "/name", "value": "X"}, {"op": "remove", "path": "/pages/9"}]);
    match draft::apply_patch(&mut host, &root, ID, &ana, Target::Draft, &bad, &mut history) {
        Err(InsightError::Invalid(p)) => assert!(p[0].starts_with("patch[1] (remove /pages/9)"), "{p:?}"),
        other => panic!("{other:?}"),
    }
    // Not an insight once applied: an unknown member, no pages, another id.
    for (patch, says) in [
        (json!([{"op": "add", "path": "/colour", "value": "red"}]), "colour"),
        (json!([{"op": "replace", "path": "/pages", "value": []}]), "at least one page"),
        (json!([{"op": "replace", "path": "/id", "value": "other"}]), "cannot be changed"),
    ] {
        match draft::apply_patch(&mut host, &root, ID, &ana, Target::Draft, &patch, &mut history) {
            Err(InsightError::Invalid(p)) => assert!(p[0].contains(says), "{p:?}"),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(draft_text(&dir), before, "a refused patch writes nothing");

    // An unfinished draft is kept, and validate says what is wrong with it.
    let slot = json!([{"op": "replace", "path": "/pages/0/visuals/0/measure", "value": "nps"}]);
    let c = draft::apply_patch(&mut host, &root, ID, &ana, Target::Draft, &slot, &mut history).unwrap();
    assert!(c.opened.errors.iter().any(|e| e.contains("pages[0].visuals[0].measure") && e.contains("nps")), "{:?}", c.opened.errors);
    assert_eq!((c.undo, c.redo), (2, 0));

    // Undo twice: back to the original bytes; redo once.
    draft::undo(&mut host, &root, ID, &ana, &mut history).unwrap();
    let c = draft::undo(&mut host, &root, ID, &ana, &mut history).unwrap();
    assert_eq!((c.undo, c.redo), (0, 2));
    assert_eq!(draft_text(&dir), original);
    assert!(draft::undo(&mut host, &root, ID, &ana, &mut history).is_err(), "nothing to undo");
    let c = draft::redo(&mut host, &root, ID, &ana, &mut history).unwrap();
    assert_eq!(c.opened.insight["name"], "Sales 2026 (draft)");
    assert_eq!((c.undo, c.redo), (1, 1));

    // A change made elsewhere is kept: undo refuses and the history is cleared.
    let p = dir.join("insights").join(ID).join("insight.cins");
    std::fs::write(&p, draft_text(&dir).replace("Sales 2026 (draft)", "Edited by hand")).unwrap();
    let e = draft::undo(&mut host, &root, ID, &ana, &mut history).unwrap_err();
    assert!(e.to_string().contains("changed outside the Studio"), "{e}");
    assert_eq!(history.counts(ID), (0, 0));
    assert!(draft_text(&dir).contains("Edited by hand"));
    std::fs::write(&p, &original).unwrap();

    // A version is read-only (R8).
    let out = insight::publish(&mut host, &root, ID, &ana, &PublishOptions::default()).unwrap();
    let v = *out.state.live.get(DEVELOPMENT).unwrap();
    let opened = draft::open(&root, ID, Target::Version(v)).unwrap();
    assert_eq!(opened.read_only, Some(VERSION_READ_ONLY));
    assert_eq!(opened.insight["id"], ID);
    let version_file = dir.join("insights").join(ID).join("versions").join(version::folder_name(v)).join("insight.cins");
    let kept = std::fs::read(&version_file).unwrap();
    refused(draft::apply_patch(&mut host, &root, ID, &ana, Target::Version(v), &rename_patch("No"), &mut history), VERSION_READ_ONLY);
    assert_eq!(std::fs::read(&version_file).unwrap(), kept);

    // Editing a Published draft does not touch what is served (R6): the live pointer stays.
    let c = draft::apply_patch(&mut host, &root, ID, &ana, Target::Draft, &rename_patch("Next"), &mut history).unwrap();
    assert_eq!(c.opened.state, State::Edited);
    assert_eq!(insight::read_state(&root, ID).unwrap().unwrap().live.get(DEVELOPMENT), Some(&v));
    assert_eq!(std::fs::read(&version_file).unwrap(), kept);

    // Archived: the draft is read-only (T6's rule), for patches and for undo.
    insight::archive(&root, ID, &ana, None).unwrap();
    assert_eq!(draft::open(&root, ID, Target::Draft).unwrap().read_only, Some(rules::EDIT_READ_ONLY));
    let before = draft_text(&dir);
    refused(draft::apply_patch(&mut host, &root, ID, &ana, Target::Draft, &rename_patch("No"), &mut history), rules::EDIT_READ_ONLY);
    refused(draft::undo(&mut host, &root, ID, &ana, &mut history), rules::EDIT_READ_ONLY);
    assert_eq!(draft_text(&dir), before);

    // Removed: hidden, refused too.
    insight::remove(&root, ID, &ana, None).unwrap();
    refused(draft::apply_patch(&mut host, &root, ID, &ana, Target::Draft, &rename_patch("No"), &mut history), rules::REMOVED_HIDDEN);
    clean(&dir);
}

/// New Insight (blank): a Created insight on the first model with one empty page, listed in the project.
#[test]
fn new_insight_makes_a_blank_listed_draft() {
    let (dir, root, mut host) = project("new");
    let id = draft::create(&mut host, &root, "Sales performance 2026", "Page 1").unwrap();
    assert_eq!(id, "sales-performance-2026-2", "the example's id is taken");
    let opened = draft::open(&root, &id, Target::Draft).unwrap();
    assert_eq!(opened.state, State::Created);
    assert_eq!(opened.insight["name"], "Sales performance 2026");
    assert_eq!(opened.insight["model"], "insights/models/sales.csem");
    assert_eq!(opened.insight["pages"], json!([{"id": "page-1", "name": "Page 1", "visuals": []}]));
    assert!(opened.errors.is_empty(), "a blank insight is valid: {:?}", opened.errors);
    assert!(insight::read_state(&root, &id).unwrap().is_none(), "no record until someone acts on it");
    let manifest = std::fs::read_to_string(root.manifest()).unwrap();
    assert!(manifest.contains("insights/sales-performance-2026-2/insight.cins"), "{manifest}");
    assert!(draft::create(&mut host, &root, "   ", "Page 1").is_err());

    // A project with no model cannot have an insight yet, and says what to do.
    let text = manifest.replace("models = [\"insights/models/sales.csem\"]", "models = []");
    std::fs::write(root.manifest(), text).unwrap();
    let e = draft::create(&mut host, &root, "Another", "Page 1").unwrap_err();
    assert!(e.to_string().contains("semantic model"), "{e}");
    assert!(!dir.join("insights/another").exists());

    // New Model (divergence 23) makes one from the project's data sources; then the insight can be made.
    let rel = cobolt_project_tools::insight_model::create(&mut host, &root, "Sales").unwrap();
    assert_eq!(rel, "insights/models/sales-2.csem", "sales.csem is still on disk");
    let manifest = std::fs::read_to_string(root.manifest()).unwrap();
    assert!(manifest.contains("insights/models/sales-2.csem"), "listed: {manifest}");
    let model = cobolt_insight::model::semantic::SemanticModel::from_toml(&std::fs::read_to_string(dir.join(&rel)).unwrap()).unwrap();
    assert_eq!(model.name, "sales-2");
    // Every source's default query resolves against it: each of its fields is one of the model's.
    let view = cobolt_compiler::project_manifest_view(root.manifest()).unwrap();
    let sources: Vec<_> = view
        .datasources
        .iter()
        .map(|r| cobolt_insight::model::datasource::DataSource::from_toml(&std::fs::read_to_string(dir.join(r)).unwrap()).unwrap())
        .collect();
    let catalog = cobolt_insight::fields::Catalog::new(&sources, Some(&model)).unwrap();
    for ds in &sources {
        let q = cobolt_insight::sql::parse(&cobolt_insight::fields::default_query_text(ds), ds.lang().into()).unwrap();
        let fields = cobolt_insight::fields::resolve(&q, &catalog).unwrap_or_else(|e| panic!("{}: {}", ds.name, e.message));
        assert!(!fields.is_empty(), "{}", ds.name);
    }
    let id = draft::create(&mut host, &root, "Another", "Page 1").unwrap();
    assert_eq!(draft::open(&root, &id, Target::Draft).unwrap().insight["model"], "insights/models/sales-2.csem");

    // With no data source there is nothing to name, and it says so.
    let text = std::fs::read_to_string(root.manifest()).unwrap();
    let start = text.find("datasources = [").unwrap();
    let end = start + text[start..].find(']').unwrap() + 1;
    std::fs::write(root.manifest(), format!("{}datasources = []{}", &text[..start], &text[end..])).unwrap();
    let e = cobolt_project_tools::insight_model::create(&mut host, &root, "Other").unwrap_err();
    assert!(e.to_string().contains("Add a data source first"), "{e}");
    assert!(!dir.join("insights/models/other.csem").exists());
    clean(&dir);
}
