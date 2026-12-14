// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **What a Web package carries of the project's insights** (spec 117 M8, T59; plan §10 C1, P11).
//!
//! One package holds the application and its insights. For each insight the project lists that is not Removed:
//!
//! ```text
//! insights/<id>/versions/vNNNN/…   every published version, whole, beside the Backend (what the service reads)
//! insights/<id>/target.toml        what this deployment serves (cobolt_insight::target), hashed
//! web/insights/<id>/vNNNN/…        each version's bundle/, the page the browser loads
//! web/insights/<id>/live.json      { "version": N, "archived": false }, the version the target serves
//! web/insights/<id>/ARCHIVED       an empty file, only when the insight is archived: nginx answers 410 for its page
//! ```
//!
//! The package is for **Production** when an insight has a version there, otherwise for **Test** when one has a version
//! there, otherwise Production, which then serves nothing yet. The notes say which, and which insights serve no version.
//! Every version is checked against its `SHA256SUMS` first (A8), so what is packaged is what Publish scanned for secrets
//! and physical names (A2, A9); a changed one stops the package, naming the file. Never the draft, `state.toml`,
//! `insights/datasources/` or `insights/models/`: a deployment serves versions only (C3).

use std::path::{Path, PathBuf};

use cobolt_insight::state::{is_insight_id, State, StateFile, PRODUCTION, TEST};
use cobolt_insight::target::{TargetFile, TARGET_FILE};
use cobolt_insight::version;

/// One file of the deployment: where it goes in the zip, and its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// A file of the project, copied as it is.
    File(PathBuf),
    /// A file the package makes (`target.toml`, `live.json`).
    Made(Vec<u8>),
}

/// The insights' part of a package.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Deployment {
    /// The target the package serves: `production` or `test`.
    pub target: &'static str,
    /// `(name in the zip, content)`, in the order found.
    pub files: Vec<(String, Content)>,
    /// What the developer should know: the target, and the insights that serve no version.
    pub notes: Vec<String>,
    /// The insights deployed, by id.
    pub insights: Vec<String>,
}

/// The deployment of the insights `listed` (the manifest's `insights` entries, `insights/<id>/insight.cins`) in the
/// project at `project_dir`. An error names what stops the package: a record changed by hand, a version that does not
/// verify.
pub fn deployment(project_dir: &Path, listed: &[String]) -> Result<Deployment, String> {
    let mut records: Vec<(String, StateFile)> = Vec::new();
    let mut notes = Vec::new();
    for rel in listed {
        // Exactly `insights/<id>/insight.cins`: nothing above or beside an insight's own folder is read.
        let parts: Vec<&str> = rel.split(['/', '\\']).collect();
        let id = match parts.as_slice() {
            ["insights", id, "insight.cins"] => id.to_string(),
            _ => String::new(),
        };
        if !is_insight_id(&id) {
            return Err(format!("{rel} is not in an insight's folder (insights/<id>/insight.cins)"));
        }
        let state_path = project_dir.join("insights").join(&id).join("state.toml");
        let text = match std::fs::read_to_string(&state_path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                notes.push(format!("The insight {id} was never published: the package carries nothing of it."));
                continue;
            }
            Err(e) => return Err(format!("insights/{id}/state.toml cannot be read: {e}")),
        };
        let read = StateFile::from_toml(&text).map_err(|e| format!("insights/{id}/state.toml: {e}"))?;
        if read.edited {
            return Err(format!("insights/{id}/state.toml was changed outside the IDE (its hash does not match), so what it serves cannot be trusted. Undo the change, or act on the insight in the IDE, then package again"));
        }
        if read.file.state == State::Removed {
            continue;
        }
        records.push((id, read.file));
    }
    let target = if records.iter().any(|(_, r)| r.live.contains_key(PRODUCTION)) {
        PRODUCTION
    } else if records.iter().any(|(_, r)| r.live.contains_key(TEST)) {
        TEST
    } else {
        PRODUCTION
    };
    let target_name = if target == TEST { "Test" } else { "Production" };
    if !records.is_empty() {
        notes.insert(0, format!("The insights are packaged for {target_name}: each serves the version {target_name} serves, and the package carries every published version."));
    }

    let mut files = Vec::new();
    let mut insights = Vec::new();
    for (id, record) in records {
        let versions_dir = project_dir.join("insights").join(&id).join("versions");
        let mut numbers = Vec::new();
        if versions_dir.is_dir() {
            for e in std::fs::read_dir(&versions_dir).map_err(|e| format!("insights/{id}/versions cannot be read: {e}"))? {
                let name = e.map_err(|e| format!("insights/{id}/versions cannot be read: {e}"))?.file_name().to_string_lossy().into_owned();
                // Only version folders: a publish that failed leaves nothing under another name it would not remove.
                if let Some(n) = name.strip_prefix('v').and_then(|d| d.parse::<u32>().ok()).filter(|n| version::folder_name(*n) == name) {
                    numbers.push(n);
                }
            }
        }
        numbers.sort_unstable();
        for &n in &numbers {
            let dir = versions_dir.join(version::folder_name(n));
            let info = version::verify(&dir).map_err(|e| format!("Version {n} of the insight {id} cannot be packaged: {e}"))?;
            if info.insight != id || info.number != n {
                return Err(format!("insights/{id}/versions/{} holds version {} of {}, not version {n} of {id}", version::folder_name(n), info.number, info.insight));
            }
            let mut found = Vec::new();
            walk(&dir, &dir, &mut found).map_err(|e| format!("insights/{id}/versions/{} cannot be read: {e}", version::folder_name(n)))?;
            for (rel, path) in found {
                if let Some(page) = rel.strip_prefix("bundle/") {
                    files.push((format!("web/insights/{id}/{}/{page}", version::folder_name(n)), Content::File(path.clone())));
                }
                files.push((format!("insights/{id}/versions/{}/{rel}", version::folder_name(n)), Content::File(path)));
            }
        }
        let deployed = TargetFile::of(&record, target, &numbers).expect("a record that is not Removed, on a target");
        if deployed.live.is_none() && !deployed.archived {
            notes.push(format!("The insight {id} has no version on {target_name}: its page will say it is not deployed. Promote one to {target_name} first."));
        }
        let live = serde_json::json!({ "version": deployed.live, "archived": deployed.archived });
        files.push((format!("insights/{id}/{TARGET_FILE}"), Content::Made(deployed.to_toml().into_bytes())));
        files.push((format!("web/insights/{id}/live.json"), Content::Made(format!("{live}\n").into_bytes())));
        if deployed.archived {
            // nginx answers 410 for the insight's page while this file is there (T60).
            files.push((format!("web/insights/{id}/{}", cobolt_web_bundle::csp::INSIGHT_ARCHIVED_MARK), Content::Made(Vec::new())));
        }
        insights.push(id);
    }
    Ok(Deployment { target, files, notes, insights })
}

/// Every file under `dir`, as `(path relative to base with '/', path)`.
fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> std::io::Result<()> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)?.map(|e| e.map(|e| e.path())).collect::<Result<_, _>>()?;
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(base, &p, out)?;
        } else {
            out.push((p.strip_prefix(base).unwrap_or(&p).to_string_lossy().replace('\\', "/"), p));
        }
    }
    Ok(())
}
