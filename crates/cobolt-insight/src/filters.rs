// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Editing the insight's filters (spec 124 R10, R11), for the Studio's editor and the agent tool alike: which fields a
//! new filter may have, the filter itself, and the JSON Patch that writes it in the draft.

use serde_json::{json, Value};

use crate::fields::QueryField;
use crate::model::insight::{FilterDefault, FilterKind, FiltersAt, Insight, InsightFilter};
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

/// What a new filter is asked to be; what is left out is the field's own. Without a `default` it starts as its kind does
/// ([`FilterDefault::of_new`]); an empty one is every row.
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
    if let Some(problem) = new.default.as_ref().filter(|d| **d != FilterDefault::default()).and_then(|d| default_problem(kind, d)) {
        return Err(format!("The default: {problem}"));
    }
    let default = new.default.map_or_else(|| FilterDefault::of_new(kind), |d| Some(d).filter(|d| *d != FilterDefault::default()));
    let base = format!("f-{}", new.field.replace('_', "-"));
    let id = std::iter::once(base.clone()).chain((2..).map(|n| format!("{base}-{n}"))).find(|id| !insight.filters.iter().any(|f| &f.id == id)).unwrap_or(base);
    let label = new.label.map(str::trim).filter(|l| !l.is_empty()).unwrap_or(&first.label).to_string();
    Ok(InsightFilter { id, field: new.field.to_string(), label, kind, default, param: None })
}

/// The patch that adds `filter` after the others. A draft without a filter has no `filters`, so the first one makes it,
/// and puts them in the panel at the page's left unless the draft says where they go.
pub fn add_patch(insight: &Insight, filter: &InsightFilter) -> Value {
    if insight.filters.is_empty() {
        let mut patch = json!([{ "op": "add", "path": "/filters", "value": [filter] }]);
        if insight.filters_at.is_none() {
            patch.as_array_mut().expect("a list").push(place_patch(FiltersAt::Panel));
        }
        patch
    } else {
        json!([{ "op": "add", "path": "/filters/-", "value": filter }])
    }
}

/// The operation that puts the filters at `at`.
pub fn place_patch(at: FiltersAt) -> Value {
    json!({ "op": "add", "path": "/filters_at", "value": at.name() })
}

/// The patch that moves the filter `id` one place up or down the list; nothing for one that is at that end already.
pub fn move_patch(insight: &Insight, id: &str, up: bool) -> Result<Value, String> {
    let i = index_of(insight, id)?;
    let j = if up { i.checked_sub(1) } else { Some(i + 1).filter(|j| *j < insight.filters.len()) };
    Ok(match j {
        None => json!([]),
        Some(j) => json!([
            { "op": "replace", "path": format!("/filters/{i}"), "value": insight.filters[j] },
            { "op": "replace", "path": format!("/filters/{j}"), "value": insight.filters[i] },
        ]),
    })
}

/// Where the filter `id` is, or that the insight has none of that id.
pub fn index_of(insight: &Insight, id: &str) -> Result<usize, String> {
    insight.filters.iter().position(|f| f.id == id).ok_or_else(|| format!("The insight has no filter {id}."))
}
