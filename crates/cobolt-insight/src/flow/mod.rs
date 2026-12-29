// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Prep flows** (spec 118 §4.1, R1–R5; plan §3.1; T3, T4): a curated dataset built as a graph of steps — sources,
//! joins, unions, filters, calculations, aggregations, field changes and enrichment — ending in one Output, whose
//! fields are what a model's dimensions and measures are today.
//!
//! A flow is a JSON file, `insights/flows/<name>.cflow`. It holds names and formulas, never SQL or PartiQL (R5; the
//! operator's rule of 2026-12-11): a Source names one of the project's data sources, and every condition and
//! calculation is a [`formula`](crate::formula). The same code checks a flow in the Studio, as the developer edits it,
//! and in the Backend, before it runs one.
//!
//! - [`Flow::from_json`] reads a file and refuses what is not a flow; [`Flow::to_json`] writes it back canonically.
//! - [`Flow::analyze`] checks it against the project's data sources and enrichment providers and infers each step's
//!   columns, their types and their sensitivity (R4, R10, R25); every problem is listed at its step.
//! - [`from_model`] writes a semantic model as a flow (*Convert to flow*, R29).
//! - [`run`] computes a step's rows (the Output's, or any step's for the preview grid) from the sources' rows.

pub(crate) mod check;
mod convert;
mod push;
pub(crate) mod run;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use check::{Analysis, CuratedField, FlowContext, Problem, Schema, SchemaColumn};
pub use convert::{from_model, from_query, Converted};
pub use run::{run, NodeTable, ReadSource, RunError};

use crate::formula::Value;
use crate::parameters::{Given, Parameter};
use crate::model::{json, Aggregation, Better, Column, ColumnPolicy, ColumnType, LogicalTable, ModelError, ValueFormat};
pub use crate::model::Sensitivity;

/// The `format` this version reads and writes.
pub const FLOW_FORMAT: u32 = 1;

/// A prep flow: a `.cflow` file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flow {
    pub format: u32,
    /// The curated dataset's logical table name, the file's stem: lower case, a letter first.
    pub name: String,
    /// What the Studio and the IDE's tree call it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(default, skip_serializing_if = "Refresh::is_live")]
    pub refresh: Refresh,
    /// The parameters its formulas read as `[param:name]` ([`crate::parameters`]). An insight that reads the query gives
    /// the ones of these names their values.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<Parameter>,
    pub nodes: Vec<Node>,
    /// Where each step sits on the Studio's canvas, by id; never read by the engine.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub layout: BTreeMap<String, (i32, i32)>,
}

/// When a flow's rows are computed (R14).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Refresh {
    pub mode: RefreshMode,
    /// A materialized flow's schedule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every_minutes: Option<u32>,
}

impl Refresh {
    pub fn is_live(&self) -> bool {
        *self == Refresh::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RefreshMode {
    /// On every query, from the sources (the default, plan P3).
    #[default]
    Live,
    /// On a schedule, into an extract the queries read.
    Materialized,
}

/// One step of a flow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Node {
    /// One data source's table: the columns listed, or all of them.
    Source {
        id: String,
        /// The data source's name (`LEDGER`), as its `.cdsrc` names it.
        source: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        columns: Option<Vec<String>>,
    },
    /// Two inputs, on pairs of equal columns (left's, right's).
    Join { id: String, inputs: Vec<String>, how: JoinHow, on: Vec<(String, String)> },
    /// Two or more inputs, their columns matched by name.
    Union { id: String, inputs: Vec<String> },
    /// The rows for which a condition is TRUE.
    Filter { id: String, inputs: Vec<String>, formula: String },
    /// Columns added or replaced, each a formula, in order: a column may read the ones before it.
    Calculate { id: String, inputs: Vec<String>, columns: Vec<Calculated> },
    /// One row per group, with the values computed over it.
    Aggregate {
        id: String,
        inputs: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        group: Vec<String>,
        values: Vec<AggValue>,
    },
    /// Columns renamed, retyped or removed; the others pass unchanged.
    Fields { id: String, inputs: Vec<String>, columns: Vec<FieldChange> },
    /// Columns added by an enrichment provider (§4.5).
    Enrich {
        id: String,
        inputs: Vec<String>,
        /// The provider's name (`geo.country`).
        provider: String,
        /// Each value the provider reads, from a column: provider input → column.
        map: BTreeMap<String, String>,
        /// Each column added, from a provider output: new column → provider output.
        add: BTreeMap<String, String>,
        /// Why the data is sent, for providers that send it out of the project (R22).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        purpose: Option<String>,
        /// How many days such a provider's answers are kept before they are asked again (R21; 30 when not given).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expiry_days: Option<u32>,
    },
    /// The curated dataset: its fields and its security.
    Output {
        id: String,
        inputs: Vec<String>,
        fields: Vec<OutputField>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        row_policies: Vec<FlowRowPolicy>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        column_policies: Vec<ColumnPolicy>,
    },
}

impl Node {
    pub fn id(&self) -> &str {
        match self {
            Node::Source { id, .. }
            | Node::Join { id, .. }
            | Node::Union { id, .. }
            | Node::Filter { id, .. }
            | Node::Calculate { id, .. }
            | Node::Aggregate { id, .. }
            | Node::Fields { id, .. }
            | Node::Enrich { id, .. }
            | Node::Output { id, .. } => id,
        }
    }

    /// The steps it reads, in order.
    pub fn inputs(&self) -> &[String] {
        match self {
            Node::Source { .. } => &[],
            Node::Join { inputs, .. }
            | Node::Union { inputs, .. }
            | Node::Filter { inputs, .. }
            | Node::Calculate { inputs, .. }
            | Node::Aggregate { inputs, .. }
            | Node::Fields { inputs, .. }
            | Node::Enrich { inputs, .. }
            | Node::Output { inputs, .. } => inputs,
        }
    }

    /// Its `kind`, as the file writes it.
    pub fn kind(&self) -> &'static str {
        match self {
            Node::Source { .. } => "source",
            Node::Join { .. } => "join",
            Node::Union { .. } => "union",
            Node::Filter { .. } => "filter",
            Node::Calculate { .. } => "calculate",
            Node::Aggregate { .. } => "aggregate",
            Node::Fields { .. } => "fields",
            Node::Enrich { .. } => "enrich",
            Node::Output { .. } => "output",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JoinHow {
    /// The rows that match.
    Inner,
    /// Every left row; the right's columns NULL where none matches.
    Left,
    /// Every right row; the left's columns NULL where none matches.
    Right,
    /// Every row of both.
    Full,
}

/// A Calculate step's column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Calculated {
    pub name: String,
    pub formula: String,
    /// The column's type, when the formula's is not the one wanted (`integer` for a whole number) or cannot be
    /// known (`NULL` alone).
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub ty: Option<ColumnType>,
}

/// An Aggregate step's value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AggValue {
    pub name: String,
    pub op: AggOp,
    /// The column it reads; none for `count`, which then counts rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AggOp {
    Sum,
    /// Rows, or the column's values that are not NULL.
    Count,
    /// The column's different values, NULL left out.
    CountDistinct,
    Avg,
    Min,
    Max,
    /// The first value that is not NULL, in the input's order.
    First,
    /// The last value that is not NULL, in the input's order.
    Last,
}

impl AggOp {
    pub fn word(self) -> &'static str {
        match self {
            AggOp::Sum => "sum",
            AggOp::Count => "count",
            AggOp::CountDistinct => "count_distinct",
            AggOp::Avg => "avg",
            AggOp::Min => "min",
            AggOp::Max => "max",
            AggOp::First => "first",
            AggOp::Last => "last",
        }
    }
}

/// A Fields step's change to one column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldChange {
    pub column: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rename: Option<String>,
    /// Text reads as any type (NULL where it does not); any type writes as text; a decimal becomes a whole number
    /// rounded half away from zero.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub ty: Option<ColumnType>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub remove: bool,
}

/// A curated field: what a model's dimension or measure says, read from a column of the Output's input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputField {
    pub column: String,
    /// The field's name, when it is not the column's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub label: String,
    pub role: Role,
    /// How a visual adds a measure up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agg: Option<Aggregation>,
    /// How a measure is shown; from its type unless set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<ValueFormat>,
    #[serde(default, skip_serializing_if = "Better::is_up")]
    pub better: Better,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub synonyms: Vec<String>,
    /// Raised above what the flow infers; never lowered below it (R25).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensitivity: Option<Sensitivity>,
    /// The groups that may see a *personal* or *special* field (R26). Until one is named the field is hidden from
    /// every reader, as a column policy hides it; a field of a lower sensitivity is not gated, and ignores this list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub readers: Vec<String>,
    /// Why a *special* field is shown to its readers (R26, as R22 asks of a step that sends data out). A special
    /// field with readers and no purpose is a problem of the flow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
}

impl OutputField {
    /// The field's name.
    pub fn field_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.column)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Dimension,
    Measure,
}

/// `field IN claim("claim")` on every query of the curated dataset (spec 117 §10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowRowPolicy {
    /// A dimension of the Output.
    pub field: String,
    pub claim: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all_rows: Option<String>,
}

/// An enrichment provider (§4.5): what it reads, what it adds, and the lookup. Tier 1 providers are reference data in
/// the product or the project ([`crate::enrich`]); tiers 2 and 3 (M5) reach a service.
pub trait Provider: Sync {
    fn name(&self) -> &str;
    /// Where its lookups run, and so what leaves the Backend (R19, R22).
    fn tier(&self) -> crate::enrich::Tier {
        crate::enrich::Tier::Reference
    }
    /// One sentence for the Studio: what it adds from what.
    fn about(&self) -> String {
        String::new()
    }
    /// The data it answers from: each source's release, licence and the attribution to show, if any.
    fn sources(&self) -> Vec<crate::enrich::Provenance> {
        Vec::new()
    }
    /// The values it reads, by name and type.
    fn inputs(&self) -> Vec<(String, ColumnType)>;
    /// The columns it can add.
    fn outputs(&self) -> Vec<ProviderColumn>;
    /// Who receives the values, for a provider that sends them out of the Backend (R22).
    fn sends_to(&self) -> Option<&str> {
        None
    }
    /// The connector it is, for a refresh to make it live ([`crate::enrich::connector::Live`]).
    fn connector(&self) -> Option<&crate::enrich::connector::Connector> {
        None
    }
    /// One row's outputs, in the order of [`Provider::outputs`], NULL for what it does not know.
    fn lookup(&self, inputs: &[Value]) -> Result<Vec<Value>, String>;
    /// The outputs of `rows`, no two alike, in their order. A provider that asks a service asks for them together.
    fn lookup_all(&self, rows: &[Vec<Value>], _step: &Step) -> Result<Vec<Vec<Value>>, String> {
        rows.iter().map(|r| self.lookup(r)).collect()
    }
}

/// What an Enrich step says to its provider beside the values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Step {
    pub expiry_days: Option<u32>,
}

/// A column a provider can add.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderColumn {
    pub name: String,
    pub ty: ColumnType,
    pub sensitivity: Sensitivity,
}

impl Flow {
    /// Reads a `.cflow`: its format first, then its structure, refusing a member it does not know. The checks that
    /// need the project (sources, providers) are [`Flow::analyze`]'s.
    pub fn from_json(text: &str) -> Result<Flow, ModelError> {
        if let Ok(serde_json::Value::Object(m)) = serde_json::from_str::<serde_json::Value>(text) {
            match m.get("format").and_then(|v| v.as_u64()) {
                Some(f) if f == u64::from(FLOW_FORMAT) => {}
                Some(f) => {
                    return Err(ModelError::at(
                        "format",
                        format!("format {f} is not one this version reads (it reads format {FLOW_FORMAT}); open it with a newer PowerRustCOBOL"),
                    ))
                }
                None => return Err(ModelError::at("format", format!("missing; a query file starts with \"format\": {FLOW_FORMAT}"))),
            }
        }
        json::read(text)
    }

    /// The flow in canonical JSON.
    pub fn to_json(&self) -> String {
        json::write(self)
    }

    /// The query with the parameters it declares holding what `given` says, by name; the others keep their defaults.
    pub fn given(mut self, given: &Given) -> Result<Flow, String> {
        for p in &mut self.parameters {
            if let Some(v) = given.get(&p.name) {
                p.default = p.read(v).map_err(|e| format!("The query {}: {e}", self.name))?;
            }
        }
        Ok(self)
    }

    /// The step with this id.
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id() == id)
    }
}

/// A checked flow, ready for the catalog (T5): its Output as a logical table named after the flow, which queries,
/// datasets and visuals read as they read a data source's table (R2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Curated {
    pub flow: Flow,
    pub analysis: Analysis,
    /// The curated fields as columns: name, type, none hidden.
    pub table: LogicalTable,
    /// The enrichment providers it was checked against, and runs with.
    pub providers: crate::enrich::Providers,
}

impl Curated {
    /// Whether its queries read its extract rather than run it (R14, [`crate::extract`]).
    pub fn materialized(&self) -> bool {
        self.flow.refresh.mode == RefreshMode::Materialized
    }

    /// What must be shown beside its values: the attribution of each source of the providers its Enrich steps use, once
    /// each (spec 118 T22).
    pub fn credits(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for n in &self.flow.nodes {
            let Node::Enrich { provider, .. } = n else { continue };
            let sources = self.providers.refs().iter().find(|p| p.name() == provider).map(|p| p.sources()).unwrap_or_default();
            for a in sources.into_iter().filter_map(|s| s.attribution).map(|a| a.trim().to_string()).filter(|a| !a.is_empty()) {
                if !out.contains(&a) {
                    out.push(a);
                }
            }
        }
        out
    }

    /// The curated fields the personal-data gate hides from a reader in `groups` (R26): each *personal* or *special*
    /// field whose readers name none of them; every one of them when the field names no reader. A special field
    /// also needs its purpose, which the flow's check already asks for.
    pub fn gated<'s>(&'s self, groups: &[String]) -> Vec<&'s str> {
        self.analysis
            .fields
            .iter()
            .filter(|f| f.sensitivity >= Sensitivity::Personal)
            .filter(|f| {
                let purposeful = f.sensitivity < Sensitivity::Special || f.purpose.as_deref().is_some_and(|p| !p.trim().is_empty());
                !(purposeful && f.readers.iter().any(|r| groups.contains(r)))
            })
            .map(|f| f.name.as_str())
            .collect()
    }

    /// The flow checked against `sources` and `providers`, if it has no problem; else its problems (R10: an insight
    /// does not read a flow with one).
    pub fn new(flow: Flow, sources: &[crate::model::DataSource], providers: &crate::enrich::Providers) -> Result<Curated, Vec<Problem>> {
        let analysis = flow.analyze(&FlowContext { sources, providers: &providers.refs() });
        if !analysis.is_ok() {
            return Err(analysis.problems);
        }
        let columns = analysis.fields.iter().map(|f| Column { name: f.name.clone(), from: None, kind: f.ty, length: None, declared: f.declared.clone(), index: None, hidden: false, sensitivity: Some(f.sensitivity) }).collect();
        let table = LogicalTable { name: flow.name.clone(), from: None, keys: Vec::new(), columns };
        Ok(Curated { flow, analysis, table, providers: providers.clone() })
    }

    /// A flow checked elsewhere, from its curated fields alone (spec 124 T2): what the Studio's catalog reads, sent by the
    /// IDE, which checked it against the sources and the reference tables. It resolves fields and carries the Output's
    /// policies; it is never run.
    pub fn described(flow: Flow, fields: Vec<CuratedField>) -> Curated {
        let output = flow.nodes.iter().find(|n| matches!(n, Node::Output { .. })).map(|n| n.id().to_string());
        let columns = fields.iter().map(|f| Column { name: f.name.clone(), from: None, kind: f.ty, length: None, declared: f.declared.clone(), index: None, hidden: false, sensitivity: Some(f.sensitivity) }).collect();
        let table = LogicalTable { name: flow.name.clone(), from: None, keys: Vec::new(), columns };
        let analysis = Analysis { output, fields, ..Analysis::default() };
        Curated { flow, analysis, table, providers: crate::enrich::Providers::product() }
    }

    /// Every flow of a project or a version checked against its sources and providers: the ones that check, in the
    /// order given, and the others with their problems.
    pub fn all(flows: Vec<Flow>, sources: &[crate::model::DataSource], providers: &crate::enrich::Providers) -> (Vec<Curated>, Vec<(String, Vec<Problem>)>) {
        let (mut good, mut bad) = (Vec::new(), Vec::new());
        for f in flows {
            let name = f.name.clone();
            match Curated::new(f, sources, providers) {
                Ok(c) => good.push(c),
                Err(p) => bad.push((name, p)),
            }
        }
        (good, bad)
    }

    /// A curated field, by name.
    pub fn field(&self, name: &str) -> Option<&CuratedField> {
        self.analysis.fields.iter().find(|f| f.name.eq_ignore_ascii_case(name))
    }

    /// The Output's row and column policies.
    pub fn policies(&self) -> (&[FlowRowPolicy], &[ColumnPolicy]) {
        match self.analysis.output.as_deref().and_then(|id| self.flow.node(id)) {
            Some(Node::Output { row_policies, column_policies, .. }) => (row_policies, column_policies),
            _ => (&[], &[]),
        }
    }

    /// The Source steps the Output reads, in the order a run asks them, with the columns each reads.
    pub fn reads(&self) -> Vec<(&str, &str, Vec<String>)> {
        let Some(out) = self.analysis.output.as_deref() else { return Vec::new() };
        let mut needed = std::collections::BTreeSet::new();
        let mut stack = vec![out];
        while let Some(id) = stack.pop() {
            if needed.insert(id) {
                if let Some(n) = self.flow.node(id) {
                    stack.extend(n.inputs().iter().map(String::as_str));
                }
            }
        }
        self.analysis
            .order
            .iter()
            .map(|&i| &self.flow.nodes[i])
            .filter(|n| needed.contains(n.id()))
            .filter_map(|n| match n {
                Node::Source { id, source, .. } => Some((id.as_str(), source.as_str(), self.analysis.schema(id)?.iter().map(|c| c.name.clone()).collect())),
                _ => None,
            })
            .collect()
    }
}
