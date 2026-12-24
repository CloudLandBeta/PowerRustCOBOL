// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A semantic model, `insights/models/<name>.csem` (spec 117 §1.2, §6.1 step 6, §10).
//!
//! Business names over the data sources' logical tables: **dimensions** (what rows are grouped
//! by), **measures** (what is added up, with their aggregation and format), the **joins**
//! between tables, the **synonyms** people use for each, and the **security policies**.
//!
//! The policies are here, not in an insight (plan §9, T4): every insight on the model gets them,
//! and `INSIGHT-SERVICE` adds a row policy to the SQL after the page's statement has been parsed
//! and checked, so no page can leave it out (§10).
//!
//! TOML, like a data source. Whether each table and column exists in a data source is checked
//! across files by validation (T11); this file checks what it can alone.
//!
//! ```toml
//! format = 1
//! name   = "sales"
//!
//! [[dimensions]]
//! name     = "month"
//! label    = "Month"
//! table    = "ledger"
//! synonyms = ["period"]
//!
//! [[measures]]
//! name   = "revenue"
//! label  = "Revenue"
//! table  = "ledger"
//! agg    = "sum"
//! format = "money"
//!
//! [[joins]]
//! left  = "ledger"
//! right = "customers"
//! on    = [["cust_id", "cust_id"]]
//!
//! [[row_policies]]
//! table  = "customers"
//! column = "region"
//! claim  = "regions"
//! ```

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::datasource::is_logical_name;
use super::json::ModelError;
use super::toml_file;

/// The one format of `.csem` this version reads.
pub const SEMANTIC_FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SemanticModel {
    pub format: u32,
    /// The file's stem: `sales` for `sales.csem`.
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dimensions: Vec<Dimension>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub measures: Vec<Measure>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub joins: Vec<ModelJoin>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub row_policies: Vec<RowPolicy>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub column_policies: Vec<ColumnPolicy>,
}

/// A field rows are grouped by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dimension {
    /// The field's name in queries and visuals.
    pub name: String,
    /// What people see.
    pub label: String,
    /// The logical table it is a column of.
    pub table: String,
    /// The column; unset is the same as `name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<String>,
    /// Words people use for it, for the Ask bar (Generative BI, Phase 2).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub synonyms: Vec<String>,
}

/// A field that is aggregated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Measure {
    pub name: String,
    pub label: String,
    pub table: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<String>,
    /// How a visual adds it up (§7.4: the visual adds `SUM` or `AVG` from the model).
    pub agg: Aggregation,
    pub format: ValueFormat,
    /// Which way is good: up unless set (revenue), down for a measure such as cost. A KPI's change
    /// against its reference is drawn in the good color when it moves this way.
    #[serde(default, skip_serializing_if = "Better::is_up")]
    pub better: Better,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub synonyms: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Aggregation {
    Sum,
    Avg,
    Min,
    Max,
    Count,
}

impl Aggregation {
    /// The SQL function.
    pub fn sql(self) -> &'static str {
        match self {
            Aggregation::Sum => "SUM",
            Aggregation::Avg => "AVG",
            Aggregation::Min => "MIN",
            Aggregation::Max => "MAX",
            Aggregation::Count => "COUNT",
        }
    }

    /// How a field added up this way is named when the visual that does it carries no caption of its own
    /// ([`Visual::captions`](super::insight::Visual::captions)): `{}` is the field's label. English, as the
    /// player has no language of its own; the Studio writes each visual's caption in its language.
    pub fn caption(self) -> &'static str {
        match self {
            Aggregation::Sum => "Sum of {}",
            Aggregation::Avg => "Average of {}",
            Aggregation::Min => "Minimum of {}",
            Aggregation::Max => "Maximum of {}",
            Aggregation::Count => "Count of {}",
        }
    }
}

/// How a value is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ValueFormat {
    /// Currency, with the viewer's locale.
    Money,
    /// A whole number.
    Int,
    /// A number with decimals.
    Dec,
    /// A ratio shown as a percentage.
    Percent,
}

/// Which way a measure is good (*Better when* in a query's Output step).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Better {
    #[default]
    Up,
    Down,
}

impl Better {
    pub fn is_up(&self) -> bool {
        *self == Better::Up
    }

    /// Whether moving from a reference by `gap` (positive: above it) is good news.
    pub fn is_good(self, gap: f64) -> bool {
        match self {
            Better::Up => gap >= 0.0,
            Better::Down => gap <= 0.0,
        }
    }
}

/// How two logical tables join: the default query and the cover queries use it (R16, R17).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelJoin {
    pub left: String,
    pub right: String,
    /// Pairs of columns, left's then right's, all equal.
    pub on: Vec<(String, String)>,
    /// `left` keeps the left table's rows with no match; `inner` unless set.
    #[serde(default, skip_serializing_if = "JoinType::is_inner")]
    pub kind: JoinType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JoinType {
    #[default]
    Inner,
    Left,
}

impl JoinType {
    fn is_inner(&self) -> bool {
        *self == JoinType::Inner
    }
}

/// `table.column IN claim("claim")` on every statement that reads the model (§10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowPolicy {
    pub table: String,
    pub column: String,
    /// The identity's claim that lists the values the person may see (`regions`).
    pub claim: String,
    /// A claim value that means every row (for example `*` for leadership groups). Unset: none,
    /// and a person without the claim sees no rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all_rows: Option<String>,
}

/// Fields hidden or masked for some groups (§10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColumnPolicy {
    /// Dimension or measure names.
    pub fields: Vec<String>,
    /// The identity-provider groups that may not see them.
    pub deny_groups: Vec<String>,
    /// `hide` removes them (visuals show *Restricted*, the agent is not told they exist); `mask`
    /// keeps them with blank values. `hide` unless set.
    #[serde(default, skip_serializing_if = "ColumnAction::is_hide")]
    pub action: ColumnAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColumnAction {
    #[default]
    Hide,
    Mask,
}

impl ColumnAction {
    fn is_hide(&self) -> bool {
        *self == ColumnAction::Hide
    }
}

/// A dimension or a measure, by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field<'a> {
    Dimension(&'a Dimension),
    Measure(&'a Measure),
}

impl SemanticModel {
    /// Reads a `.csem`, refusing what [`super::toml_file`] refuses and a model that contradicts
    /// itself: a name used twice, a policy on a field it does not have, a join of a table with
    /// itself.
    pub fn from_toml(text: &str) -> Result<SemanticModel, ModelError> {
        let m: SemanticModel = toml_file::read(text, SEMANTIC_FORMAT)?;
        m.check()?;
        Ok(m)
    }

    pub fn to_toml(&self) -> String {
        toml::to_string(self).expect("a semantic model serialises to TOML")
    }

    /// Whether the model restricts rows or columns by the person asking: then only a signed-in person sees it (§10).
    pub fn has_policies(&self) -> bool {
        !self.row_policies.is_empty() || !self.column_policies.is_empty()
    }

    /// Every logical table the model names.
    pub fn tables(&self) -> BTreeSet<&str> {
        let fields = self.dimensions.iter().map(|d| &d.table).chain(self.measures.iter().map(|m| &m.table));
        let joined = self.joins.iter().flat_map(|j| [&j.left, &j.right]);
        fields.chain(joined).chain(self.row_policies.iter().map(|p| &p.table)).map(String::as_str).collect()
    }

    /// Every field by name.
    pub fn fields(&self) -> BTreeMap<&str, Field<'_>> {
        let mut out = BTreeMap::new();
        for d in &self.dimensions {
            out.insert(d.name.as_str(), Field::Dimension(d));
        }
        for m in &self.measures {
            out.insert(m.name.as_str(), Field::Measure(m));
        }
        out
    }

    fn check(&self) -> Result<(), ModelError> {
        if self.name.is_empty() || !self.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(ModelError::at("name", "the file's stem: use letters, digits, - and _"));
        }
        let mut names: BTreeMap<&str, String> = BTreeMap::new();
        let fields = self
            .dimensions
            .iter()
            .enumerate()
            .map(|(i, d)| (format!("dimensions[{i}]"), &d.name, &d.table, &d.column))
            .chain(self.measures.iter().enumerate().map(|(i, m)| (format!("measures[{i}]"), &m.name, &m.table, &m.column)));
        for (at, name, table, column) in fields {
            if !is_logical_name(name) {
                return Err(ModelError::at(format!("{at}.name"), format!("`{name}`: use lower-case letters, digits and _ , starting with a letter")));
            }
            if let Some(first) = names.insert(name, at.clone()) {
                return Err(ModelError::at(format!("{at}.name"), format!("`{name}` is already the name of {first}")));
            }
            if !is_logical_name(table) {
                return Err(ModelError::at(format!("{at}.table"), format!("`{table}` is not a logical table name")));
            }
            if let Some(c) = column {
                if !is_logical_name(c) {
                    return Err(ModelError::at(format!("{at}.column"), format!("`{c}` is not a column name")));
                }
            }
        }
        for (i, j) in self.joins.iter().enumerate() {
            if j.left == j.right {
                return Err(ModelError::at(format!("joins[{i}].right"), "a table does not join itself"));
            }
            if j.on.is_empty() {
                return Err(ModelError::at(format!("joins[{i}].on"), "a join needs at least one pair of columns"));
            }
        }
        for (i, p) in self.column_policies.iter().enumerate() {
            for (k, f) in p.fields.iter().enumerate() {
                if !names.contains_key(f.as_str()) {
                    return Err(ModelError::at(format!("column_policies[{i}].fields[{k}]"), format!("`{f}` is not a dimension or measure of this model")));
                }
            }
            if p.deny_groups.is_empty() {
                return Err(ModelError::at(format!("column_policies[{i}].deny_groups"), "name at least one group"));
            }
        }
        Ok(())
    }
}
