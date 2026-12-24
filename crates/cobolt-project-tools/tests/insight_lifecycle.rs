// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T26 (R5–R7, A5, A6, A8): an insight's lifecycle, one call per action, on a copy of
//! `examples/PowerInsights`.
//!
//! ```text
//! cargo test -p cobolt-project-tools --test insight_lifecycle -- --nocapture
//! ```

use std::path::{Path, PathBuf};

use cobolt_insight::state::{rules, Action, Actor, State, DEVELOPMENT};
use cobolt_insight::version;
use cobolt_project_tools::insight::{self, InsightError, PublishOptions};
use cobolt_project_tools::{HeadlessHost, ProjectRoot};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights");
const ID: &str = "sales-performance-2026";

/// A copy of the example without what a build or a run left in it.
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
    let dir = std::env::temp_dir().join(format!("prc-117-t26-{name}-{}", std::process::id()));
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

fn ana(when: &str) -> Actor<'_> {
    Actor { who: "ana", when }
}

fn draft_path(dir: &Path) -> PathBuf {
    dir.join("insights").join(ID).join("insight.cins")
}

/// Changes the draft as an editor would: its name.
fn rename(dir: &Path, name: &str) {
    let p = draft_path(dir);
    let text = std::fs::read_to_string(&p).unwrap();
    let at = text.find("\"name\": \"").unwrap() + "\"name\": \"".len();
    let end = at + text[at..].find('"').unwrap();
    std::fs::write(&p, format!("{}{name}{}", &text[..at], &text[end..])).unwrap();
}

fn refused(r: Result<insight::Outcome, InsightError>, rule: &str) {
    match r {
        Err(InsightError::Refused(r)) => assert_eq!(r.rule, rule, "{r}"),
        other => panic!("expected the refusal “{rule}”, got {other:?}"),
    }
}

fn actions(s: &cobolt_insight::state::StateFile) -> Vec<Action> {
    s.history.iter().map(|e| e.action).collect()
}

fn files_under(base: &Path, dir: &Path, out: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if e.path().is_dir() {
            files_under(base, &e.path(), out);
        } else {
            out.push(e.path().strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/"));
        }
    }
}

/// T26's Verify: publish v1, edit, publish v2, restore v1. The folders, `state.toml` and the
/// generated programs are as expected, and the reply lists each step's time.
#[test]
fn insight_publish_edit_publish_and_restore_v1() {
    let (dir, root, mut host) = project("publish");
    let folder = dir.join("insights").join(ID);
    let v1_draft = std::fs::read(draft_path(&dir)).unwrap();

    let checked = insight::validate(&host, &root, ID).unwrap();
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);

    // v1, by an insight with no record yet: Created by the first to act, then Published.
    let one = insight::publish(&mut host, &root, ID, &ana("2026-12-10T10:00:00Z"), &PublishOptions::default()).unwrap();
    println!("v1: {}", serde_json::to_string_pretty(&one.to_json()).unwrap());
    let steps: Vec<&str> = one.steps.iter().map(|s| s.name).collect();
    assert_eq!(steps, ["validate", "regenerate", "bundle", "snapshot", "live pointer"]);
    assert_eq!(one.to_json()["steps"].as_array().unwrap().len(), 5, "each step with its time");
    assert_eq!((one.version, one.state.state, one.state.live.get(DEVELOPMENT)), (Some(1), State::Published, Some(&1)));
    assert_eq!(one.folder.as_deref(), Some("insights/sales-performance-2026/versions/v0001"));
    assert_eq!(actions(&one.state), [Action::Create, Action::Publish]);
    assert_eq!(one.state.owner, "ana");

    // The version folder: §9.2's contents, hashed and read-only.
    let v1 = folder.join("versions/v0001");
    let info = version::verify(&v1).unwrap();
    assert_eq!((info.number, info.label.as_str(), info.author.as_str(), info.time.as_str()), (1, "v1", "ana", "2026-12-10T10:00:00Z"));
    assert_eq!(info.draft_hash, format!("sha256:{}", version::sha256_hex(&v1_draft)));
    let mut files = Vec::new();
    files_under(&v1, &v1, &mut files);
    files.sort();
    for f in ["insight.cins", "model.csem", "datasources/LEDGER.cdsrc", "datasources/TARGETS.cdsrc", "bundle/manifest.json", "bundle/insight.wasm", "bundle/index.html", "version.toml", "SHA256SUMS"] {
        assert!(files.iter().any(|x| x == f), "{f} in {files:?}");
    }
    assert!(std::fs::metadata(v1.join("insight.cins")).unwrap().permissions().readonly(), "written read-only");
    // The frozen programs are the generated ones, byte for byte.
    let generated = dir.join("backend/generated/insights");
    let backend: Vec<&String> = files.iter().filter(|f| f.starts_with("backend/")).collect();
    assert!(backend.len() >= 5, "INSIGHT-SERVICE, its copybooks and a program per source: {backend:?}");
    for f in &backend {
        let name = f.trim_start_matches("backend/");
        assert_eq!(std::fs::read(v1.join(f)).unwrap(), std::fs::read(generated.join(name)).unwrap(), "{name}");
    }
    assert!(std::fs::read_to_string(folder.join("state.toml")).unwrap().contains("development = 1"));

    // Nothing changed: there is nothing to publish.
    refused(insight::publish(&mut host, &root, ID, &ana("2026-12-10T10:01:00Z"), &PublishOptions::default()), rules::PUBLISH_FROM);

    // An edit, recorded as the Studio records a save, then v2 with a label and notes.
    rename(&dir, "Sales performance 2026 (revised)");
    let edited = insight::edit(&root, ID, &ana("2026-12-10T11:00:00Z")).unwrap();
    assert_eq!((edited.state.state, edited.state.live.get(DEVELOPMENT)), (State::Edited, Some(&1)), "Edited · live v1");
    let opts = PublishOptions { label: Some("Q4 refresh".into()), notes: "Renamed.".into(), reason: Some("review".into()) };
    let two = insight::publish(&mut host, &root, ID, &ana("2026-12-10T11:05:00Z"), &opts).unwrap();
    assert_eq!((two.version, two.state.live.get(DEVELOPMENT)), (Some(2), Some(&2)));
    let info2 = version::verify(&folder.join("versions/v0002")).unwrap();
    assert_eq!((info2.label.as_str(), info2.notes.as_str()), ("Q4 refresh", "Renamed."));
    assert_eq!(two.state.history.last().unwrap().reason.as_deref(), Some("review"));

    // A6: v1 is what it was.
    version::verify(&v1).unwrap();
    assert_eq!(std::fs::read(v1.join("insight.cins")).unwrap(), v1_draft);
    let bundle_v1 = std::fs::read_to_string(v1.join("bundle/index.html")).unwrap();
    assert!(bundle_v1.contains("<title>Sales performance 2026</title>"), "{bundle_v1}");

    // A change made in an editor, with no save recorded, is still published, as an edit by the publisher.
    rename(&dir, "Sales performance 2026 (third)");
    let three = insight::publish(&mut host, &root, ID, &ana("2026-12-10T12:00:00Z"), &PublishOptions::default()).unwrap();
    assert_eq!(three.version, Some(3));
    let draft_after = std::fs::read(draft_path(&dir)).unwrap();

    // Restore v1: the live pointer only; the state and the draft are unchanged.
    let back = insight::restore(&root, ID, &ana("2026-12-10T13:00:00Z"), 1, Some("rollback")).unwrap();
    println!("restore: {}", back.to_json());
    assert_eq!((back.state.state, back.state.live.get(DEVELOPMENT), back.state.last_version), (State::Published, Some(&1), 3));
    assert_eq!(std::fs::read(draft_path(&dir)).unwrap(), draft_after, "the draft is untouched");
    assert_eq!(
        actions(&back.state),
        [Action::Create, Action::Publish, Action::Edit, Action::Publish, Action::Edit, Action::Publish, Action::RestoreLive]
    );
    let read = insight::read_state(&root, ID).unwrap().unwrap();
    assert_eq!(read, back.state, "the record on disk is the one returned");

    // A version never published, and one changed after publishing (A8), are not served.
    refused(insight::restore(&root, ID, &ana("2026-12-10T13:01:00Z"), 9, None), rules::RESTORE_LIVE_UNKNOWN);
    let v2_css = folder.join("versions/v0002/bundle/insight.css");
    version::make_writable(&folder.join("versions/v0002"));
    std::fs::write(&v2_css, "body{}").unwrap();
    match insight::restore(&root, ID, &ana("2026-12-10T13:02:00Z"), 2, None) {
        Err(InsightError::Failed(m)) => assert!(m.contains("Version 2") && m.contains("insight.css"), "{m}"),
        other => panic!("a changed version is refused: {other:?}"),
    }
    assert_eq!(insight::read_state(&root, ID).unwrap().unwrap().live.get(DEVELOPMENT), Some(&1), "nothing moved");

    // A record edited by hand is not acted on.
    let state_path = folder.join("state.toml");
    let text = std::fs::read_to_string(&state_path).unwrap();
    std::fs::write(&state_path, text.replace("owner = \"ana\"", "owner = \"mallory\"")).unwrap();
    match insight::archive(&root, ID, &ana("2026-12-10T14:00:00Z"), None) {
        Err(InsightError::Failed(m)) => assert!(m.contains("edited outside the IDE"), "{m}"),
        other => panic!("{other:?}"),
    }
    clean(&dir);
}

/// The other actions of §8.2: discard, archive, reactivate, remove, restore and delete.
#[test]
fn insight_discard_archive_reactivate_remove_and_delete() {
    let (dir, root, mut host) = project("lifecycle");
    let folder = dir.join("insights").join(ID);
    let v1_draft = std::fs::read(draft_path(&dir)).unwrap();
    insight::publish(&mut host, &root, ID, &ana("2026-12-10T10:00:00Z"), &PublishOptions::default()).unwrap();

    // A served insight cannot be removed.
    refused(insight::remove(&root, ID, &ana("2026-12-10T10:01:00Z"), None), rules::REMOVE_LIVE);

    // Discard: the draft goes back to the live version.
    rename(&dir, "Scratch");
    insight::edit(&root, ID, &ana("2026-12-10T10:02:00Z")).unwrap();
    let d = insight::discard(&mut host, &root, ID, &ana("2026-12-10T10:03:00Z")).unwrap();
    assert_eq!((d.state.state, d.version), (State::Published, Some(1)));
    assert_eq!(std::fs::read(draft_path(&dir)).unwrap(), v1_draft);
    assert_eq!(d.written, ["insights/sales-performance-2026/insight.cins"]);

    // Archive: nothing served, the draft read-only.
    let a = insight::archive(&root, ID, &ana("2026-12-10T10:04:00Z"), Some("season over")).unwrap();
    assert_eq!(a.state.state, State::Archived);
    assert!(a.state.live.is_empty());
    refused(insight::edit(&root, ID, &ana("2026-12-10T10:05:00Z")), rules::EDIT_READ_ONLY);
    refused(insight::publish(&mut host, &root, ID, &ana("2026-12-10T10:05:00Z"), &PublishOptions::default()), rules::PUBLISH_FROM);

    // Reactivate v1: live again, the draft reset to it.
    rename(&dir, "Changed while archived");
    let r = insight::reactivate(&mut host, &root, ID, &ana("2026-12-10T10:06:00Z"), 1, None).unwrap();
    assert_eq!((r.state.state, r.state.live.get(DEVELOPMENT)), (State::Published, Some(&1)));
    assert_eq!(std::fs::read(draft_path(&dir)).unwrap(), v1_draft);

    // Archive, reopen, archive, remove, restore, remove.
    insight::archive(&root, ID, &ana("2026-12-10T10:07:00Z"), None).unwrap();
    let o = insight::reopen(&root, ID, &ana("2026-12-10T10:08:00Z")).unwrap();
    assert_eq!((o.state.state, o.state.live.len()), (State::Edited, 0), "nothing served until the next publish");
    let rm = insight::remove(&root, ID, &ana("2026-12-10T10:09:00Z"), Some("duplicate")).unwrap();
    assert_eq!(rm.state.state, State::Removed);
    let back = insight::restore_removed(&root, ID, &ana("2026-12-11T10:00:00Z")).unwrap();
    assert_eq!(back.state.state, State::Edited, "the state it was removed from");
    insight::remove(&root, ID, &ana("2026-12-11T10:01:00Z"), None).unwrap();
    // The retention period (90 days by default) has passed.
    refused(insight::restore_removed(&root, ID, &ana("2027-03-12T10:01:00Z")), rules::RESTORE_EXPIRED);

    // Delete Permanently: the owner only; the folder, the manifest entry and the programs go.
    refused(insight::delete_permanently(&mut host, &root, ID, &Actor { who: "bob", when: "2026-12-12T10:00:00Z" }), rules::DELETE_OWNER);
    assert!(folder.is_dir());
    let gone = insight::delete_permanently(&mut host, &root, ID, &ana("2026-12-12T10:00:00Z")).unwrap();
    println!("delete: {}", gone.to_json());
    assert_eq!(gone.state.history.last().unwrap().action, Action::DeletePermanently, "the last record is returned");
    assert!(!folder.exists(), "the draft, the record and every version");
    let manifest = std::fs::read_to_string(dir.join("PowerInsights.project.toml")).unwrap();
    assert!(!manifest.contains("sales-performance-2026/insight.cins"), "no longer listed");
    assert!(!dir.join("backend/generated/insights").exists(), "the last insight gone, its programs go");
    assert!(gone.written.iter().any(|w| w.contains("backend/generated/insights")), "{:?}", gone.written);
    clean(&dir);
}

/// A failed Publish writes no version and no record.
#[test]
fn insight_a_failed_publish_leaves_nothing() {
    let (dir, root, mut host) = project("failed");
    let folder = dir.join("insights").join(ID);
    let p = draft_path(&dir);
    let original = std::fs::read_to_string(&p).unwrap();

    // Validation: a visual names a field its query does not have.
    std::fs::write(&p, original.replacen("\"measure\": \"revenue\"", "\"measure\": \"nonexistent\"", 1)).unwrap();
    let checked = insight::validate(&host, &root, ID).unwrap();
    assert!(checked.errors.iter().any(|e| e.contains("nonexistent")), "{:?}", checked.errors);
    match insight::publish(&mut host, &root, ID, &ana("2026-12-10T10:00:00Z"), &PublishOptions::default()) {
        Err(InsightError::Invalid(p)) => assert!(p.iter().any(|e| e.contains("nonexistent")), "{p:?}"),
        other => panic!("{other:?}"),
    }
    assert!(!folder.join("versions").exists() && !folder.join("state.toml").exists());

    // The bundle's scan: a physical name in a title (A9).
    std::fs::write(&p, original.replacen("\"name\": \"Overview\"", "\"name\": \"period_month\"", 1)).unwrap();
    match insight::publish(&mut host, &root, ID, &ana("2026-12-10T10:00:00Z"), &PublishOptions::default()) {
        Err(InsightError::Invalid(p)) => assert!(p.iter().any(|e| e.contains("period_month")), "{p:?}"),
        other => panic!("{other:?}"),
    }
    let left: Vec<_> = std::fs::read_dir(folder.join("versions")).map(|r| r.flatten().map(|e| e.file_name()).collect()).unwrap_or_default();
    assert!(left.is_empty() && !folder.join("state.toml").exists(), "no version, no half version, no record: {left:?}");

    // An id that is not a folder name is refused before anything is read.
    assert!(matches!(insight::publish(&mut host, &root, "../x", &ana("2026-12-10T10:00:00Z"), &PublishOptions::default()), Err(InsightError::Failed(_))));
    clean(&dir);
}

/// T27: what the project tree shows of each data source, model and insight.
#[test]
fn insight_overview_rows_follow_the_state() {
    let (dir, root, mut host) = project("overview");
    // The lists as the product reads them, whatever the layout of the arrays.
    let view = |dir: &Path| {
        let m = cobolt_compiler::project_manifest_view(&dir.join("PowerInsights.project.toml")).unwrap();
        insight::overview(dir, &m.insights, &m.datasources, &m.models)
    };
    let o = view(&dir);
    println!("{o:#?}");
    let kinds: Vec<(String, Option<cobolt_insight::model::SourceKind>)> = o.sources.iter().map(|s| (s.name.clone(), s.kind)).collect();
    use cobolt_insight::model::SourceKind::*;
    // The example's first four sources, one of each kind, in the order the manifest lists them; it may list more.
    assert_eq!(kinds[..4], [("LEDGER".into(), Some(Sql)), ("CUSTMAST".into(), Some(Indexed)), ("TICKETS".into(), Some(Csv)), ("TARGETS".into(), Some(Csv))]);
    // The example's own model and insight, found by name: the example may hold others.
    let sales = o.models.iter().find(|m| m.name == "sales").expect("the model sales");
    assert_eq!(sales.problem.as_deref(), None);
    assert!(sales.sources >= 2 && sales.fields >= 5, "{sales:?}");
    let ours = |o: &insight::Overview| o.insights.iter().find(|r| r.id == ID).cloned().expect("the example's insight");
    let row = &ours(&o);
    assert_eq!((row.id.as_str(), row.name.as_str(), row.state, row.live, row.draft_changed), (ID, "Sales performance 2026", State::Created, None, false));

    insight::publish(&mut host, &root, ID, &ana("2026-12-10T10:00:00Z"), &PublishOptions::default()).unwrap();
    let row = ours(&view(&dir));
    assert_eq!((row.state, row.live, row.draft_changed), (State::Published, Some(1), false));
    // Changed in an editor: the draft differs from the live version, before any save is recorded.
    rename(&dir, "Changed");
    let row = ours(&view(&dir));
    assert_eq!((row.name.as_str(), row.live, row.draft_changed), ("Changed", Some(1), true));
    insight::archive(&root, ID, &ana("2026-12-10T10:01:00Z"), None).unwrap();
    let row = ours(&view(&dir));
    assert_eq!((row.state, row.live, row.last_live), (State::Archived, None, Some(1)), "Archived · last live v1");
    // A record edited by hand is shown with its problem, not hidden.
    let state = dir.join("insights").join(ID).join("state.toml");
    std::fs::write(&state, std::fs::read_to_string(&state).unwrap().replace("owner = \"ana\"", "owner = \"x\"")).unwrap();
    let row = ours(&view(&dir));
    assert!(row.problem.as_deref().is_some_and(|p| p.contains("edited outside the IDE")), "{row:?}");
    clean(&dir);
}

/// T30: Version History's list, Copy to Draft, Rename, Duplicate, and Discard of a change made in
/// an editor.
#[test]
fn insight_versions_copy_rename_duplicate_and_discard() {
    let (dir, root, mut host) = project("versions");
    let folder = dir.join("insights").join(ID);
    let v1_draft = std::fs::read(draft_path(&dir)).unwrap();
    insight::publish(&mut host, &root, ID, &ana("2026-12-10T10:00:00Z"), &PublishOptions::default()).unwrap();
    rename(&dir, "Second");
    insight::publish(&mut host, &root, ID, &ana("2026-12-10T10:01:00Z"), &PublishOptions { label: Some("two".into()), ..Default::default() }).unwrap();

    // Newest first, each verified; a changed one names its problem.
    let list = insight::versions(&root, ID).unwrap();
    assert_eq!(list.iter().map(|v| v.number).collect::<Vec<_>>(), [2, 1]);
    assert_eq!(list[0].info.as_ref().map(|i| i.label.as_str()), Some("two"));
    assert!(list.iter().all(|v| v.verified.is_ok()));
    let canon = |p: PathBuf| std::fs::canonicalize(p).unwrap();
    assert_eq!(canon(insight::version_draft(&root, ID, 1).unwrap()), canon(folder.join("versions/v0001/insight.cins")));

    // Discard of a change made in an editor, with no save recorded: back to the live v2.
    let v2_draft = std::fs::read(draft_path(&dir)).unwrap();
    rename(&dir, "Scribble");
    let d = insight::discard(&mut host, &root, ID, &ana("2026-12-10T10:02:00Z")).unwrap();
    assert_eq!((d.state.state, d.version), (State::Published, Some(2)));
    assert_eq!(std::fs::read(draft_path(&dir)).unwrap(), v2_draft);

    // Copy to Draft: v1's definition, a saved change.
    let c = insight::copy_to_draft(&mut host, &root, ID, &ana("2026-12-10T10:03:00Z"), 1).unwrap();
    assert_eq!((c.state.state, c.state.live.get(DEVELOPMENT)), (State::Edited, Some(&2)), "Edited · live v2");
    assert_eq!(std::fs::read(draft_path(&dir)).unwrap(), v1_draft);

    // Rename: the name only, a saved change; refused while archived.
    let r = insight::rename(&mut host, &root, ID, &ana("2026-12-10T10:04:00Z"), "  Renamed  ").unwrap();
    assert_eq!(r.state.state, State::Edited);
    assert!(std::fs::read_to_string(draft_path(&dir)).unwrap().contains("\"Renamed\""));
    assert!(matches!(insight::rename(&mut host, &root, ID, &ana("2026-12-10T10:04:00Z"), " "), Err(InsightError::Failed(_))));

    // Duplicate: a new draft, listed, with no versions and no record.
    let dup = insight::duplicate(&mut host, &root, ID, "sales-copy", "Sales copy").unwrap();
    assert_eq!(dup.written, ["insights/sales-copy/insight.cins"]);
    let copy_dir = dir.join("insights/sales-copy");
    assert!(copy_dir.join("insight.cins").is_file() && !copy_dir.join("versions").exists() && !copy_dir.join("state.toml").exists());
    let draft = std::fs::read_to_string(copy_dir.join("insight.cins")).unwrap();
    assert!(draft.contains("\"sales-copy\"") && draft.contains("\"Sales copy\""), "{draft}");
    let manifest = std::fs::read_to_string(dir.join("PowerInsights.project.toml")).unwrap();
    assert!(manifest.contains("insights/sales-copy/insight.cins"), "listed");
    assert!(matches!(insight::duplicate(&mut host, &root, ID, "sales-copy", "Again"), Err(InsightError::Failed(_))), "an id in use");
    assert!(matches!(insight::duplicate(&mut host, &root, ID, "../x", "X"), Err(InsightError::Failed(_))));
    // The copy publishes on its own.
    let p = insight::publish(&mut host, &root, "sales-copy", &ana("2026-12-10T10:05:00Z"), &PublishOptions::default()).unwrap();
    assert_eq!((p.version, p.state.owner.as_str()), (Some(1), "ana"));

    insight::archive(&root, ID, &ana("2026-12-10T10:06:00Z"), None).unwrap();
    refused(insight::rename(&mut host, &root, ID, &ana("2026-12-10T10:07:00Z"), "No"), rules::EDIT_READ_ONLY);
    refused(insight::copy_to_draft(&mut host, &root, ID, &ana("2026-12-10T10:07:00Z"), 1), rules::EDIT_READ_ONLY);
    assert!(!insight::local_user().is_empty());
    clean(&dir);
}

/// Spec 118 T8 (R15): a version freezes the project's flows with it, and Publish refuses while a flow does not check.
#[test]
fn insight_a_version_freezes_the_projects_flows() {
    use cobolt_project_tools::{FileList, ProjectHost};
    let (dir, root, mut host) = project("flows");
    let flow = include_str!("../../cobolt-insight/tests/fixtures/sales.cflow").replace("\"LEDGER-PG\"", "\"LEDGER\"");
    let rel = "insights/flows/sales_prepared.cflow";
    std::fs::create_dir_all(dir.join("insights/flows")).unwrap();
    std::fs::write(dir.join(rel), flow.replace("\"source\": \"TICKETS\"", "\"source\": \"NO-SUCH-SOURCE\"")).unwrap();
    host.record(rel, FileList::Flows).unwrap();
    let manifest = std::fs::read_to_string(root.manifest()).unwrap();
    assert!(manifest.contains("flows = [\"insights/flows/sales_prepared.cflow\"]") || manifest.contains("\"insights/flows/sales_prepared.cflow\""), "{manifest}");

    let checked = insight::validate(&host, &root, ID).unwrap();
    assert!(checked.errors.iter().any(|e| e.starts_with("insights/flows/sales_prepared.cflow: ")), "{:?}", checked.errors);
    assert!(insight::publish(&mut host, &root, ID, &ana("2026-12-19T10:00:00Z"), &PublishOptions::default()).is_err(), "a query with a problem is not published");

    std::fs::write(dir.join(rel), &flow).unwrap();
    let checked = insight::validate(&host, &root, ID).unwrap();
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);
    let one = insight::publish(&mut host, &root, ID, &ana("2026-12-19T10:05:00Z"), &PublishOptions::default()).unwrap();
    let v1 = dir.join("insights").join(ID).join("versions/v0001");
    version::verify(&v1).unwrap();
    assert_eq!(std::fs::read_to_string(v1.join("flows/sales_prepared.cflow")).unwrap(), flow, "frozen byte for byte");
    let sums = std::fs::read_to_string(v1.join(version::SUMS)).unwrap();
    assert!(sums.contains("  flows/sales_prepared.cflow\n") || sums.contains(" flows/sales_prepared.cflow"), "{sums}");
    assert_eq!(one.version, Some(1));
    clean(&dir);
}

/// Spec 118 T11: a reference table is added from a CSV, a flow enriches from it, and a version freezes both of its
/// files; a table whose CSV changed since it was added is refused, and so is Publish.
#[test]
fn insight_a_version_freezes_the_projects_reference_tables() {
    use cobolt_project_tools::insight_reference::{self as reference, NewTable};
    use cobolt_project_tools::{FileList, ProjectHost};
    let (dir, root, mut host) = project("references");
    std::fs::create_dir_all(dir.join("data")).unwrap();
    let csv = "channel,group,weight\nRetail,Direct,1.5\nPartner,Indirect,0.5\n";
    std::fs::write(dir.join("data/channels.csv"), csv).unwrap();
    let mut t = NewTable {
        name: "channels".into(),
        label: Some("Channel to sales group".into()),
        csv: csv.as_bytes().to_vec(),
        key: vec!["channel".into()],
        matching: Some(cobolt_insight::enrich::table::Match::Folded),
        source: Some("Sales operations".into()),
        columns: vec![("weight".into(), Some("decimal".into()), None)],
        ..NewTable::default()
    };
    let added = reference::add(&mut host, &root, &t).unwrap();
    assert_eq!((added["provider"].as_str(), added["rows"].as_u64()), (Some("ref.channels"), Some(2)));
    assert_eq!(added["catalogue"]["outputs"][1], serde_json::json!({"name": "weight", "type": "decimal", "sensitivity": "none"}));
    let manifest = std::fs::read_to_string(root.manifest()).unwrap();
    assert!(manifest.contains("insights/reference/channels.cref") && manifest.contains("insights/reference/channels.csv"), "{manifest}");
    let cref = std::fs::read_to_string(dir.join("insights/reference/channels.cref")).unwrap();
    assert!(cref.contains(&format!("sha256 = \"{}\"", cobolt_insight::version::sha256_hex(csv.as_bytes()))), "{cref}");
    assert!(reference::add(&mut host, &root, &t).is_err(), "added already");
    t.name = "twice".into();
    t.csv = b"channel,group\nRetail,A\nretail,B\n".to_vec();
    let described = std::mem::take(&mut t.columns);
    let e = reference::add(&mut host, &root, &t).unwrap_err().to_string();
    assert!(e.contains("the same key"), "folded, two rows for Retail: {e}");
    t.columns = described;
    let e = reference::add(&mut host, &root, &t).unwrap_err().to_string();
    assert!(e.contains("weight"), "a described column the CSV does not have: {e}");
    assert!(!dir.join("insights/reference/twice.csv").exists(), "nothing written for a refused table");

    let flow = include_str!("../../cobolt-insight/tests/fixtures/sales.cflow").replace("\"LEDGER-PG\"", "\"LEDGER\"").replace(
        r#"{ "id": "out", "kind": "output", "inputs": ["with_tickets"],"#,
        r#"{ "id": "groups", "kind": "enrich", "inputs": ["with_tickets"], "provider": "ref.channels", "map": { "channel": "channel" }, "add": { "channel_group": "group" } },
    { "id": "out", "kind": "output", "inputs": ["groups"],"#,
    );
    let rel = "insights/flows/sales_prepared.cflow";
    std::fs::create_dir_all(dir.join("insights/flows")).unwrap();
    std::fs::write(dir.join(rel), &flow).unwrap();
    host.record(rel, FileList::Flows).unwrap();
    // Spec 118 T22: and its connectors.
    let gleif = cobolt_project_tools::insight_connector::preset("gleif").unwrap().text;
    reference::add_connector(&mut host, &root, gleif).unwrap();
    let checked = insight::validate(&host, &root, ID).unwrap();
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);
    insight::publish(&mut host, &root, ID, &ana("2026-12-21T10:00:00Z"), &PublishOptions::default()).unwrap();
    let v1 = dir.join("insights").join(ID).join("versions/v0001");
    version::verify(&v1).unwrap();
    assert_eq!(std::fs::read_to_string(v1.join("reference/channels.csv")).unwrap(), csv, "frozen byte for byte");
    assert_eq!(std::fs::read_to_string(v1.join("reference/channels.cref")).unwrap(), cref);
    assert_eq!(std::fs::read_to_string(v1.join("reference/gleif.cconn")).unwrap(), gleif);

    // The CSV changed by hand: its descriptor's SHA-256 no longer matches, so the table is not read, and the flow that
    // enriches from it does not check.
    std::fs::write(dir.join("insights/reference/channels.csv"), "channel,group,weight\nRetail,Other,1\n").unwrap();
    let checked = insight::validate(&host, &root, ID).unwrap();
    assert!(checked.errors.iter().any(|e| e.contains("is not the file that was installed")), "{:?}", checked.errors);
    clean(&dir);
}

/// Spec 118 T10 (Q4): the IP-to-country table is installed from a release served on loopback, as sapics publishes
/// it (a CSV per family, each with its SHA-256 beside it), checked, and looked up; an update whose digest does not
/// match writes nothing and the table stays as it was.
#[test]
fn insight_the_ip_to_country_table_is_installed_checked_and_looked_up() {
    use cobolt_insight::flow::Provider;
    use cobolt_insight::formula::Value as V;
    use cobolt_project_tools::insight_reference as reference;
    use std::io::{BufRead, BufReader, Write};
    use std::sync::{Arc, Mutex};

    let v4 = "1.0.0.0,1.0.0.255,AU\n1.0.1.0,1.0.3.255,CN\n";
    let v6 = "ip_range_start,ip_range_end,country_code\n2001:200::,2001:200:ffff:ffff:ffff:ffff:ffff:ffff,JP\n";
    let sum = |text: &str, file: &str| format!("{}  {file}\n", cobolt_insight::version::sha256_hex(text.as_bytes()));
    let files: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(vec![
        ("/latest/user-country-ipv4.csv".into(), v4.into()),
        ("/latest/user-country-ipv6.csv".into(), v6.into()),
        ("/checksum/user-country-ipv4.csv.sha256".into(), sum(v4, "user-country-ipv4.csv")),
        ("/checksum/user-country-ipv6.csv.sha256".into(), cobolt_insight::version::sha256_hex(v6.as_bytes())),
    ]));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let served = files.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                line.clear();
            }
            let path = first.split_whitespace().nth(1).unwrap_or_default().to_string();
            let found = served.lock().unwrap().iter().find(|(p, _)| *p == path).map(|(_, b)| b.clone());
            let mut out = stream;
            let _ = match found {
                Some(body) => write!(out, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nLast-Modified: Sun, 20 Dec 2026 23:54:09 GMT\r\nConnection: close\r\n\r\n{body}", body.len()),
                None => write!(out, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
            };
        }
    });

    let (dir, root, mut host) = project("ip-country");
    let installed = reference::install_ip_country(&mut host, &root, &base, "2026-12-21").unwrap();
    assert_eq!((installed["provider"].as_str(), installed["rows"].as_u64()), (Some("ref.ip_country"), Some(3)), "{installed}");
    let cref = std::fs::read_to_string(dir.join("insights/reference/ip_country.cref")).unwrap();
    assert!(cref.contains("match = \"ip_range\"") && cref.contains("licence = \"PDDL-1.0\"") && cref.contains("release = \"2026-12-20\""), "{cref}");
    let (tables, problems) = reference::load(&root).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    let t = &tables[0].table;
    let country = |ip: &str| t.lookup(&[V::Text(ip.into())]).unwrap()[0].clone();
    assert_eq!(country("1.0.2.5"), V::Text("CN".into()));
    assert_eq!(country("::ffff:1.0.0.7"), V::Text("AU".into()), "an IPv4-mapped address is the IPv4 one");
    assert_eq!(country("2001:200:1::1"), V::Text("JP".into()));
    assert_eq!(country("8.8.8.8"), V::Null, "outside every range");

    // An update whose file is not the one its checksum describes: refused, nothing written.
    files.lock().unwrap()[1].1 = "2001:200::,2001:200:ffff:ffff:ffff:ffff:ffff:ffff,BR\n".into();
    let before = std::fs::read(dir.join("insights/reference/ip_country.csv")).unwrap();
    let e = reference::install_ip_country(&mut host, &root, &base, "2026-12-21").unwrap_err().to_string();
    assert!(e.contains("user-country-ipv6.csv is not the file its release describes") && e.contains("Nothing was written"), "{e}");
    assert_eq!(std::fs::read(dir.join("insights/reference/ip_country.csv")).unwrap(), before);
    // A release with no checksum file is refused too.
    files.lock().unwrap().retain(|(p, _)| p != "/checksum/user-country-ipv4.csv.sha256");
    assert!(reference::install_ip_country(&mut host, &root, &base, "2026-12-21").unwrap_err().to_string().contains("404"));
    clean(&dir);
}

/// Spec 124 T1 (R18, R19, AC4): an insight on no model. Its queries that read a raw table are refused by validation,
/// saying to read it through a query; once it reads queries only, it publishes, and its version freezes no model.
#[test]
fn an_insight_without_a_model_publishes_and_its_version_freezes_none() {
    let (dir, root, mut host) = project("nomodel");
    std::fs::create_dir_all(dir.join("insights/flows")).unwrap();
    std::fs::write(
        dir.join("insights/flows/ledger_q.cflow"),
        r#"{ "format": 1, "name": "ledger_q", "label": "Ledger", "nodes": [
  { "id": "ledger", "kind": "source", "source": "LEDGER", "columns": ["month", "channel", "revenue"] },
  { "id": "out", "kind": "output", "inputs": ["ledger"], "fields": [
    { "column": "month", "label": "Month", "role": "dimension" },
    { "column": "channel", "label": "Channel", "role": "dimension" },
    { "column": "revenue", "label": "Revenue", "role": "measure", "agg": "sum" } ] } ] }
"#,
    )
    .unwrap();
    let manifest = std::fs::read_to_string(root.manifest()).unwrap();
    std::fs::write(root.manifest(), manifest.replace("models = [", "flows = [\"insights/flows/ledger_q.cflow\"]\nmodels = [")).unwrap();

    // No model: every query still reads a raw table, and validation says so.
    let mut doc: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(draft_path(&dir)).unwrap()).unwrap();
    doc.as_object_mut().unwrap().remove("model");
    std::fs::write(draft_path(&dir), serde_json::to_string_pretty(&doc).unwrap()).unwrap();
    let checked = insight::validate(&host, &root, ID).unwrap();
    assert!(checked.errors.iter().any(|e| e.contains("reads the table ledger directly") && e.contains("through one")), "{:?}", checked.errors);

    // One page of two visuals on q-ledger, a query of ledger_q; its own, whatever the example's page has.
    doc["queries"] = serde_json::json!([{ "id": "q-ledger", "name": "Ledger", "source": "ledger_q", "lang": "sql", "text": "SELECT *\nFROM ledger_q" }]);
    let overview = doc["pages"].as_array().unwrap().iter().find(|p| p["id"] == "overview").unwrap().clone();
    let mut page = overview.clone();
    page["visuals"] = serde_json::json!([
        { "id": "v-kpi", "type": "kpi", "query": "q-ledger", "title": "Revenue", "measure": "revenue", "layout": { "desktop": { "x": 0, "y": 0, "w": 3, "h": 2 } } },
        { "id": "v-column", "type": "column", "query": "q-ledger", "title": "Revenue by Month", "dim": "month", "measure": "revenue", "layout": { "desktop": { "x": 3, "y": 0, "w": 6, "h": 4 } } }]);
    doc["pages"] = serde_json::json!([page]);
    std::fs::write(draft_path(&dir), serde_json::to_string_pretty(&doc).unwrap()).unwrap();
    let checked = insight::validate(&host, &root, ID).unwrap();
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);

    // T2: the Studio's catalog carries the query, with the fields its Output gives.
    let catalog = cobolt_project_tools::insight_draft::catalog(&root, ID).unwrap();
    assert!(catalog["model"].is_null(), "{}", catalog["model"]);
    let queries = catalog["queries"].as_array().unwrap();
    assert_eq!(queries.len(), 1, "{queries:?}");
    assert_eq!(queries[0]["flow"]["name"], "ledger_q");
    let names: Vec<&str> = queries[0]["fields"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["month", "channel", "revenue"]);

    let one = insight::publish(&mut host, &root, ID, &ana("2026-12-21T22:00:00Z"), &PublishOptions::default()).unwrap();
    assert_eq!(one.version, Some(1));
    let v1 = dir.join("insights").join(ID).join("versions/v0001");
    version::verify(&v1).unwrap();
    let mut files = Vec::new();
    files_under(&v1, &v1, &mut files);
    assert!(!files.iter().any(|f| f == "model.csem"), "no model is frozen: {files:?}");
    assert!(files.iter().any(|f| f == "flows/ledger_q.cflow"), "{files:?}");
    clean(&dir);
}

/// Spec 117 M15: what differs between two versions and the draft, thing by thing, each paired by its id.
#[test]
fn insight_versions_are_compared_with_each_other_and_with_the_draft() {
    use cobolt_project_tools::insight_compare::{compare, Area, Change};
    let (dir, root, mut host) = project("compare");
    insight::publish(&mut host, &root, ID, &ana("2026-12-24T10:00:00Z"), &PublishOptions::default()).unwrap();
    assert!(compare(&root, ID, Some(1), None).unwrap().differences.is_empty(), "just published");

    // A visual changed and moved to the other page, one removed, one added; the pages in another order; a theme; a source.
    let mut d: serde_json::Value = serde_json::from_slice(&std::fs::read(draft_path(&dir)).unwrap()).unwrap();
    let at = |d: &serde_json::Value, p: usize, id: &str| d["pages"][p]["visuals"].as_array().unwrap().iter().position(|v| v["id"] == id).unwrap();
    let (line, donut) = (at(&d, 0, "v-line"), at(&d, 0, "v-donut"));
    let visuals = |d: &mut serde_json::Value, p: usize| d["pages"][p]["visuals"].as_array_mut().unwrap().clone();
    let (mut first, mut second) = (visuals(&mut d, 0), visuals(&mut d, 1));
    let mut moved = first[line].clone();
    moved["title"] = "Revenue, month by month".into();
    let mut added = first[donut].clone();
    added["id"] = "v-new".into();
    added["title"] = "New one".into();
    first.retain(|v| v["id"] != "v-line" && v["id"] != "v-donut");
    first.push(added);
    second.push(moved);
    d["pages"][0]["visuals"] = first.into();
    d["pages"][1]["visuals"] = second.into();
    d["pages"].as_array_mut().unwrap().reverse();
    d["theme"]["look"] = "neon".into();
    std::fs::write(draft_path(&dir), serde_json::to_string_pretty(&d).unwrap()).unwrap();
    let source = dir.join("insights/datasources/TICKETS.cdsrc");
    let text = std::fs::read_to_string(&source).unwrap();
    std::fs::write(&source, format!("# a comment is no difference\n{text}")).unwrap();

    let c = compare(&root, ID, Some(1), None).unwrap();
    let list: Vec<(Area, Change, &str, Option<&str>)> = c.differences.iter().map(|d| (d.area, d.change, d.id.as_str(), d.page.as_deref())).collect();
    assert_eq!(
        list,
        [
            (Area::Insight, Change::Changed, "", None),
            (Area::Theme, Change::Changed, "", None),
            (Area::Visual, Change::Removed, "v-donut", Some("Overview")),
            (Area::Visual, Change::Changed, "v-line", Some("Regions & channels")),
            (Area::Visual, Change::Added, "v-new", Some("Overview")),
        ],
        "{:#?}",
        c.differences
    );
    assert_eq!(c.differences[0].fields[0].path, "pages.order");
    let line = &c.differences[3].fields;
    assert_eq!(line.iter().map(|f| (f.path.as_str(), f.to.as_deref())).collect::<Vec<_>>(), [("page", Some("Regions & channels")), ("title", Some("Revenue, month by month"))]);

    // The other way around, what was added was removed.
    let back = compare(&root, ID, None, Some(1)).unwrap();
    assert!(back.differences.iter().any(|d| d.change == Change::Removed && d.id == "v-new"));

    // A source's own setting is listed; a version whose files changed is not compared.
    std::fs::write(&source, text.replacen("name = \"TICKETS\"", "name = \"TICKETS\"\nlabel = \"Support\"", 1)).unwrap();
    let v1 = dir.join("insights").join(ID).join("versions/v0001");
    version::make_writable(&v1);
    std::fs::write(v1.join("insight.cins"), "{}").unwrap();
    let e = compare(&root, ID, Some(1), None).unwrap_err().to_string();
    assert!(e.contains("cannot be served") && e.contains("insight.cins"), "{e}");
    clean(&dir);
}
