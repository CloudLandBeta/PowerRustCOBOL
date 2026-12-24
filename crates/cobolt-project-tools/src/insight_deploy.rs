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

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use cobolt_forms::viewer_insight::InsightPin;
use cobolt_insight::state::{is_insight_id, State, StateFile, DEVELOPMENT, PRODUCTION, TEST};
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
    /// The target the package serves: `production` or `test`; `development` for an application a developer runs.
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
    let (records, mut notes) = records(project_dir, listed)?;
    let target = target_of(&records);
    let target_name = if target == TEST { "Test" } else { "Production" };
    if !records.is_empty() {
        notes.insert(0, format!("The insights are packaged for {target_name}: each serves the version {target_name} serves, and the package carries every published version."));
    }

    let mut files = Vec::new();
    let mut insights = Vec::new();
    for (id, record) in records {
        let numbers = published(project_dir, &id)?;
        for &n in &numbers {
            for (rel, path) in version_files(project_dir, &id, n)? {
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
        files.push((format!("insights/{id}/{TARGET_FILE}"), Content::Made(deployed.to_toml().into_bytes())));
        files.push((format!("web/insights/{id}/live.json"), live_json(&deployed)));
        if deployed.archived {
            // nginx answers 410 for the insight's page while this file is there (T60).
            files.push((format!("web/insights/{id}/{}", cobolt_web_bundle::csp::INSIGHT_ARCHIVED_MARK), Content::Made(Vec::new())));
        }
        insights.push(id);
    }
    Ok(Deployment { target, files, notes, insights })
}

/// What a Mobile application carries of the project's insights (spec 117 M12): for each insight `texts` (its forms and
/// COBOL sources) name, the page of the version it shows live and of every version a reference pins, with its
/// `live.json`, under `insights/`. A reference the program completes at run time may name any insight, so the package
/// then carries the live version of each. A version's page is megabytes and an application is downloaded whole, so the
/// other versions stay out. `development`: the application a developer runs shows the versions live on Development, as
/// the Preview does; otherwise the target [`deployment`] picks.
pub fn app_pages(project_dir: &Path, listed: &[String], texts: &[&str], development: bool) -> Result<Deployment, String> {
    let named: Vec<_> = texts.iter().flat_map(|t| cobolt_forms::viewer_insight::insights_named(t)).collect();
    if named.is_empty() {
        return Ok(Deployment { target: if development { DEVELOPMENT } else { PRODUCTION }, ..Deployment::default() });
    }
    let any = named.iter().any(Option::is_none);
    let mut wanted: BTreeMap<String, BTreeSet<u32>> = BTreeMap::new();
    for (id, pin) in named.into_iter().flatten() {
        let pins = wanted.entry(id).or_default();
        if let InsightPin::Version(n) = pin {
            pins.insert(n);
        }
    }
    let (records, mut notes) = records(project_dir, listed)?;
    let target = if development { DEVELOPMENT } else { target_of(&records) };
    let target_name = match target {
        DEVELOPMENT => "Development",
        TEST => "Test",
        _ => "Production",
    };
    notes.extend(
        wanted
            .keys()
            .filter(|id| !listed.iter().any(|rel| rel.split(['/', '\\']).nth(1) == Some(id.as_str())))
            .map(|id| format!("A Viewer shows the insight {id}, which the project does not list: the application carries nothing of it.")),
    );
    let mut files = Vec::new();
    let mut insights = Vec::new();
    for (id, record) in records {
        let pins = match wanted.remove(&id) {
            Some(pins) => pins,
            None if any => BTreeSet::new(),
            None => continue,
        };
        let numbers = published(project_dir, &id)?;
        let deployed = TargetFile::of(&record, target, &numbers).expect("a record that is not Removed, on a target");
        if deployed.live.is_none() && !deployed.archived {
            notes.push(format!("The insight {id} has no version on {target_name}: the application will say it is not deployed. Publish it, or promote a version to {target_name}, and build again."));
        }
        for n in pins.iter().filter(|n| !numbers.contains(n)) {
            notes.push(format!("A Viewer shows version {n} of the insight {id}, which was never published: the application carries nothing of it."));
        }
        let live = deployed.live.filter(|_| !deployed.archived);
        for &n in numbers.iter().filter(|n| Some(**n) == live || pins.contains(n)) {
            for (rel, path) in version_files(project_dir, &id, n)? {
                if let Some(page) = rel.strip_prefix("bundle/") {
                    files.push((format!("insights/{id}/{}/{page}", version::folder_name(n)), Content::File(path)));
                }
            }
        }
        files.push((format!("insights/{id}/live.json"), live_json(&deployed)));
        insights.push(id);
    }
    Ok(Deployment { target, files, notes, insights })
}

/// `live.json`: the version the target serves, and whether the insight is archived.
fn live_json(deployed: &TargetFile) -> Content {
    let live = serde_json::json!({ "version": deployed.live, "archived": deployed.archived });
    Content::Made(format!("{live}\n").into_bytes())
}

/// The target a package is for: Production when an insight has a version there, otherwise Test when one has a version
/// there, otherwise Production.
fn target_of(records: &[(String, StateFile)]) -> &'static str {
    if !records.iter().any(|(_, r)| r.live.contains_key(PRODUCTION)) && records.iter().any(|(_, r)| r.live.contains_key(TEST)) {
        TEST
    } else {
        PRODUCTION
    }
}

/// The records of the insights `listed` that were published and are not Removed, and a note for each never published.
fn records(project_dir: &Path, listed: &[String]) -> Result<(Vec<(String, StateFile)>, Vec<String>), String> {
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
    Ok((records, notes))
}

/// The numbers of the insight `id`'s version folders, in order.
fn published(project_dir: &Path, id: &str) -> Result<Vec<u32>, String> {
    let versions_dir = project_dir.join("insights").join(id).join("versions");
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
    Ok(numbers)
}

/// The files of version `n` of the insight `id`, once the version verifies.
fn version_files(project_dir: &Path, id: &str, n: u32) -> Result<Vec<(String, PathBuf)>, String> {
    let dir = project_dir.join("insights").join(id).join("versions").join(version::folder_name(n));
    let info = version::verify(&dir).map_err(|e| format!("Version {n} of the insight {id} cannot be packaged: {e}"))?;
    if info.insight != id || info.number != n {
        return Err(format!("insights/{id}/versions/{} holds version {} of {}, not version {n} of {id}", version::folder_name(n), info.number, info.insight));
    }
    let mut found = Vec::new();
    walk(&dir, &dir, &mut found).map_err(|e| format!("insights/{id}/versions/{} cannot be read: {e}", version::folder_name(n)))?;
    Ok(found)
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
