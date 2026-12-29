// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The fields of a query over the data sources' logical tables (R17), the default query of a
//! source (R16), and rebinding a visual to another query (A15).
//!
//! **A field** is a column the query lists, named as the model names it. The model says whether
//! it is a dimension or a measure, and how a measure adds up. A column the model does not
//! describe is a measure when it is a number (added with `SUM`) and a dimension otherwise. `AS`
//! renames a field for display only (§7.4), so visuals bind by the field's name.
//!
//! **Wildcards.** `*` and `alias.*` list a table's columns except its hidden ones (join keys
//! such as `cust_id`), and a name already listed is not listed again. A hidden column named
//! explicitly is a field.

use std::collections::BTreeMap;
use std::fmt;

use crate::model::semantic::Better;
use crate::model::{Aggregation, Calculation, Column, ColumnType, DataSource, Insight, LogicalTable, Query, SemanticModel, Visual, VisualKind};
use crate::flow::{Curated, Role};
use crate::formula::EvalContext;
use crate::sql::{self, ColumnRef, Columns, SelectItem, TableRef};

/// The project's logical tables, one per data source in project order, its semantic model, and its curated datasets
/// (spec 118 T5): one table per checked flow, after the sources'.
pub struct Catalog<'a> {
    sources: Vec<&'a DataSource>,
    model: Option<&'a SemanticModel>,
    curated: Vec<&'a Curated>,
    /// The day a flow's `TODAY()` reads, fixed for the call.
    today: EvalContext,
}

impl fmt::Debug for Catalog<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Catalog")
            .field("sources", &self.sources.iter().map(|d| d.name.as_str()).collect::<Vec<_>>())
            .field("model", &self.model.map(|m| m.name.as_str()))
            .field("curated", &self.curated.iter().map(|c| c.table.name.as_str()).collect::<Vec<_>>())
            .finish()
    }
}

impl<'a> Catalog<'a> {
    /// The catalog of these sources, in project order. Two sources may not expose the same
    /// logical table: a query would not know which one it reads.
    pub fn new(sources: &'a [DataSource], model: Option<&'a SemanticModel>) -> Result<Catalog<'a>, FieldError> {
        let mut seen: BTreeMap<String, &str> = BTreeMap::new();
        for ds in sources {
            if let Some(first) = seen.insert(ds.table.name.to_ascii_lowercase(), ds.name.as_str()) {
                return Err(FieldError::new(format!(
                    "{} and {} both expose the table {}. Rename the table of one of them.",
                    first, ds.name, ds.table.name
                )));
            }
        }
        Ok(Catalog { sources: sources.iter().collect(), model, curated: Vec::new(), today: EvalContext { today: 0 } })
    }

    /// The catalog with the project's curated datasets, each named after its flow, which no data source's table may
    /// share; `today` is what their formulas' `TODAY()` reads.
    pub fn with_curated(mut self, curated: &'a [Curated], today: EvalContext) -> Result<Catalog<'a>, FieldError> {
        for c in curated {
            if let Some(ds) = self.source_of(&c.table.name) {
                return Err(FieldError::new(format!("The query {} has the name of {}'s table. Rename the query.", c.table.name, ds.name)));
            }
            if self.curated_of(&c.table.name).is_some() {
                return Err(FieldError::new(format!("Two queries are named {}.", c.table.name)));
            }
            self.curated.push(c);
        }
        self.today = today;
        Ok(self)
    }

    /// The data source whose logical table is `table`.
    pub fn source_of(&self, table: &str) -> Option<&'a DataSource> {
        self.sources.iter().copied().find(|ds| ds.table.name.eq_ignore_ascii_case(table))
    }

    /// The curated dataset named `table`.
    pub fn curated_of(&self, table: &str) -> Option<&'a Curated> {
        self.curated.iter().copied().find(|c| c.table.name.eq_ignore_ascii_case(table))
    }

    /// The logical table named `table`: a data source's or a curated dataset's.
    pub fn table(&self, table: &str) -> Option<&'a LogicalTable> {
        self.source_of(table).map(|ds| &ds.table).or_else(|| self.curated_of(table).map(|c| &c.table))
    }

    /// Every table's name: the sources', then the curated datasets'.
    pub fn table_names(&self) -> Vec<&'a str> {
        self.sources.iter().map(|d| d.table.name.as_str()).chain(self.curated.iter().map(|c| c.table.name.as_str())).collect()
    }

    /// The sources, in project order.
    pub fn sources(&self) -> impl Iterator<Item = &'a DataSource> + '_ {
        self.sources.iter().copied()
    }

    /// The curated datasets, in the order given.
    pub fn curated(&self) -> impl Iterator<Item = &'a Curated> + '_ {
        self.curated.iter().copied()
    }

    pub fn model(&self) -> Option<&'a SemanticModel> {
        self.model
    }

    pub fn today(&self) -> EvalContext {
        self.today
    }
}

/// What a field is to a visual.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldKind {
    Dimension,
    /// A measure, and how a visual adds it up.
    Measure(Aggregation),
}

/// One field of a query: a chip in the Data section, an entry of the slot pickers (A16). Every
/// name in it is logical. A page sees a field only as a [`PageField`]: its table, alias and column
/// are where the query reads it, and stay in the Backend (T39b).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryField {
    /// The name visuals bind by: the model's name for the column, or the column's own.
    pub name: String,
    /// What people see: the `AS` name, else the model's label, else the name.
    pub label: String,
    pub kind: FieldKind,
    pub ty: ColumnType,
    /// The logical table, its alias in the query (the table's name when it has none), and the
    /// column.
    pub table: String,
    pub alias: String,
    pub column: String,
    /// Which way the measure is good, from the model; up for anything else.
    #[serde(default, skip_serializing_if = "Better::is_up")]
    pub better: Better,
}

impl QueryField {
    pub fn is_measure(&self) -> bool {
        matches!(self.kind, FieldKind::Measure(_))
    }

    /// The field as a page sees it.
    pub fn page_field(&self) -> PageField {
        PageField { name: self.name.clone(), label: self.label.clone(), kind: self.kind, ty: self.ty, better: self.better }
    }
}

/// A field as the player's document carries it (T39b): what a visual binds, shows and filters by,
/// and nothing of where the query reads it. The page names fields by [`PageField::name`]; the
/// Backend finds the column.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageField {
    pub name: String,
    pub label: String,
    pub kind: FieldKind,
    pub ty: ColumnType,
    /// Which way the measure is good, for a KPI's colors; written only when it is down, so a
    /// document from before it reads as it did.
    #[serde(default, skip_serializing_if = "Better::is_up")]
    pub better: Better,
}

/// What the page and the Backend both know of a field: enough to bind a slot, name a chip and type
/// a value. [`QueryField`] (the Backend's) and [`PageField`] (the page's) both are one.
pub trait Named {
    fn name(&self) -> &str;
    fn label(&self) -> &str;
    fn kind(&self) -> FieldKind;
    fn ty(&self) -> ColumnType;
}

impl Named for QueryField {
    fn name(&self) -> &str {
        &self.name
    }
    fn label(&self) -> &str {
        &self.label
    }
    fn kind(&self) -> FieldKind {
        self.kind
    }
    fn ty(&self) -> ColumnType {
        self.ty
    }
}

impl Named for PageField {
    fn name(&self) -> &str {
        &self.name
    }
    fn label(&self) -> &str {
        &self.label
    }
    fn kind(&self) -> FieldKind {
        self.kind
    }
    fn ty(&self) -> ColumnType {
        self.ty
    }
}

/// Why a query's fields cannot be listed. The message says what to write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldError {
    pub message: String,
}

impl FieldError {
    fn new(message: impl Into<String>) -> Self {
        FieldError { message: message.into() }
    }
}

impl fmt::Display for FieldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for FieldError {}

/// A table of the query: the name it is reached by, and its definition.
struct Scoped<'a> {
    alias: String,
    table: &'a LogicalTable,
}

/// The fields of a stored query: its text read in its language, then resolved.
pub fn query_fields(query: &Query, catalog: &Catalog) -> Result<Vec<QueryField>, FieldError> {
    let parsed = query.parsed().map_err(FieldError::new)?;
    resolve(&parsed, catalog)
}

/// The fields of a parsed query. Every table must be a data source of the project, every alias
/// one table, every column one of its table's (named with its alias when two tables have it),
/// and every `ON` must join its table to one before it.
pub fn resolve(query: &sql::Query, catalog: &Catalog) -> Result<Vec<QueryField>, FieldError> {
    let mut scope: Vec<Scoped> = Vec::new();
    enter(&mut scope, &query.from, catalog)?;
    for join in &query.joins {
        enter(&mut scope, &join.table, catalog)?;
        let new = scope.len() - 1;
        for (a, b) in &join.on {
            let (ia, _) = lookup(&scope, a)?;
            let (ib, _) = lookup(&scope, b)?;
            if !((ia == new && ib < new) || (ib == new && ia < new)) {
                let me = &scope[new].alias;
                return Err(FieldError::new(format!(
                    "ON joins {} to a table before it: write {me}.key = other.key ({a} = {b} does not).",
                    scope[new].table.name
                )));
            }
        }
    }
    for p in &query.filter {
        lookup(&scope, p.column())?;
    }

    let mut fields: Vec<QueryField> = Vec::new();
    let add_all = |fields: &mut Vec<QueryField>, s: &Scoped| {
        for c in s.table.columns.iter().filter(|c| !c.hidden) {
            let f = field(catalog, s, c, None);
            if !fields.iter().any(|g| g.name == f.name) {
                fields.push(f);
            }
        }
    };
    match &query.columns {
        Columns::All => {
            for s in &scope {
                add_all(&mut fields, s);
            }
        }
        Columns::Items(items) => {
            for item in items {
                match item {
                    SelectItem::AllOf(alias) => {
                        let s = scope
                            .iter()
                            .find(|s| s.alias.eq_ignore_ascii_case(alias))
                            .ok_or_else(|| unknown_alias(&scope, alias))?;
                        add_all(&mut fields, s);
                    }
                    SelectItem::Column { column, name } => {
                        let (i, c) = lookup(&scope, column)?;
                        let f = field(catalog, &scope[i], c, name.as_deref());
                        if let Some(first) = fields.iter().find(|g| g.name == f.name) {
                            return Err(FieldError::new(format!(
                                "{} is listed twice ({}.{} and {}.{}). Keep one.",
                                f.name, first.alias, first.column, f.alias, f.column
                            )));
                        }
                        fields.push(f);
                    }
                }
            }
        }
    }
    Ok(fields)
}

/// Where each column a query names is read: the alias of its table, the column's name there, and its type.
pub(crate) struct Places<'a>(Vec<Scoped<'a>>);

impl<'a> Places<'a> {
    pub(crate) fn of(query: &sql::Query, catalog: &Catalog<'a>) -> Result<Places<'a>, FieldError> {
        let mut scope = Vec::new();
        for t in std::iter::once(&query.from).chain(query.joins.iter().map(|j| &j.table)) {
            enter(&mut scope, t, catalog)?;
        }
        Ok(Places(scope))
    }

    pub(crate) fn column(&self, c: &ColumnRef) -> Result<(&str, &'a str, ColumnType), FieldError> {
        lookup(&self.0, c).map(|(i, col)| (self.0[i].alias.as_str(), col.name.as_str(), col.kind))
    }
}

fn enter<'a>(scope: &mut Vec<Scoped<'a>>, t: &TableRef, catalog: &Catalog<'a>) -> Result<(), FieldError> {
    let table = catalog.table(&t.table).ok_or_else(|| {
        let known = catalog.table_names();
        FieldError::new(format!(
            "{} is not a table of this project's data sources ({}). Add the data source, or leave the table out.",
            t.table,
            if known.is_empty() { "none yet".to_string() } else { known.join(", ") }
        ))
    })?;
    let alias = t.alias.clone().unwrap_or_else(|| table.name.clone());
    if scope.iter().any(|s| s.alias.eq_ignore_ascii_case(&alias)) {
        return Err(FieldError::new(format!("{alias} names two tables. Give each table its own alias.")));
    }
    scope.push(Scoped { alias, table });
    Ok(())
}

fn unknown_alias(scope: &[Scoped], alias: &str) -> FieldError {
    let names: Vec<&str> = scope.iter().map(|s| s.alias.as_str()).collect();
    FieldError::new(format!("{alias} is not a table or alias of this query ({}).", names.join(", ")))
}

/// The table (by its place in the scope) and column a reference names.
fn lookup<'a>(scope: &[Scoped<'a>], c: &ColumnRef) -> Result<(usize, &'a Column), FieldError> {
    let column_of = |t: &'a LogicalTable| t.columns.iter().find(|col| col.name.eq_ignore_ascii_case(&c.name));
    if let Some(q) = &c.qualifier {
        let i = scope.iter().position(|s| s.alias.eq_ignore_ascii_case(q)).ok_or_else(|| unknown_alias(scope, q))?;
        let t = scope[i].table;
        return match column_of(t) {
            Some(col) => Ok((i, col)),
            None => {
                let shown: Vec<&str> = t.columns.iter().filter(|c| !c.hidden).map(|c| c.name.as_str()).collect();
                Err(FieldError::new(format!("{} is not a column of {} (columns: {}).", c.name, t.name, shown.join(", "))))
            }
        };
    }
    let hits: Vec<(usize, &'a Column)> =
        scope.iter().enumerate().filter_map(|(i, s)| column_of(s.table).map(|col| (i, col))).collect();
    match hits.as_slice() {
        [one] => Ok(*one),
        [] => Err(FieldError::new(format!("{} is not a column of any table in this query.", c.name))),
        many => {
            let tables: Vec<&str> = many.iter().map(|(i, _)| scope[*i].table.name.as_str()).collect();
            let fixes: Vec<String> = many.iter().map(|(i, _)| format!("{}.{}", scope[*i].alias, c.name)).collect();
            Err(FieldError::new(format!("{} is in {}. Write {}.", c.name, and_list(&tables, "and"), and_list(&fixes, "or"))))
        }
    }
}

/// `a`, `a and b`, `a, b and c`.
fn and_list<S: AsRef<str>>(items: &[S], word: &str) -> String {
    match items {
        [] => String::new(),
        [one] => one.as_ref().to_string(),
        [rest @ .., last] => {
            let head: Vec<&str> = rest.iter().map(AsRef::as_ref).collect();
            format!("{} {word} {}", head.join(", "), last.as_ref())
        }
    }
}

/// The field a column of a scoped table is, named and typed by the model when it knows it.
fn field(catalog: &Catalog, s: &Scoped, c: &Column, renamed: Option<&str>) -> QueryField {
    let table = s.table.name.as_str();
    let numeric = matches!(c.kind, ColumnType::Integer | ColumnType::Decimal);
    // A curated dataset's field says what it is itself; the model speaks for the sources' tables.
    let curated = catalog.curated_of(table).and_then(|cu| cu.field(&c.name)).map(|f| {
        let kind = match f.role {
            Role::Dimension => FieldKind::Dimension,
            Role::Measure => FieldKind::Measure(f.agg.unwrap_or(Aggregation::Sum)),
        };
        (f.name.clone(), f.label.clone(), kind, f.better)
    });
    let (name, label, kind, better) = match curated.or_else(|| catalog.model.and_then(|m| model_field(m, table, &c.name))) {
        Some(found) => found,
        None => (
            c.name.clone(),
            c.name.clone(),
            if numeric { FieldKind::Measure(Aggregation::Sum) } else { FieldKind::Dimension },
            Better::Up,
        ),
    };
    QueryField {
        name,
        label: renamed.map(str::to_string).unwrap_or(label),
        kind,
        ty: c.kind,
        table: table.to_string(),
        alias: s.alias.clone(),
        column: c.name.clone(),
        better,
    }
}

/// The model's field for a column: the one declared on that table and column, else one of the
/// same name on another table (a conformed dimension such as `month`).
fn model_field(m: &SemanticModel, table: &str, column: &str) -> Option<(String, String, FieldKind, Better)> {
    let on = |t: &str, col: &Option<String>, name: &str| {
        t.eq_ignore_ascii_case(table) && col.as_deref().unwrap_or(name).eq_ignore_ascii_case(column)
    };
    if let Some(d) = m.dimensions.iter().find(|d| on(&d.table, &d.column, &d.name)) {
        return Some((d.name.clone(), d.label.clone(), FieldKind::Dimension, Better::Up));
    }
    if let Some(x) = m.measures.iter().find(|x| on(&x.table, &x.column, &x.name)) {
        return Some((x.name.clone(), x.label.clone(), FieldKind::Measure(x.agg), x.better));
    }
    if let Some(d) = m.dimensions.iter().find(|d| d.name.eq_ignore_ascii_case(column)) {
        return Some((d.name.clone(), d.label.clone(), FieldKind::Dimension, Better::Up));
    }
    m.measures
        .iter()
        .find(|x| x.name.eq_ignore_ascii_case(column))
        .map(|x| (x.name.clone(), x.label.clone(), FieldKind::Measure(x.agg), x.better))
}

// ── The default query and the first available source (R16) ─────────────────────────────────

/// The text of a source's default query: every column of its table.
pub fn default_query_text(source: &DataSource) -> String {
    sql::Query {
        columns: Columns::All,
        from: TableRef { table: source.table.name.clone(), alias: None },
        joins: Vec::new(),
        filter: Vec::new(),
    }
    .to_string()
}

/// The id of `source`'s default query in `insight`, adding the query when the insight has none
/// yet. Each source has one default query per insight, so visuals dropped from the Visuals tab
/// on that source share it (R16).
pub fn default_query(insight: &mut Insight, source: &DataSource) -> String {
    let wanted = sql::parse(&default_query_text(source), sql::Dialect::Sql).ok();
    let existing = insight.queries.iter().find(|q| {
        q.source.eq_ignore_ascii_case(&source.table.name) && q.parsed().ok() == wanted
    });
    if let Some(q) = existing {
        return q.id.clone();
    }
    let base = format!("q-{}", source.table.name.replace('_', "-"));
    let mut id = base.clone();
    let mut n = 2;
    while insight.queries.iter().any(|q| q.id == id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    insight.queries.push(Query {
        id: id.clone(),
        name: source.name.clone(),
        source: source.table.name.clone(),
        lang: source.lang(),
        // As a dataset: the Studio, which adds it, holds no query text (T52); the IDE writes the text when it stores it.
        text: String::new(),
        dataset: Some(crate::dataset::Dataset {
            tables: vec![crate::dataset::DatasetTable { table: source.table.name.clone(), alias: None, join: None }],
            all: true,
            fields: Vec::new(),
            filters: Vec::new(),
        }),
    });
    id
}

/// The first data source, in project order, that `connected` says can feed visuals now: the one
/// the Data panel marks *Default*, and the one a new visual reads (R16). Paper-only sources,
/// which Phase 1 does not have, will be left out here.
pub fn first_available<'a>(catalog: &Catalog<'a>, connected: impl Fn(&DataSource) -> bool) -> Option<&'a DataSource> {
    catalog.sources().find(|ds| connected(ds))
}

// ── Rebinding a visual (A15) ────────────────────────────────────────────────────────────────

/// A slot of a visual that holds a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Dim,
    Dim2,
    Measure,
    Measure2,
    Measure3,
}

impl Slot {
    pub const ALL: [Slot; 5] = [Slot::Dim, Slot::Dim2, Slot::Measure, Slot::Measure2, Slot::Measure3];

    /// The member of the insight file.
    pub fn key(self) -> &'static str {
        match self {
            Slot::Dim => "dim",
            Slot::Dim2 => "dim2",
            Slot::Measure => "measure",
            Slot::Measure2 => "measure2",
            Slot::Measure3 => "measure3",
        }
    }

    pub fn wants_measure(self) -> bool {
        matches!(self, Slot::Measure | Slot::Measure2 | Slot::Measure3)
    }

    /// The slot whose member of the insight file is `key`.
    pub fn from_key(key: &str) -> Option<Slot> {
        Slot::ALL.into_iter().find(|s| s.key() == key)
    }

    /// How `v` adds up the field in this slot: the visual's own choice (T53), else the field's
    /// (`fields`); a dimension only when it is counted (T54). None for a dimension slot, an empty
    /// one, or a dimension that is not counted.
    pub fn aggregation(self, v: &Visual, fields: &[QueryField]) -> Option<Aggregation> {
        if !self.wants_measure() {
            return None;
        }
        let name = self.get(v)?;
        added_up(fields.iter().find(|f| f.name == name)?.kind, v.agg.get(self.key()).copied())
    }

    /// What `v` shows of the totals in this slot, when it is something else than them and its kind has a use for it.
    pub fn calculation(self, v: &Visual) -> Option<Calculation> {
        let how = *v.calc.get(self.key()).filter(|_| self.wants_measure() && v.dim.is_some())?;
        self.get(v).filter(|_| Calculation::offered(v.kind).contains(&how)).map(|_| how)
    }

    pub fn get(self, v: &Visual) -> Option<&str> {
        match self {
            Slot::Dim => v.dim.as_deref(),
            Slot::Dim2 => v.dim2.as_deref(),
            Slot::Measure => v.measure.as_deref(),
            Slot::Measure2 => v.measure2.as_deref(),
            Slot::Measure3 => v.measure3.as_deref(),
        }
    }

    pub fn set(self, v: &mut Visual, value: Option<String>) {
        let slot = match self {
            Slot::Dim => &mut v.dim,
            Slot::Dim2 => &mut v.dim2,
            Slot::Measure => &mut v.measure,
            Slot::Measure2 => &mut v.measure2,
            Slot::Measure3 => &mut v.measure3,
        };
        *slot = value;
    }

    /// The slots a visual of `kind` draws: a KPI or a gauge its value against a reference, a chart its axis, series,
    /// value and reference rule, a donut its slices and a treemap its tiles with their values, a heatmap and 3D columns
    /// their axis, rows and value, a word cloud its words, their colors and their size, a scatter its dots with their colors, their two values and their size, a table every
    /// slot as a column, a pivot table its rows, its columns and its values. A field held by another slot stays in the insight file for the kind that draws it, and the
    /// visual's call does not ask for it.
    pub fn drawn(kind: VisualKind) -> &'static [Slot] {
        match kind {
            VisualKind::Kpi | VisualKind::Gauge => &[Slot::Measure, Slot::Measure2],
            VisualKind::Column | VisualKind::Bar | VisualKind::Line | VisualKind::Area => &[Slot::Dim, Slot::Dim2, Slot::Measure, Slot::Measure2],
            VisualKind::Donut | VisualKind::Treemap => &[Slot::Dim, Slot::Measure],
            VisualKind::Heatmap | VisualKind::Bar3d | VisualKind::Cloud => &[Slot::Dim, Slot::Dim2, Slot::Measure],
            VisualKind::Table | VisualKind::Pivot | VisualKind::Scatter => &Slot::ALL,
            VisualKind::Narrative | VisualKind::Map => &[Slot::Dim, Slot::Measure],
        }
    }

    /// `v` with only the fields its kind draws ([`Slot::drawn`]): what its answer has columns for. A narrative tells the
    /// fields its text names, so it is as it is.
    pub fn only_drawn(v: &Visual) -> std::borrow::Cow<'_, Visual> {
        let spare = |s: &Slot| s.get(v).is_some() && !Slot::drawn(v.kind).contains(s);
        if v.kind == VisualKind::Narrative || !Slot::ALL.iter().any(spare) {
            return std::borrow::Cow::Borrowed(v);
        }
        let mut own = v.clone();
        for slot in Slot::ALL.into_iter().filter(spare) {
            slot.set(&mut own, None);
        }
        std::borrow::Cow::Owned(own)
    }

    /// The slots a visual of `kind` cannot draw without (*proposed*, plan §9 T11). The others
    /// are optional: a second dimension is a series, a second measure a target or a comparison,
    /// a third the bubble size or a column.
    pub fn required(kind: VisualKind) -> &'static [Slot] {
        match kind {
            VisualKind::Kpi | VisualKind::Gauge => &[Slot::Measure],
            VisualKind::Column
            | VisualKind::Bar
            | VisualKind::Line
            | VisualKind::Area
            | VisualKind::Donut
            | VisualKind::Treemap
            | VisualKind::Cloud
            | VisualKind::Map
            | VisualKind::Table
            | VisualKind::Pivot => &[Slot::Dim, Slot::Measure],
            VisualKind::Scatter => &[Slot::Dim, Slot::Measure, Slot::Measure2],
            VisualKind::Heatmap | VisualKind::Bar3d => &[Slot::Dim, Slot::Dim2, Slot::Measure],
            // Its text names the fields it needs.
            VisualKind::Narrative => &[],
        }
    }
}

/// What a rebind did, for the Studio to say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rebound {
    /// Slots whose field is in the new query.
    pub kept: Vec<Slot>,
    /// Slots given another field: the field they lost (none for an empty required slot), and the
    /// one they hold now.
    pub filled: Vec<(Slot, Option<String>, String)>,
    /// Optional slots whose field is gone and that nothing could fill.
    pub cleared: Vec<(Slot, String)>,
    /// What the visual still needs, as the Studio says it, when a required slot is empty.
    pub needs: Option<String>,
}

/// Points `visual` at `query` (with these fields) and binds its slots: every slot whose field is
/// still in the query keeps it, and each other slot that had a field, or that the visual
/// requires, takes the first field of its kind the visual does not use yet. A visual is never
/// left in an error: what cannot be filled is named in [`Rebound::needs`] (A15).
pub fn rebind(visual: &mut Visual, query: &str, fields: &[QueryField]) -> Rebound {
    visual.query = query.to_string();
    let required = Slot::required(visual.kind);
    let mut out = Rebound::default();
    let mut used: Vec<String> = Vec::new();
    let mut open: Vec<(Slot, Option<String>)> = Vec::new();
    for slot in Slot::ALL {
        match slot.get(visual).map(str::to_string) {
            Some(name) if fields.iter().any(|f| f.name == name) => {
                out.kept.push(slot);
                used.push(name);
            }
            Some(lost) => open.push((slot, Some(lost))),
            None if required.contains(&slot) => open.push((slot, None)),
            None => {}
        }
    }
    let mut missing: Vec<Slot> = Vec::new();
    for (slot, lost) in open {
        let pick = fields.iter().find(|f| f.is_measure() == slot.wants_measure() && !used.contains(&f.name));
        match pick {
            Some(f) => {
                used.push(f.name.clone());
                slot.set(visual, Some(f.name.clone()));
                out.filled.push((slot, lost, f.name.clone()));
            }
            None => {
                slot.set(visual, None);
                if required.contains(&slot) {
                    missing.push(slot);
                } else if let Some(lost) = lost {
                    out.cleared.push((slot, lost));
                }
            }
        }
    }
    if let Some(first) = missing.first() {
        let what = if first.wants_measure() { "a measure" } else { "a dimension" };
        out.needs = Some(format!("Needs {what}. Add one in Field wells, or choose another query."));
    }
    tidy_aggregations(visual, fields);
    out
}

/// How a value slot adds up a field of `kind` when the visual chose `chosen`: a measure by the
/// choice, else by its own aggregation (T53); a dimension only counted, one value per row that
/// has it (T54). None: the slot cannot hold this field.
pub fn added_up(kind: FieldKind, chosen: Option<Aggregation>) -> Option<Aggregation> {
    match (kind, chosen) {
        (FieldKind::Measure(own), chosen) => Some(chosen.unwrap_or(own)),
        (FieldKind::Dimension, Some(Aggregation::Count)) => Some(Aggregation::Count),
        (FieldKind::Dimension, _) => None,
    }
}

/// The answer's column of a measure slot that holds `name`: the field's own name, or another when `visual` also groups
/// by that dimension and counts it, for no two columns of an answer to have one name.
pub fn answer_name(visual: &Visual, name: &str) -> String {
    let grouped = [&visual.dim, &visual.dim2].into_iter().flatten().any(|d| d.eq_ignore_ascii_case(name));
    if grouped { format!("{name}{COUNTED}") } else { name.to_string() }
}

/// What the column of a dimension counted beside itself has after its name.
const COUNTED: &str = "_counted";

/// Sets how `visual` adds up the field in measure `slot` (T53): kept only when it differs from
/// the field's own aggregation, so a visual that follows the model stores nothing.
pub fn set_aggregation(visual: &mut Visual, slot: Slot, agg: Aggregation, fields: &[QueryField]) {
    visual.agg.insert(slot.key().to_string(), agg);
    tidy_aggregations(visual, fields);
}

/// Drops the aggregations `visual` no longer needs: on a slot that is not a measure slot, is
/// empty, holds no field of `fields`, names a measure's own, or is not *count* for a dimension. A calculation goes with its
/// field, and a level to drill down to with its own.
pub fn tidy_aggregations(visual: &mut Visual, fields: &[QueryField]) {
    let keep: BTreeMap<String, Aggregation> = visual
        .agg
        .iter()
        .filter(|(key, agg)| {
            let Some(slot) = Slot::from_key(key).filter(|s| s.wants_measure()) else { return false };
            let Some(name) = slot.get(visual) else { return false };
            match fields.iter().find(|f| f.name == name).map(|f| f.kind) {
                Some(FieldKind::Measure(own)) => own != **agg,
                Some(FieldKind::Dimension) => **agg == Aggregation::Count,
                None => false,
            }
        })
        .map(|(k, a)| (k.clone(), *a))
        .collect();
    visual.agg = keep;
    // A level to drill down to is a dimension the visual does not show already, each once.
    let mut levels: Vec<String> = Vec::new();
    for name in std::mem::take(&mut visual.drill) {
        let shown = [&visual.dim, &visual.dim2].into_iter().flatten().chain(&levels).any(|n| *n == name);
        if !shown && visual.dim.is_some() && fields.iter().any(|f| f.name == name && !f.is_measure()) {
            levels.push(name);
        }
    }
    visual.drill = levels;
    let filled: Vec<&str> = Slot::ALL.iter().filter(|s| s.wants_measure() && s.get(visual).is_some_and(|n| fields.iter().any(|f| f.name == n))).map(|s| s.key()).collect();
    visual.calc.retain(|key, _| filled.contains(&key.as_str()));
    let (agg, calc) = (&visual.agg, &visual.calc);
    let pivot = visual.kind == VisualKind::Pivot;
    visual.captions.retain(|key, _| agg.contains_key(key) || calc.contains_key(key) || pivot && key == "total");
}

/// The name a slot of `visual` shows its field `label` by (T53): said with the visual's own aggregation and calculation
/// when the slot has one (its caption, else [`Aggregation::caption`] and [`Calculation::caption`]), else the label as it is.
pub fn slot_caption(visual: &Visual, key: &str, label: &str) -> String {
    let (agg, calc) = (visual.agg.get(key), Slot::from_key(key).and_then(|s| s.calculation(visual)));
    if agg.is_none() && calc.is_none() {
        return label.to_string();
    }
    if let Some(own) = visual.captions.get(key) {
        return own.replacen("{}", label, 1);
    }
    let added = agg.map_or_else(|| label.to_string(), |a| a.caption().replacen("{}", label, 1));
    calc.map_or_else(|| added.clone(), |c| c.caption().replacen("{}", &added, 1))
}
