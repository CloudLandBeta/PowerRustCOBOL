// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A Visual Insights bundle (spec 117 §5.1, T25): what a version's `bundle/` holds.
//!
//! | File | What it is |
//! |---|---|
//! | `index.html` | The page: a strict CSP, the stylesheet and the page's script, each with its SRI hash |
//! | `insight.css` | Layout grid, cards, the table visual, chips; colors as CSS variables |
//! | `index.js` | The page's script: lays out, asks each visual's data through the host, draws, gestures |
//! | `insight.js` | The part's loader (wasm-bindgen) |
//! | `insight.wasm` | The part: pages, visuals, interaction |
//! | `insight.json` | The frozen document the part renders ([`PlayerDoc`]) |
//! | `manifest.json` | The version, the player and contracts it needs, and every other file's SHA-256 |
//!
//! **Divergence 17:** §5.1 lists five files. The page's script and the part's loader are files of
//! their own because the page's CSP is `script-src 'self'`, as the player's is: no inline script.
//! The version's `SHA256SUMS` (T7) covers the bundle; `manifest.json` is what a host checks before
//! it runs the bundle (A20).
//!
//! Before anything is written, three scans refuse the bundle, naming the file:
//! - the project's secret scan (the Web Build's own rules) over every text the bundle holds;
//! - **A9:** a data source's physical names (connection, `.cidx` and CSV paths, physical table and
//!   column names, [`DataSource::physical_names`]) anywhere in a text, as a whole word;
//! - **T39b:** a query's text, or any text in `insight.json` shaped as a statement (`SELECT … FROM`).
//!   Data access is the Backend's alone: a page names its visual and sends values, and the Backend
//!   builds the statement from the version's own query (operator rule 2026-12-11).

use cobolt_insight::model::{DataSource, Query};
use cobolt_insight::player::{PlayerDoc, PLAYER_FORMAT, QUERY_CONTRACT, SERVICE};
use serde_json::{json, Map, Value};

use crate::{hash, secrets, BundleFile};

mod ask;
mod behind;
mod explain;
mod export;
mod filters;
mod look;
mod notes;
pub mod page;
mod sheets;
mod theme;

/// The format of `manifest.json`.
pub const MANIFEST_FORMAT: u32 = 1;

/// What a bundle is made of.
pub struct InsightBundleInput<'a> {
    /// The frozen document.
    pub doc: &'a PlayerDoc,
    /// The data sources the insight reads: their physical names must not reach the bundle.
    pub sources: &'a [DataSource],
    /// The insight's queries: their text must not reach the bundle (T39b).
    pub queries: &'a [Query],
    /// The version being published.
    pub version: u32,
    /// The player the bundle needs (its `player-build.json` version, as `select_player` pins it).
    pub player: &'a str,
    /// The built part: its loader and its module (`assets/web-player/parts/insight/`).
    pub part_js: &'a [u8],
    pub part_wasm: &'a [u8],
    /// The secret scan's entropy threshold; the Web Build's default when 0.
    pub entropy_len: usize,
}

/// Why a bundle was refused: each problem names its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InsightBundleError {
    pub problems: Vec<String>,
}

impl std::fmt::Display for InsightBundleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "the insight's bundle cannot be built:")?;
        for p in &self.problems {
            writeln!(f, "  - {p}")?;
        }
        Ok(())
    }
}

impl std::error::Error for InsightBundleError {}

/// The bundle's files, in the order of the table above, and the manifest's content.
#[derive(Debug, Clone)]
pub struct InsightBundle {
    pub files: Vec<BundleFile>,
    pub manifest: Value,
}

impl InsightBundle {
    pub fn file(&self, path: &str) -> Option<&BundleFile> {
        self.files.iter().find(|f| f.path == path)
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// `needle` in `hay` as a whole word: not inside a longer name (letters, digits, `_`, `-`, `.`).
fn whole_word(hay: &str, needle: &str) -> bool {
    let part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.');
    hay.match_indices(needle).any(|(i, _)| {
        let before = hay[..i].chars().next_back();
        let after = hay[i + needle.len()..].chars().next();
        !before.is_some_and(part) && !after.is_some_and(part)
    })
}

/// The physical names a page must not show: every source's, less any that is also a logical name
/// (a table or column whose physical name is its logical one, a connection named as its source).
pub fn physical_names(sources: &[DataSource]) -> Vec<(String, String)> {
    let logical: Vec<&str> = sources
        .iter()
        .flat_map(|s| std::iter::once(s.name.as_str()).chain(std::iter::once(s.table.name.as_str())).chain(s.table.columns.iter().map(|c| c.name.as_str())))
        .collect();
    let mut out: Vec<(String, String)> = Vec::new();
    for s in sources {
        for name in s.physical_names() {
            if !logical.contains(&name.as_str()) && !out.iter().any(|(_, n)| *n == name) {
                out.push((s.name.clone(), name));
            }
        }
    }
    out
}

/// `text` with every run of white space made one space, trimmed.
fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every string of `v`, keys included.
fn strings_of(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|x| strings_of(x, out)),
        Value::Object(o) => o.iter().for_each(|(k, x)| {
            out.push(k.clone());
            strings_of(x, out)
        }),
        _ => {}
    }
}

/// Build the bundle of `input`, or say every reason it cannot be.
pub fn assemble_insight_bundle(input: &InsightBundleInput) -> Result<InsightBundle, InsightBundleError> {
    let insight_json = input.doc.to_json();
    let title = esc(&input.doc.insight.name);
    let (css, js) = (page::insight_css(), page::index_js());
    // The page pins every file it runs (P13): a copy served to its frame other than the one checked is not run.
    let html = page::index_html()
        .replace("{{TITLE}}", &title)
        .replace("{{CSS_SRI}}", &hash::sri(css.as_bytes()))
        .replace("{{JS_SRI}}", &hash::sri(js.as_bytes()))
        .replace("{{PART_JS_SRI}}", &hash::sri(input.part_js))
        .replace("{{PART_WASM_SRI}}", &hash::sri(input.part_wasm));

    let mut files = vec![
        BundleFile { path: "index.html".into(), bytes: html.into_bytes() },
        BundleFile { path: "insight.css".into(), bytes: css.into_bytes() },
        BundleFile { path: "index.js".into(), bytes: js.into_bytes() },
        BundleFile { path: "insight.js".into(), bytes: input.part_js.to_vec() },
        BundleFile { path: "insight.wasm".into(), bytes: input.part_wasm.to_vec() },
        BundleFile { path: "insight.json".into(), bytes: insight_json.into_bytes() },
    ];

    // ── the scans, over every text the bundle holds ──────────────────────────
    let mut problems = Vec::new();
    if input.part_wasm.get(..4) != Some(b"\0asm") {
        problems.push("insight.wasm is not a WebAssembly module: build the player's parts first (build_player).".into());
    }
    let texts: Vec<(String, String)> = files.iter().filter(|f| f.path != "insight.wasm").filter_map(|f| std::str::from_utf8(&f.bytes).ok().map(|t| (f.path.clone(), t.to_string()))).collect();
    let entropy = if input.entropy_len == 0 { secrets::DEFAULT_ENTROPY_LEN } else { input.entropy_len };
    // The part's loader is the product's own file, as the player's are in a Web Build.
    let project: Vec<(String, String)> = texts.iter().filter(|(p, _)| p != "insight.js").cloned().collect();
    for f in secrets::scan_project(&project, entropy).into_iter().filter(|f| f.severity == secrets::Severity::Error) {
        problems.push(f.to_string());
    }
    for (source, name) in physical_names(input.sources) {
        for (path, text) in &texts {
            if whole_word(text, &name) {
                problems.push(format!("{path} names `{name}`, a physical name of the data source {source} (A9): pages name logical tables and fields only."));
            }
        }
    }
    // The document's strings as they read once decoded: an escape (`\n`) must not hide a query.
    let doc: Option<Value> = files.iter().find(|f| f.path == "insight.json").and_then(|f| serde_json::from_slice(&f.bytes).ok());
    let mut strings = Vec::new();
    if let Some(d) = &doc {
        strings_of(d, &mut strings);
    }
    let decoded = strings.iter().map(|s| words(s)).collect::<Vec<_>>().join("\n");
    for q in input.queries {
        let wanted = words(&q.text);
        if wanted.is_empty() {
            continue;
        }
        for (path, text) in &texts {
            if words(text).contains(&wanted) || (path == "insight.json" && decoded.contains(&wanted)) {
                problems.push(format!("{path} holds the text of the query {} (T39b): a page names its visual, and the Backend holds and builds the statement.", q.name));
            }
        }
    }
    for s in &strings {
        let w = words(s).to_ascii_uppercase();
        if w.strip_prefix("SELECT ").is_some_and(|after| after.contains(" FROM ") || after.starts_with("FROM ")) {
            problems.push(format!("insight.json holds a statement, “{}” (T39b): a page names its visual, and the Backend holds and builds the statement.", s.chars().take(60).collect::<String>()));
        }
    }
    if !problems.is_empty() {
        return Err(InsightBundleError { problems });
    }

    // ── the manifest: every other file's hash ────────────────────────────────
    let mut hashes = Map::new();
    for f in &files {
        hashes.insert(f.path.clone(), Value::String(hash::sha256_hex(&f.bytes)));
    }
    let manifest = json!({
        "format": MANIFEST_FORMAT,
        "insight": input.doc.insight.id,
        "name": input.doc.insight.name,
        "version": input.version,
        "player": input.player,
        "document": PLAYER_FORMAT,
        "service": SERVICE,
        "contract": QUERY_CONTRACT,
        "files": hashes,
    });
    files.push(BundleFile { path: "manifest.json".into(), bytes: serde_json::to_string_pretty(&manifest).expect("manifest").into_bytes() });
    Ok(InsightBundle { files, manifest })
}

/// Check a bundle's files against its manifest: every file it lists is there with its hash, and no
/// other file is. What a host does before it runs a bundle (A20); each problem names its file.
pub fn verify_insight_bundle(files: &[BundleFile]) -> Result<Value, Vec<String>> {
    let manifest = files.iter().find(|f| f.path == "manifest.json").ok_or_else(|| vec!["manifest.json is missing.".to_string()])?;
    let m: Value = serde_json::from_slice(&manifest.bytes).map_err(|e| vec![format!("manifest.json is not JSON: {e}")])?;
    let listed = m.get("files").and_then(Value::as_object).ok_or_else(|| vec!["manifest.json lists no files.".to_string()])?;
    let mut problems = Vec::new();
    for (path, want) in listed {
        match files.iter().find(|f| &f.path == path) {
            None => problems.push(format!("{path} is missing.")),
            Some(f) if Some(hash::sha256_hex(&f.bytes).as_str()) != want.as_str() => problems.push(format!("{path} was changed after it was published.")),
            Some(_) => {}
        }
    }
    for f in files {
        if f.path != "manifest.json" && !listed.contains_key(&f.path) {
            problems.push(format!("{} is not in the manifest.", f.path));
        }
    }
    if problems.is_empty() {
        Ok(m)
    } else {
        Err(problems)
    }
}

#[cfg(test)]
mod tests {
    use super::whole_word;

    #[test]
    fn whole_words_only() {
        assert!(whole_word("SELECT period_month FROM x", "period_month"));
        assert!(!whole_word("period_month_2", "period_month"));
        assert!(whole_word("\"data/ledger.db\"", "data/ledger.db"));
        assert!(!whole_word("a.public.ledger", "public.ledger"));
        assert!(whole_word("revenue - cost", "revenue - cost"));
    }
}
