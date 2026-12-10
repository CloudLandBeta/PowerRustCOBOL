// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A folder of `backend/generated/` that one generator owns whole: the identity programs (WASM-009 D4) and the Visual
//! Insights service with its data programs (spec 117 T19). Every path that runs or builds a Backend brings it in line
//! first, so it never lags behind what it is generated from.

use std::path::{Path, PathBuf};

use crate::remote_controls::{is_generated, GENERATED_MARK};

/// Bring `dir` in line with `wanted` (file name, text): each is written unless its text is already there, and a
/// generated file not in the list is removed. `None` removes every generated file, and the folder once nothing of the
/// developer's is left in it. A file without the generated mark is never overwritten or removed: writing over one is
/// refused, naming it. Answers the files written or removed.
pub fn sync(dir: &Path, wanted: Option<&[(String, String)]>) -> Result<Vec<PathBuf>, String> {
    let mut changed = Vec::new();
    let foreign = |p: &Path| -> Result<bool, String> {
        match std::fs::read_to_string(p) {
            Ok(t) => Ok(!is_generated(&t)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(format!("{}: {e}", p.display())),
        }
    };
    let entries = |dir: &Path| -> Result<Vec<PathBuf>, String> {
        let mut found: Vec<PathBuf> = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.filter_map(|e| e.ok().map(|e| e.path())).collect();
        found.sort();
        Ok(found)
    };
    let Some(wanted) = wanted else {
        if !dir.is_dir() {
            return Ok(changed);
        }
        for p in entries(dir)? {
            if p.is_file() && !foreign(&p)? {
                std::fs::remove_file(&p).map_err(|e| format!("{}: {e}", p.display()))?;
                changed.push(p);
            }
        }
        // Gone only when nothing of the developer's is left in it.
        let _ = std::fs::remove_dir(dir);
        return Ok(changed);
    };
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (name, text) in wanted {
        let p = dir.join(name);
        if foreign(&p)? {
            return Err(format!("{} is not a generated file (it has no \"{GENERATED_MARK}\" line): move it out of {}, then build again", p.display(), dir.display()));
        }
        if std::fs::read_to_string(&p).ok().as_deref() == Some(text.as_str()) {
            continue;
        }
        std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))?;
        changed.push(p);
    }
    // A generated file no longer wanted.
    for p in entries(dir)? {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        if p.is_file() && !wanted.iter().any(|(n, _)| *n == name) && !foreign(&p)? {
            std::fs::remove_file(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            changed.push(p);
        }
    }
    Ok(changed)
}
