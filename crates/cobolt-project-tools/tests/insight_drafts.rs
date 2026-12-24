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

/// New Insight (blank): a Created insight on no model (spec 124 R17) with one empty page, listed in the project.
/// Spec 117 A19: whoever sends the picture behind the page, the draft holds it cleaned.
#[test]
fn a_picture_a_patch_brings_is_stored_without_its_scripts() {
    let (dir, root, mut host) = project("picture");
    let ana = Actor { who: "ana", when: "2026-12-24T10:00:00Z" };
    let mut history = History::default();
    let canvas = |svg: &str| json!([{"op": "add", "path": "/theme/canvas", "value": {"kind": "image", "image": {"name": "a.svg", "svg": svg, "fit": "cover", "opacity": 1}}}]);
    let c = draft::apply_patch(&mut host, &root, ID, &ana, Target::Draft, &canvas("<svg viewBox=\"0 0 9 9\"><script>x()</script><image href=\"https://x.test/a.png\"/><path d=\"M0 0\" onclick=\"y()\"/></svg>"), &mut history).unwrap();
    assert_eq!(c.opened.insight["theme"]["canvas"]["image"]["svg"], "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"9\" height=\"9\" viewBox=\"0 0 9 9\"><path d=\"M0 0\"/></svg>");
    assert!(c.opened.errors.is_empty() && !draft_text(&dir).contains("x.test"), "{:?}", c.opened.errors);
    match draft::apply_patch(&mut host, &root, ID, &ana, Target::Draft, &canvas("GIF89a"), &mut history) {
        Err(InsightError::Invalid(why)) => assert!(why[0].starts_with("theme.canvas.image.svg: this is not an SVG picture"), "{why:?}"),
        other => panic!("{other:?}"),
    }
    clean(&dir);
}

#[test]
fn new_insight_makes_a_blank_listed_draft() {
    let (dir, root, mut host) = project("new");
    let id = draft::create(&mut host, &root, "Sales performance 2026", "Page 1").unwrap();
    assert_eq!(id, "sales-performance-2026-2", "the example's id is taken");
    let opened = draft::open(&root, &id, Target::Draft).unwrap();
    assert_eq!(opened.state, State::Created);
    assert_eq!(opened.insight["name"], "Sales performance 2026");
    assert!(opened.insight.get("model").is_none(), "a new insight reads queries, on no model: {}", opened.insight);
    assert_eq!(opened.insight["pages"], json!([{"id": "page-1", "name": "Page 1", "visuals": []}]));
    assert!(opened.errors.is_empty(), "a blank insight is valid: {:?}", opened.errors);
    assert!(insight::read_state(&root, &id).unwrap().is_none(), "no record until someone acts on it");
    let manifest = std::fs::read_to_string(root.manifest()).unwrap();
    assert!(manifest.contains("insights/sales-performance-2026-2/insight.cins"), "{manifest}");
    assert!(draft::create(&mut host, &root, "   ", "Page 1").is_err());

    // A project with no model makes an insight all the same: it needs none.
    let text = manifest.replace("models = [\"insights/models/sales.csem\"]", "models = []");
    std::fs::write(root.manifest(), text).unwrap();
    let another = draft::create(&mut host, &root, "Another", "Page 1").unwrap();
    assert!(draft::open(&root, &another, Target::Draft).unwrap().errors.is_empty());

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
    // The agents' insight_create may still name a model, for an insight made the older way.
    let id = draft::create_on(&mut host, &root, "Modelled", "Page 1", Some("insights/models/sales-2.csem")).unwrap().id;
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

/// Spec 124 T8: *Developer · every row* is true of an insight with no model too: the claims of the row policies its
/// queries carry are set to their value for every row, and those of a query it does not use are not.
#[test]
fn the_developer_reads_every_row_of_the_queries_an_insight_uses() {
    let (dir, root, mut host) = project("claims");
    std::fs::create_dir_all(dir.join("insights/flows")).unwrap();
    let query = |name: &str, claim: &str| {
        format!(
            r#"{{ "format": 1, "name": "{name}", "label": "{name}", "nodes": [
  {{ "id": "customers", "kind": "source", "source": "CUSTMAST" }},
  {{ "id": "out", "kind": "output", "inputs": ["customers"], "fields": [
    {{ "column": "region", "label": "Region", "role": "dimension" }},
    {{ "column": "cust_id", "label": "Customers", "role": "measure", "agg": "count" }} ],
    "row_policies": [{{ "field": "region", "claim": "{claim}", "all_rows": "*" }}] }} ] }}
"#
        )
    };
    std::fs::write(dir.join("insights/flows/mine.cflow"), query("mine", "regions")).unwrap();
    std::fs::write(dir.join("insights/flows/other.cflow"), query("other", "areas")).unwrap();
    let manifest = std::fs::read_to_string(root.manifest()).unwrap();
    std::fs::write(root.manifest(), manifest.replace("models = [", "flows = [\"insights/flows/mine.cflow\", \"insights/flows/other.cflow\"]\nmodels = [")).unwrap();
    let id = draft::create(&mut host, &root, "By region", "Page 1").unwrap();
    assert!(draft::developer_claims(&root, &id).unwrap().is_empty(), "it uses no query yet");
    let who = Actor { who: "ana", when: "2026-12-22T08:00:00Z" };
    draft::use_query(&mut host, &root, &id, &who, "mine", true, &mut History::default()).unwrap();
    assert_eq!(draft::developer_claims(&root, &id).unwrap().into_iter().collect::<Vec<_>>(), [("regions".to_string(), "*".to_string())]);
    clean(&dir);
}

/// Spec 124 T3 (R9, D3): an insight uses one of the project's queries, and stops using it. The IDE writes the query
/// (`SELECT *` of the flow); a query a visual reads cannot be taken out; undo takes a change back.
#[test]
fn an_insight_uses_a_query_and_stops_using_it() {
    let (dir, root, mut host) = project("use");
    std::fs::create_dir_all(dir.join("insights/flows")).unwrap();
    std::fs::write(
        dir.join("insights/flows/ledger_q.cflow"),
        r#"{ "format": 1, "name": "ledger_q", "label": "Ledger by month", "nodes": [
  { "id": "ledger", "kind": "source", "source": "LEDGER", "columns": ["month", "revenue"] },
  { "id": "out", "kind": "output", "inputs": ["ledger"], "fields": [
    { "column": "month", "label": "Month", "role": "dimension" },
    { "column": "revenue", "label": "Revenue", "role": "measure", "agg": "sum" } ] } ] }
"#,
    )
    .unwrap();
    let manifest = std::fs::read_to_string(root.manifest()).unwrap();
    std::fs::write(root.manifest(), manifest.replace("models = [", "flows = [\"insights/flows/ledger_q.cflow\"]\nmodels = [")).unwrap();
    let id = draft::create(&mut host, &root, "On queries", "Page 1").unwrap();
    let who = Actor { who: "ana", when: "2026-12-21T23:00:00Z" };
    let mut history = History::default();

    let used = draft::use_query(&mut host, &root, &id, &who, "ledger_q", true, &mut history).unwrap();
    assert!(used.changed);
    assert_eq!(used.opened.insight["queries"], json!([{ "id": "q-ledger-q", "lang": "sql", "name": "Ledger by month", "source": "ledger_q", "text": "SELECT *\nFROM ledger_q" }]));
    assert!(used.opened.errors.is_empty(), "{:?}", used.opened.errors);
    let again = draft::use_query(&mut host, &root, &id, &who, "ledger_q", true, &mut history).unwrap();
    assert!(!again.changed, "used once");
    assert!(draft::use_query(&mut host, &root, &id, &who, "no_such", true, &mut history).unwrap_err().to_string().contains("no query no_such"));

    // A visual reads it: it stays.
    let visual = json!({ "id": "v-col", "type": "column", "query": "q-ledger-q", "title": "Revenue by Month", "dim": "month", "measure": "revenue",
        "layout": { "desktop": { "x": 0, "y": 0, "w": 6, "h": 4 } } });
    draft::apply_patch(&mut host, &root, &id, &who, Target::Draft, &json!([{ "op": "add", "path": "/pages/0/visuals/-", "value": visual }]), &mut history).unwrap();
    let e = draft::use_query(&mut host, &root, &id, &who, "ledger_q", false, &mut history).unwrap_err().to_string();
    assert!(e.contains("Ledger by month is read by Revenue by Month"), "{e}");

    // Without the visual it goes, and undo brings it back.
    draft::apply_patch(&mut host, &root, &id, &who, Target::Draft, &json!([{ "op": "remove", "path": "/pages/0/visuals/0" }]), &mut history).unwrap();
    let gone = draft::use_query(&mut host, &root, &id, &who, "ledger_q", false, &mut history).unwrap();
    assert_eq!(gone.opened.insight["queries"], json!([]));
    let back = draft::undo(&mut host, &root, &id, &who, &mut history).unwrap();
    assert_eq!(back.opened.insight["queries"][0]["source"], "ledger_q");

    // A filter (T7) on a field only this query has: the query stays while the filter does, and undo takes a filter back.
    use cobolt_insight::filters::New;
    let on = |field: &'static str| New { field, ..New::default() };
    let e = draft::add_filter(&mut host, &root, &id, &who, on("region"), &mut history).unwrap_err().to_string();
    assert!(e.contains("region is not a field of the insight's queries (fields without a filter: month, revenue)"), "{e}");
    let with = draft::add_filter(&mut host, &root, &id, &who, on("revenue"), &mut history).unwrap();
    assert_eq!(with.opened.insight["filters"], json!([{ "id": "f-revenue", "field": "revenue", "label": "Revenue", "kind": "range" }]));
    assert!(with.opened.errors.is_empty(), "{:?}", with.opened.errors);
    let e = draft::add_filter(&mut host, &root, &id, &who, on("revenue"), &mut history).unwrap_err().to_string();
    assert!(e.contains("has a filter already"), "{e}");
    let e = draft::use_query(&mut host, &root, &id, &who, "ledger_q", false, &mut history).unwrap_err().to_string();
    assert!(e.contains("The filter Revenue is on a field that only Ledger by month has"), "{e}");
    let gone = draft::undo(&mut host, &root, &id, &who, &mut history).unwrap();
    assert!(gone.opened.insight.get("filters").is_none(), "a draft without a filter has no filters");

    // T5's New query of a data source (R8): every visible column; a number that is not a key a measure by sum.
    let made = cobolt_project_tools::insight_flow::create_from_source(&mut host, &root, "ledger_all", "", "LEDGER").unwrap();
    assert!(made["analysis"]["problems"].as_array().is_none_or(|p| p.is_empty()), "{}", made["analysis"]);
    let fields = made["flow"]["nodes"][1]["fields"].as_array().unwrap().clone();
    let role = |c: &str| fields.iter().find(|f| f["column"] == c).map(|f| (f["role"].as_str().unwrap().to_string(), f["agg"].as_str().map(str::to_string)));
    assert_eq!(role("revenue"), Some(("measure".into(), Some("sum".into()))));
    assert_eq!(role("orders"), Some(("measure".into(), Some("sum".into()))));
    assert_eq!(role("month"), Some(("dimension".into(), None)), "a key stays a dimension");
    assert!(std::fs::read_to_string(root.manifest()).unwrap().contains("insights/flows/ledger_all.cflow"));
    let e = cobolt_project_tools::insight_flow::create_from_source(&mut host, &root, "x_q", "", "NOPE").unwrap_err().to_string();
    assert!(e.contains("no data source NOPE"), "{e}");
    clean(&dir);
}
