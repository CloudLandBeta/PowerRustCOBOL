// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A flow's checks and its columns, step by step (R4, R10, R25). Every problem is listed at its step, with the member
//! it is in and what to do; a step with a problem still answers the columns it can, so the problems downstream are
//! the ones its fix will not clear by itself.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::{AggOp, Flow, Node, Provider, RefreshMode, Role, Sensitivity};
use crate::formula::{self, Type};
use crate::model::{is_logical_name, Aggregation, Better, ColumnType, DataSource, ValueFormat};

/// A column a step answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaColumn {
    pub name: String,
    pub ty: ColumnType,
    pub sensitivity: Sensitivity,
    /// Hidden by its data source (a key, most often): the Studio leaves it out of the Output it proposes.
    pub hidden: bool,
    /// Its source's type for it ([`crate::model::Column::type_name`]), while the steps pass its values on unchanged.
    pub declared: Option<String>,
}

impl SchemaColumn {
    /// The type two columns stacked or matched into one both have at their source.
    fn both(a: &SchemaColumn, b: &SchemaColumn) -> Option<String> {
        a.declared.clone().filter(|_| a.declared == b.declared)
    }
}

/// A step's columns, in order.
pub type Schema = Vec<SchemaColumn>;

/// What is wrong with a flow: at a step (`node`, empty for the flow itself), in a member of it (`path`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub node: String,
    pub path: String,
    pub message: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.node.is_empty(), self.path.is_empty()) {
            (true, true) => write!(f, "{}", self.message),
            (true, false) => write!(f, "{}: {}", self.path, self.message),
            (false, true) => write!(f, "Step {}: {}", self.node, self.message),
            (false, false) => write!(f, "Step {}, {}: {}", self.node, self.path, self.message),
        }
    }
}

/// A field of the curated dataset, as the catalog will list it (T5). The IDE sends it to the Studio as JSON (spec 124
/// T2), so the browser resolves a query's fields without running the flow.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CuratedField {
    pub name: String,
    /// The Output input's column it reads.
    pub column: String,
    pub label: String,
    pub role: Role,
    pub agg: Option<Aggregation>,
    pub format: Option<ValueFormat>,
    pub better: Better,
    pub synonyms: Vec<String>,
    pub sensitivity: Sensitivity,
    pub ty: ColumnType,
    /// Its source's type for it, for the developer to read in the Studio; none for a computed one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared: Option<String>,
    /// The groups that may see it, when it is personal or special (R26).
    pub readers: Vec<String>,
    /// Why a special field is shown (R26).
    pub purpose: Option<String>,
}

/// What a flow is checked against: the project's data sources and the enrichment providers it may use.
#[derive(Clone, Copy)]
pub struct FlowContext<'a> {
    pub sources: &'a [DataSource],
    pub providers: &'a [&'a dyn Provider],
}

impl<'a> FlowContext<'a> {
    pub fn provider(&self, name: &str) -> Option<&'a dyn Provider> {
        self.providers.iter().copied().find(|p| p.name() == name)
    }
}

/// A flow, checked: each step's columns, the curated fields, and the problems.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Analysis {
    /// The steps in the order they run (indexes into [`Flow::nodes`]); a step in a loop is not in it.
    pub order: Vec<usize>,
    /// Each step's columns, by id; a step that cannot answer any (an unknown source, a loop) is not in it.
    pub schemas: BTreeMap<String, Schema>,
    /// The Output's id.
    pub output: Option<String>,
    pub fields: Vec<CuratedField>,
    pub problems: Vec<Problem>,
}

impl Analysis {
    pub fn is_ok(&self) -> bool {
        self.problems.is_empty()
    }

    pub fn schema(&self, id: &str) -> Option<&Schema> {
        self.schemas.get(id)
    }

    /// The problems at one step.
    pub fn problems_at<'s>(&'s self, id: &'s str) -> impl Iterator<Item = &'s Problem> + 's {
        self.problems.iter().filter(move |p| p.node == id)
    }
}

/// Where a joined column comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Left(usize),
    Right(usize),
    /// A key the two sides share by name: the left's value, or the right's where the left has no row.
    Key(usize, usize),
}

/// A join's columns: the left's, a key both sides name alike once, then the right's, a name the left already has
/// taking `_2` (or the next number free).
pub(crate) fn join_layout(left: &Schema, right: &Schema, on: &[(usize, usize)]) -> Vec<(String, Side)> {
    let mut out: Vec<(String, Side)> = Vec::new();
    let mut merged = BTreeSet::new();
    for (i, c) in left.iter().enumerate() {
        match on.iter().find(|(l, r)| *l == i && right[*r].name == c.name) {
            Some(&(l, r)) => {
                merged.insert(r);
                out.push((c.name.clone(), Side::Key(l, r)));
            }
            None => out.push((c.name.clone(), Side::Left(i))),
        }
    }
    let right_names: BTreeSet<&str> = right.iter().map(|c| c.name.as_str()).collect();
    for (j, c) in right.iter().enumerate() {
        if merged.contains(&j) {
            continue;
        }
        let mut name = c.name.clone();
        let mut k = 2;
        while out.iter().any(|(n, _)| *n == name) || (name != c.name && right_names.contains(name.as_str())) {
            name = format!("{}_{k}", c.name);
            k += 1;
        }
        out.push((name, Side::Right(j)));
    }
    out
}

/// A union's columns, by name in the order they first appear, and where each input has each (`None`: NULL).
pub(super) fn union_layout(inputs: &[&Schema]) -> Vec<(String, Vec<Option<usize>>)> {
    let mut names: Vec<String> = Vec::new();
    for s in inputs {
        for c in s.iter() {
            if !names.contains(&c.name) {
                names.push(c.name.clone());
            }
        }
    }
    names.into_iter().map(|n| (n.clone(), inputs.iter().map(|s| s.iter().position(|c| c.name == n)).collect())).collect()
}

/// Two column types that meet: the same, or a whole number and a decimal (a decimal).
pub(super) fn meet(a: ColumnType, b: ColumnType) -> Option<ColumnType> {
    match (a, b) {
        (a, b) if a == b => Some(a),
        (ColumnType::Integer, ColumnType::Decimal) | (ColumnType::Decimal, ColumnType::Integer) => Some(ColumnType::Decimal),
        _ => None,
    }
}

pub(super) fn numeric(t: ColumnType) -> bool {
    matches!(t, ColumnType::Integer | ColumnType::Decimal)
}

fn word(t: ColumnType) -> &'static str {
    match t {
        ColumnType::Text => "text",
        ColumnType::Integer => "a whole number",
        ColumnType::Decimal => "a decimal",
        ColumnType::Date => "a date",
        ColumnType::Boolean => "TRUE or FALSE",
    }
}

/// A Fields change's type is one it can make: text to and from anything, and between the two kinds of number.
pub(super) fn can_retype(from: ColumnType, to: ColumnType) -> bool {
    from == to || from == ColumnType::Text || to == ColumnType::Text || (numeric(from) && numeric(to))
}

/// A formula's column, by name without regard to case.
pub(super) fn formula_column<'s>(schema: &'s Schema, name: &str) -> Option<&'s SchemaColumn> {
    schema.iter().find(|c| c.name.eq_ignore_ascii_case(name))
}

fn find(schema: &Schema, name: &str) -> Option<usize> {
    schema.iter().position(|c| c.name == name)
}

fn is_node_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

struct Checker<'a> {
    cx: FlowContext<'a>,
    parameters: &'a [crate::parameters::Parameter],
    problems: Vec<Problem>,
    node: String,
}

impl Checker<'_> {
    fn at(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.problems.push(Problem { node: self.node.clone(), path: path.into(), message: message.into() });
    }

    /// A formula checked against `schema`: its type and the most sensitive column it reads.
    fn formula(&mut self, path: &str, text: &str, schema: &Schema) -> Option<(Type, Sensitivity)> {
        let parsed = match formula::parse(text).map(|e| formula::with_parameters(e, self.parameters)) {
            Ok(e) => e,
            Err(e) => {
                self.at(path, e.to_string());
                return None;
            }
        };
        let lookup = |n: &str| formula_column(schema, n).map(|c| Type::of_column(c.ty));
        match formula::check(&parsed, &lookup) {
            Ok(t) => {
                let s = formula::columns_used(&parsed).iter().filter_map(|n| formula_column(schema, n)).map(|c| c.sensitivity).max().unwrap_or_default();
                Some((t, s))
            }
            Err(e) => {
                self.at(path, e.to_string());
                None
            }
        }
    }

    /// A name a step gives a column.
    fn new_name(&mut self, path: &str, name: &str) -> bool {
        if is_logical_name(name) {
            return true;
        }
        self.at(path, format!("`{name}` is not a column name: use lower-case letters, digits and _, starting with a letter."));
        false
    }

    fn source(&mut self, source: &str, columns: &Option<Vec<String>>) -> Option<Schema> {
        let Some(ds) = self.cx.sources.iter().find(|d| d.name == source) else {
            let names: Vec<&str> = self.cx.sources.iter().map(|d| d.name.as_str()).collect();
            self.at("source", format!("There is no data source {source}. The project's are: {}.", if names.is_empty() { "none yet".to_string() } else { names.join(", ") }));
            return None;
        };
        // A column's sensitivity is the source's declaration, else what its name says (R25).
        let column = |c: &crate::model::Column| SchemaColumn { name: c.name.clone(), ty: c.kind, sensitivity: crate::classify::declared_or_named(c), hidden: c.hidden, declared: c.source_type() };
        let Some(wanted) = columns else {
            return Some(ds.table.columns.iter().map(column).collect());
        };
        if wanted.is_empty() {
            self.at("columns", "List at least one column, or leave the list out to read them all.");
        }
        let mut out: Schema = Vec::new();
        for (i, w) in wanted.iter().enumerate() {
            match ds.table.columns.iter().find(|c| c.name == *w) {
                _ if out.iter().any(|c| c.name == *w) => self.at(format!("columns[{i}]"), format!("{w} is listed twice.")),
                Some(c) => out.push(column(c)),
                None => self.at(format!("columns[{i}]"), format!("{source} has no column {w}. Its columns are: {}.", ds.table.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", "))),
            }
        }
        Some(out)
    }

    fn join(&mut self, on: &[(String, String)], left: &Schema, right: &Schema) -> Schema {
        let mut pairs = Vec::new();
        if on.is_empty() {
            self.at("on", "Join on at least one pair of columns, one from each side, whose values are equal.");
        }
        for (i, (l, r)) in on.iter().enumerate() {
            let (li, ri) = (find(left, l), find(right, r));
            if li.is_none() {
                self.at(format!("on[{i}][0]"), format!("The left input has no column {l}."));
            }
            if ri.is_none() {
                self.at(format!("on[{i}][1]"), format!("The right input has no column {r}."));
            }
            if let (Some(li), Some(ri)) = (li, ri) {
                if meet(left[li].ty, right[ri].ty).is_none() {
                    self.at(format!("on[{i}]"), format!("{l} is {} and {r} is {}: a join compares values of one type. Change one with a Fields step first.", word(left[li].ty), word(right[ri].ty)));
                } else if pairs.iter().any(|&(a, b)| (a, b) == (li, ri)) {
                    self.at(format!("on[{i}]"), format!("{l} = {r} is listed twice."));
                } else {
                    pairs.push((li, ri));
                }
            }
        }
        join_layout(left, right, &pairs)
            .into_iter()
            .map(|(name, side)| match side {
                Side::Left(i) => SchemaColumn { name, ..left[i].clone() },
                Side::Right(j) => SchemaColumn { name, ..right[j].clone() },
                Side::Key(i, j) => SchemaColumn {
                    name,
                    ty: meet(left[i].ty, right[j].ty).unwrap_or(left[i].ty),
                    sensitivity: left[i].sensitivity.max(right[j].sensitivity),
                    hidden: left[i].hidden && right[j].hidden,
                    declared: SchemaColumn::both(&left[i], &right[j]),
                },
            })
            .collect()
    }

    fn union(&mut self, inputs: &[&Schema]) -> Schema {
        let mut out = Vec::new();
        for (name, places) in union_layout(inputs) {
            let mut col: Option<SchemaColumn> = None;
            for (k, place) in places.iter().enumerate() {
                let Some(i) = place else { continue };
                let c = &inputs[k][*i];
                col = Some(match col {
                    None => c.clone(),
                    Some(prev) => match meet(prev.ty, c.ty) {
                        Some(ty) => SchemaColumn { ty, sensitivity: prev.sensitivity.max(c.sensitivity), hidden: prev.hidden && c.hidden, declared: SchemaColumn::both(&prev, c), ..prev },
                        None => {
                            self.at(format!("inputs[{k}]"), format!("{name} is {} here and {} in an input before: a union stacks values of one type. Change one with a Fields step first.", word(c.ty), word(prev.ty)));
                            prev
                        }
                    },
                });
            }
            out.extend(col);
        }
        out
    }

    fn calculate(&mut self, columns: &[super::Calculated], input: &Schema) -> Schema {
        let mut schema = input.clone();
        let mut named = BTreeSet::new();
        if columns.is_empty() {
            self.at("columns", "Add at least one column, each a name and a formula.");
        }
        for (i, c) in columns.iter().enumerate() {
            let path = format!("columns[{i}]");
            if !self.new_name(&format!("{path}.name"), &c.name) {
                continue;
            }
            if !named.insert(c.name.clone()) {
                self.at(format!("{path}.name"), format!("{} is computed twice in this step.", c.name));
                continue;
            }
            let Some((t, sensitivity)) = self.formula(&format!("{path}.formula"), &c.formula, &schema) else { continue };
            let ty = match (t, c.ty) {
                (Type::Null, None) => {
                    self.at(format!("{path}.type"), "NULL alone has no type: give the column one.");
                    continue;
                }
                (Type::Null, Some(d)) => d,
                (Type::Number, Some(d @ (ColumnType::Integer | ColumnType::Decimal))) => d,
                (t, Some(d)) if Type::of_column(d) == t => d,
                (t, Some(d)) => {
                    self.at(format!("{path}.type"), format!("The formula makes {}, not {}. TEXT(…), NUMBER(…) and DATEVALUE(…) convert a value.", t.word(), word(d)));
                    continue;
                }
                (t, None) => t.column(),
            };
            let col = SchemaColumn { name: c.name.clone(), ty, sensitivity, hidden: false, declared: None };
            match find(&schema, &c.name) {
                Some(k) => schema[k] = col,
                None => schema.push(col),
            }
        }
        schema
    }

    fn aggregate(&mut self, group: &[String], values: &[super::AggValue], input: &Schema) -> Schema {
        let mut out: Schema = Vec::new();
        if group.is_empty() && values.is_empty() {
            self.at("values", "Group by at least one column, or compute at least one value.");
        }
        for (i, g) in group.iter().enumerate() {
            match find(input, g) {
                _ if out.iter().any(|c| c.name == *g) => self.at(format!("group[{i}]"), format!("{g} is listed twice.")),
                Some(k) => out.push(input[k].clone()),
                None => self.at(format!("group[{i}]"), format!("The input has no column {g}.")),
            }
        }
        for (i, v) in values.iter().enumerate() {
            let path = format!("values[{i}]");
            if !self.new_name(&format!("{path}.name"), &v.name) {
                continue;
            }
            if out.iter().any(|c| c.name == v.name) {
                self.at(format!("{path}.name"), format!("{} is already a column of this step.", v.name));
                continue;
            }
            let col = match (&v.column, v.op) {
                (None, AggOp::Count) => None,
                (None, op) => {
                    self.at(format!("{path}.column"), format!("{} needs a column.", op.word()));
                    continue;
                }
                (Some(c), _) => match find(input, c) {
                    Some(k) => Some(&input[k]),
                    None => {
                        self.at(format!("{path}.column"), format!("The input has no column {c}."));
                        continue;
                    }
                },
            };
            let (ty, sensitivity) = match (v.op, col) {
                (AggOp::Count | AggOp::CountDistinct, _) => (ColumnType::Integer, Sensitivity::Unrestricted),
                (AggOp::Sum, Some(c)) if numeric(c.ty) => (c.ty, c.sensitivity),
                (AggOp::Avg, Some(c)) if numeric(c.ty) => (ColumnType::Decimal, c.sensitivity),
                (AggOp::Sum | AggOp::Avg, Some(c)) => {
                    self.at(format!("{path}.op"), format!("{} adds numbers; {} is {}.", v.op.word(), c.name, word(c.ty)));
                    continue;
                }
                (AggOp::Min | AggOp::Max, Some(c)) if c.ty == ColumnType::Boolean => {
                    self.at(format!("{path}.op"), format!("{} compares numbers, dates or text; {} is TRUE or FALSE.", v.op.word(), c.name));
                    continue;
                }
                (_, Some(c)) => (c.ty, c.sensitivity),
                (_, None) => unreachable!("only count reads no column"),
            };
            // The least and the greatest are values of the column; a sum, an average or a count is a new number.
            let declared = col.filter(|_| matches!(v.op, AggOp::Min | AggOp::Max)).and_then(|c| c.declared.clone());
            out.push(SchemaColumn { name: v.name.clone(), ty, sensitivity, hidden: false, declared });
        }
        out
    }

    fn fields(&mut self, changes: &[super::FieldChange], input: &Schema) -> Schema {
        let mut seen = BTreeSet::new();
        for (i, c) in changes.iter().enumerate() {
            let path = format!("columns[{i}]");
            let Some(k) = find(input, &c.column) else {
                self.at(format!("{path}.column"), format!("The input has no column {}.", c.column));
                continue;
            };
            if !seen.insert(c.column.clone()) {
                self.at(format!("{path}.column"), format!("{} is changed twice in this step: make both changes in one line.", c.column));
                continue;
            }
            if c.remove && (c.rename.is_some() || c.ty.is_some()) {
                self.at(path.clone(), format!("{} is removed, so it is not renamed or retyped.", c.column));
            }
            if c.rename.is_none() && c.ty.is_none() && !c.remove {
                self.at(path.clone(), format!("Nothing changes {}: rename it, retype it or remove it.", c.column));
            }
            if let Some(r) = &c.rename {
                self.new_name(&format!("{path}.rename"), r);
            }
            if let Some(t) = c.ty {
                if !can_retype(input[k].ty, t) {
                    self.at(format!("{path}.type"), format!("{} is {} and cannot become {}: go through text, or compute it with a Calculate step.", c.column, word(input[k].ty), word(t)));
                }
            }
        }
        let out = fields_layout(changes, input);
        let mut names = BTreeSet::new();
        for c in &out {
            if !names.insert(c.1.name.clone()) {
                self.at("columns", format!("Two columns would be named {}.", c.1.name));
            }
        }
        out.into_iter().map(|(_, c)| c).collect()
    }

    /// The rules of a step whose values leave the Backend (R21, R22): its purpose is written, and the query is
    /// materialized, so they are sent when it is refreshed and never because somebody opened a page.
    fn leaves(&mut self, provider: &str, purpose: Option<&str>, expiry_days: Option<u32>, mode: RefreshMode) {
        let Some(to) = self.cx.provider(provider).and_then(|p| p.sends_to()).map(str::to_string) else {
            if expiry_days.is_some() && self.cx.provider(provider).is_some() {
                self.at("expiry_days", format!("{provider} answers in the Backend: nothing of it is kept, so nothing expires."));
            }
            return;
        };
        if purpose.is_none_or(|p| p.trim().is_empty()) {
            self.at("purpose", format!("This step sends values to {to}: write its purpose first."));
        }
        if mode != RefreshMode::Materialized {
            self.at("provider", format!("This step sends values to {to}, so the query must be materialized: on the Output step, set when it is refreshed."));
        }
        if expiry_days.is_some_and(|d| !(1..=crate::enrich::connector::MAX_EXPIRY_DAYS).contains(&d)) {
            self.at("expiry_days", format!("An answer is kept from 1 to {} days.", crate::enrich::connector::MAX_EXPIRY_DAYS));
        }
    }

    fn enrich(&mut self, provider: &str, map: &BTreeMap<String, String>, add: &BTreeMap<String, String>, input: &Schema) -> Schema {
        let mut schema = input.clone();
        let Some(p) = self.cx.provider(provider) else {
            self.at("provider", format!("There is no enrichment provider {provider} in this project."));
            return schema;
        };
        let wants = p.inputs();
        for (name, ty) in &wants {
            match map.get(name) {
                None => self.at("map", format!("{provider} reads {name}: say which column holds it.")),
                Some(col) => match find(input, col) {
                    None => self.at(format!("map.{name}"), format!("The input has no column {col}.")),
                    Some(k) if meet(input[k].ty, *ty).is_none() && input[k].ty != ColumnType::Text => {
                        self.at(format!("map.{name}"), format!("{provider} reads {name} as {}; {col} is {}.", word(*ty), word(input[k].ty)))
                    }
                    Some(_) => {}
                },
            }
        }
        for name in map.keys().filter(|n| !wants.iter().any(|(w, _)| w == *n)) {
            self.at(format!("map.{name}"), format!("{provider} reads no {name}; it reads {}.", wants.iter().map(|(w, _)| w.as_str()).collect::<Vec<_>>().join(", ")));
        }
        if add.is_empty() {
            self.at("add", format!("Add at least one of {provider}'s columns."));
        }
        let outputs = p.outputs();
        // What a lookup adds is derived from the values it reads, so it is at least as sensitive as they are (R25).
        let read = map.values().filter_map(|col| find(input, col)).map(|k| input[k].sensitivity).max().unwrap_or_default();
        for (new, from) in add {
            if !self.new_name(&format!("add.{new}"), new) {
                continue;
            }
            let Some(o) = outputs.iter().find(|o| o.name == *from) else {
                self.at(format!("add.{new}"), format!("{provider} has no column {from}; it has {}.", outputs.iter().map(|o| o.name.as_str()).collect::<Vec<_>>().join(", ")));
                continue;
            };
            if find(&schema, new).is_some() {
                self.at(format!("add.{new}"), format!("{new} is already a column: name the new one differently, or remove the old one first."));
                continue;
            }
            schema.push(SchemaColumn { name: new.clone(), ty: o.ty, sensitivity: o.sensitivity.max(read), hidden: false, declared: None });
        }
        schema
    }

    fn output(&mut self, node: &Node, input: &Schema) -> Vec<CuratedField> {
        let Node::Output { fields, row_policies, column_policies, .. } = node else { unreachable!() };
        let mut out: Vec<CuratedField> = Vec::new();
        if fields.is_empty() {
            self.at("fields", "Add at least one field: each column the visuals will read, as a dimension or a measure.");
        }
        for (i, f) in fields.iter().enumerate() {
            let path = format!("fields[{i}]");
            let Some(k) = find(input, &f.column) else {
                self.at(format!("{path}.column"), format!("The input has no column {}.", f.column));
                continue;
            };
            let c = &input[k];
            let name = f.field_name().to_string();
            if !self.new_name(&format!("{path}.name"), &name) {
                continue;
            }
            if out.iter().any(|o| o.name == name) {
                self.at(format!("{path}.name"), format!("{name} is already a field: give this one another name."));
                continue;
            }
            if f.label.trim().is_empty() {
                self.at(format!("{path}.label"), "Give the field a label: it is what the reader sees.");
            }
            match (f.role, f.agg) {
                (Role::Measure, None) => self.at(format!("{path}.agg"), "A measure says how a visual adds it up: sum, avg, min, max or count."),
                (Role::Measure, Some(Aggregation::Sum | Aggregation::Avg)) if !numeric(c.ty) => {
                    self.at(format!("{path}.agg"), format!("{} adds numbers; {} is {}. Use count, or make it a dimension.", f.agg.map(Aggregation::sql).unwrap_or_default().to_lowercase(), f.column, word(c.ty)))
                }
                (Role::Dimension, Some(_)) => self.at(format!("{path}.agg"), "A dimension is not added up: remove agg, or make the field a measure."),
                _ => {}
            }
            if f.role == Role::Dimension && (f.format.is_some() || f.better != Better::Up) {
                self.at(path.clone(), "format and better are a measure's: remove them, or make the field a measure.");
            }
            let sensitivity = match f.sensitivity {
                Some(s) if s < c.sensitivity => {
                    self.at(format!("{path}.sensitivity"), format!("{} is {} where it comes from; a field's sensitivity is raised, never lowered.", f.column, c.sensitivity.word()));
                    c.sensitivity
                }
                Some(s) => s,
                None => c.sensitivity,
            };
            for (k, s) in f.synonyms.iter().enumerate() {
                if s.trim().is_empty() {
                    self.at(format!("{path}.synonyms[{k}]"), "A synonym is a word or a phrase; this one is empty.");
                }
            }
            // R26: a personal or special field is shown only to the groups it names; a special one also says why.
            for (k, r) in f.readers.iter().enumerate() {
                if r.trim().is_empty() {
                    self.at(format!("{path}.readers[{k}]"), "A reader is the name of a group; this one is empty.");
                }
            }
            if sensitivity == Sensitivity::Special && !f.readers.is_empty() && f.purpose.as_deref().is_none_or(|p| p.trim().is_empty()) {
                self.at(
                    format!("{path}.purpose"),
                    format!("{name} is special personal data: write why its readers may see it, or name no reader and it stays hidden."),
                );
            }
            let format = match (f.role, f.format, f.agg) {
                (Role::Dimension, ..) => None,
                (_, Some(v), _) => Some(v),
                (_, None, Some(Aggregation::Count)) => Some(ValueFormat::Int),
                (_, None, _) if c.ty == ColumnType::Integer => Some(ValueFormat::Int),
                (_, None, _) => Some(ValueFormat::Dec),
            };
            out.push(CuratedField {
                name,
                column: f.column.clone(),
                label: f.label.clone(),
                role: f.role,
                agg: f.agg,
                format,
                better: f.better,
                synonyms: f.synonyms.clone(),
                sensitivity,
                ty: c.ty,
                declared: c.declared.clone(),
                readers: f.readers.clone(),
                purpose: f.purpose.clone(),
            });
        }
        for (i, p) in row_policies.iter().enumerate() {
            match out.iter().find(|o| o.name == p.field) {
                None => self.at(format!("row_policies[{i}].field"), format!("{} is not a field of this Output.", p.field)),
                Some(o) if o.role != Role::Dimension => self.at(format!("row_policies[{i}].field"), format!("{} is a measure; a row policy compares a dimension with the reader's claim.", p.field)),
                Some(_) => {}
            }
            if p.claim.trim().is_empty() {
                self.at(format!("row_policies[{i}].claim"), "Name the reader's claim that lists the values they may see (regions, for example).");
            }
        }
        for (i, p) in column_policies.iter().enumerate() {
            for (k, f) in p.fields.iter().enumerate() {
                if !out.iter().any(|o| o.name == *f) {
                    self.at(format!("column_policies[{i}].fields[{k}]"), format!("{f} is not a field of this Output."));
                }
            }
            if p.deny_groups.is_empty() {
                self.at(format!("column_policies[{i}].deny_groups"), "Name at least one group.");
            }
        }
        out
    }
}

/// A Fields step's columns: each input column changed as listed, or unchanged, in the input's order; the index is
/// the input column's.
pub(crate) fn fields_layout(changes: &[super::FieldChange], input: &Schema) -> Vec<(usize, SchemaColumn)> {
    input
        .iter()
        .enumerate()
        .filter_map(|(k, c)| match changes.iter().find(|ch| ch.column == c.name) {
            Some(ch) if ch.remove => None,
            Some(ch) => {
                let ty = ch.ty.filter(|t| can_retype(c.ty, *t)).unwrap_or(c.ty);
                let declared = c.declared.clone().filter(|_| ty == c.ty);
                Some((k, SchemaColumn { name: ch.rename.clone().unwrap_or_else(|| c.name.clone()), ty, declared, ..c.clone() }))
            }
            None => Some((k, c.clone())),
        })
        .collect()
}

impl Flow {
    /// The flow checked against the project: every problem at its step, and each step's columns (R4, R10).
    pub fn analyze(&self, cx: &FlowContext<'_>) -> Analysis {
        let mut ck = Checker { cx: *cx, parameters: &self.parameters, problems: Vec::new(), node: String::new() };
        let mut a = Analysis::default();
        if !is_logical_name(&self.name) {
            ck.at("name", format!("`{}` is not a dataset name: use lower-case letters, digits and _, starting with a letter (it is the file's name too).", self.name));
        } else if cx.sources.iter().any(|d| d.table.name == self.name) {
            ck.at("name", format!("{} is already the table of a data source: give the query another name.", self.name));
        }
        for (at, why) in crate::parameters::problems(&self.parameters) {
            ck.at(format!("parameters{at}"), why);
        }
        if self.refresh.mode == RefreshMode::Materialized {
            if !self.parameters.is_empty() {
                ck.at("parameters", "A materialized query is computed before anyone opens the insight, so it takes no parameters. Make it live, or remove them.");
            }
            // R14 (T19): refreshed on a schedule and on command into an extract that `DS-X-<FLOW>` reads.
            if self.name.len() > crate::extract::MAX_NAME {
                ck.at("name", format!("A materialized query's name is {} characters at most: its extract's data program is named after it.", crate::extract::MAX_NAME));
            }
            if let Some(m) = self.refresh.every_minutes {
                if !(5..=10_080).contains(&m) {
                    ck.at("refresh.every_minutes", "Refresh every 5 minutes at the most often, and once a week (10080) at the least; leave it out to refresh only on command.");
                }
            }
        } else if self.refresh.every_minutes.is_some() {
            ck.at("refresh.every_minutes", "A live query is computed each time it is read and has no schedule: remove every_minutes.");
        }
        if self.nodes.is_empty() {
            ck.at("nodes", "A query starts with a source and ends with an Output.");
        }

        // Ids, then each step's inputs.
        let mut index: HashMap<&str, usize> = HashMap::new();
        let mut usable = vec![true; self.nodes.len()];
        for (i, n) in self.nodes.iter().enumerate() {
            ck.node = n.id().to_string();
            if !is_node_id(n.id()) {
                ck.node.clear();
                ck.at(format!("nodes[{i}].id"), format!("`{}` is not a step id: use letters, digits, _ and -.", n.id()));
                usable[i] = false;
            } else if index.contains_key(n.id()) {
                ck.at("id", format!("Two steps are {}: each step's id is its own.", n.id()));
                usable[i] = false;
            } else {
                index.insert(n.id(), i);
            }
        }
        let outputs: Vec<usize> = (0..self.nodes.len()).filter(|&i| usable[i] && matches!(self.nodes[i], Node::Output { .. })).collect();
        ck.node.clear();
        match outputs.len() {
            0 if !self.nodes.is_empty() => ck.at("nodes", "A query ends with one Output, which says the curated dataset's fields."),
            0 | 1 => {}
            _ => ck.at("nodes", "A query has one Output; this one has more. Remove the others, or join their inputs first."),
        }
        a.output = outputs.first().map(|&i| self.nodes[i].id().to_string());
        let mut edges: Vec<Vec<usize>> = vec![Vec::new(); self.nodes.len()];
        for (i, n) in self.nodes.iter().enumerate() {
            if !usable[i] {
                continue;
            }
            ck.node = n.id().to_string();
            let count = n.inputs().len();
            let arity_ok = match n {
                Node::Source { .. } => true,
                Node::Join { .. } => count == 2,
                Node::Union { .. } => count >= 2,
                _ => count == 1,
            };
            if !arity_ok {
                ck.at("inputs", match n {
                    Node::Join { .. } => "A join reads two steps, the left and the right.".to_string(),
                    Node::Union { .. } => "A union reads two steps or more.".to_string(),
                    _ => format!("A {} step reads one step.", n.kind()),
                });
            }
            for (k, inp) in n.inputs().iter().enumerate() {
                match index.get(inp.as_str()) {
                    None => ck.at(format!("inputs[{k}]"), format!("There is no step {inp}.")),
                    Some(&j) if j == i => ck.at(format!("inputs[{k}]"), "A step does not read itself."),
                    Some(&j) if matches!(self.nodes[j], Node::Output { .. }) => ck.at(format!("inputs[{k}]"), "The Output is the end of the query: no step reads it."),
                    Some(&j) => edges[i].push(j),
                }
            }
            if !arity_ok || edges[i].len() != count {
                usable[i] = false;
            }
        }

        // The order they run in: a step after the steps it reads. What is left is in a loop, or reads one.
        let mut done = vec![false; self.nodes.len()];
        loop {
            let ready: Vec<usize> = (0..self.nodes.len()).filter(|&i| !done[i] && edges[i].iter().all(|&j| done[j])).collect();
            if ready.is_empty() {
                break;
            }
            for i in ready {
                done[i] = true;
                a.order.push(i);
            }
        }
        for i in (0..self.nodes.len()).filter(|&i| !done[i]) {
            ck.node = self.nodes[i].id().to_string();
            ck.at("inputs", "This step is in a loop, or reads one: a query runs from its sources to its Output, never back.");
        }

        // Each step's columns, in that order.
        for &i in &a.order.clone() {
            let n = &self.nodes[i];
            ck.node = n.id().to_string();
            if !usable[i] {
                continue;
            }
            let inputs: Option<Vec<&Schema>> = edges[i].iter().map(|&j| a.schemas.get(self.nodes[j].id())).collect();
            // An input that answers no columns has its own problem; this step adds none.
            let Some(inputs) = inputs else { continue };
            let schema = match n {
                Node::Source { source, columns, .. } => ck.source(source, columns),
                Node::Join { on, .. } => Some(ck.join(on, inputs[0], inputs[1])),
                Node::Union { .. } => Some(ck.union(&inputs)),
                Node::Filter { formula, .. } => {
                    if let Some((t, _)) = ck.formula("formula", formula, inputs[0]) {
                        if !matches!(t, Type::Boolean | Type::Null) {
                            ck.at("formula", format!("A filter keeps the rows for which its condition is TRUE, such as [channel] <> \"Internal\"; this formula makes {}.", t.word()));
                        }
                    }
                    Some(inputs[0].clone())
                }
                Node::Calculate { columns, .. } => Some(ck.calculate(columns, inputs[0])),
                Node::Aggregate { group, values, .. } => Some(ck.aggregate(group, values, inputs[0])),
                Node::Fields { columns, .. } => Some(ck.fields(columns, inputs[0])),
                Node::Enrich { provider, map, add, purpose, expiry_days, .. } => {
                    ck.leaves(provider, purpose.as_deref(), *expiry_days, self.refresh.mode);
                    Some(ck.enrich(provider, map, add, inputs[0]))
                }
                Node::Output { .. } => {
                    let fields = ck.output(n, inputs[0]);
                    let schema = fields.iter().map(|f| SchemaColumn { name: f.name.clone(), ty: f.ty, sensitivity: f.sensitivity, hidden: false, declared: f.declared.clone() }).collect();
                    if Some(n.id()) == a.output.as_deref() {
                        a.fields = fields;
                    }
                    Some(schema)
                }
            };
            if let Some(s) = schema {
                a.schemas.insert(n.id().to_string(), s);
            }
        }
        a.problems = ck.problems;
        a
    }
}
