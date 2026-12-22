// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **What the shipped Studio was built from** (spec 117 T32): the fingerprint `build_studio` records in
//! `assets/insight-studio/studio-build.json`, and `tests/freshness.rs` compares with the tree, so a Studio
//! whose source changed without a rebuild fails a test instead of shipping.
//!
//! The inputs are this crate (its Rust, its page files, its manifest and lock, the build step) and the
//! crates of this repository it links: `cobolt-insight` and the secret scan it uses. Paths are relative to
//! the repository root with `/`, so the same tree gives the same value on every machine.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// The inputs, relative to the repository root. A directory is walked.
pub const INPUTS: &[&str] = &[
    "crates/cobolt-web-player/studio/src",
    "crates/cobolt-web-player/studio/web",
    "crates/cobolt-web-player/studio/examples/build_studio.rs",
    "crates/cobolt-web-player/examples/support",
    "crates/cobolt-web-player/studio/Cargo.toml",
    "crates/cobolt-web-player/studio/Cargo.lock",
    "crates/cobolt-insight/src",
    "crates/cobolt-insight/Cargo.toml",
    "crates/cobolt-secret-scan/src",
    "crates/cobolt-secret-scan/Cargo.toml",
];

/// Source files: Rust, the manifests and lock, and the page's own files.
fn is_source(p: &Path) -> bool {
    matches!(p.extension().and_then(|e| e.to_str()), Some("rs" | "toml" | "lock" | "html" | "js" | "css"))
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if p.is_dir() {
            if name != "target" && !name.starts_with('.') {
                walk(&p, out);
            }
        } else if is_source(&p) {
            out.push(p);
        }
    }
}

/// Every input file under `root`, sorted by relative path.
pub fn input_files(root: &Path) -> Vec<(String, PathBuf)> {
    let mut files = Vec::new();
    for input in INPUTS {
        let p = root.join(input);
        if p.is_dir() {
            walk(&p, &mut files);
        } else if p.is_file() {
            files.push(p);
        }
    }
    let mut named: Vec<(String, PathBuf)> =
        files.into_iter().map(|p| (p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/"), p)).collect();
    named.sort_by(|a, b| a.0.cmp(&b.0));
    named.dedup_by(|a, b| a.0 == b.0);
    named
}

/// The fingerprint of the Studio's source under `root`, in lower-case hex.
pub fn source_fingerprint(root: &Path) -> String {
    let mut all = Sha256::new();
    for (rel, path) in input_files(root) {
        all.update(rel.as_bytes());
        all.update([0]);
        all.update(Sha256::digest(std::fs::read(&path).unwrap_or_default()));
    }
    hex(&all.finalize())
}

/// The SHA-256 of a file, in lower-case hex.
pub fn file_digest(path: &Path) -> String {
    hex(&Sha256::digest(std::fs::read(path).unwrap_or_default()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A change to any input changes the fingerprint; a build folder does not.
    #[test]
    fn the_fingerprint_follows_the_inputs_and_nothing_else() {
        let dir = std::env::temp_dir().join(format!("studio-fp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (rel, text) in [
            ("crates/cobolt-web-player/studio/src/lib.rs", "pub fn a() {}"),
            ("crates/cobolt-web-player/studio/web/index.js", "x()"),
            ("crates/cobolt-insight/src/lib.rs", "pub fn i() {}"),
        ] {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let a = source_fingerprint(&dir);
        std::fs::create_dir_all(dir.join("crates/cobolt-web-player/studio/src/target")).unwrap();
        std::fs::write(dir.join("crates/cobolt-web-player/studio/src/target/x.rs"), "junk").unwrap();
        assert_eq!(source_fingerprint(&dir), a, "a target folder is not source");
        std::fs::write(dir.join("crates/cobolt-web-player/studio/web/index.js"), "y()").unwrap();
        let b = source_fingerprint(&dir);
        assert_ne!(b, a, "the page's script is an input");
        std::fs::write(dir.join("crates/cobolt-insight/src/lib.rs"), "pub fn j() {}").unwrap();
        assert_ne!(source_fingerprint(&dir), b, "the model crate is an input");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
