// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **`insights/<id>/target.toml`: what one deployment serves of an insight** (spec 117 M8; plan §10 C1, C3; T58, T59).
//!
//! A project's `state.toml` records every target's live pointer and the whole history. A deployed Backend needs less,
//! and must not be able to serve more: the package writes one `target.toml` per insight, naming the target the package
//! is for, the version that target serves, whether the insight is archived, and the versions the package carries.
//!
//! ```toml
//! format = 1
//! insight = "sales-performance-2026"
//! target = "production"
//! live = 3
//! archived = false
//! versions = [1, 2, 3]
//! hash = "sha256:…"
//! ```
//!
//! The service reads it where it finds it ([`crate::service`]): an archived insight is refused with *This insight has
//! been archived*, a version the package does not carry is refused as not deployed. Like `state.toml`, the file
//! carries a SHA-256 of its own content, and a file whose hash does not match is refused whole: a deployment that was
//! edited by hand serves nothing of that insight until it is deployed again.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::model::toml_file;
use crate::model::ModelError;
use crate::state::{State, StateFile, TARGETS};

/// The format this version writes and reads.
pub const TARGET_FORMAT: u32 = 1;

/// The file's name, beside the insight's `versions/` in a deployment.
pub const TARGET_FILE: &str = "target.toml";

/// One insight's deployment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetFile {
    pub format: u32,
    pub insight: String,
    /// `test` or `production` (or `development`, for a package of what Development serves).
    pub target: String,
    /// The version the target serves; absent when it serves none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<u32>,
    /// An archived insight serves nothing (§8.1).
    #[serde(default)]
    pub archived: bool,
    /// The versions the deployment carries, ascending: the only ones the Backend serves.
    #[serde(default)]
    pub versions: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
}

impl TargetFile {
    /// The deployment of `state` on `target`, carrying `versions` (sorted, without repeats). A Removed insight is not
    /// deployed at all, so it has none: `None`.
    pub fn of(state: &StateFile, target: &str, versions: &[u32]) -> Option<TargetFile> {
        if state.state == State::Removed || !TARGETS.contains(&target) {
            return None;
        }
        let mut versions = versions.to_vec();
        versions.sort_unstable();
        versions.dedup();
        let archived = state.state == State::Archived;
        // An archived insight serves nothing, whatever pointer its record kept.
        let live = if archived { None } else { state.live.get(target).copied().filter(|n| versions.contains(n)) };
        Some(TargetFile { format: TARGET_FORMAT, insight: state.id.clone(), target: target.to_string(), live, archived, versions, hash: None })
    }

    /// Does the deployment serve version `number`? An archived insight serves none.
    pub fn serves(&self, number: u32) -> bool {
        !self.archived && self.versions.contains(&number)
    }

    /// Reads a `target.toml`. A file that is not valid, or whose hash does not match its content, is an error.
    pub fn from_toml(text: &str) -> Result<TargetFile, ModelError> {
        let file: TargetFile = toml_file::read(text, TARGET_FORMAT)?;
        if file.hash.as_deref() != Some(file.content_hash().as_str()) {
            return Err(ModelError::at("hash", "does not match the file's content: the deployment was changed by hand; deploy it again".to_string()));
        }
        Ok(file)
    }

    /// The file's text, with its hash.
    pub fn to_toml(&self) -> String {
        let mut f = self.clone();
        f.hash = Some(self.content_hash());
        toml::to_string(&f).expect("a target file serialises to TOML")
    }

    /// `sha256:` and the hex digest of the canonical TOML of every key but `hash`.
    pub fn content_hash(&self) -> String {
        let mut f = self.clone();
        f.hash = None;
        let text = toml::to_string(&f).expect("a target file serialises to TOML");
        let mut out = String::from("sha256:");
        for b in Sha256::digest(text.as_bytes()) {
            out.push_str(&format!("{b:02x}"));
        }
        out
    }
}
