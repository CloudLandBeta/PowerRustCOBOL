// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Strict JSON reading and canonical JSON writing for the model's files.
//!
//! **Canonical form.** Object keys in byte order, two spaces of indent, `": "` after a key,
//! one member or element per line, `{}` and `[]` for empty containers, and one newline at the
//! end. Strings are escaped as `serde_json` escapes them (`"`, `\` and control characters; no
//! escape for `/` or non-ASCII). The writer sorts the keys itself, so the form does not depend
//! on whether some other crate in the build turned on `serde_json/preserve_order`.
//!
//! **Errors with a path.** `serde_json` reports where a value failed as a line and column. The
//! reader turns that position back into the path of the member, for example
//! `pages[0].visuals[4].colour`, by walking the text up to it, so a person reading the message
//! knows which field to fix without counting lines.

use std::fmt;

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

/// A model file that could not be read: what was wrong, the JSON path of the member, and
/// where it is in the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelError {
    /// The member, as `pages[0].visuals[4].colour`. Empty for the whole document.
    pub path: String,
    /// What is wrong, in `serde_json`'s words or the model's own.
    pub message: String,
    /// 1-based line, or 0 when the error is not tied to a place in the text.
    pub line: usize,
    /// 1-based column, or 0.
    pub column: usize,
}

impl ModelError {
    /// An error found after the text was read, tied to a member but not to a position.
    pub fn at(path: impl Into<String>, message: impl Into<String>) -> Self {
        ModelError { path: path.into(), message: message.into(), line: 0, column: 0 }
    }
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = if self.path.is_empty() { "the document" } else { &self.path };
        if self.line > 0 {
            write!(f, "{path}: {} (line {}, column {})", self.message, self.line, self.column)
        } else {
            write!(f, "{path}: {}", self.message)
        }
    }
}

impl std::error::Error for ModelError {}

/// Reads `text` as a `T`, refusing what `T` refuses, with the member's path in the error.
pub fn read<T: DeserializeOwned>(text: &str) -> Result<T, ModelError> {
    serde_json::from_str(text).map_err(|e| {
        let (line, column) = (e.line(), e.column());
        let message = strip_position(&e.to_string());
        let missing = message.starts_with("missing field");
        let path = if line == 0 { String::new() } else { path_at(text, line, column, missing) };
        ModelError { path, message, line, column }
    })
}

/// `value` in canonical form (see the module documentation).
pub fn write<T: Serialize>(value: &T) -> String {
    let v = serde_json::to_value(value).expect("the model's types serialise to JSON");
    let mut out = String::new();
    emit(&v, 0, &mut out);
    out.push('\n');
    out
}

/// `serde_json` appends " at line L column C"; the error carries those separately.
fn strip_position(msg: &str) -> String {
    match msg.rfind(" at line ") {
        Some(i) => msg[..i].to_string(),
        None => msg.to_string(),
    }
}

fn emit(v: &Value, depth: usize, out: &mut String) {
    match v {
        Value::Object(m) if m.is_empty() => out.push_str("{}"),
        Value::Array(a) if a.is_empty() => out.push_str("[]"),
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            out.push_str("{\n");
            for (i, k) in keys.iter().enumerate() {
                indent(depth + 1, out);
                out.push_str(&serde_json::to_string(k).expect("a key is a string"));
                out.push_str(": ");
                emit(&m[k.as_str()], depth + 1, out);
                if i + 1 < keys.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            indent(depth, out);
            out.push('}');
        }
        Value::Array(a) => {
            out.push_str("[\n");
            for (i, x) in a.iter().enumerate() {
                indent(depth + 1, out);
                emit(x, depth + 1, out);
                if i + 1 < a.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            indent(depth, out);
            out.push(']');
        }
        other => out.push_str(&serde_json::to_string(other).expect("a scalar serialises")),
    }
}

fn indent(depth: usize, out: &mut String) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

/// One open container while walking the text.
enum Frame {
    Object { key: Option<String>, want_key: bool },
    Array { index: usize },
}

/// The path of the member at `line`/`column` (1-based, columns in bytes as `serde_json`
/// counts them). For a missing field, the error sits at the object's closing brace, so the
/// path is the object itself, not its last member.
fn path_at(text: &str, line: usize, column: usize, missing: bool) -> String {
    let stop = offset_of(text, line, column);
    let b = text.as_bytes();
    let mut stack: Vec<Frame> = Vec::new();
    let mut i = 0;
    while i < stop.min(b.len()) {
        match b[i] {
            b'{' => stack.push(Frame::Object { key: None, want_key: true }),
            b'[' => stack.push(Frame::Array { index: 0 }),
            b'}' | b']' => {
                stack.pop();
            }
            b',' => match stack.last_mut() {
                Some(Frame::Object { want_key, .. }) => *want_key = true,
                Some(Frame::Array { index }) => *index += 1,
                None => {}
            },
            b'"' => {
                let start = i + 1;
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                if let Some(Frame::Object { key, want_key }) = stack.last_mut() {
                    if *want_key {
                        let raw = &text[start..i.min(text.len())];
                        *key = Some(serde_json::from_str(&format!("\"{raw}\"")).unwrap_or_else(|_| raw.to_string()));
                        *want_key = false;
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    if missing {
        if let Some(Frame::Object { key, .. }) = stack.last_mut() {
            *key = None;
        }
    }
    let mut path = String::new();
    for f in &stack {
        match f {
            Frame::Object { key: Some(k), .. } => {
                if !path.is_empty() {
                    path.push('.');
                }
                path.push_str(k);
            }
            Frame::Object { key: None, .. } => {}
            Frame::Array { index } => path.push_str(&format!("[{index}]")),
        }
    }
    path
}

fn offset_of(text: &str, line: usize, column: usize) -> usize {
    let mut off = 0;
    for (n, l) in text.split_inclusive('\n').enumerate() {
        if n + 1 == line {
            return off + column.min(l.len());
        }
        off += l.len();
    }
    text.len()
}
