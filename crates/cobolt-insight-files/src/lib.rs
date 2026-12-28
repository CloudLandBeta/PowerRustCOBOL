// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The rows of a **JSON file**, an **Excel workbook** or a **Parquet file**, for a data source of Visual Insights (spec 117
//! M9, T69 and T72).
//!
//! One reader for all: the Backend's (`COBOL::"INSIGHT-FILE-ROWS"`, on the interpreter and in a compiled module) and the
//! IDE's, which lists a file's tables and proposes its columns. What the person sees in the preview is therefore what
//! the Backend reads.
//!
//! A value is text, as every data program hands values back: a number with the digits the file holds, a date as
//! `YYYY-MM-DD`, a boolean as `true` or `false`, and `None` for a missing or null one.

mod aws;
mod excel;
mod fetch;
mod json;
mod parquet;

pub use aws::{sign_in_with, AwsKeys, AwsSignIn};
pub use fetch::{fetch, fetch_with};

use std::path::Path;

use cobolt_insight::files::{Columns, FileAsk, FileKind, Row, Sink};
use cobolt_insight::model::ColumnType;

/// The largest JSON file or workbook read: it is held in memory while it is read. A Parquet file is read a part at a time.
pub const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;

/// How many rows decide which columns a file has.
const LOOK_ROWS: usize = 200;

/// Hands `sink` the rows of `ask`, each with the values of `ask.columns` in their order. It stops, with the sink's own
/// message, at the first row the sink refuses. The [`cobolt_insight::files::ReadRows`] of both engines.
pub fn read(ask: &FileAsk, sink: &mut Sink) -> Result<(), String> {
    named(&ask.path, || match ask.kind {
        FileKind::Json => json::read(&text(&ask.path)?, &ask.table, &ask.columns, sink),
        FileKind::Excel => excel::read(&bytes(&ask.path)?, &ask.table, ask.header, &ask.columns, sink),
        FileKind::Parquet => parquet::read(&ask.path, &ask.table, &ask.columns, sink),
    })
}

/// The tables of a file: the lists of a JSON file by their paths (`$`, `$.data.items`), the sheets of a workbook, `$` for a
/// Parquet file.
pub fn tables(path: &Path, kind: FileKind) -> Result<Vec<String>, String> {
    named(path, || match kind {
        FileKind::Json => json::tables(&text(path)?),
        FileKind::Excel => excel::tables(&bytes(path)?),
        FileKind::Parquet => parquet::tables(path),
    })
}

/// The types a file itself gives the columns of [`look`], in their order; `None` for a kind whose files say none.
pub fn types(path: &Path, kind: FileKind, table: &str) -> Result<Option<Vec<ColumnType>>, String> {
    named(path, || match kind {
        FileKind::Json | FileKind::Excel => Ok(None),
        FileKind::Parquet => Ok(Some(parquet::columns(path, table)?.into_iter().map(|c| c.1).collect())),
    })
}

/// The columns of `table`, as its first rows show them, and its first `limit` rows.
pub fn look(path: &Path, kind: FileKind, table: &str, header: bool, limit: usize) -> Result<(Columns, Vec<Row>), String> {
    named(path, || {
        let source = match kind {
            FileKind::Json => Source::Json(text(path)?),
            FileKind::Excel => Source::Excel(bytes(path)?),
            FileKind::Parquet => Source::Parquet,
        };
        let columns = match &source {
            Source::Json(t) => json::columns(t, table, LOOK_ROWS)?,
            Source::Excel(b) => excel::columns(b, table, header)?,
            Source::Parquet => parquet::columns(path, table)?.into_iter().map(|c| c.0).collect(),
        };
        if columns.is_empty() {
            return Err(format!("{table} has no columns to read"));
        }
        let mut rows = Vec::new();
        let mut full = false;
        let mut take = |row: Row| {
            if rows.len() >= limit {
                full = true;
                return Err(String::new());
            }
            rows.push(row);
            Ok(())
        };
        let read = match &source {
            Source::Json(t) => json::read(t, table, &columns, &mut take),
            Source::Excel(b) => excel::read(b, table, header, &columns, &mut take),
            Source::Parquet => parquet::read(path, table, &columns, &mut take),
        };
        if !full {
            read?;
        }
        Ok((columns, rows))
    })
}

enum Source {
    Json(String),
    Excel(Vec<u8>),
    /// Read from the disk.
    Parquet,
}

/// `work`, its message led by the file's name, and a reader's panic on a malformed file turned into a message.
fn named<T>(path: &Path, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
        .unwrap_or_else(|_| Err("it is damaged and cannot be read".into()))
        .map_err(|e| if e.is_empty() { e } else { format!("{name}: {e}") })
}

fn bytes(path: &Path) -> Result<Vec<u8>, String> {
    let size = std::fs::metadata(path).map_err(|e| cannot(&e))?.len();
    if size > MAX_FILE_BYTES {
        return Err(format!("it has {} MB, and a file of a data source has at most {} MB", size / 1_048_576, MAX_FILE_BYTES / 1_048_576));
    }
    std::fs::read(path).map_err(|e| cannot(&e))
}

fn cannot(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => "there is no such file".into(),
        std::io::ErrorKind::PermissionDenied => "it may not be read".into(),
        _ => format!("it cannot be read ({e})"),
    }
}

/// The file's text, without the byte order mark some programs write first.
fn text(path: &Path) -> Result<String, String> {
    let text = String::from_utf8(bytes(path)?).map_err(|_| "it is not UTF-8 text".to_string())?;
    Ok(match text.strip_prefix('\u{FEFF}') {
        Some(t) => t.to_string(),
        None => text,
    })
}
