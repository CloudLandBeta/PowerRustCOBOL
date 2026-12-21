// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A project's reference table (spec 118 T11): a CSV in `insights/reference/`, described by a `.cref` beside it, that
//! an Enrich step looks rows up in. It is the provider `ref.<name>`, tier 1: it answers in the Backend.
//!
//! ```toml
//! format = 1
//! name = "postal_regions"
//! label = "Postal code to sales region"
//! file = "postal_regions.csv"
//! key = ["postal_code"]
//! match = "folded"                  # exact (the default), folded, or ip_range
//! source = "Finance, from the 2026 territory plan"
//! licence = "LicenseRef-Internal"
//! release = "2026-12-01"
//!
//! [[columns]]                       # optional: a column not listed is text, of sensitivity none
//! name = "region"
//! sensitivity = "internal"
//! ```
//!
//! - **exact** matches the key columns' text as it is, without the spaces around it; **folded** ignores case, accents,
//!   spaces and punctuation ([`super::fold`]). The step reads one value per key column, named as the column.
//! - **ip_range** has two key columns, the first and last address of each range (IPv4 or IPv6), and the step reads one
//!   value, `ip`. It is how an IP-to-country file is installed (spec Q4).
//! - Every other column is one the step can add, its value without the spaces around it, read as its type. The table is refused when two rows share a key or two ranges
//!   overlap, so a lookup never has two answers.
//! - `sha256`, when the descriptor gives it, is checked against the CSV, so a file changed since it was installed is
//!   refused rather than read.

use super::{fold, read_csv, Provenance};
use crate::flow::{Provider, ProviderColumn, Sensitivity};
use crate::formula::{Type, Value};
use crate::model::ColumnType;
use serde::Deserialize;
use std::collections::HashMap;
use std::net::IpAddr;

/// The `.cref` format this version reads.
pub const REF_FORMAT: u32 = 1;

/// How a row is found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Match {
    #[default]
    Exact,
    Folded,
    IpRange,
}

/// A column's declaration.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefColumn {
    pub name: String,
    #[serde(default, rename = "type")]
    pub ty: Option<ColumnType>,
    #[serde(default)]
    pub sensitivity: Option<Sensitivity>,
}

/// A `.cref`: the table's name, its file, its key and how it matches, and where its data comes from.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefTable {
    pub format: u32,
    pub name: String,
    #[serde(default)]
    pub label: Option<String>,
    /// The CSV, beside the descriptor.
    pub file: String,
    pub key: Vec<String>,
    #[serde(default, rename = "match")]
    pub matching: Match,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub licence: Option<String>,
    #[serde(default)]
    pub release: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub attribution: Option<String>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub columns: Vec<RefColumn>,
}

impl RefTable {
    /// Reads a `.cref`, refusing a member it does not know and a format it does not read.
    pub fn from_toml(text: &str) -> Result<RefTable, String> {
        let t: RefTable = toml::from_str(text).map_err(|e| e.message().to_string())?;
        if t.format != REF_FORMAT {
            return Err(format!("format {} is not one this version reads (it reads format {REF_FORMAT})", t.format));
        }
        let good = t.name.starts_with(|c: char| c.is_ascii_lowercase()) && t.name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !good || t.name.len() > 64 {
            return Err(format!("name: {} must be lower case letters, digits and _, starting with a letter", t.name));
        }
        if t.file.contains(['/', '\\']) || !t.file.to_ascii_lowercase().ends_with(".csv") {
            return Err(format!("file: {} must be a .csv beside the descriptor", t.file));
        }
        match (t.matching, t.key.len()) {
            (_, 0) => return Err("key: name at least one column".into()),
            (Match::IpRange, n) if n != 2 => return Err("key: an ip_range table's key is two columns, the first and the last address of each range".into()),
            _ => {}
        }
        Ok(t)
    }

    /// The provider's name.
    pub fn provider_name(&self) -> String {
        format!("ref.{}", self.name)
    }
}

/// A key as the table stores it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key(Vec<String>);

/// An address range, as numbers; IPv4 and IPv6 are kept apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Range {
    first: u128,
    last: u128,
    row: usize,
}

/// A reference table, loaded: the provider.
#[derive(Debug)]
pub struct Table {
    pub def: RefTable,
    /// `ref.<name>`.
    provider: String,
    /// The columns the step can add, with their types and sensitivity, in the file's order.
    outputs: Vec<ProviderColumn>,
    /// Each output's place in a CSV row.
    at: Vec<usize>,
    rows: Vec<Vec<String>>,
    keys: HashMap<Key, usize>,
    v4: Vec<Range>,
    v6: Vec<Range>,
}

fn ip(text: &str) -> Option<(bool, u128)> {
    match text.trim().parse::<IpAddr>().ok()? {
        IpAddr::V4(a) => Some((true, u128::from(u32::from(a)))),
        IpAddr::V6(a) => match a.to_ipv4_mapped() {
            Some(v4) => Some((true, u128::from(u32::from(v4)))),
            None => Some((false, u128::from(a))),
        },
    }
}

impl Table {
    /// The table from its descriptor and its CSV's bytes, or why it cannot be used.
    pub fn new(def: RefTable, csv: &[u8]) -> Result<Table, String> {
        if let Some(want) = &def.sha256 {
            let got = crate::version::sha256_hex(csv);
            if !got.eq_ignore_ascii_case(want.trim()) {
                return Err(format!("{} is not the file that was installed: its SHA-256 is {got}, and the descriptor says {want}.", def.file));
            }
        }
        let text = std::str::from_utf8(csv).map_err(|_| format!("{} is not UTF-8 text.", def.file))?;
        let (header, rows) = read_csv(text).map_err(|e| format!("{}: {e}", def.file))?;
        let header: Vec<String> = header.into_iter().map(|h| h.trim().to_string()).collect();
        let find = |name: &str| header.iter().position(|h| h.eq_ignore_ascii_case(name));
        let key_at: Vec<usize> = def.key.iter().map(|k| find(k).ok_or_else(|| format!("{} has no column {k}, which the key names.", def.file))).collect::<Result<_, _>>()?;
        for c in &def.columns {
            if find(&c.name).is_none() {
                return Err(format!("{} has no column {}, which the descriptor describes.", def.file, c.name));
            }
        }
        let mut outputs = Vec::new();
        let mut at = Vec::new();
        for (i, h) in header.iter().enumerate().filter(|(i, _)| !key_at.contains(i)) {
            let d = def.columns.iter().find(|c| c.name.eq_ignore_ascii_case(h));
            // The declaration stands, even `none`; an undeclared column is as sensitive as its name says, as a data
            // source's is (spec 118 T12).
            let sensitivity = d.and_then(|d| d.sensitivity).or_else(|| crate::classify::by_name(h).map(|f| f.sensitivity)).unwrap_or_default();
            outputs.push(ProviderColumn { name: h.clone(), ty: d.and_then(|d| d.ty).unwrap_or(ColumnType::Text), sensitivity });
            at.push(i);
        }
        if outputs.is_empty() {
            return Err(format!("{} has only its key columns: there is nothing to add.", def.file));
        }
        let mut t = Table { provider: def.provider_name(), def, outputs, at, rows: Vec::new(), keys: HashMap::new(), v4: Vec::new(), v6: Vec::new() };
        for (n, r) in rows.into_iter().enumerate() {
            let line = n + 2;
            if t.def.matching == Match::IpRange {
                let (a, b) = (ip(&r[key_at[0]]), ip(&r[key_at[1]]));
                let (Some((v4a, first)), Some((v4b, last))) = (a, b) else {
                    return Err(format!("{}, row {line}: {} – {} is not a range of addresses.", t.def.file, r[key_at[0]], r[key_at[1]]));
                };
                if v4a != v4b || first > last {
                    return Err(format!("{}, row {line}: {} – {} is not a range of addresses.", t.def.file, r[key_at[0]], r[key_at[1]]));
                }
                let range = Range { first, last, row: t.rows.len() };
                if v4a { t.v4.push(range) } else { t.v6.push(range) }
            } else {
                let key = Key(key_at.iter().map(|&k| t.normal(&r[k])).collect());
                if key.0.iter().all(String::is_empty) {
                    continue;
                }
                if let Some(&prev) = t.keys.get(&key) {
                    let shown: Vec<&str> = key_at.iter().map(|&k| r[k].as_str()).collect();
                    return Err(format!("{}: rows {} and {line} have the same key, {}; a lookup must find one row.", t.def.file, prev + 2, shown.join(", ")));
                }
                t.keys.insert(key, t.rows.len());
            }
            t.rows.push(r);
        }
        for list in [&mut t.v4, &mut t.v6] {
            list.sort_by_key(|r| r.first);
            if let Some(w) = list.windows(2).find(|w| w[1].first <= w[0].last) {
                return Err(format!("{}: rows {} and {} overlap; a lookup must find one range.", t.def.file, w[0].row + 2, w[1].row + 2));
            }
        }
        Ok(t)
    }

    fn normal(&self, text: &str) -> String {
        match self.def.matching {
            Match::Folded => fold(text),
            _ => text.trim().to_string(),
        }
    }

    /// What its first rows and names say of each column it adds whose sensitivity it does not declare, when they say
    /// more than *none* (spec 118 T12): what adding a table proposes, so the descriptor declares it.
    pub fn proposed(&self) -> Vec<(String, crate::classify::Finding)> {
        const SAMPLE: usize = 1000;
        self.outputs
            .iter()
            .zip(&self.at)
            .filter(|(o, _)| !self.def.columns.iter().any(|c| c.name.eq_ignore_ascii_case(&o.name) && c.sensitivity.is_some()))
            .filter_map(|(o, &i)| {
                let f = crate::classify::column(&o.name, self.rows.iter().take(SAMPLE).filter_map(|r| r.get(i)).map(String::as_str))?;
                (f.sensitivity > Sensitivity::Unrestricted).then(|| (o.name.clone(), f))
            })
            .collect()
    }

    /// The number of rows it holds.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    fn row_for(&self, inputs: &[Value]) -> Option<&[String]> {
        let text = |v: &Value| v.to_text().map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
        if self.def.matching == Match::IpRange {
            let (v4, n) = ip(&text(inputs.first()?)?)?;
            let list = if v4 { &self.v4 } else { &self.v6 };
            let i = list.partition_point(|r| r.first <= n).checked_sub(1)?;
            return (n <= list[i].last).then(|| self.rows[list[i].row].as_slice());
        }
        let key = Key(inputs.iter().map(|v| text(v).map(|t| self.normal(&t)).unwrap_or_default()).collect());
        self.keys.get(&key).map(|&r| self.rows[r].as_slice())
    }
}

impl Provider for Table {
    fn name(&self) -> &str {
        &self.provider
    }
    fn about(&self) -> String {
        self.def.label.clone().unwrap_or_else(|| format!("The project's reference table {}.", self.def.name))
    }
    fn inputs(&self) -> Vec<(String, ColumnType)> {
        match self.def.matching {
            Match::IpRange => vec![("ip".into(), ColumnType::Text)],
            _ => self.def.key.iter().map(|k| (k.clone(), ColumnType::Text)).collect(),
        }
    }
    fn outputs(&self) -> Vec<ProviderColumn> {
        self.outputs.clone()
    }
    fn sources(&self) -> Vec<Provenance> {
        vec![Provenance {
            name: self.def.source.clone().unwrap_or_else(|| format!("insights/reference/{}", self.def.file)),
            release: self.def.release.clone().unwrap_or_default(),
            licence: self.def.licence.clone().unwrap_or_default(),
            url: self.def.url.clone().unwrap_or_default(),
            attribution: self.def.attribution.clone(),
        }]
    }
    fn lookup(&self, inputs: &[Value]) -> Result<Vec<Value>, String> {
        Ok(match self.row_for(inputs) {
            Some(r) => self.at.iter().zip(&self.outputs).map(|(&i, o)| Value::from_text(Some(r[i].trim()).filter(|t| !t.is_empty()), Type::of_column(o.ty))).collect(),
            None => vec![Value::Null; self.outputs.len()],
        })
    }
}
