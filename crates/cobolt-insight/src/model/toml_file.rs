// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Strict reading of the model's TOML files (`.cdsrc`, `.csem`), with no credential in them.
//!
//! Reading takes four steps, each refusing with the path of the key:
//!
//! 1. **The format**, first, so a newer file says so instead of failing on its first new key.
//! 2. **Key names.** A key whose name says it holds a secret (`password`, `api_key`,
//!    `client_secret`, `token`…, [`cobolt_secret_scan::is_secret_name`]) is refused wherever it
//!    is, with a message that says where credentials go. It comes before the typed read so that
//!    the message is about the credential, not about an unknown key.
//! 3. **Values.** The bundle's secret scan ([`cobolt_secret_scan::scan_text`]) runs over the text,
//!    so a credential inside an allowed value (`connection = "postgres://u:pw@host/db"`, a cloud
//!    key in a path) is refused by the same patterns the Build uses. The message names the
//!    pattern, never the value.
//! 4. **The typed read**, refusing unknown keys and wrong values.

use serde::de::DeserializeOwned;

use super::json::ModelError;

/// What a refused credential message says about where credentials belong.
pub const WHERE_CREDENTIALS_GO: &str = "a credential never goes in a project file. A SQL data source names one of the project's SQL Connections, \
     whose password is in the IDE's key store or an environment variable; a file or REST source takes its keys from backend.toml";

/// Reads `text` (the file `file`, for messages) as a `T` whose format is `format`.
pub fn read<T: DeserializeOwned>(text: &str, format: u32) -> Result<T, ModelError> {
    let table: toml::Table = toml::from_str(text).map_err(|e| from_toml(text, &e))?;

    match table.get("format").map(|v| v.as_integer()) {
        Some(Some(f)) if f == i64::from(format) => {}
        Some(Some(f)) => {
            return Err(ModelError::at(
                "format",
                format!("format {f} is not one this version reads (it reads format {format}); open it with a newer PowerRustCOBOL"),
            ))
        }
        Some(None) => return Err(ModelError::at("format", format!("must be the number {format}"))),
        None => return Err(ModelError::at("format", format!("missing; the file starts with format = {format}"))),
    }

    if let Some(path) = secret_key(&toml::Value::Table(table), "") {
        let (line, column) = key_position(text, &path);
        return Err(ModelError { path, message: format!("this key holds a secret; {WHERE_CREDENTIALS_GO}"), line, column });
    }

    if let Some(f) = cobolt_secret_scan::scan_text("", text, 0).into_iter().find(|f| f.severity == cobolt_secret_scan::Severity::Error) {
        let line_start: usize = text.split_inclusive('\n').take(f.line - 1).map(str::len).sum();
        return Err(ModelError {
            path: path_at(text, line_start),
            message: format!("{} found in this value (not shown); {WHERE_CREDENTIALS_GO}", f.pattern),
            line: f.line,
            column: 1,
        });
    }

    toml::from_str(text).map_err(|e| from_toml(text, &e))
}

/// The first key, depth first in key order, whose name says it holds a secret.
fn secret_key(v: &toml::Value, at: &str) -> Option<String> {
    match v {
        toml::Value::Table(t) => t.iter().find_map(|(k, x)| {
            let here = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
            if cobolt_secret_scan::is_secret_name(k) {
                Some(here)
            } else {
                secret_key(x, &here)
            }
        }),
        toml::Value::Array(a) => a.iter().enumerate().find_map(|(i, x)| secret_key(x, &format!("{at}[{i}]"))),
        _ => None,
    }
}

fn from_toml(text: &str, e: &toml::de::Error) -> ModelError {
    let message = e.message().trim().to_string();
    match e.span() {
        Some(span) => {
            let (line, column) = line_col(text, span.start);
            let mut path = path_at(text, span.start);
            // A missing key is reported on its table; the path is the table, not the line's key.
            if message.starts_with("missing field") {
                path = header_at(text, span.start);
            }
            ModelError { path, message, line, column }
        }
        None => ModelError { path: String::new(), message, line: 0, column: 0 },
    }
}

fn line_col(text: &str, offset: usize) -> (usize, usize) {
    let before = &text[..offset.min(text.len())];
    let line = before.matches('\n').count() + 1;
    let column = before.len() - before.rfind('\n').map_or(0, |i| i + 1) + 1;
    (line, column)
}

/// The table header in force at `offset`, as `table.columns[2]`: `[a.b]` names a table, and
/// the n-th `[[a.b]]` names element n of an array of tables.
fn header_at(text: &str, offset: usize) -> String {
    let mut header = String::new();
    let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
    let mut pos = 0;
    for line in text.split_inclusive('\n') {
        if pos > offset {
            break;
        }
        let t = line.trim();
        if let Some(name) = t.strip_prefix("[[").and_then(|r| r.split("]]").next()) {
            let name = name.trim().to_string();
            let n = counts.entry(name.clone()).or_insert(0);
            header = format!("{name}[{n}]");
            *n += 1;
            // A nested array of tables restarts under each new parent element.
            let prefix = format!("{name}.");
            counts.retain(|k, _| !k.starts_with(&prefix));
        } else if let Some(name) = t.strip_prefix('[').and_then(|r| r.split(']').next()) {
            header = name.trim().to_string();
        }
        pos += line.len();
    }
    // `[[table.columns]]` under `[table]`: the parent has no index, so the header reads as is.
    header
}

/// The key path of the line holding `offset`: the header in force, then the line's key.
fn path_at(text: &str, offset: usize) -> String {
    let header = header_at(text, offset);
    let line_start = text[..offset.min(text.len())].rfind('\n').map_or(0, |i| i + 1);
    let line = text[line_start..].lines().next().unwrap_or("");
    let t = line.trim_start();
    if t.starts_with('[') || t.starts_with('#') {
        return header;
    }
    let key = match t.split_once('=') {
        Some((k, _)) => k.trim().split('.').map(|p| p.trim().trim_matches('"')).collect::<Vec<_>>().join("."),
        None => return header,
    };
    if header.is_empty() {
        key
    } else {
        format!("{header}.{key}")
    }
}

/// Where the key at `path` is written, for a message: the first line whose key is the path's
/// last part, under the right header. Falls back to (0, 0).
fn key_position(text: &str, path: &str) -> (usize, usize) {
    let mut off = 0;
    for (n, line) in text.split_inclusive('\n').enumerate() {
        if path_at(text, off) == path && line.contains('=') {
            return (n + 1, line.len() - line.trim_start().len() + 1);
        }
        off += line.len();
    }
    (0, 0)
}
