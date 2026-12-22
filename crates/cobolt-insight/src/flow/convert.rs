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

use std::collections::{BTreeMap, VecDeque};

use super::check::{join_layout, Side};
use super::{Flow, FlowRowPolicy, JoinHow, Node, OutputField, Role, SchemaColumn, FLOW_FORMAT};
use crate::model::{Better, DataSource, JoinType, SemanticModel, Sensitivity};

/// A model as a flow, and what the developer should know about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Converted {
    pub flow: Flow,
    /// Each join that can repeat rows, in plain words.
    pub notes: Vec<String>,
}

/// A column of the rows joined so far: its name there, its type, and each table column it holds.
struct Joined {
    name: String,
    column: SchemaColumn,
    from: Vec<(String, String)>,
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

    let mut nodes: Vec<Node> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let columns_of = |ds: &DataSource| -> Vec<SchemaColumn> {
        ds.table.columns.iter().map(|c| SchemaColumn { name: c.name.clone(), ty: c.kind, sensitivity: c.sensitivity.unwrap_or(Sensitivity::Unrestricted), hidden: c.hidden }).collect()
    };
    let first = source_of(&root)?;
    nodes.push(Node::Source { id: root.clone(), source: first.name.clone(), columns: None });
    let mut joined: Vec<Joined> = columns_of(first).into_iter().map(|c| Joined { name: c.name.clone(), from: vec![(root.clone(), c.name.clone())], column: c }).collect();
    let mut last = root.clone();
    for t in order.iter().skip(1) {
        let ds = source_of(t)?;
        let (j, reversed) = by[t];
        let join = &model.joins[j];
        let near = lower(if reversed { &join.right } else { &join.left });
        let right = columns_of(ds);
        let mut on: Vec<(String, String)> = Vec::new();
        let mut pairs: Vec<(usize, usize)> = Vec::new();
        for (a, b) in &join.on {
            let (near_col, far_col) = if reversed { (b, a) } else { (a, b) };
            let li = joined.iter().position(|c| c.from.iter().any(|(ft, fc)| *ft == near && fc.eq_ignore_ascii_case(near_col))).ok_or_else(|| format!("The join of {} and {} reads {near}.{near_col}, which {near} does not have.", join.left, join.right))?;
            let ri = right.iter().position(|c| c.name.eq_ignore_ascii_case(far_col)).ok_or_else(|| format!("The join of {} and {} reads {t}.{far_col}, which {t} does not have.", join.left, join.right))?;
            on.push((joined[li].name.clone(), right[ri].name.clone()));
            pairs.push((li, ri));
        }
        let how = match (join.kind, reversed) {
            (JoinType::Inner, _) => JoinHow::Inner,
            (JoinType::Left, false) => JoinHow::Left,
            (JoinType::Left, true) => JoinHow::Right,
        };
        // A right side not joined on all of its keys may match a row more than once.
        let keys = &ds.table.keys;
        let unique = !keys.is_empty() && keys.iter().all(|k| on.iter().any(|(_, r)| r.eq_ignore_ascii_case(k)));
        if !unique {
            let before: Vec<&str> = order.iter().take_while(|x| *x != t).map(String::as_str).collect();
            let counted: Vec<&str> = model.measures.iter().filter(|m| before.contains(&lower(&m.table).as_str())).map(|m| m.name.as_str()).collect();
            let why = if keys.is_empty() { format!("{t} declares no key") } else { format!("{t}'s key is {}", keys.join(", ")) };
            let what = if counted.is_empty() { String::new() } else { format!(" A sum of {} may count those rows again.", counted.join(", ")) };
            notes.push(format!("The join of {} and {t} on {} may repeat rows: {why}.{what} Check the numbers, or convert {t}'s fields to a query of their own.", before.join(", "), on.iter().map(|(_, r)| r.as_str()).collect::<Vec<_>>().join(", ")));
        }
        let left_schema: Vec<SchemaColumn> = joined.iter().map(|c| c.column.clone()).collect();
        let mut next: Vec<Joined> = Vec::new();
        for (n, side) in join_layout(&left_schema, &right, &pairs) {
            next.push(match side {
                Side::Left(i) => Joined { name: n, column: joined[i].column.clone(), from: joined[i].from.clone() },
                Side::Right(k) => Joined { name: n, column: right[k].clone(), from: vec![(t.clone(), right[k].name.clone())] },
                Side::Key(i, k) => {
                    let mut from = joined[i].from.clone();
                    from.push((t.clone(), right[k].name.clone()));
                    Joined { name: n, column: joined[i].column.clone(), from }
                }
            });
        }
        nodes.push(Node::Source { id: t.clone(), source: ds.name.clone(), columns: None });
        let id = format!("with_{t}");
        nodes.push(Node::Join { id: id.clone(), inputs: vec![last.clone(), t.clone()], how, on });
        joined = next;
        last = id;
    }

    let column_of = |table: &str, column: &str, field: &str| -> Result<String, String> {
        joined
            .iter()
            .find(|c| c.from.iter().any(|(ft, fc)| ft.eq_ignore_ascii_case(table) && fc.eq_ignore_ascii_case(column)))
            .map(|c| c.name.clone())
            .ok_or_else(|| format!("{field} reads {table}.{column}, which {table} does not have."))
    };
    let mut fields: Vec<OutputField> = Vec::new();
    let field = |name: &str, column: String| -> OutputField {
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
    };
    for d in &model.dimensions {
        let column = column_of(&d.table, d.column.as_deref().unwrap_or(&d.name), &d.name)?;
        fields.push(OutputField { label: d.label.clone(), synonyms: d.synonyms.clone(), ..field(&d.name, column) });
    }
    for m in &model.measures {
        let column = column_of(&m.table, m.column.as_deref().unwrap_or(&m.name), &m.name)?;
        fields.push(OutputField { label: m.label.clone(), role: Role::Measure, agg: Some(m.agg), format: Some(m.format), better: m.better, synonyms: m.synonyms.clone(), ..field(&m.name, column) });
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
    nodes.push(Node::Output { id: "out".into(), inputs: vec![last], fields, row_policies, column_policies: model.column_policies.clone() });
    let label = if label.trim().is_empty() { format!("{} (flow)", model.name.replace('_', " ")) } else { label.trim().to_string() };
    Ok(Converted { flow: Flow { format: FLOW_FORMAT, name: name.to_string(), label, refresh: Default::default(), nodes, layout: BTreeMap::new() }, notes })
}
