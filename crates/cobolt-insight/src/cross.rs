// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! What the page sends for one visual (spec 117 §7.4) and cross-filtering (§7.5).
//!
//! [`plan`] builds the statement as a tree ([`Sent`]): the visual's dimensions, the model's
//! aggregate of each measure, the query's FROM, JOIN and fixed WHERE, then the filters that reach
//! the visual, GROUP BY, ORDER BY and LIMIT. Selections, slicers and `where` filters become `=` or
//! `IN` predicates on that tree, never text (plan D11): a value is a [`Literal`] the printer
//! escapes, so `x' OR '1'='1` stays one value. INSIGHT-SERVICE checks the statement and adds the
//! policies ([`crate::service`]).
//!
//! **Who is filtered.** A selection filters the other visuals on the **same query**; the
//! selecting visual keeps its data and highlights the selection. A slicer or a `where` filter
//! applies to every visual whose query has the field. What does not apply is said, for the Query
//! tab: *Not cross-filtered by Channel = Web: “Revenue by channel” uses another query*, or *Not
//! filtered by Region: no table in this query has it*.

use std::collections::BTreeMap;
use std::fmt;

use crate::fields::{FieldKind, QueryField, Slot};
use crate::model::{ColumnType, Sort, Visual};
use crate::sql::{self, ColumnRef, Literal, OrderKey, Predicate, Sent, SentItem};

/// A selection in a visual: one value, several, or a brushed period.
#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    /// The field selected on, and its label for the chip.
    pub field: String,
    pub label: String,
    /// The values, in the order of the visual's axis.
    pub values: Vec<Literal>,
    /// Made by dragging across a time series: the chip shows the first and last values.
    pub brushed: bool,
}

impl Selection {
    /// A click on one data point, bar, slice, tile, cell, bubble or row.
    pub fn point(field: &QueryField, value: Literal) -> Selection {
        Selection::points(field, vec![value])
    }

    /// Shift-click: several values of one field, each once.
    pub fn points(field: &QueryField, values: Vec<Literal>) -> Selection {
        let mut unique: Vec<Literal> = Vec::new();
        for v in values {
            if !unique.contains(&v) {
                unique.push(v);
            }
        }
        Selection { field: field.name.clone(), label: field.label.clone(), values: unique, brushed: false }
    }

    /// A drag across a line or area chart from `from` to `to`: every value of `axis` between
    /// them, both included, in axis order (months in calendar order). `None` when either end is
    /// not on the axis.
    pub fn brush(field: &QueryField, axis: &[Literal], from: &Literal, to: &Literal) -> Option<Selection> {
        let a = axis.iter().position(|v| v == from)?;
        let b = axis.iter().position(|v| v == to)?;
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        Some(Selection { field: field.name.clone(), label: field.label.clone(), values: axis[lo..=hi].to_vec(), brushed: true })
    }

    /// The filter bar's chip: *Month = Mar–Jun*, *Channel = Web*, *Channel = Web, Store*.
    pub fn chip(&self) -> String {
        let shown: Vec<String> = self.values.iter().map(shown).collect();
        let values = match (self.brushed, shown.as_slice()) {
            (true, [first, .., last]) => format!("{first}–{last}"),
            _ => shown.join(", "),
        };
        format!("{} = {values}", self.label)
    }
}

/// A value as people read it.
fn shown(v: &Literal) -> String {
    match v {
        Literal::Text(s) | Literal::Number(s) => s.clone(),
    }
}

/// A selection made in one visual, with what the Query tab needs to name it.
#[derive(Clone, Debug, PartialEq)]
pub struct CrossFilter {
    /// The selecting visual's id and title, and its query's id.
    pub visual: String,
    pub title: String,
    pub query: String,
    pub selection: Selection,
}

/// A slicer of the filter bar: applies to every visual whose query has the field.
#[derive(Clone, Debug, PartialEq)]
pub struct Slicer {
    pub field: String,
    pub label: String,
    pub values: Vec<Literal>,
}

/// The filters around a visual: its page's `where`, the slicers and the selections. Session
/// state: none of it is saved in the draft or a version (§7.5).
#[derive(Clone, Copy, Debug, Default)]
pub struct Filters<'a> {
    pub page: Option<&'a BTreeMap<String, String>>,
    pub slicers: &'a [Slicer],
    pub cross: &'a [CrossFilter],
}

/// The statement a visual sends, and why some filters do not reach it.
#[derive(Clone, Debug, PartialEq)]
pub struct Planned {
    pub sent: Sent,
    pub notes: Vec<String>,
}

/// Why a visual cannot send a statement yet: the Format pane's message, never a failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanError {
    pub message: String,
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for PlanError {}

fn plan_error<T>(message: impl Into<String>) -> Result<T, PlanError> {
    Err(PlanError { message: message.into() })
}

/// The statement `visual` sends over its `query` (whose fields are `fields`), with the filters
/// that reach it.
pub fn plan(visual: &Visual, query: &sql::Query, fields: &[QueryField], filters: &Filters) -> Result<Planned, PlanError> {
    let field = |name: &str| fields.iter().find(|f| f.name == name);
    let mut dims: Vec<&QueryField> = Vec::new();
    let mut measures: Vec<&QueryField> = Vec::new();
    for slot in Slot::ALL {
        let Some(name) = slot.get(visual) else {
            if Slot::required(visual.kind).contains(&slot) {
                let what = if slot.wants_measure() { "a measure" } else { "a dimension" };
                return plan_error(format!("Needs {what}. Add one in Format → Data, or choose another data source."));
            }
            continue;
        };
        let Some(f) = field(name) else {
            let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
            return plan_error(format!("\"{name}\" is not a field of its query (fields: {}).", names.join(", ")));
        };
        match (slot.wants_measure(), f.kind) {
            (false, _) => dims.push(f),
            (true, FieldKind::Measure(_)) => measures.push(f),
            (true, FieldKind::Dimension) => {
                return plan_error(format!("{} is a dimension. Choose a measure for {}.", f.label, slot.key()));
            }
        }
    }

    let mut items: Vec<SentItem> = dims.iter().map(|f| SentItem::Column { column: column(f), name: renamed(f) }).collect();
    for f in &measures {
        let FieldKind::Measure(agg) = f.kind else { unreachable!("measures hold measures") };
        items.push(SentItem::Aggregate { agg: agg.into(), arg: Some(column(f)), name: f.name.clone() });
    }

    let mut filter = query.filter.clone();
    let mut notes = Vec::new();
    let by_field = |name: &str, label: &str, values: Vec<Literal>, filter: &mut Vec<Predicate>, notes: &mut Vec<String>| {
        match field(name) {
            Some(f) => filter.push(predicate(f, values)),
            None => notes.push(format!("Not filtered by {label}: no table in this query has it")),
        }
    };
    for filters_map in [filters.page, visual.filter.as_ref()].into_iter().flatten() {
        for (name, value) in filters_map {
            let value = field(name).map_or(Literal::Text(value.clone()), |f| literal_for(f, value));
            by_field(name, name, vec![value], &mut filter, &mut notes);
        }
    }
    for s in filters.slicers {
        by_field(&s.field, &s.label, s.values.clone(), &mut filter, &mut notes);
    }
    for c in filters.cross {
        if c.visual == visual.id {
            continue; // the selecting visual keeps its data and highlights the selection
        }
        if c.query != visual.query {
            notes.push(format!("Not cross-filtered by {}: “{}” uses another query", c.selection.chip(), c.title));
            continue;
        }
        by_field(&c.selection.field, &c.selection.label, c.selection.values.clone(), &mut filter, &mut notes);
    }

    let group_by: Vec<ColumnRef> = dims.iter().map(|f| column(f)).collect();
    let order_by = match visual.sort {
        Sort::Natural => Vec::new(),
        Sort::Asc | Sort::Desc => {
            let key = match measures.first() {
                Some(m) => ColumnRef { qualifier: None, name: m.name.clone() },
                None => column(dims[0]),
            };
            vec![OrderKey { key, descending: visual.sort == Sort::Desc }]
        }
    };
    let limit = (visual.limit > 0).then_some(u64::from(visual.limit));
    let sent = Sent { items, from: query.from.clone(), joins: query.joins.clone(), filter, group_by, order_by, limit };
    Ok(Planned { sent, notes })
}

/// The column a field reads, named by its alias.
fn column(f: &QueryField) -> ColumnRef {
    ColumnRef { qualifier: Some(f.alias.clone()), name: f.column.clone() }
}

/// `AS name` when the model names the column otherwise.
fn renamed(f: &QueryField) -> Option<String> {
    (!f.column.eq_ignore_ascii_case(&f.name)).then(|| f.name.clone())
}

/// `field = value` for one value, `field IN (…)` for several.
fn predicate(f: &QueryField, mut values: Vec<Literal>) -> Predicate {
    if values.len() == 1 {
        Predicate::Eq(column(f), values.remove(0))
    } else {
        Predicate::In(column(f), values)
    }
}

/// A `where` value as a literal of the field's type: a number for a numeric field when it reads
/// as one, otherwise text.
pub fn literal_for(f: &QueryField, value: &str) -> Literal {
    let numeric = matches!(f.ty, ColumnType::Integer | ColumnType::Decimal);
    let number = !value.is_empty()
        && value.trim_start_matches('-').chars().all(|c| c.is_ascii_digit() || c == '.')
        && value.matches('.').count() <= 1
        && value.trim_start_matches('-').chars().next().is_some_and(|c| c.is_ascii_digit());
    if numeric && number {
        Literal::Number(value.to_string())
    } else {
        Literal::Text(value.to_string())
    }
}
