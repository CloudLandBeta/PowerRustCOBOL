// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Operating a deployed target** (spec 117 §11.4, T64; plan §10.2 C5, P10, P12): the operator's commands on an
//! installed application, run by the installed Backend (`<exe> insight …`) and by `rcrun insight --folder DIR`.
//!
//! An installation, as a package lays it out (`cobolt_project_tools::insight_deploy`) and its install script puts it:
//!
//! ```text
//! <install>/insights/<id>/target.toml      what this deployment serves (crate::target), read by the Backend
//! <install>/insights/<id>/versions/vNNNN/  each version carried, checked against its SHA256SUMS
//! <install>/web/insights/<id>/live.json    the version the insight's page loads, read by the browser
//! <install>/web/insights/<id>/ARCHIVED     present while the insight is archived: nginx answers 410
//! <install>/web/insights/<id>/vNNNN/       each version's page
//! <install>/insights-audit.log             one JSON line per change made here
//! ```
//!
//! A package of a Desktop or Mobile application's Backend has no `web/insights/`: the pages are in the application, and
//! only what the Backend serves changes here.
//!
//! Each change is checked first (the version carried and intact, the insight's state), then written file by file, each
//! by a temporary file and a rename, in the order that never serves what is not there: the Backend's `target.toml`
//! before the page's pointer when a version goes live, the page's mark before the Backend's file when an insight is
//! archived. Nothing needs a restart or a reload: the Backend reads `target.toml` at each request and nginx tests for
//! the mark at each request. Who may run them is who may write the installation folder (P10, as decided in T64: the
//! operating system's permissions are the control; the audit line names the user).

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::sharing::Member;
use crate::state::is_insight_id;
use crate::target::{TargetFile, TARGET_FILE};
use crate::version;

/// The empty file whose presence says an insight is archived; nginx answers 410 for its page while it is there.
pub const ARCHIVED_MARK: &str = "ARCHIVED";

/// Where each change made by these commands is recorded, in the installation folder: one JSON line each.
pub const AUDIT_FILE: &str = "insights-audit.log";

/// An insight as an installation serves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deployed {
    pub id: String,
    /// What its `target.toml` says, or why it cannot be read.
    pub target: Result<TargetFile, String>,
}

/// One version carried by an installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carried {
    pub number: u32,
    /// What its `version.toml` says, once its files are checked, or why they do not check.
    pub info: Result<version::VersionInfo, String>,
    pub live: bool,
}

/// A change to one insight's deployment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Serve this version (a rollback is the same: §9.3).
    Activate(u32),
    /// Serve nothing; the page answers 410.
    Archive,
    /// An archived insight serves this version again.
    Reactivate(u32),
    /// Remove the versions that are not among the newest `keep`, the live one, and the one before it.
    Prune { keep: usize },
}

impl Change {
    fn verb(&self) -> &'static str {
        match self {
            Change::Activate(_) => "activate",
            Change::Archive => "archive",
            Change::Reactivate(_) => "reactivate",
            Change::Prune { .. } => "prune",
        }
    }
}

/// What a change did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    /// What to tell the operator.
    pub message: String,
    /// Whether anything was written (a change asked of what already is writes nothing and is not audited).
    pub changed: bool,
}

fn target_path(root: &Path, id: &str) -> PathBuf {
    root.join("insights").join(id).join(TARGET_FILE)
}

fn web_dir(root: &Path, id: &str) -> PathBuf {
    root.join("web").join("insights").join(id)
}

/// Whether the installation serves the insights' pages: not one of an application's Backend alone.
fn has_pages(root: &Path) -> bool {
    root.join("web").join("insights").is_dir()
}

fn version_dir(root: &Path, id: &str, n: u32) -> PathBuf {
    root.join("insights").join(id).join("versions").join(version::folder_name(n))
}

fn read_target(root: &Path, id: &str) -> Result<TargetFile, String> {
    let path = target_path(root, id);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{id} is not deployed here ({}: {e}).", path.display()))?;
    TargetFile::from_toml(&text).map_err(|e| format!("{id}'s deployment cannot be trusted ({}: {e}).", path.display()))
}

/// Every insight the installation at `root` deploys, by id.
pub fn list(root: &Path) -> Result<Vec<Deployed>, String> {
    let dir = root.join("insights");
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{} cannot be read: {e}", dir.display())),
    };
    let mut ids: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.path().join(TARGET_FILE).is_file())
        .filter_map(|e| e.file_name().to_str().map(str::to_owned))
        .filter(|id| is_insight_id(id))
        .collect();
    ids.sort();
    Ok(ids.into_iter().map(|id| Deployed { target: read_target(root, &id), id }).collect())
}

/// The versions the installation carries of `id`, each checked against its `SHA256SUMS`.
pub fn versions(root: &Path, id: &str) -> Result<Vec<Carried>, String> {
    if !is_insight_id(id) {
        return Err(format!("“{id}” is not an insight's id."));
    }
    let t = read_target(root, id)?;
    Ok(t.versions
        .iter()
        .map(|&n| Carried { number: n, info: version::verify(&version_dir(root, id, n)).map_err(|e| e.to_string()), live: t.live == Some(n) && !t.archived })
        .collect())
}

/// Writes `bytes` to `path` by a temporary file beside it and a rename, so a reader sees the old file or the new one.
fn replace(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().ok_or_else(|| format!("{} has no folder", path.display()))?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{} cannot be created: {e}", dir.display()))?;
    let tmp = dir.join(format!(".{}.{}.tmp", path.file_name().and_then(|n| n.to_str()).unwrap_or("file"), std::process::id()));
    let written = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    written.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{} cannot be written: {e}", path.display())
    })
}

fn live_json(t: &TargetFile) -> String {
    format!("{}\n", serde_json::json!({ "version": t.live, "archived": t.archived }))
}

/// A version that may go live: carried, and its files as published.
fn check_version(root: &Path, id: &str, t: &TargetFile, n: u32) -> Result<(), String> {
    if !t.versions.contains(&n) {
        let carried: Vec<String> = t.versions.iter().map(|v| v.to_string()).collect();
        return Err(format!("Version {n} of {id} is not installed here (installed: {}).", if carried.is_empty() { "none".into() } else { carried.join(", ") }));
    }
    version::verify(&version_dir(root, id, n)).map(|_| ()).map_err(|e| format!("Version {n} of {id} cannot be trusted: {e}. Install the package again."))?;
    if has_pages(root) && !web_dir(root, id).join(version::folder_name(n)).join("index.html").is_file() {
        return Err(format!("Version {n} of {id} has no page under web/insights/{id}/{}/. Install the package again.", version::folder_name(n)));
    }
    Ok(())
}

/// Makes `change` to the deployment of `id` in the installation at `root`, as `actor`, and records it in
/// [`AUDIT_FILE`] with `reason` (the operator's words, or empty). Refused, it changes nothing.
pub fn apply(root: &Path, id: &str, change: Change, actor: &str, reason: &str) -> Result<Done, String> {
    if !is_insight_id(id) {
        return Err(format!("“{id}” is not an insight's id."));
    }
    let before = read_target(root, id)?;
    let mut after = before.clone();
    let pages = has_pages(root);
    let mark = web_dir(root, id).join(ARCHIVED_MARK);
    // The pointer the insight's page reads, when its page is here.
    let point = |t: &TargetFile| if pages { replace(&web_dir(root, id).join("live.json"), live_json(t).as_bytes()) } else { Ok(()) };
    let nothing = |message: String| Ok(Done { message, changed: false });
    let mut removed: Vec<u32> = Vec::new();
    let message = match change {
        Change::Activate(n) => {
            if before.archived {
                return Err(format!("{id} is archived: reactivate it with a version (insight reactivate {id} --version N)."));
            }
            if before.live == Some(n) {
                return nothing(format!("Version {n} of {id} is already live on {}; nothing changed.", before.target));
            }
            check_version(root, id, &before, n)?;
            after.live = Some(n);
            replace(&target_path(root, id), after.to_toml().as_bytes())?;
            point(&after)?;
            format!("Version {n} of {id} is live on {} (was {}).", after.target, before.live.map_or("none".into(), |v| v.to_string()))
        }
        Change::Reactivate(n) => {
            if !before.archived {
                return Err(format!("{id} is not archived: use insight activate {id} --version {n}."));
            }
            check_version(root, id, &before, n)?;
            after.archived = false;
            after.live = Some(n);
            replace(&target_path(root, id), after.to_toml().as_bytes())?;
            point(&after)?;
            match std::fs::remove_file(&mark) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("{} cannot be removed: {e}; {id} serves version {n}, but its page still answers 410.", mark.display())),
            }
            format!("{id} is reactivated on {}: version {n} is live.", after.target)
        }
        Change::Archive => {
            if before.archived {
                return nothing(format!("{id} is already archived; nothing changed."));
            }
            after.archived = true;
            after.live = None;
            if pages {
                replace(&mark, b"")?;
            }
            point(&after)?;
            replace(&target_path(root, id), after.to_toml().as_bytes())?;
            let page = if pages { "its page answers 410 Gone and " } else { "" };
            format!("{id} is archived on {}: {page}the Backend serves none of its versions.", after.target)
        }
        Change::Prune { keep } => {
            if keep == 0 {
                return Err("--keep must be 1 or more.".into());
            }
            let mut kept: Vec<u32> = before.versions.iter().rev().take(keep).copied().collect();
            if let Some(live) = before.live {
                kept.push(live);
                if let Some(prev) = before.versions.iter().filter(|&&v| v < live).max() {
                    kept.push(*prev);
                }
            }
            removed = before.versions.iter().copied().filter(|v| !kept.contains(v)).collect();
            if removed.is_empty() {
                return nothing(format!("{id} keeps all {} of its versions; nothing changed.", before.versions.len()));
            }
            after.versions.retain(|v| !removed.contains(v));
            // The Backend stops serving them before their files go.
            replace(&target_path(root, id), after.to_toml().as_bytes())?;
            let mut left = Vec::new();
            for &n in &removed {
                for dir in [version_dir(root, id, n), web_dir(root, id).join(version::folder_name(n))] {
                    // A published version is read-only (§9.2); a version no longer served may go.
                    version::make_writable(&dir);
                    if let Err(e) = std::fs::remove_dir_all(&dir) {
                        if e.kind() != std::io::ErrorKind::NotFound {
                            left.push(format!("{}: {e}", dir.display()));
                        }
                    }
                }
            }
            let names: Vec<String> = removed.iter().map(|v| v.to_string()).collect();
            let mut m = format!("{id}: version {} removed; {} kept.", names.join(", "), after.versions.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", "));
            if !left.is_empty() {
                m.push_str(&format!(" No longer served, but not deleted: {}.", left.join("; ")));
            }
            m
        }
    };
    let record = serde_json::json!({
        "kind": "audit",
        "time": crate::state::now_utc(),
        "action": change.verb(),
        "actor": actor,
        "reason": reason.trim(),
        "insight": id,
        "target": after.target,
        "live_before": before.live,
        "live": after.live,
        "archived": after.archived,
        "removed": removed,
    });
    let path = root.join(AUDIT_FILE);
    let appended = std::fs::OpenOptions::new().create(true).append(true).open(&path).and_then(|mut f| f.write_all(format!("{record}\n").as_bytes()));
    if let Err(e) = appended {
        return Err(format!("{message} But the audit line could not be written to {}: {e}.", path.display()));
    }
    Ok(Done { message, changed: true })
}

/// Forgets the answers kept for the connector `provider`, or for every one when `None` (spec 118 T20, R21), so the next
/// refresh asks its service again; recorded in [`AUDIT_FILE`]. What a query already shows stays until that refresh.
pub fn clear_cache(root: &Path, provider: Option<&str>, actor: &str, reason: &str) -> Result<Done, String> {
    let removed = crate::enrich::connector::clear(root, provider)?;
    if removed.is_empty() {
        return Ok(Done { message: format!("No answer of {} is kept in {}; nothing changed.", provider.unwrap_or("a connector"), root.display()), changed: false });
    }
    let record = serde_json::json!({ "kind": "audit", "time": crate::state::now_utc(), "action": "clear-cache", "actor": actor, "reason": reason.trim(), "removed": removed });
    let path = root.join(AUDIT_FILE);
    let message = format!("The answers kept for {} are removed: the next refresh asks for them again.", removed.join(", "));
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut f| f.write_all(format!("{record}\n").as_bytes()))
        .map_err(|e| format!("{message} But the audit line could not be written to {}: {e}.", path.display()))?;
    Ok(Done { message, changed: true })
}

/// Deletes the note `note` of `id`, whoever wrote it (M10), recorded in [`AUDIT_FILE`] by its number and its author: what
/// it said is not kept anywhere.
pub fn delete_note(root: &Path, id: &str, note: u64, actor: &str, reason: &str) -> Result<Done, String> {
    let file = notes_file(root, id)?;
    let by = crate::notes::read(&file)?.notes.iter().find(|n| n.id == note && !n.gone()).map(|n| n.by.clone()).ok_or_else(|| format!("{id} has no note {note}."))?;
    crate::notes::update(&file, |n| n.delete(note).map(|()| (true, ())))?;
    let message = format!("The note {note} of {id}, by {by}, is deleted.");
    let record = serde_json::json!({ "kind": "audit", "time": crate::state::now_utc(), "action": "delete-note", "actor": actor, "reason": reason.trim(), "insight": id, "note": note, "by": by });
    append_audit(root, &record).map_err(|e| format!("{message} But {e}"))?;
    Ok(Done { message, changed: true })
}

/// A change to who may open an insight ([`crate::sharing`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Share {
    Add(Member),
    Remove(Member),
    /// No list any more: everyone who signs in.
    Everyone,
}

/// Changes who may open `id`, recorded in [`AUDIT_FILE`].
pub fn share(root: &Path, id: &str, change: Share, actor: &str, reason: &str) -> Result<Done, String> {
    read_target(root, id)?;
    let (action, member) = match &change {
        Share::Add(m) => ("share", m.to_string()),
        Share::Remove(m) => ("unshare", m.to_string()),
        Share::Everyone => ("share", "everyone".into()),
    };
    let (was_open, changed) = crate::sharing::update(&crate::sharing::file_of(root, id), |s| {
        let was_open = s.members.is_none();
        let changed = match change {
            Share::Add(m) => s.add(m)?,
            Share::Remove(m) => s.remove(&m),
            Share::Everyone => s.members.take().is_some(),
        };
        Ok((changed, (was_open, changed)))
    })?;
    if !changed {
        let already = match (action, member.as_str()) {
            ("unshare", m) => format!("{id} is not shared with {m} by name; nothing changed."),
            (_, m) => format!("{id} is already shared with {m}; nothing changed."),
        };
        return Ok(Done { message: already, changed });
    }
    let message = match action {
        "unshare" => format!("{id} is no longer shared with {member}."),
        _ if was_open => format!("{id} is shared with {member}, and no longer with everyone who signs in."),
        _ => format!("{id} is shared with {member}."),
    };
    let record = serde_json::json!({ "kind": "audit", "time": crate::state::now_utc(), "action": action, "actor": actor, "reason": reason.trim(), "insight": id, "with": member });
    append_audit(root, &record).map_err(|e| format!("{message} But {e}"))?;
    Ok(Done { message, changed })
}

fn notes_file(root: &Path, id: &str) -> Result<PathBuf, String> {
    if !is_insight_id(id) {
        return Err(format!("“{id}” is not an insight id."));
    }
    Ok(crate::notes::file_of(root, id, false))
}

/// The audit line of a materialized flow refreshed on the operator's command (spec 118 T19): who, why, the flow and the
/// definition that ran, and the rows written or why none were.
pub fn audit_refresh(root: &Path, actor: &str, reason: &str, insight: &str, version: &str, flow: &str, outcome: &Result<u64, String>) -> Result<(), String> {
    let record = serde_json::json!({
        "kind": "audit",
        "time": crate::state::now_utc(),
        "action": "refresh",
        "actor": actor,
        "reason": reason.trim(),
        "insight": insight,
        "version": version,
        "flow": flow,
        "rows": outcome.as_ref().ok(),
        "error": outcome.as_ref().err(),
    });
    append_audit(root, &record)
}

fn append_audit(root: &Path, record: &serde_json::Value) -> Result<(), String> {
    let path = root.join(AUDIT_FILE);
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut f| f.write_all(format!("{record}\n").as_bytes()))
        .map_err(|e| format!("The audit line could not be written to {}: {e}.", path.display()))
}

/// A batch run of a paper page (spec 117 T82), for its audit line.
#[derive(Debug, Clone, Default)]
pub struct PrintRun {
    pub insight: String,
    pub version: String,
    pub page: String,
    /// Whom it was printed as: the identity whose policies the rows have.
    pub printed_as: String,
    pub groups: Vec<String>,
    /// The claims given beside the name. The names only: a value may be personal.
    pub claims: Vec<String>,
    pub rows: usize,
    pub sheets: usize,
    pub files: usize,
    pub folder: String,
    /// The subscription it was delivered for, by the operator's `insight deliver`.
    pub subscription: Option<String>,
}

/// The audit line of a page printed on the operator's command: who ran it and whom it was printed as, and what was
/// written or why nothing was.
pub fn audit_print(root: &Path, actor: &str, reason: &str, run: &PrintRun, error: Option<&str>) -> Result<(), String> {
    let record = serde_json::json!({
        "kind": "audit",
        "time": crate::state::now_utc(),
        "action": if run.subscription.is_some() { "deliver" } else { "print" },
        "subscription": run.subscription,
        "actor": actor,
        "reason": reason.trim(),
        "insight": run.insight,
        "version": run.version,
        "page": run.page,
        "as": run.printed_as,
        "groups": run.groups,
        "claims": run.claims,
        "rows": run.rows,
        "sheets": run.sheets,
        "files": run.files,
        "folder": run.folder,
        "error": error,
    });
    append_audit(root, &record)
}

/// Who runs the command, as the audit line names them: the user who called `sudo`, else the session's user.
pub fn actor_from_env() -> String {
    ["SUDO_USER", "USER", "USERNAME"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty())).unwrap_or_else(|| "unknown".into())
}

/// The usage of the commands, as `program` (the installed Backend's name, or `rcrun`) is called.
pub fn usage(program: &str, folder_required: bool) -> String {
    let f = if folder_required { " --folder DIR" } else { " [--folder DIR]" };
    // Why, in the audit line.
    let r = " [--reason TEXT]";
    format!(
        "usage: {program} insight list{f}\n       {program} insight versions <id>{f}\n       {program} insight activate <id> --version N{r}{f}\n       {program} insight archive <id>{r}{f}\n       {program} insight reactivate <id> --version N{r}{f}\n       {program} insight prune <id> --keep N{r}{f}\n       {program} insight refresh <query>|--all{r}{f} [--env-file FILE]\n       {program} insight clear-cache <connector>|--all{r}{f}\n       {program} insight notes <id> [--delete N]{r}{f}\n       {program} insight share <id> [--with PERSON | --with-group GROUP | --remove PERSON | --remove-group GROUP | --everyone]{r}{f}\n       {program} insight print <id> --page NAME --as USER --out PATH [options]{r}{f}\n       {program} insight subscriptions{f}\n       {program} insight deliver <subscription> [--to RECIPIENT]{r}{f} [--env-file FILE]\n"
    )
}

/// Runs `args` (what follows `insight`) on the installation at `--folder`, or at `default_root`. Exit codes: 0 done,
/// 1 refused, 2 a usage error.
pub fn cli(program: &str, default_root: Option<&Path>, args: &[String], actor: &str, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let usage_error = |err: &mut dyn Write, what: String| {
        let _ = writeln!(err, "{what}\n{}", usage(program, default_root.is_none()));
        2
    };
    let mut words: Vec<&str> = Vec::new();
    let mut all = false;
    let (mut folder, mut number, mut keep, mut reason): (Option<PathBuf>, Option<u32>, Option<usize>, String) = (None, None, None, String::new());
    let mut delete: Option<u64> = None;
    let mut shares: Vec<Share> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |name: &str| it.next().cloned().ok_or_else(|| format!("{name} needs a value."));
        match a.as_str() {
            "--reason" => match value("--reason") {
                Ok(v) => reason = v,
                Err(e) => return usage_error(err, e),
            },
            "--folder" => match value("--folder") {
                Ok(v) => folder = Some(PathBuf::from(v)),
                Err(e) => return usage_error(err, e),
            },
            "--version" => match value("--version").and_then(|v| v.trim().parse::<u32>().ok().filter(|n| *n > 0).ok_or(format!("--version {v} is not a version number."))) {
                Ok(n) => number = Some(n),
                Err(e) => return usage_error(err, e),
            },
            "--keep" => match value("--keep").and_then(|v| v.trim().parse::<usize>().ok().filter(|n| *n > 0).ok_or(format!("--keep {v} is not a number of versions."))) {
                Ok(n) => keep = Some(n),
                Err(e) => return usage_error(err, e),
            },
            "--delete" => match value("--delete").and_then(|v| v.trim().parse::<u64>().ok().filter(|n| *n > 0).ok_or(format!("--delete {v} is not a note's number."))) {
                Ok(n) => delete = Some(n),
                Err(e) => return usage_error(err, e),
            },
            "--all" => all = true,
            "--everyone" => shares.push(Share::Everyone),
            "--with" | "--with-group" | "--remove" | "--remove-group" => {
                let member = value(a).and_then(|v| if a.ends_with("-group") { Member::group(&v) } else { Member::person(&v) });
                match member {
                    Ok(m) => shares.push(if a.starts_with("--with") { Share::Add(m) } else { Share::Remove(m) }),
                    Err(e) => return usage_error(err, e),
                }
            }
            "-h" | "--help" => {
                let _ = write!(out, "{}", usage(program, default_root.is_none()));
                return 0;
            }
            other if other.starts_with('-') => return usage_error(err, format!("Unknown option {other}.")),
            other => words.push(other),
        }
    }
    let Some(root) = folder.or_else(|| default_root.map(Path::to_path_buf)) else {
        return usage_error(err, "--folder names the installation folder.".into());
    };
    let refused = |err: &mut dyn Write, e: String| {
        let _ = writeln!(err, "{e}");
        1
    };
    if all && words != ["clear-cache"] {
        return usage_error(err, "Unknown option --all.".into());
    }
    if delete.is_some() && words.first() != Some(&"notes") {
        return usage_error(err, "Unknown option --delete.".into());
    }
    if !shares.is_empty() && words.first() != Some(&"share") {
        return usage_error(err, "Those options are insight share's.".into());
    }
    match (words.as_slice(), number, keep) {
        (["share", id], None, None) => match shares.len() {
            0 => match read_target(&root, id).and_then(|_| crate::sharing::read(&crate::sharing::file_of(&root, id))) {
                Ok(s) => {
                    match s.members {
                        None => drop(writeln!(out, "{id} is open to everyone who signs in.")),
                        Some(m) if m.is_empty() => drop(writeln!(out, "{id} is shared with nobody.")),
                        Some(m) => m.iter().for_each(|m| drop(writeln!(out, "{}", plain(&m.to_string())))),
                    }
                    0
                }
                Err(e) => refused(err, e),
            },
            1 => report(share(&root, id, shares.remove(0), actor, &reason), out, err),
            _ => usage_error(err, "insight share makes one change at a time.".into()),
        },
        (["clear-cache"], None, None) if all => report(clear_cache(&root, None, actor, &reason), out, err),
        (["clear-cache", connector], None, None) => report(clear_cache(&root, Some(connector), actor, &reason), out, err),
        (["list"], None, None) => match list(&root) {
            Ok(rows) if rows.is_empty() => {
                let _ = writeln!(out, "No insight is deployed in {}.", root.display());
                0
            }
            Ok(rows) => {
                let _ = writeln!(out, "{:<24} {:<12} {:<9} {:<10} versions", "insight", "target", "live", "state");
                let mut code = 0;
                for r in rows {
                    match r.target {
                        Ok(t) => {
                            let live = t.live.map_or("-".into(), |v| v.to_string());
                            let vs: Vec<String> = t.versions.iter().map(|v| v.to_string()).collect();
                            let _ = writeln!(out, "{:<24} {:<12} {:<9} {:<10} {}", r.id, t.target, live, if t.archived { "archived" } else { "active" }, vs.join(", "));
                        }
                        Err(e) => {
                            code = 1;
                            let _ = writeln!(out, "{:<24} {e}", r.id);
                        }
                    }
                }
                code
            }
            Err(e) => refused(err, e),
        },
        (["versions", id], None, None) => match versions(&root, id) {
            Ok(rows) => {
                let mut code = 0;
                for c in rows {
                    let live = if c.live { " (live)" } else { "" };
                    match c.info {
                        Ok(i) => {
                            let _ = writeln!(out, "{:>5}{live}  {}  {}  {}", c.number, i.label, i.time, i.author);
                        }
                        Err(e) => {
                            code = 1;
                            let _ = writeln!(out, "{:>5}{live}  cannot be trusted: {e}", c.number);
                        }
                    }
                }
                code
            }
            Err(e) => refused(err, e),
        },
        (["notes", id], None, None) => match delete {
            Some(n) => report(delete_note(&root, id, n, actor, &reason), out, err),
            None => match notes_file(&root, id).and_then(|f| crate::notes::read(&f)) {
                Ok(n) if n.notes.is_empty() => {
                    let _ = writeln!(out, "{id} has no notes.");
                    0
                }
                Ok(n) => {
                    for x in &n.notes {
                        let of = x.reply_to.map(|r| format!(" answers {r}")).unwrap_or_default();
                        let on = [x.page.as_str(), x.visual.as_str()].into_iter().chain(x.point.as_ref().map(|p| p.value.as_str())).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" / ");
                        let done = if x.resolved.is_some() { "  resolved" } else { "" };
                        let said = if x.gone() { "(deleted)".to_string() } else { x.text.split_whitespace().collect::<Vec<_>>().join(" ") };
                        let _ = writeln!(out, "{:>5}{of}  {}  version {}  {}  {on}{done}\n       {}", x.id, x.at, x.version, plain(&x.by), plain(&said));
                    }
                    0
                }
                Err(e) => refused(err, e),
            },
        },
        (["activate", id], Some(n), None) => report(apply(&root, id, Change::Activate(n), actor, &reason), out, err),
        (["archive", id], None, None) => report(apply(&root, id, Change::Archive, actor, &reason), out, err),
        (["reactivate", id], Some(n), None) => report(apply(&root, id, Change::Reactivate(n), actor, &reason), out, err),
        (["prune", id], None, Some(k)) => report(apply(&root, id, Change::Prune { keep: k }, actor, &reason), out, err),
        ([], _, _) => usage_error(err, "Which command?".into()),
        _ => usage_error(err, format!("insight {} is not a command these take.", args.join(" "))),
    }
}

/// Text a reader wrote, as a terminal can show it: no control character.
fn plain(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

fn report(done: Result<Done, String>, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    match done {
        Ok(d) => {
            let _ = writeln!(out, "{}", d.message);
            0
        }
        Err(e) => {
            let _ = writeln!(err, "{e}");
            1
        }
    }
}
