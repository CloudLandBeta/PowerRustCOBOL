// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A published version's bundle, read for a host that runs it (spec 117 T40, A20).
//!
//! A host serves the page from memory, never from the folder: [`read`] checks the version folder
//! against its `SHA256SUMS`, reads each file of `bundle/` once, checks those bytes against the
//! same sums and against the bundle's own `manifest.json`, and hands back the bytes it checked. A
//! file changed after the check is never served, because the host never reads the folder again.
//!
//! The manifest must name the document format and the request contract this host speaks
//! ([`crate::player::PLAYER_FORMAT`], [`crate::service::QUERY_CONTRACT`]): a version published
//! by an older product is refused with what to do, never run against a Backend that would refuse
//! each of its requests.

use std::collections::BTreeMap;
use std::path::Path;

use crate::version::{sha256_hex, verify, VersionError, VersionInfo};

/// The folder of a version that holds its bundle.
pub const BUNDLE: &str = "bundle";

/// A version's bundle, checked: its files by path inside `bundle/`, and the version's record.
#[derive(Debug, Clone)]
pub struct VerifiedBundle {
    pub info: VersionInfo,
    pub files: BTreeMap<String, Vec<u8>>,
}

impl VerifiedBundle {
    /// A file of the bundle, by its path inside `bundle/`.
    pub fn file(&self, path: &str) -> Option<&[u8]> {
        self.files.get(path).map(Vec::as_slice)
    }
}

/// Why a bundle cannot run. [`std::fmt::Display`] names the file and what to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BundleError {
    /// The version folder does not match its `SHA256SUMS`.
    Version(String),
    /// The version has no `bundle/` (published by a product before T25, or a test's definition only).
    NoBundle,
    /// `bundle/manifest.json` is missing or not the manifest a bundle carries.
    BadManifest(String),
    /// A file of the bundle does not match its manifest, or is not in it.
    Mismatch(String),
    /// The bundle speaks another document format or request contract than this host.
    Older { document: u64, contract: u64 },
}

impl std::fmt::Display for BundleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BundleError::Version(why) => write!(f, "the version's files do not match what was published: {why}"),
            BundleError::NoBundle => write!(f, "the version has no bundle: publish the insight again"),
            BundleError::BadManifest(why) => write!(f, "the bundle's manifest.json {why}"),
            BundleError::Mismatch(why) => write!(f, "the bundle {why}"),
            BundleError::Older { document, contract } => write!(
                f,
                "the version was published for document format {document} and request contract {contract}; this application runs format {} and contract {}: publish the insight again",
                crate::player::PLAYER_FORMAT,
                crate::service::QUERY_CONTRACT
            ),
        }
    }
}

impl std::error::Error for BundleError {}

/// Read and check the bundle of the version folder `dir` (see the module's text).
pub fn read(dir: &Path) -> Result<VerifiedBundle, BundleError> {
    let info = verify(dir).map_err(|e: VersionError| BundleError::Version(e.to_string()))?;
    let sums = std::fs::read_to_string(dir.join("SHA256SUMS")).map_err(|e| BundleError::Version(e.to_string()))?;
    let prefix = format!("{BUNDLE}/");
    let mut files = BTreeMap::new();
    for line in sums.lines() {
        let Some((hash, path)) = line.split_once("  ") else { continue };
        let Some(inner) = path.strip_prefix(&prefix) else { continue };
        let bytes = std::fs::read(dir.join(path)).map_err(|e| BundleError::Version(format!("{path}: {e}")))?;
        // The bytes served are these: checked again, now that they are in memory.
        if sha256_hex(&bytes) != hash {
            return Err(BundleError::Version(format!("{path} changed while it was read")));
        }
        files.insert(inner.to_string(), bytes);
    }
    if files.is_empty() {
        return Err(BundleError::NoBundle);
    }
    check_manifest(&files)?;
    Ok(VerifiedBundle { info, files })
}

/// The bundle's own manifest: every other file listed with its SHA-256 and nothing unlisted, and
/// the format and contract this host speaks.
pub fn check_manifest(files: &BTreeMap<String, Vec<u8>>) -> Result<(), BundleError> {
    let raw = files.get("manifest.json").ok_or_else(|| BundleError::BadManifest("is missing".into()))?;
    let m: serde_json::Value = serde_json::from_slice(raw).map_err(|e| BundleError::BadManifest(format!("is not JSON: {e}")))?;
    let listed = m["files"].as_object().ok_or_else(|| BundleError::BadManifest("lists no files".into()))?;
    for (path, want) in listed {
        match files.get(path) {
            None => return Err(BundleError::Mismatch(format!("lists {path}, which it does not hold"))),
            Some(bytes) if Some(sha256_hex(bytes).as_str()) != want.as_str() => {
                return Err(BundleError::Mismatch(format!("file {path} does not match its manifest")));
            }
            Some(_) => {}
        }
    }
    if let Some(extra) = files.keys().find(|p| p.as_str() != "manifest.json" && !listed.contains_key(p.as_str())) {
        return Err(BundleError::Mismatch(format!("holds {extra}, which its manifest does not list")));
    }
    let document = m["document"].as_u64().unwrap_or(0);
    let contract = m["contract"].as_u64().unwrap_or(0);
    if document != u64::from(crate::player::PLAYER_FORMAT) || contract != u64::from(crate::service::QUERY_CONTRACT) {
        return Err(BundleError::Older { document, contract });
    }
    Ok(())
}
