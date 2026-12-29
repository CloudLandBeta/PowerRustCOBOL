// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Running a checked flow over its sources' rows (R12, R18; T4): the steps the target needs, in order, on typed
//! values, exact to the last decimal place. The sources' rows come from the caller — the engine's data programs in
//! the Backend (M2), the development Backend for the Studio's preview grid — so this code reads no file and opens no
//! connection.
//!
//! NULL follows SQL: a join's NULL key matches nothing, a group's NULL key is one group, and the aggregates leave
//! NULLs out (`count` with no column counts rows). The first formula that fails at a row (a division by zero, a number
//! beyond 38 digits) stops the run and names the step and the row, rather than leaving a wrong value in a curated
//! dataset.

use std::collections::{HashMap, HashSet};
use std::fmt;

use super::check::{fields_layout, join_layout, union_layout, Side};
use super::{AggOp, Analysis, Flow, FlowContext, JoinHow, Node, Schema};
use crate::decimal::Dec;
use crate::exec::Rows;
use crate::formula::{self, EvalContext, Expr, Type, Value};
use crate::model::ColumnType;

/// Why a flow did not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunError {
    /// The step, empty for the flow itself.
    pub node: String,
    pub message: String,
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.node.is_empty() {
            write!(f, "{}", self.message)
        } else {
            write!(f, "Step {}: {}", self.node, self.message)
        }
    }
}

impl std::error::Error for RunError {}

/// A step's rows: its columns, as the analysis infers them, and its values as text, as the engine carries rows
/// (`None` for NULL, a number in its shortest form, a date as `YYYY-MM-DD`, a boolean as `true`/`false`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeTable {
    pub columns: Schema,
    pub rows: Rows,
}

type Frame = Vec<Vec<Value>>;

/// A Source's rows: the data source's name and the columns wanted, in that order.
pub type ReadSource<'a> = dyn FnMut(&str, &[String]) -> Result<Rows, String> + 'a;

/// The rows of `target` (the Output when `None`). `read` answers a Source's rows: the data source's name and the
/// columns wanted, in that order. `analysis` is `flow.analyze(cx)`; a run needs no problem at any step it runs, and
/// the Output's run needs none at all.
pub fn run(
    flow: &Flow,
    analysis: &Analysis,
    cx: &FlowContext<'_>,
    target: Option<&str>,
    read: &mut ReadSource<'_>,
    today: &EvalContext,
) -> Result<NodeTable, RunError> {
    run_traced(flow, analysis, cx, target, read, today, None).map(|(table, _)| table)
}

/// Which row of the traced Source step each row of a step comes from; `None` for one it gave nothing to.
type Origins = Vec<Option<usize>>;

/// [`run`], and for each row of the target the row of the Source step `traced` it comes from. The traced step's rows
/// reach the target one by one ([`super::Curated::needs`]'s caller asks for no other step): none if a step on the way
/// puts rows together.
pub(crate) fn run_traced(
    flow: &Flow,
    analysis: &Analysis,
    cx: &FlowContext<'_>,
    target: Option<&str>,
    read: &mut ReadSource<'_>,
    today: &EvalContext,
    traced: Option<&str>,
) -> Result<(NodeTable, Origins), RunError> {
    let flow_error = |m: String| RunError { node: String::new(), message: m };
    let target = match target.or(analysis.output.as_deref()) {
        Some(t) => t,
        None => return Err(flow_error("The query has no Output.".into())),
    };
    if flow.node(target).is_none() {
        return Err(flow_error(format!("There is no step {target}.")));
    }
    // The steps the target needs.
    let mut needed: HashSet<&str> = HashSet::new();
    let mut stack = vec![target];
    while let Some(id) = stack.pop() {
        if needed.insert(id) {
            if let Some(n) = flow.node(id) {
                stack.extend(n.inputs().iter().map(String::as_str));
            }
        }
    }
    let whole = Some(target) == analysis.output.as_deref();
    if let Some(p) = analysis.problems.iter().find(|p| (whole && p.node.is_empty()) || needed.contains(p.node.as_str())) {
        return Err(RunError { node: p.node.clone(), message: format!("The query has a problem to fix first. {p}") });
    }
    let mut frames: HashMap<&str, Frame> = HashMap::new();
    let mut origins: HashMap<&str, Origins> = HashMap::new();
    for &i in &analysis.order {
        let n = &flow.nodes[i];
        if !needed.contains(n.id()) {
            continue;
        }
        let err = |m: String| RunError { node: n.id().to_string(), message: m };
        let schema = analysis.schema(n.id()).ok_or_else(|| err("The step answers no columns.".into()))?;
        let input = |k: usize| -> (&Frame, &Schema) {
            let id = n.inputs()[k].as_str();
            (&frames[id], analysis.schema(id).expect("a checked step's input has columns"))
        };
        // The traced step's rows, as this step passes them on: its first input's, unless the step says otherwise.
        let mut origin: Option<Origins> = match n.inputs().first() {
            Some(i) if traced.is_some() => origins.get(i.as_str()).cloned(),
            _ => None,
        };
        let frame = match n {
            Node::Source { source, .. } => {
                let names: Vec<String> = schema.iter().map(|c| c.name.clone()).collect();
                let rows = read(source, &names).map_err(|m| err(format!("{source} did not answer: {m}")))?;
                let mut out = Vec::with_capacity(rows.len());
                for (r, row) in rows.into_iter().enumerate() {
                    if row.len() != names.len() {
                        return Err(err(format!("{source} answered {} values in row {} for {} columns.", row.len(), r + 1, names.len())));
                    }
                    out.push(row.iter().zip(schema).map(|(v, c)| Value::from_text(v.as_deref(), Type::of_column(c.ty))).collect());
                }
                if traced == Some(n.id()) {
                    origin = Some((0..out.len()).map(Some).collect());
                }
                out
            }
            Node::Join { how, on, .. } => {
                let ((left, ls), (right, rs)) = (input(0), input(1));
                let pairs: Vec<(usize, usize)> = on
                    .iter()
                    .filter_map(|(l, r)| Some((ls.iter().position(|c| c.name == *l)?, rs.iter().position(|c| c.name == *r)?)))
                    .fold(Vec::new(), |mut v, p| {
                        if !v.contains(&p) {
                            v.push(p);
                        }
                        v
                    });
                let met = join(*how, &pairs, left, right);
                let of = |k: usize| origins.get(n.inputs()[k].as_str());
                origin = match (of(0), of(1)) {
                    (Some(o), _) => Some(met.iter().map(|(l, _)| l.and_then(|l| o[l])).collect()),
                    (None, Some(o)) => Some(met.iter().map(|(_, r)| r.and_then(|r| o[r])).collect()),
                    (None, None) => None,
                };
                let layout = join_layout(ls, rs, &pairs);
                met.iter().map(|&(l, r)| joined(&layout, l.map(|l| &left[l]), r.map(|r| &right[r]))).collect()
            }
            Node::Union { .. } => {
                let inputs: Vec<(&Frame, &Schema)> = (0..n.inputs().len()).map(input).collect();
                let layout = union_layout(&inputs.iter().map(|(_, s)| *s).collect::<Vec<_>>());
                origin = None;
                let mut out = Vec::new();
                for (k, (rows, _)) in inputs.iter().enumerate() {
                    for row in rows.iter() {
                        out.push(layout.iter().map(|(_, places)| places[k].map_or(Value::Null, |i| row[i].clone())).collect());
                    }
                }
                out
            }
            Node::Filter { formula, .. } => {
                let (rows, s) = input(0);
                let e = parsed(flow, formula).map_err(err)?;
                let mut kept = Vec::new();
                for (r, row) in rows.iter().enumerate() {
                    if value(&e, s, row, today).map_err(|m| err(format!("row {}: {m}", r + 1)))? == Value::Boolean(true) {
                        kept.push(r);
                    }
                }
                origin = origin.map(|o| kept.iter().map(|&r| o[r]).collect());
                kept.into_iter().map(|r| rows[r].clone()).collect()
            }
            Node::Calculate { columns, .. } => {
                let (rows, s) = input(0);
                // Where each column lands, as the analysis placed it: replaced in place, or added at the end.
                let mut names: Vec<&str> = s.iter().map(|c| c.name.as_str()).collect();
                let mut steps = Vec::new();
                for c in columns {
                    let at = names.iter().position(|n| *n == c.name).unwrap_or_else(|| {
                        names.push(&c.name);
                        names.len() - 1
                    });
                    steps.push((parsed(flow, &c.formula).map_err(err)?, at, schema[at].ty, &c.name));
                }
                let mut out = Vec::with_capacity(rows.len());
                for (r, row) in rows.iter().enumerate() {
                    let mut row = row.clone();
                    row.resize(names.len(), Value::Null);
                    for (e, at, ty, name) in &steps {
                        let v = value(e, schema, &row, today).map_err(|m| err(format!("row {}, {name}: {m}", r + 1)))?;
                        if let (ColumnType::Integer, Value::Number(d)) = (ty, &v) {
                            if d.scale() > 0 {
                                return Err(err(format!("row {}, {name}: {d} is not a whole number. ROUND(…) makes it one, or make the column a decimal.", r + 1)));
                            }
                        }
                        row[*at] = v;
                    }
                    out.push(row);
                }
                out
            }
            Node::Aggregate { group, values, .. } => {
                origin = None;
                let (rows, s) = input(0);
                aggregate(group, values, rows, s).map_err(err)?
            }
            Node::Fields { columns, .. } => {
                let (rows, s) = input(0);
                let layout = fields_layout(columns, s);
                rows.iter().map(|row| layout.iter().map(|(k, c)| convert(&row[*k], s[*k].ty, c.ty)).collect()).collect()
            }
            Node::Enrich { provider, map, add, expiry_days, .. } => {
                let (rows, s) = input(0);
                let p = cx.provider(provider).ok_or_else(|| err(format!("There is no enrichment provider {provider}.")))?;
                let wants = p.inputs();
                let from: Vec<(usize, ColumnType)> = wants.iter().map(|(w, ty)| (s.iter().position(|c| Some(&c.name) == map.get(w)).expect("a checked map"), *ty)).collect();
                let outputs = p.outputs();
                let picks: Vec<usize> = add.values().map(|o| outputs.iter().position(|x| x.name == *o).expect("a checked output")).collect();
                // Each combination of values is looked up once, all of them together.
                let mut places: HashMap<Vec<Option<String>>, usize> = HashMap::new();
                let mut asked: Vec<Vec<Value>> = Vec::new();
                let mut at = Vec::with_capacity(rows.len());
                for row in rows {
                    let args: Vec<Value> = from.iter().map(|(k, ty)| convert(&row[*k], s[*k].ty, *ty)).collect();
                    let place = *places.entry(args.iter().map(key).collect()).or_insert(asked.len());
                    if place == asked.len() {
                        asked.push(args);
                    }
                    at.push(place);
                }
                let found = p.lookup_all(&asked, &super::Step { expiry_days: *expiry_days }).map_err(|m| err(format!("{provider}: {m}")))?;
                if found.len() != asked.len() {
                    return Err(err(format!("{provider} answered {} rows for {}.", found.len(), asked.len())));
                }
                if let Some(v) = found.iter().find(|v| v.len() != outputs.len()) {
                    return Err(err(format!("{provider} answered {} values for {} columns.", v.len(), outputs.len())));
                }
                rows.iter()
                    .zip(at)
                    .map(|(row, place)| {
                        let mut row = row.clone();
                        row.extend(picks.iter().map(|&i| found[place][i].clone()));
                        row
                    })
                    .collect()
            }
            Node::Output { fields, .. } => {
                let (rows, s) = input(0);
                let at: Vec<usize> = fields.iter().map(|f| s.iter().position(|c| c.name == f.column).expect("a checked field")).collect();
                rows.iter().map(|row| at.iter().map(|&k| row[k].clone()).collect()).collect()
            }
        };
        if let Some(o) = origin {
            origins.insert(n.id(), o);
        }
        frames.insert(n.id(), frame);
    }
    let columns = analysis.schema(target).cloned().unwrap_or_default();
    let rows = frames.remove(target).unwrap_or_default().into_iter().map(|row| row.iter().map(Value::to_text).collect()).collect();
    Ok((NodeTable { columns, rows }, origins.remove(target).unwrap_or_default()))
}

pub(crate) fn parsed(flow: &Flow, text: &str) -> Result<Expr, String> {
    formula::parse(text).map(|e| formula::with_parameters(e, &flow.parameters)).map_err(|e| e.to_string())
}

/// A formula for one row of a step whose columns are `schema`.
fn value(e: &Expr, schema: &Schema, row: &[Value], today: &EvalContext) -> Result<Value, String> {
    let lookup = |name: &str| schema.iter().position(|c| c.name.eq_ignore_ascii_case(name)).and_then(|i| row.get(i).cloned()).unwrap_or(Value::Null);
    formula::eval(e, &lookup, today).map_err(|e| e.to_string())
}

/// A value as a key: equal values alike (a number in its shortest form, text without its trailing spaces), and NULL
/// as `None`.
fn key(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::Text(t) => Some(format!("t{}", t.trim_end())),
        Value::Number(d) => Some(format!("n{d}")),
        Value::Date(d) => Some(format!("d{d}")),
        Value::Boolean(b) => Some(format!("b{b}")),
    }
}

/// A value of type `from` as type `to` (a Fields step's retype, a provider's input).
fn convert(v: &Value, from: ColumnType, to: ColumnType) -> Value {
    match (from, to) {
        _ if v.is_null() || from == to => v.clone(),
        (_, ColumnType::Text) => v.to_text().map(Value::Text).unwrap_or(Value::Null),
        (ColumnType::Text, to) => Value::from_text(v.to_text().as_deref(), Type::of_column(to)),
        (ColumnType::Decimal, ColumnType::Integer) => match v {
            Value::Number(d) => d.round(0).map(Value::Number).unwrap_or(Value::Null),
            _ => v.clone(),
        },
        _ => v.clone(),
    }
}

/// A joined row, from the two sides' rows it has.
fn joined(layout: &[(String, Side)], l: Option<&Vec<Value>>, r: Option<&Vec<Value>>) -> Vec<Value> {
    layout
        .iter()
        .map(|(_, side)| match *side {
            Side::Left(i) => l.map_or(Value::Null, |row| row[i].clone()),
            Side::Right(j) => r.map_or(Value::Null, |row| row[j].clone()),
            Side::Key(i, j) => l.map(|row| row[i].clone()).or_else(|| r.map(|row| row[j].clone())).unwrap_or(Value::Null),
        })
        .collect()
}

/// The rows of each side that meet, in order.
fn join(how: JoinHow, pairs: &[(usize, usize)], left: &Frame, right: &Frame) -> Vec<(Option<usize>, Option<usize>)> {
    let row_key = |row: &[Value], side: fn(&(usize, usize)) -> usize| -> Option<Vec<String>> { pairs.iter().map(|p| key(&row[side(p)])).collect() };
    let mut by_key: HashMap<Vec<String>, Vec<usize>> = HashMap::new();
    for (j, row) in right.iter().enumerate() {
        if let Some(k) = row_key(row, |p| p.1) {
            by_key.entry(k).or_default().push(j);
        }
    }
    let mut matched = vec![false; right.len()];
    let mut out = Vec::new();
    for (i, l) in left.iter().enumerate() {
        match row_key(l, |p| p.0).and_then(|k| by_key.get(&k)) {
            Some(js) => {
                for &j in js {
                    matched[j] = true;
                    out.push((Some(i), Some(j)));
                }
            }
            None if matches!(how, JoinHow::Left | JoinHow::Full) => out.push((Some(i), None)),
            None => {}
        }
    }
    if matches!(how, JoinHow::Right | JoinHow::Full) {
        out.extend((0..right.len()).filter(|&j| !matched[j]).map(|j| (None, Some(j))));
    }
    out
}

/// One value being computed over a group.
enum Acc {
    Sum(Option<Dec>),
    Count(i64),
    Distinct(HashSet<String>),
    Avg(Option<Dec>, i128),
    Pick(Option<Value>),
}

fn aggregate(group: &[String], values: &[super::AggValue], rows: &Frame, s: &Schema) -> Result<Frame, String> {
    let at = |name: &str| s.iter().position(|c| c.name == name).expect("a checked column");
    let keys: Vec<usize> = group.iter().map(|g| at(g)).collect();
    let cols: Vec<Option<usize>> = values.iter().map(|v| v.column.as_deref().map(at)).collect();
    let fresh = || -> Vec<Acc> {
        values
            .iter()
            .map(|v| match v.op {
                AggOp::Sum => Acc::Sum(None),
                AggOp::Count => Acc::Count(0),
                AggOp::CountDistinct => Acc::Distinct(HashSet::new()),
                AggOp::Avg => Acc::Avg(None, 0),
                AggOp::Min | AggOp::Max | AggOp::First | AggOp::Last => Acc::Pick(None),
            })
            .collect()
    };
    let mut index: HashMap<Vec<Option<String>>, usize> = HashMap::new();
    let mut groups: Vec<(Vec<Value>, Vec<Acc>)> = Vec::new();
    // With no group, one row even over no rows, as SQL answers.
    if keys.is_empty() {
        index.insert(Vec::new(), 0);
        groups.push((Vec::new(), fresh()));
    }
    for row in rows {
        let k: Vec<Option<String>> = keys.iter().map(|&i| key(&row[i])).collect();
        let g = *index.entry(k).or_insert_with(|| {
            groups.push((keys.iter().map(|&i| row[i].clone()).collect(), fresh()));
            groups.len() - 1
        });
        for ((acc, col), v) in groups[g].1.iter_mut().zip(&cols).zip(values) {
            let x = col.map_or(&Value::Null, |i| &row[i]);
            match acc {
                Acc::Count(n) => *n += i64::from(col.is_none() || !x.is_null()),
                _ if x.is_null() => {}
                Acc::Sum(sum) | Acc::Avg(sum, _) => {
                    let Value::Number(d) = x else { continue };
                    *sum = Some(match sum {
                        None => *d,
                        Some(a) => a.checked_add(*d).ok_or_else(|| format!("The {} of {} is too large.", v.op.word(), v.column.as_deref().unwrap_or_default()))?,
                    });
                    if let Acc::Avg(_, n) = acc {
                        *n += 1;
                    }
                }
                Acc::Distinct(set) => {
                    set.extend(key(x));
                }
                Acc::Pick(best) => {
                    let take = match (v.op, &*best) {
                        (_, None) => true,
                        (AggOp::Last, _) => true,
                        (AggOp::Min, Some(b)) => formula::compare(x, b) == Some(std::cmp::Ordering::Less),
                        (AggOp::Max, Some(b)) => formula::compare(x, b) == Some(std::cmp::Ordering::Greater),
                        _ => false,
                    };
                    if take {
                        *best = Some(x.clone());
                    }
                }
            }
        }
    }
    let mut out = Vec::with_capacity(groups.len());
    for (mut row, accs) in groups {
        for (acc, v) in accs.into_iter().zip(values) {
            row.push(match acc {
                Acc::Sum(sum) => sum.map_or(Value::Null, Value::Number),
                Acc::Count(n) => Value::Number(Dec::from_i64(n)),
                Acc::Distinct(set) => Value::Number(Dec::from_i64(set.len() as i64)),
                Acc::Avg(None, _) | Acc::Avg(_, 0) => Value::Null,
                Acc::Avg(Some(sum), n) => Value::Number(sum.div_count(n).ok_or_else(|| format!("The average of {} is too large.", v.column.as_deref().unwrap_or_default()))?),
                Acc::Pick(best) => best.unwrap_or(Value::Null),
            });
        }
        out.push(row);
    }
    Ok(out)
}
