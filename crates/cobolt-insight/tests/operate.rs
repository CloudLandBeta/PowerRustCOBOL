// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T64 (§11.4, A7): the operator's commands on an installed application, on a scratch installation laid out
//! as a package and its install script lay it out. A rollback, an archive and a reactivation each move the Backend's
//! `target.toml`, the page's `live.json` and the 410 mark together, are refused when they would serve what is not
//! there or not intact, write nothing when asked for what already is, and leave one audit line each. Prune keeps the
//! newest, the live one and the one before it. The service serves what the commands say, with no restart.
//!
//! ```text
//! cargo test -p cobolt-insight --test operate -- --nocapture
//! ```

use std::path::{Path, PathBuf};

use cobolt_insight::operate::{apply, cli, list, versions, Change, ARCHIVED_MARK, AUDIT_FILE};
use cobolt_insight::state::PRODUCTION;
use cobolt_insight::target::{TargetFile, TARGET_FORMAT};
use cobolt_insight::version::{folder_name, make_writable, publish_snapshot, VersionInfo};

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        make_writable(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An installation deploying `sales` with `carried` versions, `live` on Production.
fn install(tag: &str, carried: &[u32], live: Option<u32>) -> Dir {
    let root = std::env::temp_dir().join(format!("prc-insight-operate-{tag}-{}", std::process::id()));
    if root.exists() {
        make_writable(&root);
        std::fs::remove_dir_all(&root).unwrap();
    }
    let folder = root.join("insights").join("sales");
    let web = root.join("web").join("insights").join("sales");
    for &n in carried {
        let info = VersionInfo {
            format: 1,
            insight: "sales".into(),
            number: n,
            label: format!("v{n}"),
            notes: String::new(),
            author: "ana".into(),
            time: "2026-12-14T12:00:00Z".into(),
            draft_hash: "sha256:00".into(),
            player: "2.1.0".into(),
            contract: 3,
        };
        let page = format!("<p>v{n}</p>");
        publish_snapshot(&folder.join("versions"), &info, &[("insight.cins".to_string(), b"{}".to_vec()), ("bundle/index.html".to_string(), page.clone().into_bytes())]).unwrap();
        std::fs::create_dir_all(web.join(folder_name(n))).unwrap();
        std::fs::write(web.join(folder_name(n)).join("index.html"), page).unwrap();
    }
    let t = TargetFile { format: TARGET_FORMAT, insight: "sales".into(), target: PRODUCTION.into(), live, archived: false, versions: carried.to_vec(), hash: None };
    std::fs::write(folder.join("target.toml"), t.to_toml()).unwrap();
    std::fs::write(web.join("live.json"), format!("{{\"archived\":false,\"version\":{}}}\n", live.map_or("null".into(), |v| v.to_string()))).unwrap();
    Dir(root)
}

fn target(root: &Path) -> TargetFile {
    TargetFile::from_toml(&std::fs::read_to_string(root.join("insights/sales/target.toml")).unwrap()).unwrap()
}

fn live_json(root: &Path) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(root.join("web/insights/sales/live.json")).unwrap()).unwrap()
}

fn audit(root: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(root.join(AUDIT_FILE)).unwrap_or_default().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

fn marked(root: &Path) -> bool {
    root.join("web/insights/sales").join(ARCHIVED_MARK).exists()
}

#[test]
fn operate_rolls_back_archives_and_reactivates_with_one_audit_line_each() {
    let d = install("cycle", &[1, 2, 3], Some(3));
    let root = d.0.as_path();
    assert_eq!(list(root).unwrap().iter().map(|r| (r.id.as_str(), r.target.as_ref().unwrap().live)).collect::<Vec<_>>(), [("sales", Some(3))]);
    let vs = versions(root, "sales").unwrap();
    assert_eq!(vs.iter().map(|c| (c.number, c.info.is_ok(), c.live)).collect::<Vec<_>>(), [(1, true, false), (2, true, false), (3, true, true)]);

    // A rollback (§9.3): the Backend's file and the page's pointer move together.
    let done = apply(root, "sales", Change::Activate(2), "ops", " v3 shows the wrong totals ").unwrap();
    assert!(done.changed && done.message.contains("Version 2 of sales is live on production (was 3)"), "{}", done.message);
    assert_eq!((target(root).live, live_json(root)["version"].as_u64()), (Some(2), Some(2)));
    // Asked again: nothing written, nothing audited.
    assert!(!apply(root, "sales", Change::Activate(2), "ops", "").unwrap().changed);
    assert_eq!(audit(root).len(), 1);

    // Refusals change nothing.
    let before = std::fs::read(root.join("insights/sales/target.toml")).unwrap();
    for (change, says) in [
        (Change::Activate(9), "Version 9 of sales is not installed here (installed: 1, 2, 3)"),
        (Change::Reactivate(1), "sales is not archived"),
        (Change::Prune { keep: 0 }, "--keep must be 1 or more"),
    ] {
        let e = apply(root, "sales", change, "ops", "").unwrap_err();
        assert!(e.contains(says), "{change:?}: {e}");
    }
    assert!(apply(root, "../etc", Change::Archive, "ops", "").unwrap_err().contains("is not an insight's id"));
    assert!(apply(root, "other", Change::Archive, "ops", "").unwrap_err().contains("other is not deployed here"));
    // A version whose files changed after it was published is not pointed at.
    let page = root.join("insights/sales/versions/v0001/bundle/index.html");
    make_writable(&root.join("insights/sales/versions/v0001"));
    std::fs::write(&page, "<p>changed</p>").unwrap();
    let e = apply(root, "sales", Change::Activate(1), "ops", "").unwrap_err();
    assert!(e.contains("Version 1 of sales cannot be trusted") && e.contains("Install the package again"), "{e}");
    assert_eq!(std::fs::read(root.join("insights/sales/target.toml")).unwrap(), before, "a refusal writes nothing");

    // Archive: the page's mark first, then the pointer and the Backend's file.
    let done = apply(root, "sales", Change::Archive, "ops", "").unwrap();
    assert!(done.message.contains("answers 410 Gone"), "{}", done.message);
    let t = target(root);
    assert_eq!((t.archived, t.live, marked(root)), (true, None, true));
    assert_eq!(live_json(root), serde_json::json!({ "archived": true, "version": null }));
    assert!(apply(root, "sales", Change::Activate(3), "ops", "").unwrap_err().contains("sales is archived: reactivate it"));
    assert!(!apply(root, "sales", Change::Archive, "ops", "").unwrap().changed);

    // Reactivate with a version: the mark goes last.
    apply(root, "sales", Change::Reactivate(3), "ops", "").unwrap();
    let t = target(root);
    assert_eq!((t.archived, t.live, marked(root)), (false, Some(3), false));
    assert_eq!(live_json(root), serde_json::json!({ "archived": false, "version": 3 }));

    let lines = audit(root);
    assert_eq!(lines.iter().map(|l| l["action"].as_str().unwrap()).collect::<Vec<_>>(), ["activate", "archive", "reactivate"]);
    for l in &lines {
        assert_eq!((l["kind"].as_str(), l["actor"].as_str(), l["insight"].as_str(), l["target"].as_str()), (Some("audit"), Some("ops"), Some("sales"), Some("production")), "{l}");
        assert!(l["time"].as_str().is_some_and(|t| t.ends_with('Z')), "{l}");
    }
    assert_eq!((lines[0]["live_before"].as_u64(), lines[0]["live"].as_u64()), (Some(3), Some(2)));
    assert_eq!((lines[0]["reason"].as_str(), lines[1]["reason"].as_str()), (Some("v3 shows the wrong totals"), Some("")), "the operator's reason, trimmed (T65)");
    println!("T64: activate, archive and reactivate on one installation; 6 refusals changed nothing; {} audit lines", lines.len());
}

#[test]
fn operate_prune_keeps_the_newest_the_live_one_and_the_one_before_it() {
    let d = install("prune", &[1, 2, 3, 4, 5, 6], Some(3));
    let root = d.0.as_path();
    let done = apply(root, "sales", Change::Prune { keep: 1 }, "ops", "").unwrap();
    assert!(done.message.contains("version 1, 4, 5 removed; 2, 3, 6 kept"), "{}", done.message);
    assert_eq!(target(root).versions, [2, 3, 6]);
    for n in [1, 4, 5] {
        assert!(!root.join("insights/sales/versions").join(folder_name(n)).exists() && !root.join("web/insights/sales").join(folder_name(n)).exists(), "v{n} is gone");
    }
    for n in [2, 3, 6] {
        assert!(root.join("insights/sales/versions").join(folder_name(n)).join("SHA256SUMS").is_file(), "v{n} stays");
    }
    assert_eq!(audit(root)[0]["removed"], serde_json::json!([1, 4, 5]));
    assert!(!apply(root, "sales", Change::Prune { keep: 1 }, "ops", "").unwrap().changed, "nothing more to prune");
    // The rollback target survived: activating it still works.
    apply(root, "sales", Change::Activate(2), "ops", "").unwrap();
}

#[test]
fn operate_the_command_line_reads_as_the_operator_types_it() {
    let d = install("cli", &[1, 2], Some(2));
    let root = d.0.as_path();
    let run = |args: &[&str], default: Option<&Path>| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let code = cli("app-backend", default, &args, "ops", &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    };
    let folder = root.to_str().unwrap();
    let (code, out, _) = run(&["list"], Some(root));
    assert_eq!(code, 0);
    assert!(out.lines().nth(1).is_some_and(|l| l.split_whitespace().collect::<Vec<_>>() == ["sales", "production", "2", "active", "1,", "2"]), "{out}");
    let (code, out, _) = run(&["versions", "sales", "--folder", folder], None);
    assert_eq!(code, 0);
    assert!(out.contains("2 (live)  v2  2026-12-14T12:00:00Z  ana"), "{out}");
    assert_eq!(run(&["activate", "sales", "--version", "1"], Some(root)).0, 0);
    assert_eq!(target(root).live, Some(1));
    let (code, _, err) = run(&["activate", "sales", "--version", "7"], Some(root));
    assert_eq!(code, 1, "a refusal is exit 1");
    assert!(err.contains("not installed here"), "{err}");
    for (args, says) in [
        (&["list"][..], "--folder names the installation folder"),
        (&["activate", "sales", "--folder", folder][..], "is not a command these take"),
        (&["activate", "sales", "--version", "x", "--folder", folder][..], "--version x is not a version number"),
        (&["prune", "sales", "--keep", "0", "--folder", folder][..], "--keep 0 is not a number of versions"),
        (&["launch", "--folder", folder][..], "insight launch --folder"),
        (&["list", "--bogus", "--folder", folder][..], "Unknown option --bogus"),
    ] {
        let (code, _, err) = run(args, None);
        assert_eq!(code, 2, "{args:?}");
        assert!(err.contains(says) && err.contains("usage: app-backend insight list --folder DIR"), "{args:?}: {err}");
    }
    // The notes (M10): listed as text a terminal can show, and deleted whoever wrote them.
    assert!(run(&["notes", "sales"], Some(root)).1.contains("has no notes"));
    assert!(run(&["notes", "sales", "--delete", "1"], Some(root)).2.contains("no note 1"));
    let who = cobolt_insight::notes::Person { id: "u1".into(), name: "Ana".into(), handles: Vec::new() };
    let add = cobolt_insight::notes::NotesAsk::Add { page: "p".into(), visual: String::new(), point: None, reply_to: None, text: "Not for\nhere".into() };
    cobolt_insight::notes::update(&cobolt_insight::notes::file_of(root, "sales", false), |n| Ok((n.apply(&add, &who, "2", "2026-12-24T12:00:00Z")?, ()))).unwrap();
    let (code, out, _) = run(&["notes", "sales"], Some(root));
    assert!(code == 0 && out.contains("version 2  Ana  p") && out.contains("Not for here"), "{out}");
    assert_eq!(run(&["notes", "sales", "--delete", "1", "--reason", "names a customer"], Some(root)).0, 0);
    let audit = std::fs::read_to_string(root.join(AUDIT_FILE)).unwrap();
    assert!(audit.contains(r#""action":"delete-note""#) && !audit.contains("Not for"), "{audit}");
    assert_eq!(run(&["notes", "../x"], Some(root)).0, 1);
    assert_eq!(run(&["list", "--delete", "1"], Some(root)).0, 2);
    // Who may open it (§13): everyone, until the first person or group is named.
    let said = |args: &[&str]| { let (code, out, err) = run(args, Some(root)); (code, out + &err) };
    assert_eq!(said(&["share", "sales"]), (0, "sales is open to everyone who signs in.\n".into()));
    assert_eq!(said(&["share", "sales", "--with", "ana@example.com", "--reason", "board only"]), (0, "sales is shared with person ana@example.com, and no longer with everyone who signs in.\n".into()));
    assert_eq!(said(&["share", "sales", "--with-group", "directors"]), (0, "sales is shared with group directors.\n".into()));
    assert_eq!(said(&["share", "sales", "--with", "Ana@Example.com"]), (0, "sales is already shared with person Ana@Example.com; nothing changed.\n".into()));
    assert_eq!(said(&["share", "sales"]), (0, "person ana@example.com\ngroup directors\n".into()));
    assert_eq!(said(&["share", "sales", "--remove-group", "directors"]).0, 0);
    assert_eq!(said(&["share", "sales", "--remove", "ana@example.com"]).0, 0);
    assert_eq!(said(&["share", "sales"]), (0, "sales is shared with nobody.\n".into()));
    assert_eq!(said(&["share", "sales", "--everyone"]), (0, "sales is shared with everyone.\n".into()));
    assert_eq!(said(&["share", "sales", "--everyone"]), (0, "sales is already shared with everyone; nothing changed.\n".into()));
    let audit = std::fs::read_to_string(root.join(AUDIT_FILE)).unwrap();
    assert!(audit.contains(r#""action":"share""#) && audit.contains(r#""action":"unshare""#) && audit.contains(r#""reason":"board only""#), "{audit}");
    assert_eq!(audit.matches(r#""with":"#).count(), 5, "{audit}");
    assert!(said(&["share", "other"]).0 == 1 && said(&["share", "sales", "--with", " "]).0 == 2 && said(&["list", "--everyone"]).0 == 2);
    assert!(said(&["share", "sales", "--with", "a", "--with", "b"]).1.contains("one change at a time"));
    let (code, out, _) = run(&["--help"], Some(root));
    assert!(code == 0 && out.contains("insight prune <id> --keep N [--reason TEXT] [--folder DIR]"), "{out}");
    assert_eq!(run(&["archive", "sales", "--reason", "replaced by the Q1 insight"], Some(root)).0, 0);
    assert!(std::fs::read_to_string(root.join(AUDIT_FILE)).unwrap().contains(r#""reason":"replaced by the Q1 insight""#));
}

/// What the service asks of the target file it reads at each request (`TargetFile::serves`) follows each change, so a
/// change needs no restart (the service's own reading of the file: `serve_a_deployment_serves_what_its_target_file_says`).
#[test]
fn operate_what_the_service_reads_follows_each_change() {
    let d = install("service", &[1, 2], Some(2));
    let root = d.0.as_path();
    let t = target(root);
    assert!(t.serves(1) && t.serves(2));
    apply(root, "sales", Change::Prune { keep: 1 }, "ops", "").unwrap();
    assert!(target(root).serves(1), "the one before the live one is kept");
    apply(root, "sales", Change::Archive, "ops", "").unwrap();
    let t = target(root);
    assert!(!t.serves(1) && !t.serves(2), "an archived insight serves no version");
}

/// The Backend of a Desktop or Mobile application, installed alone: the insights' pages are in the application, so the
/// commands change what the Backend serves and neither ask for a page nor write one.
#[test]
fn operate_an_applications_backend_has_no_pages_to_change() {
    let d = install("no-pages", &[1, 2, 3], Some(3));
    std::fs::remove_dir_all(d.0.join("web").join("insights")).unwrap();
    let done = |c: Change| apply(&d.0, "sales", c, "ana", "").unwrap_or_else(|e| panic!("{c:?}: {e}")).message;
    done(Change::Activate(2));
    assert_eq!(target(&d.0).live, Some(2));
    let said = done(Change::Archive);
    assert!(target(&d.0).archived && !said.contains("410"), "{said}");
    done(Change::Reactivate(1));
    assert_eq!((target(&d.0).live, target(&d.0).archived), (Some(1), false));
    done(Change::Prune { keep: 1 });
    assert_eq!(target(&d.0).versions, [1, 3]);
    assert!(!d.0.join("web").join("insights").exists(), "no page folder was made");
    assert_eq!(audit(&d.0).len(), 4);
}
