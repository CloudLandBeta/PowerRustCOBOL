// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The statement of one visual (spec 117 §7.4) and cross-filtering (§7.5).
//!
//! **The page sends values; the Backend builds the statement** (operator rule 2026-12-11, T39b).
//! The page works out which of its filters reach each visual ([`reach`]), and sends them as field
//! names and values ([`FilterValues`], `INSIGHT-QUERY` contract 3). It never holds a query's text
//! or a statement.
//!
//! [`plan`], in the Backend, builds the statement as a tree ([`Sent`]): the visual's dimensions,
//! the model's aggregate of each measure, the query's FROM, JOIN and fixed WHERE, then the filters
//! that reach the visual, GROUP BY, ORDER BY and LIMIT. Selections, slicers and `where` filters
//! become `=` or `IN` predicates on that tree, never text (plan D11): a value is a [`Literal`] the
//! printer escapes, so `x' OR '1'='1` stays one value. INSIGHT-SERVICE then checks the statement
//! and adds the policies ([`crate::service`]).
//!
//! **Who is filtered.** A selection filters the other visuals on the **same query**; the
//! selecting visual keeps its data and highlights the selection. A slicer or a `where` filter
//! applies to every visual whose query has the field. What does not apply is said, for the Query
//! tab: *Not cross-filtered by Channel = Web: “Revenue by channel” uses another query*, or *Not
//! filtered by Region: no table in this query has it*.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::fields::{added_up, answer_name, Named, QueryField, Slot};
use crate::model::insight::VisualKind;
use crate::model::{Aggregation, ColumnType, Sort, Visual};
use crate::narrative;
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
    pub fn point(field: &impl Named, value: Literal) -> Selection {
        Selection::points(field, vec![value])
    }

    /// Shift-click: several values of one field, each once.
    pub fn points(field: &impl Named, values: Vec<Literal>) -> Selection {
        Selection { field: field.name().to_string(), label: field.label().to_string(), values: unique(values), brushed: false }
    }

    /// A drag across a line or area chart from `from` to `to`: every value of `axis` between
    /// them, both included, in axis order (months in calendar order). `None` when either end is
    /// not on the axis.
    pub fn brush(field: &impl Named, axis: &[Literal], from: &Literal, to: &Literal) -> Option<Selection> {
        let a = axis.iter().position(|v| v == from)?;
        let b = axis.iter().position(|v| v == to)?;
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        Some(Selection { field: field.name().to_string(), label: field.label().to_string(), values: axis[lo..=hi].to_vec(), brushed: true })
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

/// Each value once, in order.
fn unique(values: Vec<Literal>) -> Vec<Literal> {
    let mut out: Vec<Literal> = Vec::new();
    for v in values {
        if !out.contains(&v) {
            out.push(v);
        }
    }
    out
}

/// A value as people read it, and as the page sends it.
pub fn shown(v: &Literal) -> String {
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

/// A slicer of the filter bar: applies to every visual whose query has the field. It keeps the rows with one of
/// `values`, or, for a range or a period (spec 124 R10), the rows between `from` and `to`, both included.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slicer {
    pub field: String,
    pub label: String,
    pub values: Vec<Literal>,
    pub from: Option<Literal>,
    pub to: Option<Literal>,
}

impl Slicer {
    /// The slicer `values`, `from` and `to` make on `field`, each typed by the field; `None` when they say nothing.
    pub fn on(field: &impl Named, values: &[String], from: Option<&str>, to: Option<&str>) -> Option<Slicer> {
        let end = |t: Option<&str>| t.map(str::trim).filter(|t| !t.is_empty()).map(|t| literal_for(field, t));
        let s = Slicer {
            field: field.name().to_string(),
            label: field.label().to_string(),
            values: unique(values.iter().map(|v| literal_for(field, v)).collect()),
            from: end(from),
            to: end(to),
        };
        (!s.values.is_empty() || s.from.is_some() || s.to.is_some()).then_some(s)
    }

    /// What it keeps, as people read it: *Web, Store*, *10–50*, *≥ 10*, *≤ 50*.
    pub fn kept(&self) -> String {
        match (&self.from, &self.to) {
            (Some(a), Some(b)) => format!("{}–{}", shown(a), shown(b)),
            (Some(a), None) => format!("≥ {}", shown(a)),
            (None, Some(b)) => format!("≤ {}", shown(b)),
            (None, None) => self.values.iter().map(shown).collect::<Vec<_>>().join(", "),
        }
    }

    /// The predicates it adds on `f`.
    fn predicates(&self, f: &QueryField) -> Vec<Predicate> {
        let mut out = Vec::new();
        if !self.values.is_empty() {
            out.push(predicate(f, self.values.clone()));
        }
        out.extend(self.from.clone().map(|l| Predicate::AtLeast(column(f), l)));
        out.extend(self.to.clone().map(|l| Predicate::AtMost(column(f), l)));
        out
    }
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

/// Why a visual cannot send a statement yet: the Studio's message, never a failure.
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

/// Which of the session's filters reach a visual, and why the others do not (for the Query tab
/// and the answer's message).
#[derive(Clone, Debug, PartialEq)]
pub struct Reach<'a> {
    pub slicers: Vec<&'a Slicer>,
    pub cross: Vec<&'a CrossFilter>,
    pub notes: Vec<String>,
}

/// The slicers and selections that reach `visual`, whose query has the fields for which `has`
/// answers true. A slicer reaches every visual whose query has its field. A selection reaches the
/// other visuals on the **same query**; the selecting visual keeps its data and highlights it.
/// The page asks this to know what to send, and the Backend asks it again before it builds.
pub fn reach<'a>(visual: &Visual, has: &dyn Fn(&str) -> bool, slicers: &'a [Slicer], cross: &'a [CrossFilter]) -> Reach<'a> {
    let mut out = Reach { slicers: Vec::new(), cross: Vec::new(), notes: Vec::new() };
    for s in slicers {
        if has(&s.field) {
            out.slicers.push(s);
        } else {
            out.notes.push(not_filtered(&s.label));
        }
    }
    for c in cross {
        if c.visual == visual.id {
            continue; // the selecting visual keeps its data and highlights the selection
        }
        if c.query != visual.query {
            out.notes.push(format!("Not cross-filtered by {}: “{}” uses another query", c.selection.chip(), c.title));
        } else if has(&c.selection.field) {
            out.cross.push(c);
        } else {
            out.notes.push(not_filtered(&c.selection.label));
        }
    }
    out
}

fn not_filtered(label: &str) -> String {
    format!("Not filtered by {label}: no table in this query has it")
}

/// The filters a page sends with one visual's request: `IQ-FILTERS` of `INSIGHT-QUERY` contract 3
/// (T39b). Field names and values only, as JSON; no table, column, operator or statement. Each
/// value is sent as text, and the Backend types it by its field ([`literal_for`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilterValues {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slicers: Vec<SlicerValues>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selections: Vec<SelectionValues>,
    /// The values picked on the way down the visual asked for, from the top ([`crate::drill`]). Values only: the levels are
    /// the visual's own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<String>,
    /// What the page's address gives the insight's parameters ([`crate::parameters`]), which the query's formulas may read.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: crate::parameters::Given,
}

/// A slicer as the page sends it: a field's values, or the ends of a range or a period (spec 124 R10).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlicerValues {
    pub field: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

impl SlicerValues {
    pub fn of(s: &Slicer) -> SlicerValues {
        SlicerValues { field: s.field.clone(), values: s.values.iter().map(shown).collect(), from: s.from.as_ref().map(shown), to: s.to.as_ref().map(shown) }
    }
}

/// A selection as the page sends it, with the visual it was made in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectionValues {
    pub visual: String,
    pub field: String,
    pub values: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub brushed: bool,
}

impl FilterValues {
    /// What the page sends for the filters that reach a visual.
    pub fn of(reach: &Reach) -> FilterValues {
        let values = |v: &[Literal]| v.iter().map(shown).collect();
        FilterValues {
            slicers: reach.slicers.iter().map(|s| SlicerValues::of(s)).collect(),
            selections: reach
                .cross
                .iter()
                .map(|c| SelectionValues { visual: c.visual.clone(), field: c.selection.field.clone(), values: values(&c.selection.values), brushed: c.selection.brushed })
                .collect(),
            path: Vec::new(),
            params: Default::default(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.slicers.is_empty() && self.selections.is_empty() && self.path.is_empty() && self.params.is_empty()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("filter values are always JSON")
    }

    /// Read `IQ-FILTERS`. Anything but this shape (an unknown key, a value that is not text, a
    /// slicer or selection with no value) is refused, and the message says what.
    pub fn from_json(text: &str) -> Result<FilterValues, String> {
        if text.trim().is_empty() {
            return Ok(FilterValues::default());
        }
        let f: FilterValues = serde_json::from_str(text).map_err(|e| format!("IQ-FILTERS is not the filters of contract 3: {e}"))?;
        f.whole()
    }

    /// These filters, when each has what it needs; or what one lacks.
    pub(crate) fn whole(self) -> Result<FilterValues, String> {
        let f = self;
        if let Some(s) = f.slicers.iter().find(|s| s.values.is_empty() && s.from.is_none() && s.to.is_none()) {
            return Err(format!("IQ-FILTERS has a slicer on {} with no value.", s.field));
        }
        if let Some(s) = f.slicers.iter().find(|s| !s.values.is_empty() && (s.from.is_some() || s.to.is_some())) {
            return Err(format!("IQ-FILTERS has a slicer on {} with values and a range: send one or the other.", s.field));
        }
        if let Some(s) = f.selections.iter().find(|s| s.values.is_empty()) {
            return Err(format!("IQ-FILTERS has a selection on {} with no value.", s.field));
        }
        Ok(f)
    }
}

/// The dimensions and measures `visual` draws, each a field of its query, or why it cannot ask yet. A field its kind does
/// not draw ([`Slot::drawn`]) is not asked for: grouping by it would split the marks the visual shows.
/// Each measure comes with how it is added up, which the visual may have chosen for the slot that holds it (T53).
fn bound<'f, F: Named>(visual: &Visual, fields: &'f [F]) -> Result<Bound<'f, F>, PlanError> {
    if visual.kind == VisualKind::Narrative {
        return told(visual, fields);
    }
    let mut dims: Vec<&F> = Vec::new();
    let mut measures: Vec<Measure<F>> = Vec::new();
    for &slot in Slot::drawn(visual.kind) {
        let Some(name) = slot.get(visual) else {
            if Slot::required(visual.kind).contains(&slot) {
                let what = if slot.wants_measure() { "a measure" } else { "a dimension" };
                return plan_error(format!("Needs {what}. Add one in Field wells, or choose another query."));
            }
            continue;
        };
        let Some(f) = fields.iter().find(|f| f.name() == name) else {
            let names: Vec<&str> = fields.iter().map(|f| f.name()).collect();
            return plan_error(format!("\"{name}\" is not a field of its query (fields: {}).", names.join(", ")));
        };
        if !slot.wants_measure() {
            dims.push(f);
            // The rows under the rows of a pivot table are columns of its answer, before the dimension across.
            if slot == Slot::Dim && visual.kind == VisualKind::Pivot {
                for level in &visual.drill {
                    dims.push(fields.iter().find(|f| f.name() == level).ok_or_else(|| PlanError { message: format!("\"{level}\" is not a field of its query.") })?);
                }
            }
        } else if let Some(agg) = added_up(f.kind(), visual.agg.get(slot.key()).copied()) {
            measures.push(Measure { field: f, agg, name: answer_name(visual, f.name()) });
        } else {
            return plan_error(format!("{} is a dimension. Choose a measure for {}, or count it.", f.label(), slot.key()));
        }
    }
    Ok((dims, measures))
}

/// What a narrative asks for: the fields its text and its slots name. An average comes with how many it is of, for the
/// whole to be worked out from its parts.
fn told<'f, F: Named>(visual: &Visual, fields: &'f [F]) -> Result<Bound<'f, F>, PlanError> {
    let (dims, named) = narrative::asked(visual, fields).map_err(|message| PlanError { message })?;
    if dims.is_empty() && named.is_empty() {
        return plan_error("Needs a field. Name one in its text, as in [value], or add one in Field wells.".to_string());
    }
    let mut measures: Vec<Measure<F>> = Vec::new();
    for (field, agg) in named {
        for agg in std::iter::once(agg).chain((agg == Aggregation::Avg).then_some(Aggregation::Count)) {
            let name = narrative::answer_name(field.name(), Some(agg));
            if !measures.iter().any(|m| m.name == name) {
                measures.push(Measure { field, agg, name });
            }
        }
    }
    Ok((dims, measures))
}

/// The measures a narrative adds up, each its own way: what [`crate::service::check`] accepts besides the model's.
pub(crate) fn told_measures(visual: &Visual, fields: &[QueryField]) -> Vec<(String, Aggregation)> {
    told(visual, fields).map(|(_, m)| m.into_iter().map(|m| (m.field.name.clone(), m.agg)).collect()).unwrap_or_default()
}

/// A measure of a statement: its field, how it is added up, and the answer's column.
struct Measure<'f, F> {
    field: &'f F,
    agg: Aggregation,
    name: String,
}

type Bound<'f, F> = (Vec<&'f F>, Vec<Measure<'f, F>>);

/// Whether `visual` can ask for data with the fields of its query: the page asks before it sends,
/// so a visual with an empty slot shows why on its card instead.
pub fn ready(visual: &Visual, fields: &[impl Named]) -> Result<(), PlanError> {
    bound(visual, fields).map(|_| ())
}

/// The most words a word cloud shows when its limit asks for no fewer.
pub const WORDS_SHOWN: u32 = 150;

/// The order and the limit (0 for none) `visual`'s statement has. A word cloud asks for its largest words first, and for
/// no more than it shows; with a Color by, or when it reads its values as text, a row is no word, so the drawing counts.
fn asked_for(visual: &Visual) -> (Sort, u32) {
    // A narrative's totals are of all the rows, and it finds the first and the last itself.
    if visual.kind == VisualKind::Narrative {
        return (Sort::Natural, 0);
    }
    // A map has a place for each, and draws all of them. A pivot table's order and rows are of its totals ([`crate::pivot`]).
    if matches!(visual.kind, VisualKind::Map | VisualKind::Pivot) {
        return (Sort::Natural, 0);
    }
    if visual.kind != VisualKind::Cloud {
        return (visual.sort, visual.limit);
    }
    let sort = if visual.sort == Sort::Natural { Sort::Desc } else { visual.sort };
    (sort, if visual.split || visual.dim2.is_some() { 0 } else if visual.limit == 0 { WORDS_SHOWN } else { visual.limit })
}

/// The statement `visual` sends over its `query` (whose fields are `fields`), with the filters
/// that reach it. The Backend's: the page never builds one (T39b).
pub fn plan(visual: &Visual, query: &sql::Query, fields: &[QueryField], filters: &Filters) -> Result<Planned, PlanError> {
    let field = |name: &str| fields.iter().find(|f| f.name == name);
    let (dims, measures) = bound(visual, fields)?;

    let mut items: Vec<SentItem> = dims.iter().map(|f| SentItem::Column { column: column(f), name: renamed(f) }).collect();
    items.extend(measures.iter().map(|m| SentItem::Aggregate { agg: m.agg.into(), arg: Some(column(m.field)), name: m.name.clone() }));

    let (mut filter, mut notes) = fixed(query, fields, [filters.page, visual.filter.as_ref()]);
    // The levels above the one shown keep to the values the reader picked.
    for (level, value) in visual.came_by() {
        let Some(f) = field(level) else { return plan_error(format!("\"{level}\" is not a field of its query.")) };
        filter.push(predicate(f, vec![literal_for(f, value)]));
    }
    let reached = reach(visual, &|name| field(name).is_some(), filters.slicers, filters.cross);
    for s in &reached.slicers {
        filter.extend(s.predicates(field(&s.field).expect("reach keeps the query's fields")));
    }
    for c in &reached.cross {
        filter.push(predicate(field(&c.selection.field).expect("reach keeps the query's fields"), c.selection.values.clone()));
    }
    notes.extend(reached.notes);

    let group_by: Vec<ColumnRef> = dims.iter().map(|f| column(f)).collect();
    let (sort, limit) = asked_for(visual);
    let order_by = match sort {
        Sort::Natural => Vec::new(),
        Sort::Asc | Sort::Desc => {
            let key = match measures.first() {
                Some(m) => ColumnRef { qualifier: None, name: m.name.clone() },
                None => column(dims[0]),
            };
            vec![OrderKey { key, descending: sort == Sort::Desc }]
        }
    };
    let limit = (limit > 0).then_some(u64::from(limit));
    let sent = Sent { items, from: query.from.clone(), joins: query.joins.clone(), filter, group_by, order_by, limit };
    Ok(Planned { sent, notes })
}

/// The query's own filters and the ones a page or a visual keeps, field to value; and the notes of those on a field
/// the query does not have.
fn fixed<const N: usize>(query: &sql::Query, fields: &[QueryField], kept: [Option<&BTreeMap<String, String>>; N]) -> (Vec<Predicate>, Vec<String>) {
    let (mut filter, mut notes) = (query.filter.clone(), Vec::new());
    for (name, value) in kept.into_iter().flatten().flatten() {
        match fields.iter().find(|f| f.name == *name) {
            Some(f) => filter.push(predicate(f, vec![literal_for(f, value)])),
            None => notes.push(not_filtered(name)),
        }
    }
    (filter, notes)
}

/// The statement of a paper page's rows (spec 117 §12.5): the fields it prints, one row for each row of its query,
/// with the page's fixed filters and the slicers on a field the query has, in the page's order.
pub fn detail(query: &sql::Query, fields: &[QueryField], paper: &crate::model::Paper, page: Option<&BTreeMap<String, String>>, slicers: &[Slicer]) -> Result<Planned, PlanError> {
    let mut items = Vec::new();
    for name in &crate::paper::used(paper) {
        match fields.iter().find(|f| f.name == *name) {
            Some(f) => items.push(SentItem::Column { column: column(f), name: renamed(f) }),
            None => return plan_error(format!("The page prints {name}, which its query does not have.")),
        }
    }
    // A page that prints no field still has a row for each of its query's.
    if items.is_empty() {
        items.extend(fields.first().map(|f| SentItem::Column { column: column(f), name: renamed(f) }));
    }
    let order_by = paper.order().filter_map(|(name, descending)| Some(OrderKey { key: column(fields.iter().find(|f| f.name == name)?), descending })).collect();
    let (mut filter, mut notes) = fixed(query, fields, [page]);
    for s in slicers {
        match fields.iter().find(|f| f.name == s.field) {
            Some(f) => filter.extend(s.predicates(f)),
            None => notes.push(not_filtered(&s.label)),
        }
    }
    let sent = Sent { items, from: query.from.clone(), joins: query.joins.clone(), filter, group_by: Vec::new(), order_by, limit: None };
    Ok(Planned { sent, notes })
}

/// The values of `f`, each once and in order, over `query` as it is.
pub fn distinct(f: &QueryField, query: &sql::Query) -> Sent {
    Sent {
        items: vec![SentItem::Column { column: column(f), name: renamed(f) }],
        from: query.from.clone(),
        joins: query.joins.clone(),
        filter: query.filter.clone(),
        group_by: vec![column(f)],
        order_by: vec![OrderKey { key: column(f), descending: false }],
        limit: None,
    }
}

/// [`distinct`] with how many rows have each value, among those `slicers` keep: what a filter offers (spec 124 R12). A
/// slicer on a field the query (whose fields are `fields`) does not have keeps every row, as it does for the visuals.
/// The Backend checks it and adds the reader's policies as it does a visual's.
pub fn counted(f: &QueryField, query: &sql::Query, fields: &[QueryField], slicers: &[Slicer]) -> Sent {
    let mut sent = distinct(f, query);
    sent.items.push(SentItem::Aggregate { agg: sql::Aggregate::Count, arg: Some(column(f)), name: format!("{}_rows", f.name) });
    for s in slicers {
        sent.filter.extend(fields.iter().find(|x| x.name == s.field).into_iter().flat_map(|x| s.predicates(x)));
    }
    sent
}

/// The lowest and the highest value of `f` over `query` as it is, in one row: the ends of a range's track. The Backend
/// checks it and adds the reader's policies, as it does for [`distinct`].
pub fn extent(f: &QueryField, query: &sql::Query) -> Sent {
    let end = |agg, end: &str| SentItem::Aggregate { agg, arg: Some(column(f)), name: format!("{}_{end}", f.name) };
    Sent {
        items: vec![end(sql::Aggregate::Min, "from"), end(sql::Aggregate::Max, "to")],
        from: query.from.clone(),
        joins: query.joins.clone(),
        filter: query.filter.clone(),
        group_by: Vec::new(),
        order_by: Vec::new(),
        limit: None,
    }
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

/// A value as a literal of the field's type: a number for a numeric field when it reads as one,
/// otherwise text. The type is the field's, never the sender's.
pub fn literal_for(f: &impl Named, value: &str) -> Literal {
    let numeric = matches!(f.ty(), ColumnType::Integer | ColumnType::Decimal);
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
