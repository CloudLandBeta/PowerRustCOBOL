// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! *Convert to Queries* (spec 118 T27): an insight made on a semantic model, moved to queries of the project. Each stored
//! query of its draft that reads the data sources' tables becomes a query of its own, with the same rows, fields and
//! policies ([`cobolt_insight::flow::from_query`]); the draft then reads those, under the same ids, and names no model.
//! Every visual and filter stays as it is. All of it or nothing: a query that cannot convert refuses the insight, and
//! nothing is written. The model and the published versions stay as they are, and the draft as it was is kept beside the
//! new one ([`BACKUP`]).

use cobolt_insight::fields::Catalog;
use cobolt_insight::flow::{self, Curated};
use cobolt_insight::formula::EvalContext;
use cobolt_insight::state::Actor;
use serde_json::{json, Value};

use crate::host::ProjectHost;
use crate::insight::{failed, InsightError};
use crate::insight_draft::{self as draft, Changed, History, Target};
use crate::ProjectRoot;

/// The draft as it was before its conversion, in the insight's folder. Not a `.cins`, so it is no insight of the project.
pub const BACKUP: &str = "insight.cins.before-queries";

/// A query the conversion wrote, and which of the insight's queries now read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    /// The insight's queries, by the names people gave them.
    pub reads: Vec<String>,
    /// The project's query: its name and its file.
    pub flow: String,
    pub file: String,
    /// What the developer should look at.
    pub notes: Vec<String>,
}

pub struct Outcome {
    pub changed: Changed,
    pub made: Vec<Made>,
}

impl Outcome {
    pub fn to_json(&self) -> Value {
        let mut v = self.changed.to_json();
        v["queries"] = json!(self.made.iter().map(|m| json!({"query": m.flow, "file": m.file, "reads": m.reads, "notes": m.notes})).collect::<Vec<_>>());
        v
    }
}

/// Why an insight does not convert, each reason on its line.
fn refused(why: Vec<String>) -> InsightError {
    failed(format!("The insight stays on its model:\n- {}", why.join("\n- ")))
}

/// Moves the draft of `id` from its model to queries.
pub fn to_queries<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, id: &str, actor: &Actor, history: &mut History) -> Result<Outcome, InsightError> {
    draft::changeable(host, root, id, actor)?;
    let d = crate::insight::read_draft(root, id).map_err(refused)?;
    if d.model.is_none() {
        return Err(failed("This insight has no model: it reads queries already."));
    }
    let catalog = d.catalog().map_err(|e| refused(vec![e.message]))?;
    let mut taken: Vec<String> = d.sources.iter().map(|s| s.table.name.to_ascii_lowercase()).collect();
    taken.extend(crate::insight_flow::names(root)?.into_iter().map(|(n, _)| n.to_ascii_lowercase()));
    let free = |n: &str| !taken.iter().any(|t| t == n) && !root.dir().join(crate::insight_flow::FLOWS_DIR).join(format!("{n}.cflow")).exists();

    let mut problems = Vec::new();
    let mut made: Vec<(cobolt_insight::sql::Query, flow::Converted, Made)> = Vec::new();
    let mut after = d.insight.clone();
    after.model = None;
    let mut patch = Vec::new();
    for (i, q) in d.insight.queries.iter().enumerate() {
        let parsed = match q.parsed() {
            Ok(p) => p,
            Err(e) => {
                problems.push(format!("{}: {e}", q.name));
                continue;
            }
        };
        if std::iter::once(&parsed.from).chain(parsed.joins.iter().map(|j| &j.table)).all(|t| catalog.curated_of(&t.table).is_some()) {
            continue;
        }
        let name = match made.iter_mut().find(|(p, _, _)| *p == parsed) {
            Some((_, _, m)) => {
                m.reads.push(q.name.clone());
                m.flow.clone()
            }
            None => {
                let name = logical_name(&q.name, &q.id, |n| free(n) && !made.iter().any(|(_, _, m)| m.flow == n));
                match flow::from_query(&parsed, &catalog, &name, &q.name) {
                    Ok(c) => {
                        let file = format!("{}/{name}.cflow", crate::insight_flow::FLOWS_DIR);
                        let notes = c.notes.clone();
                        made.push((parsed, c, Made { reads: vec![q.name.clone()], flow: name.clone(), file, notes }));
                    }
                    Err(e) => problems.push(format!("{}: {e}", q.name)),
                }
                name
            }
        };
        let entry = draft::query_of_flow(&q.id, &q.name, &name);
        after.queries[i] = serde_json::from_value(entry.clone()).map_err(|e| failed(e.to_string()))?;
        patch.push(json!({"op": "replace", "path": format!("/queries/{i}"), "value": entry}));
    }
    // The draft as it would be, read as the Backend will read it.
    let mut curated: Vec<Curated> = d.curated.clone();
    for (_, c, m) in &made {
        match Curated::new(c.flow.clone(), &d.sources, &cobolt_insight::enrich::Providers::product()) {
            Ok(c) => curated.push(c),
            Err(found) => problems.extend(found.iter().map(|p| format!("{}: {p}", m.reads[0]))),
        }
    }
    if problems.is_empty() {
        match Catalog::new(&d.sources, None).and_then(|c| c.with_curated(&curated, EvalContext::now())) {
            Ok(c) => problems.extend(cobolt_insight::validate::validate(&after, &c).iter().map(|i| i.to_string())),
            Err(e) => problems.push(e.message),
        }
    }
    if !problems.is_empty() {
        return Err(refused(problems));
    }
    let path = crate::insight::draft_path(root, id)?;
    let backup = path.with_file_name(BACKUP);
    std::fs::copy(&path, &backup).map_err(|e| failed(format!("{}: {e}", backup.display())))?;
    let mut written = Vec::new();
    for (_, c, m) in &made {
        crate::insight_flow::write_new(host, root, &c.flow)?;
        written.push(m.file.clone());
    }
    patch.push(json!({"op": "remove", "path": "/model"}));
    let mut changed = draft::apply_patch(host, root, id, actor, Target::Draft, &json!(patch), history)?;
    changed.written.extend(written);
    Ok(Outcome { changed, made: made.into_iter().map(|(_, _, m)| m).collect() })
}

/// The project's insights whose draft is on a model and may be changed: what [`all_to_queries`] converts.
pub fn on_models<H: ProjectHost + ?Sized>(host: &H, root: &ProjectRoot, drafts: &[String], actor: &Actor) -> Vec<String> {
    drafts
        .iter()
        .filter_map(|rel| {
            let text = std::fs::read_to_string(root.dir().join(rel)).ok()?;
            cobolt_insight::model::Insight::from_json(&text).ok()?.model?;
            let id = std::path::Path::new(rel).parent()?.file_name()?.to_str()?.to_string();
            draft::changeable(host, root, &id, actor).is_ok().then_some(id)
        })
        .collect()
}

/// [`to_queries`] on each insight of `ids`. One that cannot convert stays on its model; the others convert.
pub fn all_to_queries<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, ids: &[String], actor: &Actor) -> Vec<(String, Result<Outcome, InsightError>)> {
    ids.iter().map(|id| (id.clone(), to_queries(host, root, id, actor, &mut History::default()))).collect()
}

/// A free query name made from what people call it (`Sales (all sources)` → `sales_all_sources`), or from `id`.
fn logical_name(name: &str, id: &str, free: impl Fn(&str) -> bool) -> String {
    let worded = |s: &str| {
        let mut out = String::new();
        for c in s.chars() {
            if c.is_ascii_alphanumeric() {
                out.push(c.to_ascii_lowercase());
            } else if !out.is_empty() && !out.ends_with('_') {
                out.push('_');
            }
        }
        // A name of this length can be materialized too.
        out.trim_start_matches(|c: char| !c.is_ascii_lowercase()).chars().take(cobolt_insight::extract::MAX_NAME - 3).collect::<String>().trim_end_matches('_').to_string()
    };
    let base = [worded(name), worded(id)].into_iter().find(|s| !s.is_empty()).unwrap_or_else(|| "query".into());
    if free(&base) {
        return base;
    }
    (2..).map(|n| format!("{base}_{n}")).find(|n| free(n)).expect("a number is free")
}

#[cfg(test)]
mod tests {
    use super::logical_name;

    #[test]
    fn a_query_is_named_after_what_people_call_it() {
        assert_eq!(logical_name("Sales (all sources)", "q-1", |_| true), "sales_all_sources");
        assert_eq!(logical_name("2026 — Vendas", "q-1", |_| true), "vendas");
        assert_eq!(logical_name("売上", "q-sales", |_| true), "q_sales");
        assert_eq!(logical_name("LEDGER", "q-1", |n| n != "ledger" && n != "ledger_2"), "ledger_3");
        assert_eq!(logical_name("売上", "9", |_| true), "query");
        assert!(logical_name(&"long name ".repeat(9), "q", |_| true).len() <= cobolt_insight::extract::MAX_NAME - 3);
    }
}
