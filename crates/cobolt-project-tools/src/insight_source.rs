// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Adding a data source** (spec 117 §6, R1, A1, A2; T29): what the IDE's wizard and the agent
//! tools share.
//!
//! - **Find** what a source offers: a SQL connection's tables and their columns, a `.cidx`'s
//!   fields and keys, a CSV file's columns. Each becomes a [`Found`] column with a logical name
//!   (lower case, one word), its physical name, a type and, for text, a length.
//! - **Preview** its first [`PREVIEW_ROWS`] rows. Nothing is written: a SQL table is read with a
//!   `SELECT … LIMIT`, an indexed file with `OPEN INPUT`, a CSV file as text.
//! - **Write** the chosen columns as `insights/datasources/<NAME>.cdsrc` ([`add_source`]), record
//!   it in the project's `datasources` list and regenerate the insight programs, so `DS-<NAME>`
//!   exists at once.
//!
//! A `.cdsrc` never holds a credential (A2): a SQL source names one of the project's SQL
//! Connections, whose user and password stay in the IDE's key store or the environment, and the
//! file is read back through [`DataSource::from_toml`], which refuses a key or a value that looks
//! like a secret.

use std::path::{Path, PathBuf};

use cobolt_insight::model::{Column, ColumnType, DataSource, IndexKey, LogicalTable, Sensitivity, SourceKind, DATASOURCE_FORMAT};
use cobolt_runtime::esql::backend::BackendKind;
use cobolt_runtime::esql::SqlValue;
use cobolt_runtime::esql::catalog::Target;

use crate::host::{FileList, ProjectHost};
use crate::ProjectRoot;

/// How many rows a preview shows.
pub const PREVIEW_ROWS: usize = 20;

/// The folder data sources live in.
pub const FOLDER: &str = "insights/datasources";

/// A column a source offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The name queries would use: lower case, one word.
    pub name: String,
    /// The physical name: a SQL column, a COBOL field, a CSV header. Empty for a CSV file with no
    /// header, whose columns are read by position.
    pub from: String,
    pub kind: ColumnType,
    /// Characters, for text, when the source says.
    pub length: Option<u32>,
    /// `.cidx` only: the key it is.
    pub index: Option<IndexKey>,
}

/// The first rows of a source, as text, one value per column of [`Preview::columns`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Preview {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

// ---------------------------------------------------------------------------------------------
// Names

/// `CM-CUST-ID` → `cust_id` (with the record's common prefix `CM-`), `Period Month` →
/// `period_month`, `2024` → `c_2024`: a name [`cobolt_insight::model::is_logical_name`] accepts.
pub fn logical_name(physical: &str, prefix: &str) -> String {
    let rest = physical.strip_prefix(prefix).filter(|r| !r.is_empty()).unwrap_or(physical);
    let mut out = String::new();
    for c in rest.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let out = out.trim_matches('_').to_string();
    match out.chars().next() {
        None => "column".to_string(),
        Some(c) if !c.is_ascii_lowercase() => format!("c_{out}"),
        Some(_) => out,
    }
}

/// `ledger.db`'s table `public.ledger` → `LEDGER`, `targets-2026.csv` → `TARGETS-2026`,
/// `custmast.cidx` → `CUSTMAST`: a name [`cobolt_insight::model::is_source_name`] accepts, or
/// `SOURCE` when nothing is left.
pub fn source_name(hint: &str) -> String {
    let last = hint.rsplit(['/', '\\']).next().unwrap_or(hint);
    let lower = last.to_ascii_lowercase();
    let stem = [".csv", ".tsv", ".txt", ".cidx", ".db", ".sqlite"].iter().find_map(|x| lower.ends_with(x).then(|| &last[..last.len() - x.len()])).unwrap_or(last);
    // `public.ledger`: the table, not its schema.
    let base = stem.rsplit('.').next().unwrap_or(stem);
    let mut out = String::new();
    for c in base.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_uppercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out: String = out.trim_matches('-').chars().take(29).collect::<String>().trim_end_matches('-').to_string();
    match out.chars().next() {
        Some(c) if c.is_ascii_uppercase() && out.len() >= 2 => out,
        Some(_) => format!("S-{out}").chars().take(29).collect::<String>().trim_end_matches('-').to_string(),
        None => "SOURCE".to_string(),
    }
}

/// The prefix every name shares up to and including a hyphen (`CM-` for `CM-CUST-ID`,
/// `CM-REGION`), or nothing.
fn common_prefix(names: &[&str]) -> String {
    let Some(first) = names.first() else { return String::new() };
    let Some(cut) = first.find('-') else { return String::new() };
    let prefix = &first[..=cut];
    if names.len() > 1 && names.iter().all(|n| n.starts_with(prefix) && n.len() > prefix.len()) {
        prefix.to_string()
    } else {
        String::new()
    }
}

/// Gives each name a suffix (`_2`, `_3`) where it repeats one before it.
fn unique(found: &mut [Found]) {
    let mut seen: Vec<String> = Vec::new();
    for f in found.iter_mut() {
        let mut name = f.name.clone();
        let mut n = 2;
        while seen.contains(&name) {
            name = format!("{}_{n}", f.name);
            n += 1;
        }
        f.name = name.clone();
        seen.push(name);
    }
}

// ---------------------------------------------------------------------------------------------
// SQL

/// SQL connection `connection` of the project, with its user and password from `env` (the
/// environment variables a built application reads, which the IDE answers from its key store).
pub fn sql_target(root: &ProjectRoot, connection: &str, env: &dyn Fn(&str) -> Option<String>) -> Result<Target, String> {
    let view = cobolt_compiler::project_manifest_view(root.manifest()).map_err(|e| e.to_string())?;
    let catalog = cobolt_runtime::esql::catalog::SqlCatalog::from_project(root.manifest(), &view.name)?;
    let target = catalog.resolve(connection, env).map_err(|e| e.message.clone())?;
    // A preview never creates a database: a SQLite file that is not there is reported.
    Ok(match target {
        Target::Sqlite { path, .. } => Target::Sqlite { path, create: false },
        other => other,
    })
}

fn kind_of(target: &Target) -> BackendKind {
    match target {
        Target::Sqlite { .. } => BackendKind::Sqlite,
        Target::ConnString(s) => BackendKind::of(s),
        Target::Server { kind, .. } => *kind,
    }
}

/// `schema.table` quoted for the database: each part in double quotes (backticks for MySQL), a
/// quote inside doubled.
fn quoted(kind: BackendKind, name: &str) -> String {
    let q = if kind == BackendKind::MySql { '`' } else { '"' };
    name.split('.').map(|part| format!("{q}{}{q}", part.replace(q, &format!("{q}{q}")))).collect::<Vec<_>>().join(".")
}

/// The tables and views of the database, as `schema.table` where the database has schemas.
pub fn sql_tables(target: &Target) -> Result<Vec<String>, String> {
    let kind = kind_of(target);
    let sql = match kind {
        BackendKind::Sqlite => "SELECT name FROM sqlite_master WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' ORDER BY name",
        BackendKind::MySql => "SELECT table_name FROM information_schema.tables WHERE table_schema = DATABASE() ORDER BY table_name",
        _ => "SELECT table_schema || '.' || table_name FROM information_schema.tables WHERE table_schema NOT IN ('pg_catalog', 'information_schema') ORDER BY 1",
    };
    let mut db = cobolt_runtime::esql::backend::open_target(target).map_err(|e| e.message.clone())?;
    let rows = db.query(sql, &[]).map_err(|e| e.message.clone())?;
    Ok(rows.rows.into_iter().filter_map(|r| r.into_iter().next()).map(|v| v.display()).filter(|s| !s.is_empty()).collect())
}

/// A declared SQL type as a column type, with the length of a `CHAR(n)` or `VARCHAR(n)`.
pub fn sql_type(decl: Option<&str>) -> (ColumnType, Option<u32>) {
    let d = decl.unwrap_or("").to_ascii_uppercase();
    let length = d.split_once('(').and_then(|(_, r)| r.split([')', ',']).next()).and_then(|n| n.trim().parse().ok());
    if d.contains("BOOL") {
        (ColumnType::Boolean, None)
    } else if d.contains("INT") {
        (ColumnType::Integer, None)
    } else if ["DEC", "NUM", "REAL", "FLOA", "DOUB", "MONEY"].iter().any(|k| d.contains(k)) {
        (ColumnType::Decimal, None)
    } else if d.contains("DATE") || d.contains("TIME") {
        (ColumnType::Date, None)
    } else {
        (ColumnType::Text, length.filter(|_| d.contains("CHAR")))
    }
}

/// The columns of `table`, one of [`sql_tables`]'s.
pub fn sql_columns(target: &Target, table: &str) -> Result<Vec<Found>, String> {
    if !sql_tables(target)?.iter().any(|t| t == table) {
        return Err(format!("the database has no table or view named {table}"));
    }
    let kind = kind_of(target);
    let mut db = cobolt_runtime::esql::backend::open_target(target).map_err(|e| e.message.clone())?;
    let (_, columns) = db.describe(&format!("SELECT * FROM {}", quoted(kind, table))).map_err(|e| e.message.clone())?;
    let mut found: Vec<Found> = columns
        .iter()
        .map(|c| {
            let (kind, length) = sql_type(c.decl_type.as_deref());
            Found { name: logical_name(&c.name, ""), from: c.name.clone(), kind, length, index: None }
        })
        .collect();
    unique(&mut found);
    Ok(found)
}

/// The columns of `table`'s primary key, as the database declares them (physical names, in key
/// order): SQLite's `pragma_table_info`, `information_schema` for the others. Empty for a view or a
/// table with no primary key. Adding a table asks nothing more (T51): its key is the database's.
pub fn sql_keys(target: &Target, table: &str) -> Result<Vec<String>, String> {
    if !sql_tables(target)?.iter().any(|t| t == table) {
        return Err(format!("the database has no table or view named {table}"));
    }
    let lit = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let kind = kind_of(target);
    let sql = match kind {
        BackendKind::Sqlite => format!("SELECT name FROM pragma_table_info({}) WHERE pk > 0 ORDER BY pk", lit(table)),
        BackendKind::MySql => format!(
            "SELECT column_name FROM information_schema.key_column_usage WHERE table_schema = DATABASE() AND table_name = {} AND constraint_name = 'PRIMARY' ORDER BY ordinal_position",
            lit(table)
        ),
        _ => {
            let (schema, name) = table.split_once('.').unwrap_or(("public", table));
            format!(
                "SELECT k.column_name FROM information_schema.table_constraints c JOIN information_schema.key_column_usage k \
                 ON k.constraint_name = c.constraint_name AND k.table_schema = c.table_schema AND k.table_name = c.table_name \
                 WHERE c.constraint_type = 'PRIMARY KEY' AND c.table_schema = {} AND c.table_name = {} ORDER BY k.ordinal_position",
                lit(schema),
                lit(name)
            )
        }
    };
    let mut db = cobolt_runtime::esql::backend::open_target(target).map_err(|e| e.message.clone())?;
    let rows = db.query(&sql, &[]).map_err(|e| e.message.clone())?;
    Ok(rows.rows.into_iter().filter_map(|r| r.into_iter().next()).map(|v| v.display()).filter(|s| !s.is_empty()).collect())
}

/// The first rows of `table`'s columns `columns` (physical names from [`sql_columns`]).
pub fn sql_preview(target: &Target, table: &str, columns: &[Found]) -> Result<Preview, String> {
    sql_rows(target, table, columns, PREVIEW_ROWS)
}

/// The first `limit` rows of `table`'s columns `columns`; a NULL is an empty value.
pub fn sql_rows(target: &Target, table: &str, columns: &[Found], limit: usize) -> Result<Preview, String> {
    if !sql_tables(target)?.iter().any(|t| t == table) {
        return Err(format!("the database has no table or view named {table}"));
    }
    let kind = kind_of(target);
    let list = columns.iter().map(|c| quoted(kind, &c.from)).collect::<Vec<_>>().join(", ");
    let sql = format!("SELECT {} FROM {} LIMIT {limit}", if list.is_empty() { "*".to_string() } else { list }, quoted(kind, table));
    let mut db = cobolt_runtime::esql::backend::open_target(target).map_err(|e| e.message.clone())?;
    let rows = db.query(&sql, &[]).map_err(|e| e.message.clone())?;
    Ok(Preview {
        columns: columns.iter().map(|c| c.name.clone()).collect(),
        rows: rows.rows.iter().map(|r| r.iter().map(|v| if matches!(v, SqlValue::Null) { String::new() } else { v.display() }).collect()).collect(),
    })
}

// ---------------------------------------------------------------------------------------------
// Indexed

fn load_cidx(project_dir: &Path, cidx: &str) -> Result<cobolt_indexed::IndexedDefinition, String> {
    cobolt_indexed::load_indexed(project_dir.join(cidx)).map_err(|e| format!("{cidx}: {e}"))
}

/// The elementary fields of a `.cidx`'s record, each with the key it is. A field of a group that
/// occurs more than once, or that redefines another, is left out: it is not one column.
pub fn indexed_columns(project_dir: &Path, cidx: &str) -> Result<Vec<Found>, String> {
    let def = load_cidx(project_dir, cidx)?;
    let root = def.record_root().ok_or_else(|| format!("{cidx} describes no record"))?;
    let mut leaves = Vec::new();
    single_leaves(root, &mut leaves);
    let names: Vec<&str> = leaves.iter().map(|f| f.name.as_str()).collect();
    let prefix = common_prefix(&names);
    let key_of = |name: &str| {
        if def.keys.primary.parts.iter().any(|p| p.field_name.eq_ignore_ascii_case(name)) {
            Some(IndexKey::Primary)
        } else if def.keys.alternates.iter().any(|k| k.parts.iter().any(|p| p.field_name.eq_ignore_ascii_case(name))) {
            Some(IndexKey::Alternate)
        } else {
            None
        }
    };
    let mut found: Vec<Found> = leaves
        .iter()
        .map(|f| {
            let pic = f.pic.to_ascii_uppercase();
            let parsed = cobolt_indexed::parse_pic(&f.pic);
            let (kind, length) = match parsed.category {
                cobolt_indexed::PicCategory::Numeric if pic.contains('V') => (ColumnType::Decimal, None),
                cobolt_indexed::PicCategory::Numeric => (ColumnType::Integer, None),
                cobolt_indexed::PicCategory::Indicator => (ColumnType::Boolean, None),
                _ => (ColumnType::Text, Some(parsed.width as u32).filter(|w| *w > 0)),
            };
            Found { name: logical_name(&f.name, &prefix), from: f.name.clone(), kind, length, index: key_of(&f.name) }
        })
        .collect();
    unique(&mut found);
    Ok(found)
}

fn single_leaves<'a>(f: &'a cobolt_indexed::IndexedField, out: &mut Vec<&'a cobolt_indexed::IndexedField>) {
    if f.occurs.is_some_and(|n| n > 1) || f.redefines.is_some() {
        return;
    }
    if f.children.is_empty() {
        if f.offset.is_some() && !f.name.eq_ignore_ascii_case("FILLER") {
            out.push(f);
        }
    } else {
        for c in &f.children {
            single_leaves(c, out);
        }
    }
}

/// The first records of the `.cidx`'s file, read with `OPEN INPUT`.
pub fn indexed_preview(project_dir: &Path, cidx: &str, columns: &[Found]) -> Result<Preview, String> {
    indexed_rows(project_dir, cidx, columns, PREVIEW_ROWS)
}

/// The first `limit` records of the `.cidx`'s file.
pub fn indexed_rows(project_dir: &Path, cidx: &str, columns: &[Found], limit: usize) -> Result<Preview, String> {
    let def = load_cidx(project_dir, cidx)?;
    let root = def.record_root().ok_or_else(|| format!("{cidx} describes no record"))?;
    let leaves = root.all_leaves();
    let data = cobolt_indexed::resolve_path(project_dir, &def.assign_path);
    let records = cobolt_runtime::indexed_ide::read_first(&def, &data, limit)?;
    let cells = |rec: &[u8]| -> Vec<String> {
        columns
            .iter()
            .map(|c| {
                leaves.iter().find(|f| f.name == c.from).map_or_else(String::new, |f| {
                    let (off, len) = (f.offset.unwrap_or(0) as usize, f.length.unwrap_or(0) as usize);
                    rec.get(off..(off + len).min(rec.len())).map_or_else(String::new, |b| cobolt_indexed::format_field_display(f, b))
                })
            })
            .collect()
    };
    Ok(Preview { columns: columns.iter().map(|c| c.name.clone()).collect(), rows: records.iter().map(|r| cells(r)).collect() })
}

// ---------------------------------------------------------------------------------------------
// CSV

/// One CSV line's values: `delimiter` separates them, a value in double quotes may hold the
/// delimiter, and `""` inside quotes is one quote.
pub fn csv_values(line: &str, delimiter: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            c if c == delimiter && !quoted => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    out.push(cur);
    out.into_iter().map(|v| v.trim().to_string()).collect()
}

/// The type the values of one column agree on: all whole numbers → integer, all numbers →
/// decimal, all `YYYY-MM-DD` → date, all true/false → boolean, otherwise text. Empty values count
/// for every type.
pub fn infer_type<'a>(values: impl Iterator<Item = &'a str> + Clone) -> ColumnType {
    let all = |f: &dyn Fn(&str) -> bool| values.clone().filter(|v| !v.is_empty()).all(f) && values.clone().any(|v| !v.is_empty());
    let int = |v: &str| v.strip_prefix(['-', '+']).unwrap_or(v).chars().all(|c| c.is_ascii_digit()) && !v.trim_start_matches(['-', '+']).is_empty();
    let dec = |v: &str| {
        let d = v.strip_prefix(['-', '+']).unwrap_or(v);
        let (a, b) = d.split_once('.').unwrap_or((d, ""));
        !d.is_empty() && d != "." && a.chars().all(|c| c.is_ascii_digit()) && b.chars().all(|c| c.is_ascii_digit())
    };
    let date = |v: &str| {
        let b = v.as_bytes();
        b.len() == 10 && b[4] == b'-' && b[7] == b'-' && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
    };
    let boolean = |v: &str| ["true", "false"].contains(&v.to_ascii_lowercase().as_str());
    if all(&int) {
        ColumnType::Integer
    } else if all(&dec) {
        ColumnType::Decimal
    } else if all(&date) {
        ColumnType::Date
    } else if all(&boolean) {
        ColumnType::Boolean
    } else {
        ColumnType::Text
    }
}

/// A CSV file's columns and its first rows. With a header, its names are the physical names;
/// without one, the columns are `column_1`, `column_2`, … read by position. The types are
/// inferred from the first 200 rows.
pub fn csv_columns(project_dir: &Path, path: &str, delimiter: char, header: bool) -> Result<(Vec<Found>, Preview), String> {
    csv_rows(project_dir, path, delimiter, header, PREVIEW_ROWS)
}

/// As [`csv_columns`], with the first `limit` rows (the types are still inferred from the first 200).
pub fn csv_rows(project_dir: &Path, path: &str, delimiter: char, header: bool, limit: usize) -> Result<(Vec<Found>, Preview), String> {
    let text = std::fs::read_to_string(project_dir.join(path)).map_err(|e| format!("{path}: {e}"))?;
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let heads: Option<Vec<String>> = if header { Some(csv_values(lines.next().ok_or_else(|| format!("{path} is empty"))?, delimiter)) } else { None };
    let rows: Vec<Vec<String>> = lines.take(limit.max(200)).map(|l| csv_values(l, delimiter)).collect();
    let width = heads.as_ref().map_or_else(|| rows.iter().map(Vec::len).max().unwrap_or(0), Vec::len);
    if width == 0 {
        return Err(format!("{path} has no columns"));
    }
    let mut found: Vec<Found> = (0..width)
        .map(|i| {
            let from = heads.as_ref().and_then(|h| h.get(i)).cloned().unwrap_or_default();
            let name = if from.is_empty() { format!("column_{}", i + 1) } else { logical_name(&from, "") };
            let kind = infer_type(rows.iter().take(200).map(move |r| r.get(i).map_or("", String::as_str)));
            Found { name, from, kind, length: None, index: None }
        })
        .collect();
    unique(&mut found);
    let preview = Preview {
        columns: found.iter().map(|c| c.name.clone()).collect(),
        rows: rows.iter().take(limit).map(|r| (0..width).map(|i| r.get(i).cloned().unwrap_or_default()).collect()).collect(),
    };
    Ok((found, preview))
}

// ---------------------------------------------------------------------------------------------
// The choice, and writing it

/// Where the rows come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// A SQL connection's table or view.
    Sql { connection: String, table: String },
    /// A `.cidx`, as a project path.
    Indexed { cidx: String },
    /// A CSV file, as a project path.
    Csv { path: String, delimiter: char, header: bool },
}

/// One offered column, and what the person chose for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    pub found: Found,
    pub include: bool,
    /// Kept for joins, out of the field list.
    pub hidden: bool,
    /// One of the keys other tables join on.
    pub key: bool,
    /// How much care its values need (spec 118 R25): the classifier's proposal, which the person may change.
    /// Written into the data source; unset, a flow reads the column's name instead.
    pub sensitivity: Option<Sensitivity>,
    /// Why the classifier proposed it, for the person to judge; none once the person chose.
    pub why: Option<String>,
}

impl Pick {
    /// A column as offered, with what its name says about its sensitivity.
    pub fn new(found: Found) -> Self {
        let key = found.index == Some(IndexKey::Primary);
        let finding = cobolt_insight::classify::by_name(&found.name);
        Pick { found, include: true, hidden: false, key, sensitivity: finding.as_ref().map(|f| f.sensitivity), why: finding.map(|f| f.reason()) }
    }

    /// The person's choice, which stands over the classifier's.
    pub fn choose(&mut self, sensitivity: Sensitivity) {
        self.sensitivity = Some(sensitivity);
        self.why = None;
    }
}

/// Raises each column whose sample values say it needs more care than its name did (spec 118 R20): most of them
/// email addresses, phone, card, IBAN, CPF or social security numbers, or IP addresses. Never lowers one.
pub fn classify_values(picks: &mut [Pick], preview: &Preview) {
    for p in picks.iter_mut() {
        let Some(i) = preview.columns.iter().position(|c| *c == p.found.name) else { continue };
        let values = preview.rows.iter().filter_map(|r| r.get(i)).map(String::as_str);
        if let Some(f) = cobolt_insight::classify::by_values(values).filter(|f| Some(f.sensitivity) > p.sensitivity) {
            p.sensitivity = Some(f.sensitivity);
            p.why = Some(f.reason());
        }
    }
}

/// A data source as the wizard holds it before it is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub name: String,
    /// The logical table's name.
    pub table: String,
    pub origin: Origin,
    pub picks: Vec<Pick>,
}

impl Choice {
    /// The data source, or every problem with it.
    pub fn source(&self) -> Result<DataSource, Vec<String>> {
        use cobolt_insight::model::{is_logical_name, is_source_name};
        let mut problems = Vec::new();
        if !is_source_name(&self.name) {
            problems.push(format!("“{}” is not a data source's name: use 2 to 29 capital letters, digits or hyphens, a letter first and not a hyphen last", self.name));
        }
        if !is_logical_name(&self.table) {
            problems.push(format!("“{}” is not a table name: use lower-case letters, digits and _, a letter first", self.table));
        }
        let chosen: Vec<&Pick> = self.picks.iter().filter(|p| p.include).collect();
        if chosen.is_empty() {
            problems.push("Choose at least one column.".to_string());
        }
        for p in &chosen {
            if !is_logical_name(&p.found.name) {
                problems.push(format!("“{}” is not a column name: use lower-case letters, digits and _, a letter first", p.found.name));
            }
        }
        for (i, p) in chosen.iter().enumerate() {
            if chosen[..i].iter().any(|q| q.found.name == p.found.name) {
                problems.push(format!("Two columns are named “{}”.", p.found.name));
            }
        }
        if !problems.is_empty() {
            return Err(problems);
        }
        let header = match &self.origin {
            Origin::Csv { header, .. } => *header,
            _ => true,
        };
        let columns = chosen
            .iter()
            .map(|p| Column {
                name: p.found.name.clone(),
                // A physical name equal to the logical one is left out, as in the examples; a CSV
                // file without a header is read by position.
                from: (header && !p.found.from.is_empty() && p.found.from != p.found.name).then(|| p.found.from.clone()),
                kind: p.found.kind,
                length: p.found.length,
                index: p.found.index,
                hidden: p.hidden,
                sensitivity: p.sensitivity,
            })
            .collect();
        let keys = chosen.iter().filter(|p| p.key).map(|p| p.found.name.clone()).collect();
        let mut ds = DataSource {
            format: DATASOURCE_FORMAT,
            name: self.name.clone(),
            kind: SourceKind::Sql,
            connection: None,
            cidx: None,
            path: None,
            delimiter: None,
            header: None,
            lang: None,
            cache_seconds: None,
            table: LogicalTable { name: self.table.clone(), from: None, keys, columns },
        };
        match &self.origin {
            Origin::Sql { connection, table } => {
                ds.connection = Some(connection.clone());
                ds.table.from = Some(table.clone());
            }
            Origin::Indexed { cidx } => {
                ds.kind = SourceKind::Indexed;
                ds.cidx = Some(cidx.clone());
            }
            Origin::Csv { path, delimiter, header } => {
                ds.kind = SourceKind::Csv;
                ds.path = Some(path.clone());
                ds.delimiter = Some(delimiter.to_string());
                ds.header = Some(*header);
            }
        }
        Ok(ds)
    }
}

// ---------------------------------------------------------------------------------------------
// Adding tables: what the IDE's window, the Studio's Data step and the agents' `datasource_add` share

/// Where tables come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// One of the project's SQL Connections, by name.
    Sql(String),
    /// A `.cidx`, as a project path: one table.
    Indexed(String),
    /// A CSV file, as a project path: one table.
    Csv(String),
}

impl Place {
    pub fn name(&self) -> &str {
        match self {
            Place::Sql(n) | Place::Indexed(n) | Place::Csv(n) => n,
        }
    }

    /// Where `table`'s rows come from, a CSV file read with `csv`: its separator, and whether its first line names
    /// the columns.
    pub fn origin(&self, table: &str, csv: (char, bool)) -> Origin {
        match self {
            Place::Sql(connection) => Origin::Sql { connection: connection.clone(), table: table.to_string() },
            Place::Indexed(cidx) => Origin::Indexed { cidx: cidx.clone() },
            Place::Csv(path) => Origin::Csv { path: path.clone(), delimiter: csv.0, header: csv.1 },
        }
    }

    /// Whether `ds` reads `table` here.
    pub fn read_by(&self, ds: &DataSource, table: &str) -> bool {
        match self {
            Place::Sql(connection) => {
                ds.kind == SourceKind::Sql
                    && ds.connection.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(connection))
                    && ds.table.from.as_deref().unwrap_or(&ds.table.name) == table
            }
            Place::Indexed(cidx) => ds.kind == SourceKind::Indexed && ds.cidx.as_deref() == Some(cidx.as_str()),
            Place::Csv(path) => ds.kind == SourceKind::Csv && ds.path.as_deref() == Some(path.as_str()),
        }
    }

    /// The tables here: a connection's, or the file itself.
    pub fn tables(&self, root: &ProjectRoot, env: &dyn Fn(&str) -> Option<String>) -> Result<Vec<String>, String> {
        match self {
            Place::Sql(connection) => sql_tables(&sql_target(root, connection, env)?),
            Place::Indexed(file) | Place::Csv(file) => Ok(vec![file.clone()]),
        }
    }
}

/// What a table offers: its columns, as they would be added, and its first rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detail {
    pub table: String,
    pub picks: Vec<Pick>,
    pub preview: Preview,
}

/// The columns of `table` at `place`, each included, typed as the source declares (or its values show) and keyed as
/// it declares, with its first rows.
pub fn read_table(root: &ProjectRoot, place: &Place, table: &str, csv: (char, bool), env: &dyn Fn(&str) -> Option<String>) -> Result<Detail, String> {
    let (mut picks, preview): (Vec<Pick>, Preview) = match place {
        Place::Sql(connection) => {
            let target = sql_target(root, connection, env)?;
            let found = sql_columns(&target, table)?;
            let keys = sql_keys(&target, table)?;
            let preview = sql_preview(&target, table, &found)?;
            let picks = found
                .into_iter()
                .map(|f| {
                    let key = keys.contains(&f.from);
                    let mut p = Pick::new(f);
                    p.key |= key;
                    p
                })
                .collect();
            (picks, preview)
        }
        Place::Indexed(cidx) => {
            let found = indexed_columns(root.dir(), cidx)?;
            let preview = indexed_preview(root.dir(), cidx, &found)?;
            (found.into_iter().map(Pick::new).collect(), preview)
        }
        Place::Csv(path) => {
            let (found, preview) = csv_columns(root.dir(), path, csv.0, csv.1)?;
            (found.into_iter().map(Pick::new).collect(), preview)
        }
    };
    classify_values(&mut picks, &preview);
    Ok(Detail { table: table.to_string(), picks, preview })
}

/// One table to add: the columns as the person edited them (else as [`read_table`] reads them) and the logical
/// table's name they gave (else one made from the table's).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ticked {
    pub table: String,
    pub picks: Option<Vec<Pick>>,
    pub logical: Option<String>,
}

/// The data source of each table of `tables`, named free of `existing`'s and of each other; or every problem, by
/// table.
pub fn sources_of(
    root: &ProjectRoot,
    place: &Place,
    tables: Vec<Ticked>,
    csv: (char, bool),
    env: &dyn Fn(&str) -> Option<String>,
    existing: &[DataSource],
) -> Result<Vec<DataSource>, Vec<String>> {
    let mut names: Vec<String> = existing.iter().map(|d| d.name.clone()).collect();
    let mut logicals: Vec<String> = existing.iter().map(|d| d.table.name.clone()).collect();
    let mut out = Vec::new();
    let mut problems = Vec::new();
    for Ticked { table, picks, logical } in tables {
        let picks = match picks {
            Some(p) => p,
            None => match read_table(root, place, &table, csv, env) {
                Ok(d) => d.picks,
                Err(e) => {
                    problems.push(format!("{table}: {e}"));
                    continue;
                }
            },
        };
        let hint = source_name(&table);
        let name = free(&names, &hint, |base, n| format!("{}-{n}", base.chars().take(26).collect::<String>().trim_end_matches('-')));
        let wanted = logical.unwrap_or_else(|| logical_name(&hint.to_ascii_lowercase(), ""));
        let table_name = free(&logicals, &wanted, |base, n| format!("{base}_{n}"));
        let choice = Choice { name: name.clone(), table: table_name.clone(), origin: place.origin(&table, csv), picks };
        match choice.source() {
            Ok(ds) => {
                names.push(name);
                logicals.push(table_name);
                out.push(ds);
            }
            Err(p) => problems.extend(p.into_iter().map(|p| format!("{table}: {p}"))),
        }
    }
    if problems.is_empty() {
        Ok(out)
    } else {
        Err(problems)
    }
}

/// `base`, or the first of `next(base, 2)`, `next(base, 3)`… that `taken` has not (case ignored).
fn free(taken: &[String], base: &str, next: impl Fn(&str, u32) -> String) -> String {
    let used = |n: &str| taken.iter().any(|t| t.eq_ignore_ascii_case(n));
    if !used(base) {
        return base.to_string();
    }
    (2..1000).map(|n| next(base, n)).find(|n| !used(n)).unwrap_or_else(|| base.to_string())
}

/// What [`add_source`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Added {
    /// `insights/datasources/<NAME>.cdsrc`.
    pub rel: String,
    /// Every file written, as project paths: the `.cdsrc` and the regenerated programs.
    pub written: Vec<String>,
}

/// Write `ds` as `insights/datasources/<NAME>.cdsrc`, record it in the project's `datasources`
/// list and regenerate the insight programs. Refused when a source of that name exists, or when
/// the file would not read back (a credential among its values, A2). Nothing is left behind when
/// it fails before the file is recorded.
pub fn add_source<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, ds: &DataSource) -> Result<Added, String> {
    let rel = format!("{FOLDER}/{}.cdsrc", ds.name);
    let path = root.dir().join(&rel);
    let taken = std::fs::read_dir(root.dir().join(FOLDER))
        .map(|rd| rd.flatten().any(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(&format!("{}.cdsrc", ds.name))))
        .unwrap_or(false);
    if taken {
        return Err(format!("{rel} already exists; choose another name."));
    }
    let text = format!(
        "# SPDX-License-Identifier: Apache-2.0\n# Written by the IDE's data-source wizard. It holds no credential: a SQL source names one of the project's SQL Connections.\n{}",
        ds.to_toml()
    );
    let back = DataSource::from_toml(&text).map_err(|e| format!("{rel}: {e}"))?;
    if &back != ds {
        return Err(format!("{rel} would not read back as written"));
    }
    std::fs::create_dir_all(root.dir().join(FOLDER)).map_err(|e| format!("{FOLDER}: {e}"))?;
    crate::insight::write_atomically(&path, text.as_bytes()).map_err(|e| format!("{rel}: {e}"))?;
    if let Err(e) = host.record(&rel, FileList::Datasources) {
        let _ = std::fs::remove_file(&path);
        return Err(e);
    }
    host.written(std::slice::from_ref(&path));
    let changed = cobolt_compiler::backend_build::regenerate_insights(root.dir()).map_err(|e| e.to_string())?;
    host.written(&changed);
    let mut written = vec![rel.clone()];
    written.extend(changed.iter().map(|p| rel_of(root, p)));
    Ok(Added { rel, written })
}

fn rel_of(root: &ProjectRoot, p: &Path) -> String {
    p.strip_prefix(root.dir()).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_else(|_| p.display().to_string())
}

/// The project's `.cidx` files and its CSV files under `data/`, as project paths: what the wizard
/// offers for an indexed or a CSV source.
pub fn local_files(project_dir: &Path) -> (Vec<String>, Vec<String>) {
    fn walk(dir: &Path, root: &Path, ext: &str, out: &mut Vec<String>, depth: usize) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p: PathBuf = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if p.is_dir() {
                if depth < 4 && !name.starts_with('.') && !["dist", "target", "versions", "generated", "bin", "debug", "temp"].contains(&name.as_str()) {
                    walk(&p, root, ext, out, depth + 1);
                }
            } else if p.extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case(ext)) {
                if let Ok(r) = p.strip_prefix(root) {
                    out.push(r.to_string_lossy().replace('\\', "/"));
                }
            }
        }
    }
    let (mut cidx, mut csv) = (Vec::new(), Vec::new());
    walk(project_dir, project_dir, "cidx", &mut cidx, 0);
    walk(project_dir, project_dir, "csv", &mut csv, 0);
    cidx.sort();
    csv.sort();
    (cidx, csv)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_logical_and_source_names() {
        assert_eq!(logical_name("CM-CUST-ID", "CM-"), "cust_id");
        assert_eq!(logical_name("Period Month", ""), "period_month");
        assert_eq!(logical_name("2024", ""), "c_2024");
        assert_eq!(logical_name("--", ""), "column");
        assert_eq!(source_name("data/targets-2026.csv"), "TARGETS-2026");
        assert_eq!(source_name("public.ledger"), "LEDGER");
        assert_eq!(source_name("indexed/custmast.cidx"), "CUSTMAST");
        assert_eq!(source_name("2024 sales"), "S-2024-SALES");
        assert_eq!(source_name("x"), "S-X");
        assert_eq!(source_name("__"), "SOURCE");
        for s in ["TARGETS-2026", "LEDGER", "S-2024-SALES", "S-X", "SOURCE"] {
            assert!(cobolt_insight::model::is_source_name(s), "{s}");
        }
        assert_eq!(common_prefix(&["CM-CUST-ID", "CM-REGION"]), "CM-");
        assert_eq!(common_prefix(&["CM-CUST-ID", "XX-REGION"]), "");
    }

    /// T51: a table is added with the key its database declares, in key order; a view or a table with
    /// none has no key, and a table the database has not is refused.
    #[test]
    fn a_tables_primary_key_is_read_from_the_database() {
        let path = std::env::temp_dir().join(format!("prc-117-t51-keys-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let target = Target::Sqlite { path: path.clone(), create: true };
        let mut db = cobolt_runtime::esql::backend::open_target(&target).unwrap();
        for ddl in [
            "CREATE TABLE orders (line INTEGER, order_id INTEGER, note TEXT, PRIMARY KEY (order_id, line))",
            "CREATE TABLE notes (body TEXT)",
            "CREATE VIEW recent AS SELECT order_id FROM orders",
        ] {
            db.execute(ddl, &[]).unwrap();
        }
        drop(db);
        assert_eq!(sql_keys(&target, "orders").unwrap(), ["order_id", "line"]);
        assert!(sql_keys(&target, "notes").unwrap().is_empty());
        assert!(sql_keys(&target, "recent").unwrap().is_empty());
        assert!(sql_keys(&target, "missing").is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn csv_values_types_and_sql_types() {
        assert_eq!(csv_values(r#"a,"b, c","say ""hi""",  d "#, ','), ["a", "b, c", r#"say "hi""#, "d"]);
        assert_eq!(csv_values("1;2", ';'), ["1", "2"]);
        let t = |v: &[&str]| infer_type(v.iter().copied());
        assert_eq!(t(&["1", "-2", ""]), ColumnType::Integer);
        assert_eq!(t(&["1", "2.50"]), ColumnType::Decimal);
        assert_eq!(t(&["2026-01-31", ""]), ColumnType::Date);
        assert_eq!(t(&["TRUE", "false"]), ColumnType::Boolean);
        assert_eq!(t(&["East", "1"]), ColumnType::Text);
        assert_eq!(t(&["", ""]), ColumnType::Text);
        assert_eq!(sql_type(Some("VARCHAR(12)")), (ColumnType::Text, Some(12)));
        assert_eq!(sql_type(Some("NUMERIC(9,2)")), (ColumnType::Decimal, None));
        assert_eq!(sql_type(Some("bigint")), (ColumnType::Integer, None));
        assert_eq!(sql_type(None), (ColumnType::Text, None));
        assert_eq!(quoted(BackendKind::Postgres, "public.le\"dger"), r#""public"."le""dger""#);
        assert_eq!(quoted(BackendKind::MySql, "ledger"), "`ledger`");
    }
}
