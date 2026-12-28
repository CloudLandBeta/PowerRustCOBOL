// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A data source, `insights/datasources/<NAME>.cdsrc` (spec 117 §6; R1, A2).
//!
//! TOML, as the prototype's wizard writes it (the spec's §6.3 example is JSON; plan §9). A data
//! source exposes **one logical table** (§7.4): the name queries use (`ledger`), its columns, and
//! the keys other tables join on. Physical names (a SQL table, a COBOL field, a CSV header) are
//! in `from` and reach only the generated data program `DS-<NAME>`.
//!
//! It never holds a credential (A2). A SQL source names one of the project's SQL Connections; the
//! password stays in the IDE's key store or an environment variable. A key named like a secret, or
//! a value the bundle's secret scan flags, is refused ([`super::toml_file`]).
//!
//! ```toml
//! format     = 1
//! name       = "LEDGER-PG"
//! kind       = "sql"
//! connection = "LEDGER-PG"
//!
//! [table]
//! name = "ledger"
//! from = "public.ledger"
//! keys = ["cust_id", "month"]
//!
//! [[table.columns]]
//! name = "month"
//! from = "period_month"
//! type = "text"
//! ```

use serde::{Deserialize, Serialize};

use super::json::ModelError;
use super::toml_file;

/// The one format of `.cdsrc` this version reads.
pub const DATASOURCE_FORMAT: u32 = 1;

/// A data source definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataSource {
    pub format: u32,
    /// Its name: two to 29 capital letters, digits or hyphens, a letter first and not a hyphen
    /// last. The file is `<name>.cdsrc` and the data program `DS-<name>`, which must be a COBOL word.
    pub name: String,
    pub kind: SourceKind,
    /// `sql`: the name of one of the project's SQL Connections (`[[sql-connections]]`). `rest`: the name of one of its REST
    /// connections, whose key stays in the environment. A file on S3: the name of one of its AWS connections.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<String>,
    /// `indexed`: the `.cidx` file, as a project path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cidx: Option<String>,
    /// `csv`, `json`, `excel`, `parquet`: the file, as a path the backend reads (relative to the backend's data folder), or
    /// `s3://bucket/folder/file`. `rest`: what follows the connection's address, such as `/orders?status=open`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// `csv`: the field separator, one character; `,` when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delimiter: Option<String>,
    /// `csv`, `excel`: whether the first row names the columns; true when unset. An Excel column with no header is read by
    /// its letter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<bool>,
    /// `program`: the PROGRAM-ID of the Backend program that hands over the rows. `table.from` is the record of its
    /// WORKING-STORAGE the columns come from, and a column's `from` is a field of that record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// The language its queries are written in; unset is the kind's own ([`SourceKind::lang`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<super::Lang>,
    /// How long the backend keeps a result, in seconds; unset or 0 keeps none. `rest` and a file on S3: how long what came is
    /// used before it is asked for again, 300 when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_seconds: Option<u32>,
    pub table: LogicalTable,
}

/// The kinds a data source may be (§6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    /// A database table or view, read with `EXEC SQL` through a named connection.
    Sql,
    /// A RustCOBOL indexed file, read with `START` and `READ NEXT` through its `.cidx`.
    Indexed,
    /// A CSV file the backend reads, queried in PartiQL.
    Csv,
    /// A JSON file the backend reads: one document, or JSON Lines.
    Json,
    /// An Excel workbook the backend reads, or an OpenDocument spreadsheet.
    Excel,
    /// A Parquet file the backend reads, only the columns a query needs.
    Parquet,
    /// A web service that answers a GET with JSON, asked through a named REST connection.
    Rest,
    /// A hand-written Backend program that implements the data contract (§7.2).
    Program,
}

impl SourceKind {
    /// The language a query on this kind is written in by default (§7.4).
    pub fn lang(self) -> super::Lang {
        match self {
            SourceKind::Sql | SourceKind::Indexed | SourceKind::Program | SourceKind::Json | SourceKind::Excel | SourceKind::Parquet | SourceKind::Rest => super::Lang::Sql,
            SourceKind::Csv => super::Lang::Partiql,
        }
    }

    /// The file kind `INSIGHT-FILE-ROWS` reads for it, when it is one.
    pub fn file(self) -> Option<crate::files::FileKind> {
        match self {
            SourceKind::Json => Some(crate::files::FileKind::Json),
            SourceKind::Excel => Some(crate::files::FileKind::Excel),
            SourceKind::Parquet => Some(crate::files::FileKind::Parquet),
            _ => None,
        }
    }
}

/// The table a data source exposes to queries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogicalTable {
    /// The name queries use, lower case: `ledger`, `customers`.
    pub name: String,
    /// `sql`: the physical table or view (`public.ledger`). `program`: the record that describes a row. `json`, `rest`: the
    /// path of the list of rows, `$` when unset. `excel`: the sheet, or cells of one (`Sales!A4:F`). `parquet`: `$`, the file's one table. Not used by the other
    /// kinds, whose file is the table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The columns other tables join on (§7.4), each one of [`LogicalTable::columns`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<String>,
    pub columns: Vec<Column>,
}

/// A column of the logical table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Column {
    /// The name queries use, lower case.
    pub name: String,
    /// The physical name: a SQL column or expression, a COBOL field of the record, a CSV header.
    /// Unset is the same as `name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(rename = "type")]
    pub kind: ColumnType,
    /// Characters, for text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<u32>,
    /// The type as its source declares it, for the developer to read: `numeric(12,2)` as the database said when the
    /// source was added. A COBOL field's picture is not kept in the file: the IDE reads it from the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared: Option<String>,
    /// `indexed`: the `.cidx` key this column is, a pushdown candidate (§6.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<IndexKey>,
    /// Hidden from the field list: a key that is only for joining, such as `cust_id`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// How much care its values need (spec 118 R25), as the developer declared it, or as the classifier proposed
    /// when the source was added ([`crate::classify`]). Unset, a flow takes the classifier's reading of its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensitivity: Option<Sensitivity>,
}

/// How much care a value needs (R25), lowest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sensitivity {
    /// No care beyond the insight's own security.
    #[default]
    #[serde(rename = "none")]
    Unrestricted,
    /// The organisation's, not the public's.
    Internal,
    /// About a person who can be identified: hidden until the developer names who may see it (R26).
    Personal,
    /// The special categories of personal data (health, beliefs, biometrics…): also needs a purpose.
    Special,
}

impl Sensitivity {
    /// As the file writes it.
    pub fn word(self) -> &'static str {
        match self {
            Sensitivity::Unrestricted => "none",
            Sensitivity::Internal => "internal",
            Sensitivity::Personal => "personal",
            Sensitivity::Special => "special",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColumnType {
    Text,
    Integer,
    Decimal,
    Date,
    Boolean,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IndexKey {
    Primary,
    Alternate,
}

impl ColumnType {
    /// The type in a word a developer knows, the same in every language: `int`, `decimal`, `date`.
    pub fn short(self) -> &'static str {
        match self {
            ColumnType::Text => "text",
            ColumnType::Integer => "int",
            ColumnType::Decimal => "decimal",
            ColumnType::Date => "date",
            ColumnType::Boolean => "bool",
        }
    }
}

impl Column {
    /// The column's type as the Studio shows it: as its source declares it (`S9(7)V99`, `numeric(12,2)`), else its kind,
    /// with a text's length when it is known (`text(10)`).
    pub fn type_name(&self) -> String {
        self.source_type().unwrap_or_else(|| self.kind.short().to_string())
    }

    /// [`Column::type_name`] when the source says more than the column's kind.
    pub fn source_type(&self) -> Option<String> {
        match (&self.declared, self.length) {
            (Some(d), _) => Some(d.clone()),
            (None, Some(n)) if self.kind == ColumnType::Text => Some(format!("text({n})")),
            _ => None,
        }
    }
}

impl DataSource {
    /// What a page must never show (A9): the connection's name, the `.cidx` and CSV paths, the program, and every
    /// physical table and column name that differs from its logical one. A name equal to its logical
    /// name is the logical name, which pages use.
    pub fn physical_names(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut add = |s: &str| {
            let s = s.trim();
            if !s.is_empty() && !out.iter().any(|o| o == s) {
                out.push(s.to_string());
            }
        };
        for s in [&self.connection, &self.cidx, &self.path, &self.program].into_iter().flatten() {
            add(s);
        }
        if let Some(from) = self.table.from.as_deref().filter(|f| *f != self.table.name) {
            add(from);
        }
        for c in &self.table.columns {
            if let Some(from) = c.from.as_deref().filter(|f| *f != c.name) {
                add(from);
            }
        }
        out
    }

    /// Reads a `.cdsrc`. Refuses a credential, an unknown key, a wrong value, a newer format, and
    /// a definition that does not fit its kind, naming the key.
    pub fn from_toml(text: &str) -> Result<DataSource, ModelError> {
        let ds: DataSource = toml_file::read(text, DATASOURCE_FORMAT)?;
        ds.check()?;
        Ok(ds)
    }

    /// The `.cdsrc` text: keys in the order of the types, as the wizard writes them.
    pub fn to_toml(&self) -> String {
        toml::to_string(self).expect("a data source serialises to TOML")
    }

    /// Whether its rows are in a file of an S3 bucket, which the backend brings before it reads it.
    pub fn on_s3(&self) -> bool {
        matches!(self.kind, SourceKind::Csv | SourceKind::Json | SourceKind::Excel | SourceKind::Parquet) && self.path.as_deref().is_some_and(|p| p.trim_start().starts_with("s3://"))
    }

    /// The language its queries use.
    pub fn lang(&self) -> super::Lang {
        self.lang.unwrap_or(self.kind.lang())
    }

    fn check(&self) -> Result<(), ModelError> {
        if !is_source_name(&self.name) {
            return Err(ModelError::at("name", format!("`{}`: use 2 to 29 capital letters, digits or hyphens, a letter first and not a hyphen last", self.name)));
        }
        let need = |field: &str, v: &Option<String>, what: &str| match v.as_deref() {
            Some(s) if !s.trim().is_empty() => Ok(()),
            _ => Err(ModelError::at(field, {
                let kind = kind_word(self.kind);
                let a = if kind.starts_with(['i', 'E']) { "an" } else { "a" };
                format!("{a} {kind} source needs {what}")
            })),
        };
        let only = |field: &str, set: bool, kinds: &str| {
            if set {
                Err(ModelError::at(field, format!("is for {kinds} sources only, and this one is {}", kind_word(self.kind))))
            } else {
                Ok(())
            }
        };
        match self.kind {
            SourceKind::Sql => {
                need("connection", &self.connection, "the name of one of the project's SQL Connections")?;
                need("table.from", &self.table.from, "the table or view it reads")?;
            }
            SourceKind::Indexed => need("cidx", &self.cidx, "its .cidx file")?,
            SourceKind::Csv | SourceKind::Json | SourceKind::Parquet => need("path", &self.path, "the path of its file")?,
            SourceKind::Excel => {
                need("path", &self.path, "the path of its file")?;
                need("table.from", &self.table.from, "the sheet its rows are in")?;
            }
            SourceKind::Rest => {
                need("connection", &self.connection, "the name of one of the project's REST connections")?;
                let path = self.path.as_deref().unwrap_or_default();
                if path.contains("://") || path.chars().any(char::is_control) {
                    return Err(ModelError::at("path", "is what follows the REST connection's address, such as /orders?status=open"));
                }
            }
            SourceKind::Program => {
                need("program", &self.program, "the PROGRAM-ID of a program of the Backend")?;
                let p = self.program.as_deref().unwrap_or_default();
                if !is_program_name(p) {
                    return Err(ModelError::at("program", format!("`{p}`: use a program's name of up to 30 letters, digits or hyphens; a generated program (INSIGHT-SERVICE, DS-…) is not one")));
                }
            }
        }
        if self.on_s3() {
            need("connection", &self.connection, "the name of one of the project's AWS connections, for a file on S3")?;
            crate::files::s3_address(self.path.as_deref().unwrap_or_default()).map_err(|e| ModelError::at("path", e))?;
        }
        only("connection", self.connection.is_some() && !self.on_s3() && !matches!(self.kind, SourceKind::Sql | SourceKind::Rest), "SQL, REST and s3://")?;
        only("cidx", self.cidx.is_some() && self.kind != SourceKind::Indexed, "indexed")?;
        only("path", self.path.is_some() && !matches!(self.kind, SourceKind::Csv | SourceKind::Json | SourceKind::Excel | SourceKind::Parquet | SourceKind::Rest), "CSV, JSON, Excel, Parquet and REST")?;
        only("delimiter", self.delimiter.is_some() && self.kind != SourceKind::Csv, "CSV")?;
        only("header", self.header.is_some() && !matches!(self.kind, SourceKind::Csv | SourceKind::Excel), "CSV and Excel")?;
        only("program", self.program.is_some() && self.kind != SourceKind::Program, "COBOL program")?;
        only("table.from", self.table.from.is_some() && matches!(self.kind, SourceKind::Indexed | SourceKind::Csv), "SQL, COBOL program, JSON, Excel, Parquet and REST")?;
        if let Some(d) = &self.delimiter {
            if d.chars().count() != 1 {
                return Err(ModelError::at("delimiter", "is one character"));
            }
        }

        if !is_logical_name(&self.table.name) {
            return Err(ModelError::at("table.name", format!("`{}`: use lower-case letters, digits and _ , starting with a letter", self.table.name)));
        }
        if self.table.columns.is_empty() {
            return Err(ModelError::at("table.columns", "a table has at least one column"));
        }
        let mut seen = std::collections::BTreeSet::new();
        for (i, c) in self.table.columns.iter().enumerate() {
            let at = format!("table.columns[{i}]");
            if !is_logical_name(&c.name) {
                return Err(ModelError::at(format!("{at}.name"), format!("`{}`: use lower-case letters, digits and _ , starting with a letter", c.name)));
            }
            if !seen.insert(c.name.as_str()) {
                return Err(ModelError::at(format!("{at}.name"), format!("`{}` is already a column of this table", c.name)));
            }
            if c.index.is_some() && self.kind != SourceKind::Indexed {
                return Err(ModelError::at(format!("{at}.index"), "is for indexed sources only"));
            }
            if c.length.is_some() && c.kind != ColumnType::Text {
                return Err(ModelError::at(format!("{at}.length"), "is for text columns only"));
            }
        }
        for (i, k) in self.table.keys.iter().enumerate() {
            if !seen.contains(k.as_str()) {
                return Err(ModelError::at(format!("table.keys[{i}]"), format!("`{k}` is not a column of the table")));
            }
        }
        Ok(())
    }
}

fn kind_word(k: SourceKind) -> &'static str {
    match k {
        SourceKind::Sql => "SQL",
        SourceKind::Indexed => "indexed",
        SourceKind::Csv => "CSV",
        SourceKind::Json => "JSON",
        SourceKind::Excel => "Excel",
        SourceKind::Parquet => "Parquet",
        SourceKind::Rest => "REST",
        SourceKind::Program => "COBOL program",
    }
}

/// A data source's name: `^[A-Z][A-Z0-9-]{0,27}[A-Z0-9]$`. The prototype's wizard allowed a hyphen last, but
/// `DS-<name>` is then no COBOL word (a word does not end in a hyphen), so its data program could not be written.
pub fn is_source_name(s: &str) -> bool {
    let b = s.as_bytes();
    (2..=29).contains(&b.len())
        && b[0].is_ascii_uppercase()
        && b[b.len() - 1] != b'-'
        && b.iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == b'-')
}

/// A Backend program a source may name: a COBOL word of up to 30 characters that is not one the Build generates for
/// Visual Insights, which would call itself.
pub fn is_program_name(s: &str) -> bool {
    let b = s.as_bytes();
    let generated = s.eq_ignore_ascii_case("INSIGHT-SERVICE") || s.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("DS-"));
    (1..=30).contains(&b.len())
        && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-' || *c == b'_')
        && b.iter().any(u8::is_ascii_alphabetic)
        && b[0] != b'-'
        && b[b.len() - 1] != b'-'
        && !generated
}

#[cfg(test)]
mod name_tests {
    use super::{is_program_name, is_source_name};

    #[test]
    fn a_program_source_never_names_a_generated_program() {
        for ok in ["BALANCES", "customer-balances", "B2"] {
            assert!(is_program_name(ok), "{ok}");
        }
        for bad in ["", "INSIGHT-SERVICE", "ds-ledger", "-X", "X-", "A\"B", "12", "A234567890123456789012345678901"] {
            assert!(!is_program_name(bad), "{bad}");
        }
    }

    #[test]
    fn a_source_name_makes_a_data_program_name() {
        for ok in ["LEDGER-PG", "CUSTMAST", "T2", "A2345678901234567890123456789"] {
            assert!(is_source_name(ok), "{ok}");
        }
        for bad in ["LEDGER-", "ledger", "1LEDGER", "L", "LEDGER_PG", "A23456789012345678901234567890", ""] {
            assert!(!is_source_name(bad), "{bad}");
        }
    }
}

/// A logical table, column, dimension or measure name: `^[a-z][a-z0-9_]*$`, so it is one word in
/// a query and needs no quoting.
pub fn is_logical_name(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty() && b[0].is_ascii_lowercase() && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
}
