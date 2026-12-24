// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Materialized flows** (spec 118 R14, T19): a flow whose `refresh.mode` is `materialized` is run by a refresh,
//! not by every query. A refresh writes the flow's Output rows as an **extract**, a CSV in the Backend's data folder
//! (spec Q3), and a sidecar that says which definition of the flow wrote it, when, and how many rows. A query of the
//! curated dataset then asks one data program, `DS-X-<FLOW>`, generated like any CSV data source's, for the
//! extract's rows; the Output's row and column policies and the personal-data gate apply to them as they apply to a
//! live flow's.
//!
//! - [`csv_path`] and [`meta_path`]: `data/insights/extracts/<flow>.csv` and `.json`, relative to the Backend's
//!   folder, as a CSV data source's `path` is.
//! - [`data_source`]: the extract as the CSV data source the code generator writes `DS-X-<FLOW>` for.
//! - [`write`]: a refresh's rows, written by a temporary file and a rename, the sidecar last.
//! - [`ready`]: the sidecar of the definition being served, or why a query cannot be answered yet.
//!
//! An extract belongs to the definition of the flow that wrote it ([`definition_hash`]): a version whose flow differs
//! from the one last refreshed is refused until it is refreshed in turn, never answered from rows of another shape.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::flow::{Curated, Flow, NodeTable};
use crate::model::{DataSource, SourceKind};

/// The extracts' folder, relative to the Backend's.
pub const EXTRACTS_DIR: &str = "data/insights/extracts";

/// The prefix of an extract's data program name: `DS-X-LEDGER-MONTHLY` for the flow `ledger_monthly`.
pub const SOURCE_PREFIX: &str = "X-";

/// The longest flow name a materialized flow may have: its data program's name is at most 29 characters.
pub const MAX_NAME: usize = 27;

/// The data source name of the flow `flow`'s extract: `X-` and the name in capitals, `_` as `-`.
pub fn source_name(flow: &str) -> String {
    format!("{SOURCE_PREFIX}{}", flow.to_ascii_uppercase().replace('_', "-"))
}

/// The extract's CSV, relative to the Backend's folder.
pub fn csv_path(flow: &str) -> String {
    format!("{EXTRACTS_DIR}/{flow}.csv")
}

/// The extract's sidecar, relative to the Backend's folder.
pub fn meta_path(flow: &str) -> String {
    format!("{EXTRACTS_DIR}/{flow}.json")
}

/// The definition an extract belongs to: the SHA-256 of the flow as its file writes it.
pub fn definition_hash(flow: &Flow) -> String {
    crate::version::sha256_hex(flow.to_json().as_bytes())
}

/// What a refresh wrote, beside the extract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Meta {
    pub flow: String,
    /// [`definition_hash`] of the flow that wrote it.
    pub definition: String,
    pub rows: usize,
    /// When, `YYYY-MM-DDTHH:MM:SSZ`.
    pub refreshed: String,
    /// The extract's columns, the curated fields in order.
    pub columns: Vec<String>,
}

/// The extract of `c` as the CSV data source its data program reads: the curated fields as columns, a header line.
pub fn data_source(c: &Curated) -> DataSource {
    DataSource {
        format: 1,
        name: source_name(&c.table.name),
        kind: SourceKind::Csv,
        connection: None,
        cidx: None,
        path: Some(csv_path(&c.table.name)),
        delimiter: None,
        header: Some(true),
        lang: None,
        program: None,
        cache_seconds: None,
        table: c.table.clone(),
    }
}

/// One value as the extract writes it: NULL empty; text quoted when it holds a comma, a quote or nothing (an empty
/// text is not NULL), with its quotes doubled. A line break would end the record a line-sequential file reads, so it
/// is refused.
fn csv_value(v: Option<&str>, field: &str) -> Result<String, String> {
    let Some(v) = v else { return Ok(String::new()) };
    if v.contains(['\n', '\r']) {
        return Err(format!("A value of {field} holds a line break, which an extract cannot keep. Replace it in a Calculate step."));
    }
    Ok(if v.is_empty() || v.contains([',', '"']) || v.starts_with(' ') || v.ends_with(' ') { format!("\"{}\"", v.replace('"', "\"\"")) } else { v.to_string() })
}

/// The extract's text for `rows` of `c`'s Output: a header of the field names, then one line per row.
pub fn csv_text(c: &Curated, rows: &NodeTable) -> Result<String, String> {
    let fields: Vec<&str> = c.analysis.fields.iter().map(|f| f.name.as_str()).collect();
    let at: Vec<usize> = fields
        .iter()
        .map(|f| rows.columns.iter().position(|col| col.name.eq_ignore_ascii_case(f)).ok_or_else(|| format!("The query {} has no field {f}.", c.table.name)))
        .collect::<Result<_, _>>()?;
    let mut out = fields.join(",");
    out.push('\n');
    for row in &rows.rows {
        let line: Vec<String> = at.iter().zip(&fields).map(|(&i, f)| csv_value(row.get(i).and_then(Option::as_deref), f)).collect::<Result<_, _>>()?;
        out.push_str(&line.join(","));
        out.push('\n');
    }
    Ok(out)
}

/// Writes `rows` as `c`'s extract under `root` (the Backend's folder) and then its sidecar, each by a temporary file
/// and a rename: a query reads the old extract or the new one, and a sidecar never names rows not yet written.
pub fn write(root: &Path, c: &Curated, rows: &NodeTable, now: &str) -> Result<Meta, String> {
    let text = csv_text(c, rows)?;
    let meta = Meta {
        flow: c.table.name.clone(),
        definition: definition_hash(&c.flow),
        rows: rows.rows.len(),
        refreshed: now.to_string(),
        columns: c.analysis.fields.iter().map(|f| f.name.clone()).collect(),
    };
    let json = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())? + "\n";
    replace(&root.join(csv_path(&c.table.name)), text.as_bytes())?;
    replace(&root.join(meta_path(&c.table.name)), json.as_bytes())?;
    Ok(meta)
}

/// The sidecar of `c`'s extract under `root`, when it was written by this definition of the flow; else why a query
/// of it cannot be answered yet.
pub fn ready(root: &Path, c: &Curated) -> Result<Meta, String> {
    let name = &c.table.name;
    let not_yet = format!("The query {name} is materialized and has not been refreshed yet: refresh it (`insight refresh {name}`), or wait for its schedule.");
    let text = std::fs::read_to_string(root.join(meta_path(name))).map_err(|_| not_yet.clone())?;
    let meta: Meta = serde_json::from_str(&text).map_err(|e| format!("{} cannot be read ({e}): refresh the query {name}.", meta_path(name)))?;
    if meta.definition != definition_hash(&c.flow) {
        return Err(format!("The extract of {name} was written by another definition of the query (refreshed {}): refresh it for the one served.", meta.refreshed));
    }
    if !root.join(csv_path(name)).is_file() {
        return Err(not_yet);
    }
    Ok(meta)
}

/// Whether the extract of `c` is due at `now` (seconds since 1970): never written, of another definition, or older
/// than its schedule. A flow with no schedule is never due: it is refreshed on command only.
pub fn due(root: &Path, c: &Curated, now: i64) -> bool {
    let Some(every) = c.flow.refresh.every_minutes else { return false };
    match ready(root, c) {
        Err(_) => true,
        Ok(meta) => crate::state::unix_seconds(&meta.refreshed).is_none_or(|at| now - at >= i64::from(every) * 60),
    }
}

/// Writes `bytes` to `path` by a temporary file beside it and a rename.
fn replace(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let dir = path.parent().ok_or_else(|| format!("{} has no folder", path.display()))?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{} cannot be created: {e}", dir.display()))?;
    let tmp = dir.join(format!(".{}.{}.tmp", path.file_name().and_then(|n| n.to_str()).unwrap_or("extract"), std::process::id()));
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
