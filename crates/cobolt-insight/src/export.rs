// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 §13: the data a page shows, as CSV, JSON, XML or SQL. It is made only of what the Backend answered the page's
//! own requests, so a policy that hides a row or a value hides it here too (§9). The SQL is the rows as INSERT statements:
//! nothing of the query, its tables or its connection is known here.

use std::fmt::Write as _;

use serde_json::{json, Value};

use crate::fields::PageField;
use crate::model::{ColumnType, Page};
use crate::paper::data::BoardData;
use crate::paper::svg::escape;
use crate::paper::Data;
use crate::player::PlayerDoc;

/// A format of data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Csv,
    Json,
    Xml,
    Sql,
}

impl Format {
    /// Their names, in the order a page offers them.
    pub const NAMES: [&'static str; 4] = ["CSV", "JSON", "XML", "SQL"];

    /// The ones `list` names, as [`Format::NAMES`] writes them.
    pub fn listed(list: &[String]) -> Vec<&'static str> {
        Self::NAMES.into_iter().filter(|n| list.iter().any(|w| w.eq_ignore_ascii_case(n))).collect()
    }

    /// The files' extension.
    pub fn extension(self) -> &'static str {
        match self {
            Format::Csv => "csv",
            Format::Json => "json",
            Format::Xml => "xml",
            Format::Sql => "sql",
        }
    }

    /// The format `word` names, in any case.
    pub fn named(word: &str) -> Option<Format> {
        [Format::Csv, Format::Json, Format::Xml, Format::Sql].into_iter().find(|f| f.extension().eq_ignore_ascii_case(word))
    }
}

/// What one visual shows, or the rows of a paper report page.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    /// The visual's id, or the page's.
    pub id: String,
    pub title: String,
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Value>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub name: String,
    pub label: String,
    pub ty: ColumnType,
}

fn column(name: &str, fields: &[PageField]) -> Column {
    let field = fields.iter().find(|f| f.name == name);
    Column { name: name.to_owned(), label: field.map_or(name, |f| &f.label).to_owned(), ty: field.map_or(ColumnType::Text, |f| f.ty) }
}

/// The visuals of a dashboard page that were answered, in the page's order. One whose filters leave no row has none; one
/// that was refused is not here ([`BoardData::said`]).
pub fn of_board(doc: &PlayerDoc, page: &Page, data: &BoardData) -> Vec<Table> {
    let answered = page.visuals.iter().filter_map(|v| {
        let (columns, rows) = match data.answers.get(&v.id) {
            Some(a) => (a.columns.as_slice(), a.rows.clone()),
            None if data.messages.get(&v.id).is_some_and(|m| m == crate::paper::data::NO_DATA) => (&[][..], Vec::new()),
            None => return None,
        };
        let fields = doc.fields_of(v);
        Some(Table { id: v.id.clone(), title: v.title.clone(), columns: columns.iter().map(|c| column(c, fields)).collect(), rows })
    });
    answered.collect()
}

/// What a dashboard page's files do not have, for the person who saves them: the visuals that say something in place of
/// their data, and the ones whose rows the Backend cut.
pub fn left_out(page: &Page, data: &BoardData) -> Vec<String> {
    let mut said = data.said(page);
    said.extend(page.visuals.iter().filter(|v| data.answers.get(&v.id).is_some_and(|a| a.truncated)).map(|v| format!("{}: the Backend left rows out, so they are not in the file", v.title)));
    said
}

/// The rows of a paper report page. A number column's values are numbers again.
pub fn of_rows(page: &Page, fields: &[PageField], data: &Data) -> Table {
    let columns = data.fields.iter().map(|(name, ty)| Column { ty: *ty, ..column(name, fields) }).collect();
    let cell = |(cell, (_, ty)): (&Option<String>, &(String, ColumnType))| match (cell, ty) {
        (None, _) => Value::Null,
        (Some(s), ColumnType::Integer | ColumnType::Decimal) => serde_json::from_str::<serde_json::Number>(s).map_or_else(|_| Value::from(s.as_str()), Value::Number),
        (Some(s), _) => Value::from(s.as_str()),
    };
    let rows = data.rows.iter().map(|r| r.iter().zip(&data.fields).map(cell).collect()).collect();
    Table { id: page.id.clone(), title: page.name.clone(), columns, rows }
}

/// The files `tables` make, each with what its name takes when there are several: CSV holds one table, so a page of several
/// visuals is a file for each, named by the visual's id; the other formats hold them all.
pub fn files(format: Format, doc: &PlayerDoc, version: &str, page: &Page, tables: &[Table]) -> Vec<(Option<String>, String)> {
    let one = |text: String| vec![(None, text)];
    match format {
        Format::Csv if tables.len() == 1 => one(csv(&tables[0])),
        Format::Csv => tables.iter().map(|t| (Some(t.id.clone()), csv(t))).collect(),
        Format::Json => one(json_of(doc, version, page, tables)),
        Format::Xml => one(xml(doc, version, page, tables)),
        Format::Sql => one(sql(page, tables)),
    }
}

/// Writes `files` at `path`: `sales.csv`, or for a file with a part, `sales-<part>.csv`, and answers where each is. Each is
/// written under a name of its own and then renamed, so nobody finds half a file.
pub fn save(path: &std::path::Path, files: &[(Option<String>, Vec<u8>)]) -> Result<Vec<std::path::PathBuf>, String> {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("insight");
    let extension = path.extension().and_then(|s| s.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
    let mut saved = Vec::with_capacity(files.len());
    for (part, bytes) in files {
        let to = part.as_ref().map_or_else(|| path.to_path_buf(), |p| path.with_file_name(format!("{stem}-{p}{extension}")));
        let mut half = to.clone().into_os_string();
        half.push(".part");
        std::fs::write(&half, bytes).and_then(|()| std::fs::rename(&half, &to)).map_err(|e| {
            let _ = std::fs::remove_file(&half);
            format!("could not write {}: {e}", to.display())
        })?;
        saved.push(to);
    }
    Ok(saved)
}

/// A cell as text; `None` for no value.
fn text(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

/// RFC 4180: the column names, then a line for each row. No value is an empty field, and an empty text is `""`.
fn csv(t: &Table) -> String {
    let quoted = |s: &str| if s.is_empty() || s.contains(['"', ',', '\r', '\n']) || s.trim() != s { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_owned() };
    let mut o = String::new();
    let mut line = |cells: Vec<String>| {
        if !cells.is_empty() {
            o.push_str(&cells.join(","));
            o.push_str("\r\n");
        }
    };
    line(t.columns.iter().map(|c| quoted(&c.name)).collect());
    for row in &t.rows {
        line(row.iter().map(|v| text(v).map_or(String::new(), |s| quoted(&s))).collect());
    }
    o
}

fn type_name(ty: ColumnType) -> &'static str {
    match ty {
        ColumnType::Text => "text",
        ColumnType::Integer => "integer",
        ColumnType::Decimal => "decimal",
        ColumnType::Date => "date",
        ColumnType::Boolean => "boolean",
    }
}

fn json_of(doc: &PlayerDoc, version: &str, page: &Page, tables: &[Table]) -> String {
    let tables: Vec<Value> = tables
        .iter()
        .map(|t| {
            let columns: Vec<Value> = t.columns.iter().map(|c| json!({ "name": c.name, "label": c.label, "type": type_name(c.ty) })).collect();
            json!({ "id": t.id, "title": t.title, "columns": columns, "rows": t.rows })
        })
        .collect();
    format!("{:#}\n", json!({ "insight": doc.insight.id, "version": version, "page": page.id, "tables": tables }))
}

fn xml(doc: &PlayerDoc, version: &str, page: &Page, tables: &[Table]) -> String {
    let mut o = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<insight id=\"{}\" version=\"{}\" page=\"{}\">\n", escape(&doc.insight.id), escape(version), escape(&page.id));
    // Writing to a String does not fail.
    for t in tables {
        let _ = writeln!(o, "  <table id=\"{}\" title=\"{}\">", escape(&t.id), escape(&t.title));
        for c in &t.columns {
            let _ = writeln!(o, "    <column name=\"{}\" label=\"{}\" type=\"{}\"/>", escape(&c.name), escape(&c.label), type_name(c.ty));
        }
        for row in &t.rows {
            o.push_str("    <row>");
            for (c, v) in t.columns.iter().zip(row) {
                let _ = match text(v) {
                    Some(s) => write!(o, "<value column=\"{}\">{}</value>", escape(&c.name), escape(&s)),
                    None => write!(o, "<value column=\"{}\" null=\"true\"/>", escape(&c.name)),
                };
            }
            o.push_str("</row>\n");
        }
        o.push_str("  </table>\n");
    }
    o.push_str("</insight>\n");
    o
}

/// A CREATE TABLE and an INSERT for each row, in standard SQL. A table is named by its page and its visual.
fn sql(page: &Page, tables: &[Table]) -> String {
    let mut o = String::new();
    let name = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    // MySQL reads a backslash in a text as the start of an escape unless told not to, so a value could end its own quotes.
    if tables.iter().flat_map(|t| &t.rows).flatten().any(|v| v.as_str().is_some_and(|s| s.contains('\\'))) {
        o.push_str("-- A text here has a backslash. In MySQL, set the SQL mode NO_BACKSLASH_ESCAPES before you run this file.\n\n");
    }
    for t in tables.iter().filter(|t| !t.columns.is_empty()) {
        let table = name(&if t.id == page.id { t.id.clone() } else { format!("{}_{}", page.id, t.id) });
        let columns: Vec<String> = t.columns.iter().enumerate().map(|(i, c)| format!("  {} {}", name(&c.name), sql_type(c.ty, t.rows.iter().filter_map(|r| r.get(i))))).collect();
        let _ = writeln!(o, "CREATE TABLE {table} (\n{}\n);", columns.join(",\n"));
        let names: Vec<String> = t.columns.iter().map(|c| name(&c.name)).collect();
        for row in &t.rows {
            let values: Vec<String> = row
                .iter()
                .map(|v| match v {
                    Value::Null => "NULL".to_owned(),
                    Value::Number(n) => n.to_string(),
                    other => format!("'{}'", text(other).unwrap_or_default().replace('\'', "''")),
                })
                .collect();
            let _ = writeln!(o, "INSERT INTO {table} ({}) VALUES ({});", names.join(", "), values.join(", "));
        }
        o.push('\n');
    }
    o
}

/// The type that holds every one of `values`: a column of numbers holds numbers, and of anything else text. An average of
/// whole numbers has decimals, so the values decide, not the field.
fn sql_type<'a>(ty: ColumnType, values: impl Iterator<Item = &'a Value>) -> String {
    let (mut decimals, mut longest, mut texts) = (0, 1, false);
    for v in values {
        match v {
            Value::Null => {}
            Value::Number(n) => {
                let n = n.to_string();
                decimals = decimals.max(if n.contains(['e', 'E']) { 10 } else { n.split_once('.').map_or(0, |(_, d)| d.len()) });
                longest = longest.max(n.len());
            }
            other => {
                texts = true;
                longest = longest.max(text(other).map_or(0, |s| s.chars().count()));
            }
        }
    }
    match ty {
        ColumnType::Integer | ColumnType::Decimal if !texts && decimals == 0 && ty == ColumnType::Integer => "BIGINT".to_owned(),
        ColumnType::Integer | ColumnType::Decimal if !texts => format!("DECIMAL(31, {})", decimals.clamp(2, 15)),
        _ => format!("VARCHAR({longest})"),
    }
}
