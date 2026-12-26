// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **What a published version of an insight is made of, as one JSON or XML document** (spec 117 §13, *Export*): for a
//! review, a comparison in another tool or an archive. A package (`insight_package`) is what another project imports;
//! this is for reading, and nothing reads it back.
//!
//! The document holds the version's own files as they are: its pages, visuals and queries (`insight.cins`), its model,
//! data sources, prepared queries and the descriptions of its reference tables and connectors. It holds no data, no
//! program and no credential, since none of those files does.

use cobolt_insight::version::{VersionInfo, SUMS};
use serde_json::{json, Map, Value};

use crate::insight::{self, failed, InsightError};
use crate::ProjectRoot;

const FORMAT: u32 = 1;
const RECORD: &str = "version.toml";

/// How the document is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Json,
    Xml,
}

impl Format {
    /// By the ending of the file it goes to: `.xml` is XML, anything else JSON.
    pub fn of(path: &std::path::Path) -> Format {
        match path.extension() {
            Some(e) if e.eq_ignore_ascii_case("xml") => Format::Xml,
            _ => Format::Json,
        }
    }
}

/// The file name to offer for version `number` of `id`.
pub fn file_name(id: &str, number: u32) -> String {
    format!("{id}-v{number}.json")
}

/// Version `number` of `id` as a document. A version whose files are not the ones it was published with is refused.
pub fn text(root: &ProjectRoot, id: &str, number: u32, format: Format) -> Result<String, InsightError> {
    let dir = insight::verified(root, id, number)?;
    let read = |path: &str| std::fs::read_to_string(dir.join(path)).map_err(|e| failed(format!("{path}: {e}")));
    let info = VersionInfo::from_toml(&read(RECORD)?).map_err(|e| failed(format!("{RECORD}: {e}")))?;
    let mut doc = Map::new();
    doc.insert("format".into(), json!(FORMAT));
    doc.insert("insight".into(), json!(info.insight));
    doc.insert("version".into(), json!({ "number": info.number, "label": info.label, "notes": info.notes, "author": info.author, "time": info.time }));
    // `verified` found every file listed and no other.
    for path in read(SUMS)?.lines().filter_map(|l| l.split_once("  ")).map(|(_, p)| p) {
        let (folder, name) = path.split_once('/').unwrap_or(("", path));
        let Some((stem, ending)) = name.rsplit_once('.') else { continue };
        let part = match (folder, ending) {
            ("", "cins") => "definition",
            ("", "csem") => "model",
            ("datasources", _) => "datasources",
            ("flows", _) => "queries",
            // Beside each description is the table's own data, which is not part of the definition.
            ("reference", e) if e != "csv" => "reference",
            _ => continue,
        };
        let content = read(path)?;
        let value: Result<Value, String> = if ending == "cins" { serde_json::from_str(&content).map_err(|e| e.to_string()) } else { toml::from_str(&content).map_err(|e| e.to_string()) };
        let value = value.map_err(|e| failed(format!("{path}: {e}")))?;
        if folder.is_empty() {
            doc.insert(part.into(), value);
        } else {
            doc.entry(part).or_insert_with(|| json!({}))[stem] = value;
        }
    }
    let doc = Value::Object(doc);
    Ok(match format {
        Format::Json => serde_json::to_string_pretty(&doc).map_err(failed)? + "\n",
        Format::Xml => {
            let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
            element(&mut out, "insight-definition", &doc, 0);
            out
        }
    })
}

/// `value` as the element `name`. A `type` says what is not text, so a reader never has to guess.
fn element(out: &mut String, name: &str, value: &Value, depth: usize) {
    let indent = "  ".repeat(depth);
    // A key that cannot be an element's name (a field called `2026 total`) is an attribute instead.
    let (open, close) = if is_name(name) { (name.to_string(), name) } else { (format!("entry name=\"{}\"", escaped(name)), "entry") };
    match value {
        Value::Null => out.push_str(&format!("{indent}<{open} type=\"null\"/>\n")),
        Value::Bool(b) => out.push_str(&format!("{indent}<{open} type=\"boolean\">{b}</{close}>\n")),
        Value::Number(n) => out.push_str(&format!("{indent}<{open} type=\"number\">{n}</{close}>\n")),
        Value::String(s) => out.push_str(&format!("{indent}<{open}>{}</{close}>\n", escaped(s))),
        Value::Array(items) => {
            out.push_str(&format!("{indent}<{open} type=\"list\">\n"));
            items.iter().for_each(|v| element(out, "item", v, depth + 1));
            out.push_str(&format!("{indent}</{close}>\n"));
        }
        Value::Object(fields) => {
            out.push_str(&format!("{indent}<{open} type=\"group\">\n"));
            fields.iter().for_each(|(k, v)| element(out, k, v, depth + 1));
            out.push_str(&format!("{indent}</{close}>\n"));
        }
    }
}

fn is_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) && !s.to_ascii_lowercase().starts_with("xml") && s != "entry"
}

/// Text as XML 1.0 can carry it: a character it has no way to write becomes `U+FFFD`.
fn escaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\r' => out.push_str("&#13;"),
            '\n' | '\t' => out.push(c),
            c if c.is_control() && (c as u32) < 0x20 || matches!(c, '\u{FFFE}' | '\u{FFFF}') => out.push('\u{FFFD}'),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_value_is_written_as_xml_a_reader_can_take_back() {
        let mut out = String::new();
        element(&mut out, "root", &json!({ "a": "x < y & \"z\"\u{1}", "2026 total": 1.5, "b": [true, null], "entry": {} }), 0);
        for line in ["<root type=\"group\">", "  <a>x &lt; y &amp; &quot;z&quot;\u{FFFD}</a>", "  <entry name=\"2026 total\" type=\"number\">1.5</entry>", "    <item type=\"boolean\">true</item>", "    <item type=\"null\"/>", "  <entry name=\"entry\" type=\"group\">", "</root>"] {
            assert!(out.lines().any(|l| l == line), "{line}\n{out}");
        }
        assert_eq!((Format::of("a/b.XML".as_ref()), Format::of("a/b.json".as_ref()), Format::of("b".as_ref())), (Format::Xml, Format::Json, Format::Json));
    }
}
