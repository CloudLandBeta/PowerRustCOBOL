// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! *Convert to flow* (spec 118 R29, T24): a semantic model written as a prep flow. One Source per table the model's
//! fields and row policies read, joined as the model joins them, from the table of its first measure; an Output with
//! the model's dimensions, measures, row policies and column policies, under the same names, so an insight's queries
//! read the same fields.
//!
//! A model joins only the tables a query reads; a flow joins every table it has, for every query. A join that can
//! match a row more than once (the right table's keys are not all joined on, or it declares none) repeats the rows
//! before it, and a sum over them counts them again. [`Converted::notes`] names each such join and the measures it
//! may count more than once: the flow is still written, as the model said it, and the developer decides.
//!
//! [`from_query`] converts one stored query of an insight instead, with the joins that query has, so that the insight can
//! leave its model with the same answers (T27).

use std::collections::{BTreeMap, VecDeque};

use super::check::{join_layout, Side};
use super::{Flow, FlowRowPolicy, JoinHow, Node, OutputField, Role, SchemaColumn, FLOW_FORMAT};
use crate::fields::{Catalog, FieldKind, Places};
use crate::model::{Better, ColumnPolicy, ColumnType, DataSource, JoinType, SemanticModel, Sensitivity};
use crate::sql::{self, JoinKind, Literal, Predicate};

/// A model as a flow, and what the developer should know about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Converted {
    pub flow: Flow,
    /// Each join that can repeat rows, and whatever else the developer should look at, in plain words.
    pub notes: Vec<String>,
}

/// A column of the rows joined so far: its name there, its type, and each table column it holds.
struct Joined {
    name: String,
    column: SchemaColumn,
    from: Vec<(String, String)>,
}

/// The steps joined so far, and the columns of their rows.
struct Steps {
    nodes: Vec<Node>,
    joined: Vec<Joined>,
    last: String,
}

fn columns_of(ds: &DataSource) -> Vec<SchemaColumn> {
    ds.table.columns.iter().map(|c| SchemaColumn { name: c.name.clone(), ty: c.kind, sensitivity: c.sensitivity.unwrap_or(Sensitivity::Unrestricted), hidden: c.hidden, declared: c.source_type() }).collect()
}

impl Steps {
    /// The Source `id` of `ds`, whose columns are known as `table`'s.
    fn start(id: &str, table: &str, ds: &DataSource) -> Steps {
        let joined = columns_of(ds).into_iter().map(|c| Joined { name: c.name.clone(), from: vec![(table.to_string(), c.name.clone())], column: c }).collect();
        Steps { nodes: vec![Node::Source { id: id.to_string(), source: ds.name.clone(), columns: None }], joined, last: id.to_string() }
    }

    /// Where the rows have `table`'s `column`.
    fn at(&self, table: &str, column: &str) -> Option<usize> {
        self.joined.iter().position(|c| c.from.iter().any(|(t, k)| t.eq_ignore_ascii_case(table) && k.eq_ignore_ascii_case(column)))
    }

    /// Joins `ds`, known as `table`, by the Source `id` and the Join `join_id`, on pairs of a column of the rows and one
    /// of its own, each by its place.
    fn join(&mut self, id: &str, join_id: &str, table: &str, ds: &DataSource, how: JoinHow, pairs: &[(usize, usize)]) {
        let right = columns_of(ds);
        let left: Vec<SchemaColumn> = self.joined.iter().map(|c| c.column.clone()).collect();
        let on = pairs.iter().map(|&(l, r)| (self.joined[l].name.clone(), right[r].name.clone())).collect();
        let mut next: Vec<Joined> = Vec::new();
        for (name, side) in join_layout(&left, &right, pairs) {
            next.push(match side {
                Side::Left(i) => Joined { name, column: self.joined[i].column.clone(), from: self.joined[i].from.clone() },
                Side::Right(k) => Joined { name, column: right[k].clone(), from: vec![(table.to_string(), right[k].name.clone())] },
                Side::Key(i, k) => {
                    let mut from = self.joined[i].from.clone();
                    from.push((table.to_string(), right[k].name.clone()));
                    Joined { name, column: self.joined[i].column.clone(), from }
                }
            });
        }
        self.nodes.push(Node::Source { id: id.to_string(), source: ds.name.clone(), columns: None });
        self.nodes.push(Node::Join { id: join_id.to_string(), inputs: vec![self.last.clone(), id.to_string()], how, on });
        self.joined = next;
        self.last = join_id.to_string();
    }
}

/// Whether a row meets at most one of `ds`'s, joined on its columns `on`: they hold all of its key.
fn meets_one(ds: &DataSource, on: &[&str]) -> bool {
    let keys = &ds.table.keys;
    !keys.is_empty() && keys.iter().all(|k| on.iter().any(|r| r.eq_ignore_ascii_case(k)))
}

/// `ds`'s key, as a note says it.
fn key_words(table: &str, ds: &DataSource) -> String {
    if ds.table.keys.is_empty() { format!("{table} declares no key") } else { format!("{table}'s key is {}", ds.table.keys.join(", ")) }
}

/// A field of the Output with nothing but its name and column.
fn plain_field(name: &str, column: String) -> OutputField {
    OutputField {
        name: (column != name).then(|| name.to_string()),
        column,
        label: String::new(),
        role: Role::Dimension,
        agg: None,
        format: None,
        better: Better::Up,
        synonyms: Vec::new(),
        sensitivity: None,
        readers: Vec::new(),
        purpose: None,
    }
}

/// `model` as a flow named `name`, over `sources` (the project's data sources). Refused, with the reason, when a
/// table it reads has no data source, is joined to none of the others, or a row policy reads a column no dimension
/// shows (the Output applies a row policy to one of its own dimensions).
pub fn from_model(model: &SemanticModel, sources: &[DataSource], name: &str, label: &str) -> Result<Converted, String> {
    let lower = |s: &str| s.to_ascii_lowercase();
    // The tables the fields and the row policies read, the measures' first: the first is where the flow starts.
    let mut used: Vec<String> = Vec::new();
    let reads = model.measures.iter().map(|m| m.table.as_str()).chain(model.dimensions.iter().map(|d| d.table.as_str())).chain(model.row_policies.iter().map(|p| p.table.as_str()));
    for t in reads {
        if !used.contains(&lower(t)) {
            used.push(lower(t));
        }
    }
    let Some(root) = used.first().cloned() else {
        return Err(format!("The model {} has no dimension or measure to convert.", model.name));
    };
    let source_of = |t: &str| sources.iter().find(|d| d.table.name.eq_ignore_ascii_case(t)).ok_or_else(|| format!("The model reads the table {t}, which no data source of the project has."));

    // Breadth first over the model's joins, either way round: each table reached, by which join, and whether the
    // join's right is the table nearer the start.
    let mut reached: Vec<String> = vec![root.clone()];
    let mut by: BTreeMap<String, (usize, bool)> = BTreeMap::new();
    let mut queue: VecDeque<String> = VecDeque::from([root.clone()]);
    while let Some(at) = queue.pop_front() {
        for (j, join) in model.joins.iter().enumerate() {
            let (l, r) = (lower(&join.left), lower(&join.right));
            let next = if l == at { Some((r, false)) } else if r == at { Some((l, true)) } else { None };
            if let Some((t, reversed)) = next {
                if !reached.contains(&t) {
                    reached.push(t.clone());
                    by.insert(t.clone(), (j, reversed));
                    queue.push_back(t);
                }
            }
        }
    }
    // The tables needed: the ones read, and each one between them and the start.
    let mut needed: Vec<String> = Vec::new();
    for t in &used {
        if !reached.contains(t) {
            return Err(format!("The model joins {t} to none of the tables on the way to {root}: add a join to the model, or leave {t}'s fields out."));
        }
        let mut at = t.clone();
        while !needed.contains(&at) {
            needed.push(at.clone());
            let Some(&(j, reversed)) = by.get(&at) else { break };
            let join = &model.joins[j];
            at = lower(if reversed { &join.right } else { &join.left });
        }
    }
    let order: Vec<String> = reached.into_iter().filter(|t| needed.contains(t)).collect();

    let mut notes: Vec<String> = Vec::new();
    let mut steps = Steps::start(&root, &root, source_of(&root)?);
    for t in order.iter().skip(1) {
        let ds = source_of(t)?;
        let (j, reversed) = by[t];
        let join = &model.joins[j];
        let near = lower(if reversed { &join.right } else { &join.left });
        let mut on: Vec<&str> = Vec::new();
        let mut pairs: Vec<(usize, usize)> = Vec::new();
        for (a, b) in &join.on {
            let (near_col, far_col) = if reversed { (b, a) } else { (a, b) };
            let li = steps.at(&near, near_col).ok_or_else(|| format!("The join of {} and {} reads {near}.{near_col}, which {near} does not have.", join.left, join.right))?;
            let ri = ds.table.columns.iter().position(|c| c.name.eq_ignore_ascii_case(far_col)).ok_or_else(|| format!("The join of {} and {} reads {t}.{far_col}, which {t} does not have.", join.left, join.right))?;
            on.push(&ds.table.columns[ri].name);
            pairs.push((li, ri));
        }
        let how = match (join.kind, reversed) {
            (JoinType::Inner, _) => JoinHow::Inner,
            (JoinType::Left, false) => JoinHow::Left,
            (JoinType::Left, true) => JoinHow::Right,
        };
        // A right side not joined on all of its keys may match a row more than once.
        if !meets_one(ds, &on) {
            let before: Vec<&str> = order.iter().take_while(|x| *x != t).map(String::as_str).collect();
            let counted: Vec<&str> = model.measures.iter().filter(|m| before.contains(&lower(&m.table).as_str())).map(|m| m.name.as_str()).collect();
            let what = if counted.is_empty() { String::new() } else { format!(" A sum of {} may count those rows again.", counted.join(", ")) };
            notes.push(format!("The join of {} and {t} on {} may repeat rows: {}.{what} Check the numbers, or convert {t}'s fields to a query of their own.", before.join(", "), on.join(", "), key_words(t, ds)));
        }
        steps.join(t, &format!("with_{t}"), t, ds, how, &pairs);
    }

    let column_of = |table: &str, column: &str, field: &str| -> Result<String, String> {
        steps
            .at(table, column)
            .map(|i| steps.joined[i].name.clone())
            .ok_or_else(|| format!("{field} reads {table}.{column}, which {table} does not have."))
    };
    let mut fields: Vec<OutputField> = Vec::new();
    for d in &model.dimensions {
        let column = column_of(&d.table, d.column.as_deref().unwrap_or(&d.name), &d.name)?;
        fields.push(OutputField { label: d.label.clone(), synonyms: d.synonyms.clone(), ..plain_field(&d.name, column) });
    }
    for m in &model.measures {
        let column = column_of(&m.table, m.column.as_deref().unwrap_or(&m.name), &m.name)?;
        fields.push(OutputField { label: m.label.clone(), role: Role::Measure, agg: Some(m.agg), format: Some(m.format), better: m.better, synonyms: m.synonyms.clone(), ..plain_field(&m.name, column) });
    }
    let mut row_policies = Vec::new();
    for p in &model.row_policies {
        let shown = model.dimensions.iter().find(|d| d.table.eq_ignore_ascii_case(&p.table) && d.column.as_deref().unwrap_or(&d.name).eq_ignore_ascii_case(&p.column));
        let Some(d) = shown else {
            return Err(format!(
                "The row policy on {}.{} reads a column no dimension shows, and a query's Output applies a row policy to one of its dimensions. Add a dimension for {} to the model, then convert it.",
                p.table, p.column, p.column
            ));
        };
        row_policies.push(FlowRowPolicy { field: d.name.clone(), claim: p.claim.clone(), all_rows: p.all_rows.clone() });
    }
    let Steps { mut nodes, last, .. } = steps;
    nodes.push(Node::Output { id: "out".into(), inputs: vec![last], fields, row_policies, column_policies: model.column_policies.clone() });
    let label = if label.trim().is_empty() { format!("{} (flow)", model.name.replace('_', " ")) } else { label.trim().to_string() };
    Ok(Converted { flow: Flow { format: FLOW_FORMAT, name: name.to_string(), label, refresh: Default::default(), parameters: Vec::new(), nodes, layout: BTreeMap::new() }, notes })
}

/// One stored query of an insight as a flow named `name`: its tables joined as it joins them, its fixed filter, and an
/// Output with its fields, as `catalog`'s model names them, and the model's policies on them. The rows are the query's
/// own, so a visual that reads the same fields gives the same answer, and the insight no longer needs the model.
///
/// The model's row policy on a table the query does not read joins that table, as INSIGHT-SERVICE does for a reader it
/// applies to. Here the join is there for every reader, so it keeps the rows that match nothing, which a reader of every
/// row sees today. Refused, with the reason, when the answers could not be the same.
pub fn from_query(query: &sql::Query, catalog: &Catalog, name: &str, label: &str) -> Result<Converted, String> {
    let fields = crate::fields::resolve(query, catalog).map_err(|e| e.message)?;
    if let Some(t) = std::iter::once(&query.from).chain(query.joins.iter().map(|j| &j.table)).find(|t| catalog.curated_of(&t.table).is_some()) {
        return Err(format!("It joins the query {} to other tables. Join them in a query, and read that one.", t.table));
    }
    let model = catalog.model();
    let places = Places::of(query, catalog).map_err(|e| e.message)?;
    let source_of = |table: &str| catalog.source_of(table).ok_or_else(|| format!("{table} is not the table of a data source."));
    let mut taken: Vec<String> = vec!["out".into(), "keep".into()];
    let mut free = |wanted: String| {
        let wanted = wanted.to_ascii_lowercase();
        let mut id = wanted.clone();
        let mut n = 2;
        while taken.contains(&id) {
            id = format!("{wanted}_{n}");
            n += 1;
        }
        taken.push(id.clone());
        id
    };
    let alias_of = |t: &sql::TableRef| t.alias.clone().unwrap_or_else(|| t.table.clone());

    let first = alias_of(&query.from);
    let mut steps = Steps::start(&free(first.clone()), &first, source_of(&query.from.table)?);
    // The key columns of a LEFT JOIN's right side: NULL in the query where nothing matches, the left's value in a flow.
    let mut filled: Vec<(String, String)> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    // The rows' column for one the query names.
    fn found(steps: &Steps, filled: &[(String, String)], alias: &str, column: &str) -> Result<usize, String> {
        if filled.iter().any(|(a, c)| a.eq_ignore_ascii_case(alias) && c.eq_ignore_ascii_case(column)) {
            return Err(format!("It reads {alias}.{column}, a key of the optional side of a LEFT JOIN, which is empty where nothing matches; a query's Join gives the other side's value there. Read the other side's column instead."));
        }
        steps.at(alias, column).ok_or_else(|| format!("{alias} has no column {column}."))
    }

    for j in &query.joins {
        let (alias, ds) = (alias_of(&j.table), source_of(&j.table.table)?);
        let mut pairs = Vec::new();
        for (a, b) in &j.on {
            let (a, b) = (places.column(a).map_err(|e| e.message)?, places.column(b).map_err(|e| e.message)?);
            let (near, far) = if a.0.eq_ignore_ascii_case(&alias) { (b, a) } else { (a, b) };
            let right = ds.table.columns.iter().position(|c| c.name.eq_ignore_ascii_case(far.1)).ok_or_else(|| format!("{alias} has no column {}.", far.1))?;
            pairs.push((found(&steps, &filled, near.0, near.1)?, right));
        }
        let how = match j.kind {
            JoinKind::Inner => JoinHow::Inner,
            JoinKind::Left => JoinHow::Left,
        };
        if how == JoinHow::Left {
            filled.extend(pairs.iter().filter(|(l, r)| steps.joined[*l].column.name == ds.table.columns[*r].name).map(|(_, r)| (alias.clone(), ds.table.columns[*r].name.clone())));
        }
        let (id, join_id) = (free(alias.clone()), free(format!("with_{alias}")));
        steps.join(&id, &join_id, &alias, ds, how, &pairs);
    }

    if !query.filter.is_empty() {
        let mut tests = Vec::new();
        for p in &query.filter {
            let (alias, column, ty) = places.column(p.column()).map_err(|e| e.message)?;
            let c = &steps.joined[found(&steps, &filled, alias, column)?].name;
            tests.push(match p {
                Predicate::Eq(_, v) => format!("[{c}] = {}", constant(v, ty, column)?),
                Predicate::AtLeast(_, v) => format!("[{c}] >= {}", constant(v, ty, column)?),
                Predicate::AtMost(_, v) => format!("[{c}] <= {}", constant(v, ty, column)?),
                Predicate::In(_, vs) => format!("IN([{c}], {})", vs.iter().map(|v| constant(v, ty, column)).collect::<Result<Vec<_>, _>>()?.join(", ")),
            });
        }
        let inputs = vec![std::mem::replace(&mut steps.last, "keep".into())];
        steps.nodes.push(Node::Filter { id: "keep".into(), inputs, formula: tests.join(" AND ") });
    }

    // The tables the model's row policies are on, reached as INSIGHT-SERVICE reaches them.
    let mut reads = sql::Sent { items: Vec::new(), from: query.from.clone(), joins: query.joins.clone(), filter: Vec::new(), group_by: Vec::new(), order_by: Vec::new(), limit: None };
    let mut policies: Vec<(String, &crate::model::RowPolicy)> = Vec::new();
    for p in model.map(|m| m.row_policies.as_slice()).unwrap_or_default() {
        let alias = match crate::service::alias_of(&reads, &p.table) {
            Some(a) => a,
            None => {
                let before = reads.joins.len();
                let a = model.and_then(|m| crate::service::join_to(&mut reads, m, &p.table)).ok_or_else(|| format!("The model joins none of its tables to {}, which has a row policy.", p.table))?;
                for j in &reads.joins[before..] {
                    let (alias, ds) = (alias_of(&j.table), source_of(&j.table.table)?);
                    let mut pairs = Vec::new();
                    let mut on: Vec<&str> = Vec::new();
                    for (mine, theirs) in &j.on {
                        let right = ds.table.columns.iter().position(|c| c.name.eq_ignore_ascii_case(&mine.name)).ok_or_else(|| format!("{alias} has no column {}.", mine.name))?;
                        pairs.push((found(&steps, &filled, theirs.qualifier.as_deref().unwrap_or_default(), &theirs.name)?, right));
                        on.push(&ds.table.columns[right].name);
                    }
                    if !meets_one(ds, &on) {
                        notes.push(format!("Its row policy is on {}, now joined for every reader on {}: {}, so rows may repeat and sums count them again. Check the numbers.", p.table, on.join(", "), key_words(&alias, ds)));
                    }
                    let (id, join_id) = (free(alias.clone()), free(format!("with_{alias}")));
                    steps.join(&id, &join_id, &alias, ds, JoinHow::Left, &pairs);
                }
                a
            }
        };
        policies.push((alias, p));
    }

    let mut out: Vec<OutputField> = Vec::new();
    for f in &fields {
        let column = steps.joined[found(&steps, &filled, &f.alias, &f.column)?].name.clone();
        let synonyms = model.and_then(|m| m.dimensions.iter().find(|d| d.name == f.name).map(|d| d.synonyms.clone()).or_else(|| m.measures.iter().find(|x| x.name == f.name).map(|x| x.synonyms.clone())));
        let (role, agg) = match f.kind {
            FieldKind::Dimension => (Role::Dimension, None),
            FieldKind::Measure(a) => (Role::Measure, Some(a)),
        };
        let format = agg.and_then(|_| model.and_then(|m| m.measures.iter().find(|x| x.name == f.name)).map(|x| x.format));
        out.push(OutputField { label: f.label.clone(), role, agg, format, better: f.better, synonyms: synonyms.unwrap_or_default(), ..plain_field(&f.name, column) });
    }
    let mut row_policies = Vec::new();
    for (alias, p) in policies {
        let at = found(&steps, &filled, &alias, &p.column)?;
        let column = steps.joined[at].name.clone();
        let field = match out.iter().find(|f| f.column == column && f.role == Role::Dimension) {
            Some(f) => f.field_name().to_string(),
            None => {
                let known = model.and_then(|m| m.dimensions.iter().find(|d| d.table.eq_ignore_ascii_case(&p.table) && d.column.as_deref().unwrap_or(&d.name).eq_ignore_ascii_case(&p.column)));
                let wanted = known.map_or(p.column.clone(), |d| d.name.clone());
                let mut name = wanted.clone();
                let mut n = 2;
                while out.iter().any(|f| f.field_name().eq_ignore_ascii_case(&name)) {
                    name = format!("{wanted}_{n}");
                    n += 1;
                }
                let label = known.map_or(name.clone(), |d| d.label.clone());
                notes.push(format!("{label} was added to its fields, because its row policy keeps rows by it."));
                out.push(OutputField { label, ..plain_field(&name, column) });
                name
            }
        };
        row_policies.push(FlowRowPolicy { field, claim: p.claim.clone(), all_rows: p.all_rows.clone() });
    }
    let has = |n: &String| out.iter().any(|f| f.field_name() == n);
    let column_policies: Vec<ColumnPolicy> = model
        .map(|m| m.column_policies.as_slice())
        .unwrap_or_default()
        .iter()
        .map(|p| ColumnPolicy { fields: p.fields.iter().filter(|f| has(f)).cloned().collect(), ..p.clone() })
        .filter(|p| !p.fields.is_empty())
        .collect();
    let private: Vec<&str> = out.iter().filter(|f| steps.joined.iter().any(|c| c.name == f.column && c.column.sensitivity >= Sensitivity::Personal)).map(|f| f.label.as_str()).collect();
    if !private.is_empty() {
        notes.push(format!("{} holds personal data, so a query hides it from every reader until its Output names the groups that may see it.", private.join(", ")));
    }
    let Steps { mut nodes, last, .. } = steps;
    nodes.push(Node::Output { id: "out".into(), inputs: vec![last], fields: out, row_policies, column_policies });
    Ok(Converted { flow: Flow { format: FLOW_FORMAT, name: name.to_string(), label: label.trim().to_string(), refresh: Default::default(), parameters: Vec::new(), nodes, layout: BTreeMap::new() }, notes })
}

/// A constant of a fixed filter on a column of type `ty`, as a formula writes it.
fn constant(v: &Literal, ty: ColumnType, column: &str) -> Result<String, String> {
    let (Literal::Text(t) | Literal::Number(t)) = v;
    let number = |t: &str| !t.is_empty() && t.trim_start_matches('-').split('.').count() <= 2 && t.trim_start_matches('-').split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    let written = match ty {
        ColumnType::Text => Some(format!("\"{}\"", t.replace('"', "\"\""))),
        ColumnType::Integer | ColumnType::Decimal => number(t).then(|| t.to_string()),
        ColumnType::Date => {
            let p: Vec<&str> = t.split('-').collect();
            (p.len() == 3 && p.iter().all(|x| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit()))).then(|| format!("DATE({}, {}, {})", p[0], p[1].trim_start_matches('0'), p[2].trim_start_matches('0')))
        }
        ColumnType::Boolean => match t.to_ascii_lowercase().as_str() {
            "true" | "1" => Some("TRUE".into()),
            "false" | "0" => Some("FALSE".into()),
            _ => None,
        },
    };
    written.ok_or_else(|| format!("Its filter compares {column} to {t}, which is not a value of that column's type."))
}
