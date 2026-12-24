// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T59: what a Web package carries of the project's insights. Every published version of each insight that is
//! not Removed, verified first, beside the Backend and (its `bundle/`) beside the site; a `target.toml` and a
//! `live.json` for the target the package serves; never the draft or the record. A changed version or a record edited
//! by hand stops the package.
//!
//! ```text
//! cargo test -p cobolt-project-tools --test insight_deploy -- --nocapture
//! ```

use std::path::{Path, PathBuf};

use cobolt_insight::state::{Actor, StateFile, PRODUCTION, TEST};
use cobolt_insight::target::TargetFile;
use cobolt_insight::version::{make_writable, publish_snapshot, VersionInfo};
use cobolt_project_tools::insight_deploy::{app_pages, deployment, Content, Deployment};

const ANA: Actor = Actor { who: "ana", when: "2026-12-14T12:00:00Z" };

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        make_writable(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(tag: &str) -> Dir {
    let root = std::env::temp_dir().join(format!("prc-insight-deploy-{tag}-{}", std::process::id()));
    if root.exists() {
        make_writable(&root);
        std::fs::remove_dir_all(&root).unwrap();
    }
    std::fs::create_dir_all(root.join("insights")).unwrap();
    Dir(root)
}

/// Insight `id` with its draft, `versions` published (each with a page under `bundle/`) and `record` as its state.
fn insight(root: &Path, id: &str, versions: &[u32], record: Option<&StateFile>) -> String {
    let folder = root.join("insights").join(id);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("insight.cins"), "{\"the\": \"draft\"}").unwrap();
    for &n in versions {
        let info = VersionInfo {
            format: 1,
            insight: id.into(),
            number: n,
            label: format!("v{n}"),
            notes: String::new(),
            author: "ana".into(),
            time: "2026-12-14T12:00:00Z".into(),
            draft_hash: "sha256:00".into(),
            player: "2.1.0".into(),
            contract: 3,
        };
        let files = vec![
            ("insight.cins".to_string(), format!("{{\"version\": {n}}}").into_bytes()),
            ("bundle/index.html".to_string(), format!("<p>v{n}</p>").into_bytes()),
            ("bundle/insight.json".to_string(), b"{}".to_vec()),
        ];
        publish_snapshot(&folder.join("versions"), &info, &files).unwrap();
    }
    if let Some(r) = record {
        std::fs::write(folder.join("state.toml"), r.to_toml()).unwrap();
    }
    format!("insights/{id}/insight.cins")
}

fn names(d: &Deployment) -> Vec<&str> {
    let mut n: Vec<&str> = d.files.iter().map(|(n, _)| n.as_str()).collect();
    n.sort();
    n
}

fn made(d: &Deployment, name: &str) -> String {
    match d.files.iter().find(|(n, _)| n == name).map(|(_, c)| c) {
        Some(Content::Made(b)) => String::from_utf8(b.clone()).unwrap(),
        other => panic!("{name}: {other:?}"),
    }
}

/// Spec 117 M12: a Mobile application carries the pages its forms can show, and nothing else of the insights.
#[test]
fn a_mobile_application_carries_the_versions_its_forms_show() {
    let d = dir("app");
    let root = &d.0;
    // v1 on Production, v3 live on Development.
    let v1 = StateFile::create("sales", &ANA).publish(&ANA, None).unwrap().promote(&ANA, TEST, 1, None).unwrap().promote(&ANA, PRODUCTION, 1, None).unwrap();
    let v3 = v1.edit(&ANA).unwrap().publish(&ANA, None).unwrap().edit(&ANA).unwrap().publish(&ANA, None).unwrap();
    let archived = StateFile::create("old", &ANA).publish(&ANA, None).unwrap().archive(&ANA, None).unwrap();
    let only_dev = StateFile::create("pilot", &ANA).publish(&ANA, None).unwrap();
    let listed = vec![insight(root, "sales", &[1, 2, 3], Some(&v3)), insight(root, "old", &[1], Some(&archived)), insight(root, "pilot", &[1], Some(&only_dev))];
    let pages = |texts: &[&str], development: bool| app_pages(root, &listed, texts, development).unwrap();

    // A form with a document: nothing, and nothing to say.
    let none = pages(&["<Property name=\"Source\">data/report.pdf</Property>"], true);
    assert_eq!((none.files.len(), none.notes.len()), (0, 0), "{none:?}");

    // The live version and the pinned one; not v2, not the other insights, not the draft or the record.
    let form = "<Property name=\"Source\">insight:sales</Property> MOVE \"insight:sales@1\" TO VWR-1::Source";
    let run = pages(&[form], true);
    assert_eq!(
        names(&run),
        ["insights/sales/live.json", "insights/sales/v0001/index.html", "insights/sales/v0001/insight.json", "insights/sales/v0003/index.html", "insights/sales/v0003/insight.json"],
        "{:?}",
        run.notes
    );
    assert_eq!(made(&run, "insights/sales/live.json").trim(), r#"{"archived":false,"version":3}"#, "a developer's run shows Development");

    // A release shows what Production serves.
    let release = pages(&["insight:sales"], false);
    assert_eq!((release.target, made(&release, "insights/sales/live.json").trim()), (PRODUCTION, r#"{"archived":false,"version":1}"#));
    assert_eq!(names(&release), ["insights/sales/live.json", "insights/sales/v0001/index.html", "insights/sales/v0001/insight.json"]);

    // A reference completed at run time may name any insight; an archived one says so and has no page.
    let any = pages(&["STRING \"insight:\" WS-NAME INTO WS-SOURCE"], true);
    assert_eq!(any.insights, ["sales", "old", "pilot"]);
    assert_eq!(made(&any, "insights/old/live.json").trim(), r#"{"archived":true,"version":null}"#);
    assert!(!names(&any).iter().any(|n| n.starts_with("insights/old/v")), "{:?}", names(&any));

    // What cannot be shown is said.
    let said = pages(&["insight:sales@9", "insight:nowhere", "insight:pilot"], false).notes.join("\n");
    assert!(said.contains("version 9 of the insight sales") && said.contains("the insight nowhere, which the project does not list") && said.contains("pilot has no version on Production"), "{said}");

    // A version changed by hand stops the Build.
    let file = root.join("insights/sales/versions/v0003/bundle/index.html");
    make_writable(root);
    std::fs::write(&file, "<p>changed</p>").unwrap();
    assert!(app_pages(root, &listed, &["insight:sales"], true).unwrap_err().contains("Version 3 of the insight sales cannot be packaged"));
}

#[test]
fn deploy_carries_every_published_version_and_what_the_target_serves() {
    let d = dir("carry");
    let root = &d.0;
    let v1 = StateFile::create("sales", &ANA).publish(&ANA, None).unwrap();
    let v2 = v1.promote(&ANA, TEST, 1, None).unwrap().promote(&ANA, PRODUCTION, 1, None).unwrap().edit(&ANA).unwrap().publish(&ANA, None).unwrap();
    let archived = StateFile::create("old", &ANA).publish(&ANA, None).unwrap().archive(&ANA, None).unwrap();
    let removed = StateFile::create("gone", &ANA).publish(&ANA, None).unwrap().archive(&ANA, None).unwrap().remove(&ANA, None).unwrap();
    let only_dev = StateFile::create("pilot", &ANA).publish(&ANA, None).unwrap();
    let listed = vec![
        insight(root, "sales", &[1, 2], Some(&v2)),
        insight(root, "old", &[1], Some(&archived)),
        insight(root, "gone", &[1], Some(&removed)),
        insight(root, "pilot", &[1], Some(&only_dev)),
        insight(root, "fresh", &[], None),
    ];
    let dep = deployment(root, &listed).unwrap();
    assert_eq!(dep.target, PRODUCTION, "an insight is on Production, so the package is for Production");
    assert_eq!(dep.insights, ["sales", "old", "pilot"], "Removed and never-published insights are not deployed");
    let n = names(&dep);
    for want in [
        "insights/sales/versions/v0001/version.toml",
        "insights/sales/versions/v0001/SHA256SUMS",
        "insights/sales/versions/v0002/bundle/index.html",
        "insights/sales/target.toml",
        "web/insights/sales/v0001/index.html",
        "web/insights/sales/v0002/insight.json",
        "web/insights/sales/live.json",
        "insights/old/target.toml",
        "web/insights/old/ARCHIVED",
        "web/insights/pilot/live.json",
    ] {
        assert!(n.contains(&want), "{want} is deployed: {n:#?}");
    }
    assert!(!n.iter().any(|f| f.ends_with("/ARCHIVED") && !f.starts_with("web/insights/old/")), "only the archived insight is marked (T60): {n:#?}");
    for (name, _) in &dep.files {
        assert!(!name.ends_with("state.toml") && name != "insights/sales/insight.cins" && !name.contains("/gone/") && !name.contains("/fresh/"), "{name} is not deployed");
        assert!(!name.starts_with("insights/datasources") && !name.starts_with("insights/models"), "{name}");
    }
    // What each target file says, and the page's pointer.
    let sales = TargetFile::from_toml(&made(&dep, "insights/sales/target.toml")).unwrap();
    assert_eq!((sales.target.as_str(), sales.live, sales.versions.as_slice(), sales.archived), (PRODUCTION, Some(1), &[1, 2][..], false), "Production serves v1; v2 is on Development only");
    assert_eq!(made(&dep, "web/insights/sales/live.json").trim(), r#"{"archived":false,"version":1}"#);
    let old = TargetFile::from_toml(&made(&dep, "insights/old/target.toml")).unwrap();
    assert_eq!((old.archived, old.live), (true, None));
    assert_eq!(made(&dep, "web/insights/old/live.json").trim(), r#"{"archived":true,"version":null}"#);
    assert_eq!(TargetFile::from_toml(&made(&dep, "insights/pilot/target.toml")).unwrap().live, None);
    // The notes: the target, the insight with nothing on it, the one never published.
    let notes = dep.notes.join("\n");
    assert!(notes.contains("packaged for Production"), "{notes}");
    assert!(notes.contains("pilot has no version on Production"), "{notes}");
    assert!(notes.contains("fresh was never published"), "{notes}");
    assert!(!notes.contains("old has no version"), "an archived insight is expected to serve nothing: {notes}");
    println!("T59: {} files for {:?}; notes:\n{notes}", dep.files.len(), dep.insights);
}

#[test]
fn deploy_is_for_test_when_nothing_is_on_production() {
    let d = dir("test");
    let tested = StateFile::create("sales", &ANA).publish(&ANA, None).unwrap().promote(&ANA, TEST, 1, None).unwrap();
    let listed = vec![insight(&d.0, "sales", &[1], Some(&tested))];
    let dep = deployment(&d.0, &listed).unwrap();
    assert_eq!(dep.target, TEST);
    assert_eq!(TargetFile::from_toml(&made(&dep, "insights/sales/target.toml")).unwrap().live, Some(1));
    assert!(dep.notes[0].contains("packaged for Test"), "{:?}", dep.notes);
}

#[test]
fn deploy_refuses_a_changed_version_and_an_edited_record() {
    let d = dir("refuse");
    let v1 = StateFile::create("sales", &ANA).publish(&ANA, None).unwrap();
    let listed = vec![insight(&d.0, "sales", &[1], Some(&v1))];
    assert!(deployment(&d.0, &listed).is_ok());

    // A byte changed in a published page.
    let page = d.0.join("insights/sales/versions/v0001/bundle/index.html");
    make_writable(&d.0.join("insights/sales/versions"));
    std::fs::write(&page, "<p>changed</p>").unwrap();
    let e = deployment(&d.0, &listed).unwrap_err();
    assert!(e.contains("Version 1 of the insight sales cannot be packaged") && e.contains("index.html"), "{e}");
    std::fs::write(&page, "<p>v1</p>").unwrap();
    assert!(deployment(&d.0, &listed).is_ok(), "put back, it packages again");

    // The record edited by hand: Production said to serve v1, the hash kept.
    let state = d.0.join("insights/sales/state.toml");
    let text = std::fs::read_to_string(&state).unwrap();
    std::fs::write(&state, text.replace("development = 1", "development = 1\nproduction = 1")).unwrap();
    let e = deployment(&d.0, &listed).unwrap_err();
    assert!(e.contains("state.toml was changed outside the IDE"), "{e}");

    // A list entry outside an insight's folder.
    assert!(deployment(&d.0, &["insights/../x/insight.cins".to_string()]).is_err());
}
