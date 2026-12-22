// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Editing the insight's filters (spec 124 R10, R11), for the Studio's editor and the agent tool alike: which fields a
//! new filter may have, the filter itself, and the JSON Patch that writes it in the draft.

use serde_json::{json, Value};

use crate::fields::QueryField;
use crate::model::insight::{FilterDefault, FilterKind, Insight, InsightFilter};
use crate::validate::default_problem;

/// The fields a new filter may have: each field of the insight's queries once, by name, that has no filter yet.
/// `fields` is every query's fields, in the insight's order.
pub fn free<'a>(insight: &Insight, fields: &'a [QueryField]) -> Vec<&'a QueryField> {
    let mut out: Vec<&QueryField> = Vec::new();
    for f in fields {
        if !insight.filters.iter().any(|x| x.field == f.name) && !out.iter().any(|x| x.name == f.name) {
            out.push(f);
        }
    }
    out
}

/// What a new filter is asked to be; what is left out is the field's own.
#[derive(Debug, Clone, Default)]
pub struct New<'a> {
    pub field: &'a str,
    pub label: Option<&'a str>,
    pub kind: Option<FilterKind>,
    pub default: Option<FilterDefault>,
}

/// The filter `new` asks for, with an id of its own, or why the insight cannot have it.
pub fn make(insight: &Insight, fields: &[QueryField], new: New) -> Result<InsightFilter, String> {
    if let Some(f) = insight.filters.iter().find(|f| f.field == new.field) {
        return Err(format!("{} has a filter already ({}). A field has one filter.", new.field, f.id));
    }
    let found: Vec<&QueryField> = fields.iter().filter(|f| f.name == new.field).collect();
    let Some(first) = found.first() else {
        let names: Vec<&str> = free(insight, fields).iter().map(|f| f.name.as_str()).collect();
        return Err(format!("{} is not a field of the insight's queries (fields without a filter: {}).", new.field, names.join(", ")));
    };
    let kind = new.kind.unwrap_or_else(|| FilterKind::for_type(first.ty));
    if !found.iter().all(|f| kind.fits(f.ty)) {
        let wants = if kind == FilterKind::Range { "a number" } else { "a date" };
        return Err(format!("A {} is for {wants}; {} is not one in every query that has it.", kind.name(), new.field));
    }
    if let Some(problem) = new.default.as_ref().and_then(|d| default_problem(kind, d)) {
        return Err(format!("The default: {problem}"));
    }
    let base = format!("f-{}", new.field.replace('_', "-"));
    let id = std::iter::once(base.clone()).chain((2..).map(|n| format!("{base}-{n}"))).find(|id| !insight.filters.iter().any(|f| &f.id == id)).unwrap_or(base);
    let label = new.label.map(str::trim).filter(|l| !l.is_empty()).unwrap_or(&first.label).to_string();
    Ok(InsightFilter { id, field: new.field.to_string(), label, kind, default: new.default })
}

/// The patch that adds `filter` after the others. A draft without a filter has no `filters`, so the first one makes it.
pub fn add_patch(insight: &Insight, filter: &InsightFilter) -> Value {
    if insight.filters.is_empty() {
        json!([{ "op": "add", "path": "/filters", "value": [filter] }])
    } else {
        json!([{ "op": "add", "path": "/filters/-", "value": filter }])
    }
}

/// Where the filter `id` is, or that the insight has none of that id.
pub fn index_of(insight: &Insight, id: &str) -> Result<usize, String> {
    insight.filters.iter().position(|f| f.id == id).ok_or_else(|| format!("The insight has no filter {id}."))
}
