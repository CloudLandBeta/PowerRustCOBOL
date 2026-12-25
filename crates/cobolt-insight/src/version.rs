// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Versions of an insight (spec 117 §9; R6, R7, R8, A6, A8).
//!
//! Publishing freezes **everything production needs** in `insights/<id>/versions/vNNNN/`
//! (§9.2): the definition, the model, the data sources, the generated backend programs and the
//! bundle. Nothing done to the draft, the model or the sources afterwards can change what a
//! deployed version serves (A6).
//!
//! ```text
//! versions/v0003/
//!   version.toml          number, label, notes, author, time, draft hash, player and contract
//!   insight.cins          the frozen definition
//!   model.csem            the frozen model
//!   datasources/*.cdsrc   the frozen sources (no credentials)
//!   flows/*.cflow         the frozen prep flows (spec 118 R15)
//!   backend/              the frozen INSIGHT-SERVICE and DS-* programs
//!   bundle/               the web bundle (§5.1), with its own manifest.json
//!   SHA256SUMS            every other file's hash
//! ```
//!
//! `SHA256SUMS` has one line per file, `<64 hex>  <path>`, sorted by path, the format of the
//! release manifests. The files are written read-only. [`verify`] reads them back and names the
//! first file that is changed, missing or not listed (A8); Check and the backend runner call it
//! before a version is deployed or loaded.
//!
//! Restore to Production moves the live pointer in `state.toml` only
//! ([`crate::state::StateFile::restore_live`]); it never touches a version folder.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::model::{toml_file, ModelError};

/// The one format of `version.toml` this version reads.
pub const VERSION_FORMAT: u32 = 1;

/// The file that lists every other file's hash.
pub const SUMS: &str = "SHA256SUMS";

/// The record of a version, `version.toml` (§9.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VersionInfo {
    pub format: u32,
    /// The insight's id.
    pub insight: String,
    /// The version number, from `state.toml`'s `last_version` (never reused).
    pub number: u32,
    /// `v<n>` unless the publisher wrote another.
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    pub author: String,
    /// UTC, `YYYY-MM-DDTHH:MM:SSZ`.
    pub time: String,
    /// `sha256:` and the hex digest of the draft `insight.cins` it was published from.
    pub draft_hash: String,
    /// The lowest player version that may run it (§5.2: an older host refuses it).
    pub player: String,
    /// The backend data contract version (§7.2).
    pub contract: u32,
}

impl VersionInfo {
    pub fn from_toml(text: &str) -> Result<VersionInfo, ModelError> {
        toml_file::read(text, VERSION_FORMAT)
    }

    pub fn to_toml(&self) -> String {
        toml::to_string(self).expect("a version record serialises to TOML")
    }
}

/// `v0001` for 1.
pub fn folder_name(number: u32) -> String {
    format!("v{number:04}")
}

/// The hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(64);
    for b in Sha256::digest(bytes) {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// The text of `SHA256SUMS` for `files` (`(path, bytes)`, paths with `/`): sorted by path.
pub fn sha256sums(files: &[(String, Vec<u8>)]) -> String {
    let mut lines: Vec<(String, String)> = files.iter().map(|(p, b)| (p.clone(), sha256_hex(b))).collect();
    lines.sort();
    lines.iter().map(|(p, h)| format!("{h}  {p}\n")).collect()
}

/// Why a version cannot be written or does not match its hashes.
#[derive(Debug)]
pub enum VersionError {
    /// The folder already exists: version numbers are never reused (§9.2).
    Exists(PathBuf),
    /// A path that would leave the version folder or is not a plain relative path.
    BadPath(String),
    /// A file whose bytes differ from its line in `SHA256SUMS`.
    Changed(String),
    /// A file `SHA256SUMS` lists that is not there.
    Missing(String),
    /// A file that `SHA256SUMS` does not list.
    NotListed(String),
    /// `SHA256SUMS` itself is missing or not in its format.
    BadSums(String),
    Io(PathBuf, std::io::Error),
}

impl fmt::Display for VersionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VersionError::Exists(p) => write!(f, "{} already exists; a version number is never reused", p.display()),
            VersionError::BadPath(p) => write!(f, "`{p}` is not a path inside the version"),
            VersionError::Changed(p) => write!(f, "{p} was modified after the version was published; this version will not deploy or load"),
            VersionError::Missing(p) => write!(f, "{p} is missing from the version; this version will not deploy or load"),
            VersionError::NotListed(p) => write!(f, "{p} was added to the version after it was published; this version will not deploy or load"),
            VersionError::BadSums(why) => write!(f, "{SUMS}: {why}"),
            VersionError::Io(p, e) => write!(f, "{}: {e}", p.display()),
        }
    }
}

impl std::error::Error for VersionError {}

fn io(p: &Path) -> impl FnOnce(std::io::Error) -> VersionError + '_ {
    move |e| VersionError::Io(p.to_path_buf(), e)
}

/// A relative path with `/`, no `..`, no leading `/`, no `:` (a drive on Windows), and not `SHA256SUMS` or
/// `version.toml`.
fn check_rel(p: &str) -> Result<(), VersionError> {
    let ok = !p.is_empty()
        && !p.starts_with('/')
        && !p.contains(['\\', ':', '\0'])
        && p.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
        && p != SUMS
        && p != "version.toml";
    if ok {
        Ok(())
    } else {
        Err(VersionError::BadPath(p.to_string()))
    }
}

/// Writes version `info.number` under `versions` (the insight's `versions/` folder): `files`
/// (`(path, bytes)`), then `version.toml`, then `SHA256SUMS`, then makes every file read-only.
/// Refuses a folder that exists. Returns the folder.
pub fn publish_snapshot(versions: &Path, info: &VersionInfo, files: &[(String, Vec<u8>)]) -> Result<PathBuf, VersionError> {
    for (p, _) in files {
        check_rel(p)?;
    }
    let mut all: Vec<(String, Vec<u8>)> = files.to_vec();
    all.push(("version.toml".to_string(), info.to_toml().into_bytes()));
    all.push((SUMS.to_string(), sha256sums(&all).into_bytes()));
    write_snapshot(versions, info.number, all.iter().map(|(p, b)| (p.as_str(), b.as_slice())))
}

/// Writes a version that was published elsewhere, byte for byte, `SHA256SUMS` and `version.toml` among `files` (by
/// path). It is checked first ([`verify_files`]), keeps its number and becomes read-only. Refuses a folder that exists.
/// Returns the folder.
pub fn install_snapshot(versions: &Path, files: &BTreeMap<String, Vec<u8>>) -> Result<PathBuf, VersionError> {
    let info = verify_files(files)?;
    write_snapshot(versions, info.number, files.iter().map(|(p, b)| (p.as_str(), b.as_slice())))
}

/// Writes `files`, whose paths were checked, as version `number` under `versions`, read-only.
fn write_snapshot<'a>(versions: &Path, number: u32, files: impl Iterator<Item = (&'a str, &'a [u8])>) -> Result<PathBuf, VersionError> {
    let dir = versions.join(folder_name(number));
    if dir.exists() {
        return Err(VersionError::Exists(dir));
    }
    std::fs::create_dir_all(versions).map_err(io(versions))?;
    // Write into a sibling folder and rename, so a failed publish never leaves a half version.
    let partial = versions.join(format!(".{}.partial", folder_name(number)));
    if partial.exists() {
        make_writable(&partial);
        std::fs::remove_dir_all(&partial).map_err(io(&partial))?;
    }
    for (p, bytes) in files {
        let path = partial.join(p);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io(parent))?;
        }
        std::fs::write(&path, bytes).map_err(io(&path))?;
        set_read_only(&path)?;
    }
    std::fs::rename(&partial, &dir).map_err(io(&dir))?;
    Ok(dir)
}

fn set_read_only(p: &Path) -> Result<(), VersionError> {
    let mut perm = std::fs::metadata(p).map_err(io(p))?.permissions();
    perm.set_readonly(true);
    std::fs::set_permissions(p, perm).map_err(io(p))
}

/// Makes every file under `dir` writable again, so the folder can be deleted (permanent deletion
/// of an insight, §8.2, and tests).
pub fn make_writable(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            make_writable(&p);
        } else if let Ok(m) = std::fs::metadata(&p) {
            let mut perm = m.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perm.set_readonly(false);
            let _ = std::fs::set_permissions(&p, perm);
        }
    }
}

/// Checks the version folder `dir` against its `SHA256SUMS`: every listed file is there with its
/// bytes, and no file is there that is not listed. Names the first problem, in path order.
pub fn verify(dir: &Path) -> Result<VersionInfo, VersionError> {
    let sums_path = dir.join(SUMS);
    let text = std::fs::read_to_string(&sums_path).map_err(|_| VersionError::BadSums("missing or not text".into()))?;
    let mut present = Vec::new();
    walk(dir, dir, &mut present);
    check_sums(&text, &present, |p| std::fs::read(dir.join(p)).ok().map(Cow::Owned))?;
    let info = std::fs::read_to_string(dir.join("version.toml")).map_err(io(dir))?;
    VersionInfo::from_toml(&info).map_err(|e| VersionError::BadSums(format!("version.toml: {e}")))
}

/// [`verify`] of a version held in memory, by path, `SHA256SUMS` among its files: a package before it is installed.
pub fn verify_files(files: &BTreeMap<String, Vec<u8>>) -> Result<VersionInfo, VersionError> {
    let text = |p: &str| files.get(p).and_then(|b| std::str::from_utf8(b).ok());
    let sums = text(SUMS).ok_or_else(|| VersionError::BadSums("missing or not text".into()))?;
    let present: Vec<String> = files.keys().cloned().collect();
    check_sums(sums, &present, |p| files.get(p).map(|b| Cow::Borrowed(b.as_slice())))?;
    let info = text("version.toml").ok_or_else(|| VersionError::Missing("version.toml".into()))?;
    VersionInfo::from_toml(info).map_err(|e| VersionError::BadSums(format!("version.toml: {e}")))
}

/// Checks the files `present` against the text of `SHA256SUMS`; `bytes` reads one of them.
fn check_sums<'a>(text: &str, present: &[String], bytes: impl Fn(&str) -> Option<Cow<'a, [u8]>>) -> Result<(), VersionError> {
    let mut listed = BTreeMap::new();
    for (n, line) in text.lines().enumerate() {
        let (hash, path) = line.split_once("  ").ok_or_else(|| VersionError::BadSums(format!("line {} is not `<hash>  <path>`", n + 1)))?;
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(VersionError::BadSums(format!("line {} has no SHA-256", n + 1)));
        }
        if path != "version.toml" {
            check_rel(path).map_err(|_| VersionError::BadSums(format!("line {} names `{path}`", n + 1)))?;
        }
        listed.insert(path.to_string(), hash.to_string());
    }
    let mut problems: Vec<(String, VersionError)> = Vec::new();
    for (path, hash) in &listed {
        match bytes(path) {
            Some(bytes) if sha256_hex(&bytes) == *hash => {}
            Some(_) => problems.push((path.clone(), VersionError::Changed(path.clone()))),
            None => problems.push((path.clone(), VersionError::Missing(path.clone()))),
        }
    }
    for p in present {
        if p != SUMS && !listed.contains_key(p) {
            problems.push((p.clone(), VersionError::NotListed(p.clone())));
        }
    }
    problems.sort_by(|a, b| a.0.cmp(&b.0));
    problems.into_iter().next().map_or(Ok(()), |(_, e)| Err(e))
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(root, &p, out);
        } else if let Ok(rel) = p.strip_prefix(root) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// Test support for the hosts that show an insight (spec 117 T39): an insight published the way
/// the IDE publishes it, with only its definition in each version.
#[doc(hidden)]
pub mod testing {
    use std::path::Path;

    use crate::state::{Actor, StateFile};

    const WHEN: &str = "2026-12-11T00:00:00Z";

    fn actor() -> Actor<'static> {
        Actor { who: "test", when: WHEN }
    }

    /// Writes `insights/<id>/` under `root`: one published version per definition in `versions`
    /// (1, 2, …), the last one live on Development and also the draft, and `state.toml`.
    pub fn publish(root: &Path, id: &str, versions: &[&str]) -> Result<(), String> {
        publish_with(root, id, versions, &[])
    }

    /// [`publish`], each version with the files `more` too.
    pub fn publish_with(root: &Path, id: &str, versions: &[&str], more: &[(String, Vec<u8>)]) -> Result<(), String> {
        let dir = root.join("insights").join(id);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut state = StateFile::create(id, &actor());
        for (i, text) in versions.iter().enumerate() {
            if i > 0 {
                state = state.edit(&actor()).map_err(|e| e.to_string())?;
            }
            state = state.publish(&actor(), None).map_err(|e| e.to_string())?;
            let info = super::VersionInfo {
                format: super::VERSION_FORMAT,
                insight: id.to_string(),
                number: state.last_version,
                label: format!("v{}", state.last_version),
                notes: String::new(),
                author: "test".into(),
                time: WHEN.into(),
                draft_hash: format!("sha256:{}", super::sha256_hex(text.as_bytes())),
                player: "1.0.0".into(),
                contract: 1,
            };
            let mut files = vec![("insight.cins".to_string(), text.as_bytes().to_vec())];
            files.extend_from_slice(more);
            super::publish_snapshot(&dir.join("versions"), &info, &files).map_err(|e| e.to_string())?;
            std::fs::write(dir.join("insight.cins"), text).map_err(|e| e.to_string())?;
        }
        std::fs::write(dir.join("state.toml"), state.to_toml()).map_err(|e| e.to_string())
    }

    /// Archives the insight `id` under `root`.
    pub fn archive(root: &Path, id: &str) -> Result<(), String> {
        let path = root.join("insights").join(id).join("state.toml");
        let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let state = StateFile::from_toml(&text).map_err(|e| e.to_string())?.file;
        let state = state.archive(&actor(), None).map_err(|e| e.to_string())?;
        std::fs::write(&path, state.to_toml()).map_err(|e| e.to_string())
    }
}
