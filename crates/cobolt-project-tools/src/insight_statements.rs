// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **What a visual runs** (spec 117 §7.4, T52 follow-up): for an agent in the IDE, the three
//! statements the Studio's Query tab showed before datasets replaced it. They are the Backend's
//! and the IDE's to know, never the browser's (operator rule 2026-12-11), so they are answered by
//! `insight_describe` only.
//!
//! For each visual:
//! 1. **sent**: the statement the Backend builds for it from its dataset, its slots and its page's
//!    fixed filter, with no slicer or selection ([`cobolt_insight::service::statement_for`]), and its notes;
//! 2. **run**: that statement after the check and the policies, as the developer sees it: an
//!    Owner, every row policy's claim set to its `all_rows` value ([`cobolt_insight::service::run`]);
//! 3. **plan**: what each data program `DS-<source>` is asked for ([`cobolt_insight::exec::plan`]).
//!
//! A paper report page has one entry, `@rows`: the rows it prints, one for each of its query's (§12, T76).
//!
//! What stops a step is said in `problem`, or in `no_rows` when a policy leaves no rows.

use cobolt_insight::cross::FilterValues;
use cobolt_insight::fields::Catalog;
use cobolt_insight::flow::{Flow, Node};
use cobolt_insight::model::{DataSource, Insight, Page, Paper, RowSource, SemanticModel, Visual};
use cobolt_insight::service::{chosen_over, rows_statement, run, statement_for, Identity, Outcome, ROWS_VISUAL};
use cobolt_insight::sql::{self, Aggregate, Sent};
use serde_json::{json, Value};

/// The developer in the IDE: the claim of each row policy, the model's and each of `queries`' own, set to its value
/// for every row, where the policy gives one.
pub fn developer<'a>(model: Option<&'a SemanticModel>, queries: impl Iterator<Item = &'a Flow>) -> Identity {
    let mut id = Identity::default();
    let of_model = model.into_iter().flat_map(|m| m.row_policies.iter()).map(|p| (&p.claim, &p.all_rows));
    let of_queries = queries
        .flat_map(|f| f.nodes.iter())
        .filter_map(|n| if let Node::Output { row_policies, .. } = n { Some(row_policies) } else { None })
        .flatten()
        .map(|p| (&p.claim, &p.all_rows));
    for (claim, all) in of_model.chain(of_queries) {
        if let Some(all) = all {
            let values = id.claims.entry(claim.clone()).or_default();
            if !values.contains(all) {
                values.push(all.clone());
            }
        }
    }
    id
}

/// The statements of every visual of `insight` (or of visual `only`), over `sources` and `model`, capped at
/// `max_rows` as the Backend caps them.
pub fn statements(insight: &Insight, sources: &[DataSource], model: Option<&SemanticModel>, queries: &[cobolt_insight::flow::Curated], max_rows: u64, only: Option<&str>) -> Result<Vec<Value>, String> {
    let catalog = Catalog::new(sources, model).and_then(|c| c.with_curated(queries, cobolt_insight::formula::EvalContext::now())).map_err(|e| e.message)?;
    let identity = developer(model, queries.iter().map(|c| &c.flow));
    let mut out = Vec::new();
    for page in &insight.pages {
        if let Some((paper, RowSource::Query(query))) = page.paper.as_ref().map(|p| (p, &p.rows)).filter(|_| only.is_none_or(|id| id == ROWS_VISUAL)) {
            let mut entry = json!({ "page": page.id, "visual": ROWS_VISUAL, "title": page.name, "query": query });
            if let Err(problem) = rows(insight, page, paper, query, &catalog, &identity, max_rows, &mut entry) {
                entry["problem"] = json!(problem);
            }
            out.push(entry);
        }
        for visual in page.visuals.iter().filter(|v| only.is_none_or(|id| v.id == id)) {
            let mut entry = json!({ "page": page.id, "visual": visual.id, "title": visual.title, "query": visual.query });
            out.push(match one(insight, page, visual, &catalog, &identity, max_rows, &mut entry) {
                Ok(()) => entry,
                Err(problem) => {
                    entry["problem"] = json!(problem);
                    entry
                }
            });
        }
    }
    if let Some(id) = only {
        if out.is_empty() {
            let known: Vec<&str> = insight.pages.iter().flat_map(|p| p.visuals.iter().map(|v| v.id.as_str())).collect();
            return Err(format!("{} has no visual {id} (its visuals: {}).", insight.id, known.join(", ")));
        }
    }
    Ok(out)
}

fn parsed(insight: &Insight, id: &str) -> Result<sql::Query, String> {
    let query = insight.queries.iter().find(|q| q.id == id).ok_or_else(|| format!("The insight has no query {id}."))?;
    query.parsed().map_err(|e| format!("Its query does not read: {e}"))
}

fn one(insight: &Insight, page: &Page, visual: &Visual, catalog: &Catalog, identity: &Identity, max_rows: u64, entry: &mut Value) -> Result<(), String> {
    let parsed = parsed(insight, &visual.query)?;
    let sent = statement_for(insight, page, visual, &parsed, catalog, &FilterValues::default()).map_err(|(_, r)| r.message)?;
    described(sent, &parsed, catalog, &chosen_over(visual, &parsed, catalog), identity, max_rows, entry)
}

#[allow(clippy::too_many_arguments)]
fn rows(insight: &Insight, page: &Page, paper: &Paper, query: &str, catalog: &Catalog, identity: &Identity, max_rows: u64, entry: &mut Value) -> Result<(), String> {
    let parsed = parsed(insight, query)?;
    let sent = rows_statement(insight, page, paper, query, &parsed, catalog, &[]).map_err(|(_, r)| r.message)?;
    described(sent, &parsed, catalog, &[], identity, max_rows, entry)
}

fn described((sent, notes): (Sent, Vec<String>), parsed: &sql::Query, catalog: &Catalog, chosen: &[(String, Aggregate)], identity: &Identity, max_rows: u64, entry: &mut Value) -> Result<(), String> {
    entry["sent"] = json!(sent.to_string());
    entry["notes"] = json!(notes);
    match run(&sent, parsed, catalog, chosen, identity, max_rows).map_err(|r| r.message)? {
        Outcome::NoRows { reason } => entry["no_rows"] = json!(reason),
        Outcome::Run { statement, notes, restricted } => {
            entry["run"] = json!(statement.to_string());
            entry["run_notes"] = json!(notes);
            if !restricted.is_empty() {
                entry["restricted"] = json!(restricted.iter().map(|(f, how)| format!("{f}: {how:?}")).collect::<Vec<_>>());
            }
            let exec = cobolt_insight::exec::plan(&statement, catalog).map_err(|r| r.message)?;
            entry["plan"] = json!(exec
                .requests
                .iter()
                .map(|r| json!({
                    "program": format!("DS-{}", r.source),
                    "table": r.table,
                    "alias": r.alias,
                    "fields": r.fields,
                    "filters": r.filters.iter().map(|f| format!("{} {} {}", f.field, f.op(), f.values.join(", "))).collect::<Vec<_>>(),
                    "limit": r.limit,
                }))
                .collect::<Vec<_>>());
        }
    }
    Ok(())
}
