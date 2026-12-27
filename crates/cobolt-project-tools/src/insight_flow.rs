// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **A prep flow, as the Studio's Data mode changes it** (spec 118 R5, R8; T14).
//!
//! A flow is a file `insights/flows/<name>.cflow` the manifest lists under `[files] flows` (R1). The Studio never
//! writes it: it sends JSON Patches here, and the IDE writes the result, as it does an insight's draft
//! ([`crate::insight_draft`]).
//!
//! - [`list`] the project's flows, each with how many problems it has; [`names`] only their names and labels.
//! - [`open`] a flow: its definition, what the engine infers for each step (its columns, the curated fields, the
//!   problems), and the project's data sources the palette offers.
//! - [`create`] a blank flow, listed in the manifest.
//! - [`apply_patch`], [`undo`] and [`redo`]: the patch is applied whole or not at all, and the result must be a flow
//!   of the same name; it is written in its canonical form. Problems are answered with the result, not refused: a
//!   flow may be unfinished, and Publish refuses it (R10).
//! - [`preview`] a step's rows (R8): the flow run up to that step over each source's first [`SAMPLE_ROWS`] rows,
//!   read by the IDE with the credentials it keeps. The Studio is given values only, never a query.

use std::path::{Path, PathBuf};

use cobolt_insight::enrich::Providers;
use cobolt_insight::flow::{Analysis, Flow, FlowContext, FLOW_FORMAT};
use cobolt_insight::model::{is_logical_name, DataSource};
use serde_json::{json, Value};

use crate::host::{FileList, ProjectHost};
use crate::insight::{failed, refuse_unsaved, rel, write_atomically, InsightError};
use crate::insight_draft::History;
use crate::root::ProjectRoot;

/// Where a new flow is written.
pub const FLOWS_DIR: &str = "insights/flows";
/// The rows of each source a preview reads.
pub const SAMPLE_ROWS: usize = 1000;
/// The rows of a step a preview answers.
pub const PREVIEW_LIMIT: usize = 200;

/// The key of a flow's changes in the Studio's [`History`], apart from the insights'.
fn key(name: &str) -> String {
    format!("flow:{name}")
}

fn bad_name(name: &str) -> InsightError {
    InsightError::Invalid(vec![format!("“{name}” is not a query's name: letters, digits and _, starting with a letter, as a table's name")])
}

/// The project's data sources and enrichment providers (the product's and its reference tables), and the problems of
/// those that cannot be read.
fn sources(root: &ProjectRoot) -> Result<(Vec<DataSource>, Providers, Vec<String>), InsightError> {
    let view = cobolt_compiler::project_manifest_view(root.manifest()).map_err(failed)?;
    Ok(sources_of(root, &view.datasources, &view.references))
}

/// [`sources`] for the lists given.
fn sources_of(root: &ProjectRoot, datasources: &[String], references: &[String]) -> (Vec<DataSource>, Providers, Vec<String>) {
    let (mut out, mut problems) = (Vec::new(), Vec::new());
    for r in datasources {
        let text = root.resolve(r).and_then(|p| std::fs::read_to_string(p).map_err(|e| e.to_string()));
        match text.and_then(|t| DataSource::from_toml(&t).map_err(|e| e.to_string())) {
            Ok(ds) => out.push(ds),
            Err(e) => problems.push(format!("{r}: {e}")),
        }
    }
    crate::insight_source::declare_pictures(root.dir(), &mut out);
    let (providers, provider_problems) = crate::insight_reference::providers_listed(root, references);
    problems.extend(provider_problems);
    (out, providers, problems)
}

/// The manifest's flows: `(name, project-relative path)`, the name being the file's.
fn listed(root: &ProjectRoot) -> Result<Vec<(String, String)>, InsightError> {
    let view = cobolt_compiler::project_manifest_view(root.manifest()).map_err(failed)?;
    Ok(view.flows.iter().map(|r| (Path::new(r).file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string(), r.clone())).collect())
}

/// The file of the flow `name`, which the manifest lists.
fn path_of(root: &ProjectRoot, name: &str) -> Result<PathBuf, InsightError> {
    if !is_logical_name(name) {
        return Err(bad_name(name));
    }
    let (_, r) = listed(root)?.into_iter().find(|(n, _)| n == name).ok_or_else(|| failed(format!("The project has no query {name}.")))?;
    root.resolve(&r).map_err(failed)
}

fn read(root: &ProjectRoot, path: &Path) -> Result<(String, Flow), InsightError> {
    let text = std::fs::read_to_string(path).map_err(|e| failed(format!("{}: {e}", rel(root, path))))?;
    let flow = Flow::from_json(&text).map_err(|e| InsightError::Invalid(vec![format!("{}: {e}", rel(root, path))]))?;
    Ok((text, flow))
}

/// What the engine infers, as the Studio draws it: each step's columns, the curated fields and the problems.
pub fn analysis_json(flow: &Flow, a: &Analysis) -> Value {
    let column = |c: &cobolt_insight::flow::SchemaColumn| json!({"name": c.name, "type": c.ty, "sensitivity": c.sensitivity, "hidden": c.hidden});
    let schemas: serde_json::Map<String, Value> =
        flow.nodes.iter().filter_map(|n| a.schema(n.id()).map(|s| (n.id().to_string(), Value::Array(s.iter().map(column).collect())))).collect();
    json!({
        "order": a.order.iter().map(|&i| flow.nodes[i].id()).collect::<Vec<_>>(),
        "schemas": schemas,
        "output": a.output,
        "fields": a.fields.iter().map(|f| json!({
            "name": f.name, "column": f.column, "label": f.label, "role": f.role, "agg": f.agg, "format": f.format,
            "better": f.better, "synonyms": f.synonyms, "sensitivity": f.sensitivity, "type": f.ty,
        })).collect::<Vec<_>>(),
        "problems": a.problems.iter().map(|p| json!({"node": p.node, "path": p.path, "message": p.message, "text": p.to_string()})).collect::<Vec<_>>(),
    })
}

/// A flow as the IDE's tree lists it (spec 118 R11, T18).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowRow {
    /// The `.cflow`, project-relative.
    pub rel: String,
    /// The file's name, which is the flow's.
    pub name: String,
    pub label: String,
    pub steps: usize,
    /// What the engine finds, each as its text: a flow may be unfinished (R10).
    pub problems: Vec<String>,
    /// Why the file cannot be read; it has no steps or problems then.
    pub unreadable: Option<String>,
}

/// Every flow of the manifest, each read and checked as the Studio checks it. Never fails for one flow: a file that
/// cannot be read is a row with the reason. Answers with the problems of the data sources and tables the flows read.
pub fn rows(root: &ProjectRoot) -> Result<(Vec<FlowRow>, Vec<String>), InsightError> {
    let view = cobolt_compiler::project_manifest_view(root.manifest()).map_err(failed)?;
    Ok(rows_listed(root, &view.datasources, &view.flows, &view.references))
}

/// [`rows`] for the lists given, as the IDE holds them: the data sources, the flows and the reference tables.
pub fn rows_listed(root: &ProjectRoot, datasources: &[String], flows: &[String], references: &[String]) -> (Vec<FlowRow>, Vec<String>) {
    let (ds, providers, problems) = sources_of(root, datasources, references);
    let refs = providers.refs();
    let rows = flows
        .iter()
        .map(|r| (Path::new(r).file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string(), r.clone()))
        .map(|(name, r)| match root.resolve(&r).map_err(failed).and_then(|p| read(root, &p)) {
            Ok((_, f)) => {
                let a = f.analyze(&FlowContext { sources: &ds, providers: &refs });
                FlowRow { rel: r, name, label: f.label.clone(), steps: f.nodes.len(), problems: a.problems.iter().map(|p| p.to_string()).collect(), unreadable: None }
            }
            Err(e) => FlowRow { rel: r, name, label: String::new(), steps: 0, problems: Vec::new(), unreadable: Some(e.to_string()) },
        })
        .collect();
    (rows, problems)
}

/// The project's queries (its flows) as the Studio's catalog reads them (spec 124 T2): each flow that checks with its
/// curated fields, `{"flow", "fields"}`, and why each other cannot be read yet. The Studio resolves a visual's fields
/// from these, as Publish does, without running a flow in the browser.
pub fn catalog_entries(root: &ProjectRoot, datasources: &[String], flows: &[String], references: &[String]) -> (Vec<Value>, Vec<String>) {
    let (ds, providers, mut problems) = sources_of(root, datasources, references);
    let refs = providers.refs();
    let mut out = Vec::new();
    for r in flows {
        match root.resolve(r).map_err(failed).and_then(|p| read(root, &p)) {
            Ok((_, f)) => {
                let a = f.analyze(&FlowContext { sources: &ds, providers: &refs });
                if a.is_ok() {
                    out.push(json!({"flow": f, "fields": a.fields}));
                } else {
                    problems.extend(a.problems.iter().map(|p| format!("{r}: {p}")));
                }
            }
            Err(e) => problems.push(e.to_string()),
        }
    }
    (out, problems)
}

/// The project's flows.
pub fn list(root: &ProjectRoot) -> Result<Value, InsightError> {
    let (rows, mut problems) = rows(root)?;
    let mut flows = Vec::new();
    for f in rows {
        match f.unreadable {
            None => flows.push(json!({"name": f.name, "label": f.label, "rel": f.rel, "problems": f.problems.len()})),
            Some(e) => problems.push(e),
        }
    }
    Ok(json!({"flows": flows, "problems": problems}))
}

/// The project's flows by name and label only, in the manifest's order, without running the engine: what the Studio's
/// list and its session need. A flow whose file cannot be read is listed by its name, its label empty.
pub fn names(root: &ProjectRoot) -> Result<Vec<(String, String)>, InsightError> {
    Ok(listed(root)?
        .into_iter()
        .map(|(name, r)| {
            let label = root.resolve(&r).ok().and_then(|p| read(root, &p).ok()).map(|(_, f)| f.label).unwrap_or_default();
            (name, label)
        })
        .collect())
}

/// A flow, with what the engine infers, and the sources and enrichment providers the palette offers.
pub fn open(root: &ProjectRoot, name: &str) -> Result<Value, InsightError> {
    let path = path_of(root, name)?;
    let (_, flow) = read(root, &path)?;
    let (ds, providers, problems) = sources(root)?;
    let refs = providers.refs();
    let a = flow.analyze(&FlowContext { sources: &ds, providers: &refs });
    let palette: Vec<Value> = ds
        .iter()
        .map(|d| {
            json!({
                "name": d.name, "table": d.table.name,
                "columns": d.table.columns.iter().map(|c| json!({"name": c.name, "type": c.kind, "hidden": c.hidden})).collect::<Vec<_>>(),
            })
        })
        .collect();
    let doc: Value = serde_json::from_str(&flow.to_json()).map_err(failed)?;
    Ok(json!({"name": name, "rel": rel(root, &path), "flow": doc, "analysis": analysis_json(&flow, &a), "sources": palette, "sourceProblems": problems, "providers": cobolt_insight::enrich::catalogue(&refs)}))
}

/// A blank flow named `name`, written under [`FLOWS_DIR`] and listed in the manifest. Its name is a table's name to
/// the insights that read it, so it may not be one a data source has.
pub fn create<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, name: &str, label: &str) -> Result<Value, InsightError> {
    free_name(root, name)?;
    let label = if label.trim().is_empty() { name.replace('_', " ") } else { label.trim().to_string() };
    let doc = json!({"format": FLOW_FORMAT, "name": name, "label": label, "nodes": []});
    let flow = Flow::from_json(&doc.to_string()).map_err(failed)?;
    write_new(host, root, &flow)?;
    open(root, name)
}

/// *New query* from a data source (spec 124 R8): the flow `name` reads `source` whole and outputs every visible
/// column. A number that is not one of the table's keys is a *measure* added up by sum; every other column is a
/// *dimension*, labelled from its name (`order_date` → *Order date*).
pub fn create_from_source<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, name: &str, label: &str, source: &str) -> Result<Value, InsightError> {
    free_name(root, name)?;
    let (ds, _, _) = sources(root)?;
    let d = ds.iter().find(|d| d.name.eq_ignore_ascii_case(source)).ok_or_else(|| failed(format!("The project has no data source {source}.")))?;
    // Unlabelled, the query is called by the name the operator gave it (`revenue_by_month` → *revenue by month*).
    let label = if label.trim().is_empty() { name.replace('_', " ") } else { label.trim().to_string() };
    let fields: Vec<Value> = d
        .table
        .columns
        .iter()
        .filter(|c| !c.hidden)
        .map(|c| {
            let words: Vec<&str> = c.name.split('_').filter(|w| !w.is_empty()).collect();
            let shown = words.join(" ");
            let mut chars = shown.chars();
            let shown: String = chars.next().map(|f| f.to_uppercase().chain(chars).collect()).unwrap_or_default();
            let key = d.table.keys.iter().any(|k| k.eq_ignore_ascii_case(&c.name));
            let number = matches!(c.kind, cobolt_insight::model::ColumnType::Integer | cobolt_insight::model::ColumnType::Decimal);
            if number && !key {
                json!({"column": c.name, "label": shown, "role": "measure", "agg": "sum"})
            } else {
                json!({"column": c.name, "label": shown, "role": "dimension"})
            }
        })
        .collect();
    let id = d.table.name.to_ascii_lowercase();
    let doc = json!({"format": FLOW_FORMAT, "name": name, "label": label, "nodes": [
        {"id": id, "kind": "source", "source": d.name},
        {"id": "out", "kind": "output", "inputs": [id], "fields": fields},
    ]});
    let flow = Flow::from_json(&doc.to_string()).map_err(failed)?;
    write_new(host, root, &flow)?;
    open(root, name)
}

/// *Convert to flow* (spec 118 R29, T24): the model `model` (its project path) written as the flow `name`, one Source
/// per table it reads, its joins and an Output with its fields and policies ([`cobolt_insight::flow::from_model`]).
/// The model stays as it is. The answer is the flow as [`open`] gives it, with `notes`: each join that may repeat
/// rows, which the developer should check.
pub fn from_model<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, model: &str, name: &str, label: &str) -> Result<Value, InsightError> {
    free_name(root, name)?;
    let text = std::fs::read_to_string(root.resolve(model).map_err(failed)?).map_err(|e| failed(format!("{model}: {e}")))?;
    let m = cobolt_insight::model::SemanticModel::from_toml(&text).map_err(|e| failed(format!("{model}: {e}")))?;
    let (ds, _, problems) = sources(root)?;
    let converted = cobolt_insight::flow::from_model(&m, &ds, name, label).map_err(|e| {
        // A data source that does not read is the likelier cause of a table it cannot find.
        if problems.is_empty() { failed(e) } else { failed(format!("{e} ({})", problems.join("; "))) }
    })?;
    write_new(host, root, &converted.flow)?;
    let mut v = open(root, name)?;
    v["notes"] = json!(converted.notes);
    v["model"] = json!(model);
    Ok(v)
}

/// Refuses `name` for a new flow: not a logical name, a flow's already, or a data source's table.
fn free_name(root: &ProjectRoot, name: &str) -> Result<(), InsightError> {
    if !is_logical_name(name) {
        return Err(bad_name(name));
    }
    if listed(root)?.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
        return Err(failed(format!("The project has a query {name} already.")));
    }
    if let Some(ds) = sources(root)?.0.iter().find(|d| d.table.name.eq_ignore_ascii_case(name)) {
        return Err(failed(format!("{name} is {}'s table; a query needs a name of its own.", ds.name)));
    }
    Ok(())
}

/// Writes a new flow's file under [`FLOWS_DIR`] and lists it in the manifest.
pub(crate) fn write_new<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, flow: &Flow) -> Result<(), InsightError> {
    let r = format!("{FLOWS_DIR}/{}.cflow", flow.name);
    let path = root.dir().join(&r);
    if path.exists() {
        return Err(failed(format!("{r} exists; add it to the project, or choose another name.")));
    }
    std::fs::create_dir_all(root.dir().join(FLOWS_DIR)).map_err(|e| failed(format!("{FLOWS_DIR}: {e}")))?;
    write_atomically(&path, flow.to_json().as_bytes()).map_err(|e| failed(format!("{r}: {e}")))?;
    host.record(&r, FileList::Flows).map_err(failed)?;
    host.written(&[path]);
    Ok(())
}

/// The answer to a change: the flow as it is now, whether it changed, the undo and redo counts, the files written.
fn changed(root: &ProjectRoot, name: &str, did: bool, written: Vec<String>, history: &History) -> Result<Value, InsightError> {
    let mut v = open(root, name)?;
    let (undo, redo) = history.counts(&key(name));
    v["changed"] = json!(did);
    v["undo"] = json!(undo);
    v["redo"] = json!(redo);
    v["written"] = json!(written);
    Ok(v)
}

/// Applies `patch` to the flow `name`.
pub fn apply_patch<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, name: &str, patch: &Value, history: &mut History) -> Result<Value, InsightError> {
    let path = path_of(root, name)?;
    refuse_unsaved(host, root, std::slice::from_ref(&path))?;
    let (before, _) = read(root, &path)?;
    let doc: Value = serde_json::from_str(&before).map_err(|e| InsightError::Invalid(vec![format!("{}: {e}", rel(root, &path))]))?;
    let patched = crate::json_patch::apply(&doc, patch).map_err(|e| InsightError::Invalid(vec![e]))?;
    let flow = Flow::from_json(&patched.to_string()).map_err(|e| InsightError::Invalid(vec![e.to_string()]))?;
    if flow.name != name {
        return Err(InsightError::Invalid(vec![format!("name: a query's name is its file's, “{name}”; it cannot be changed here")]));
    }
    let after = flow.to_json();
    if after == before {
        return changed(root, name, false, Vec::new(), history);
    }
    write_atomically(&path, after.as_bytes()).map_err(|e| failed(format!("{}: {e}", rel(root, &path))))?;
    host.written(&[path.clone()]);
    history.record(&key(name), before, after);
    changed(root, name, true, vec![rel(root, &path)], history)
}

/// Undoes the last change made to the flow in this session.
pub fn undo<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, name: &str, history: &mut History) -> Result<Value, InsightError> {
    step(host, root, name, history, true)
}

/// Makes again the last change undone.
pub fn redo<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, name: &str, history: &mut History) -> Result<Value, InsightError> {
    step(host, root, name, history, false)
}

fn step<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, name: &str, history: &mut History, back: bool) -> Result<Value, InsightError> {
    let path = path_of(root, name)?;
    refuse_unsaved(host, root, std::slice::from_ref(&path))?;
    let Some((expected, wanted)) = history.next_step(&key(name), back) else {
        return Err(failed(if back { "There is nothing to undo." } else { "There is nothing to redo." }));
    };
    let now = std::fs::read_to_string(&path).map_err(|e| failed(format!("{}: {e}", rel(root, &path))))?;
    if now != expected {
        history.forget(&key(name));
        return Err(failed(format!("{} changed outside the Studio since; its undo history is cleared so that change is kept.", rel(root, &path))));
    }
    write_atomically(&path, wanted.as_bytes()).map_err(|e| failed(format!("{}: {e}", rel(root, &path))))?;
    host.written(&[path.clone()]);
    history.stepped(&key(name), back);
    changed(root, name, true, vec![rel(root, &path)], history)
}

/// A step's first [`PREVIEW_LIMIT`] rows (R8): [`preview_page`] at its start, unsorted.
pub fn preview<H: ProjectHost + ?Sized>(host: &H, root: &ProjectRoot, name: &str, node: &str) -> Result<Value, InsightError> {
    preview_page(host, root, name, node, Page::default())
}

/// Which rows of a step's preview are answered (spec 118 T17): from `offset`, sorted by the column at `sort` when
/// one is given, `desc` for the other way. Every row the run kept is sorted, not only a page's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Page {
    pub offset: usize,
    pub sort: Option<usize>,
    pub desc: bool,
}

/// How long a step's rows are kept for its other pages and sorts: they then come from the same read.
const KEPT_FOR: std::time::Duration = std::time::Duration::from_secs(120);

type KeptRows = (String, std::time::Instant, std::sync::Arc<cobolt_insight::flow::NodeTable>);

/// The steps read last: `(key, when, rows)`; the key is the project, the flow, its text and the step.
static KEPT: std::sync::Mutex<Vec<KeptRows>> = std::sync::Mutex::new(Vec::new());

/// A page of a step's rows, run over each source's first [`SAMPLE_ROWS`] rows and read by the IDE with the
/// credentials it keeps (an empty value a source answers is read as NULL). The first page unsorted always reads afresh, as selecting a step does; another page or a sort
/// of the same step, flow unchanged, uses the rows that read kept for [`KEPT_FOR`], so the pages agree with each
/// other. The answer says how long the run took (`ms`; AC2).
pub fn preview_page<H: ProjectHost + ?Sized>(host: &H, root: &ProjectRoot, name: &str, node: &str, page: Page) -> Result<Value, InsightError> {
    let started = std::time::Instant::now();
    let path = path_of(root, name)?;
    let (text, flow) = read(root, &path)?;
    if flow.node(node).is_none() {
        return Err(failed(format!("The query {name} has no step {node}.")));
    }
    let key = format!("{}\u{0}{name}\u{0}{node}\u{0}{}", root.dir().display(), cobolt_insight::version::sha256_hex(text.as_bytes()));
    let fresh = page.offset == 0 && page.sort.is_none();
    let kept = if fresh {
        None
    } else {
        let mut k = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        k.retain(|(_, at, _)| at.elapsed() < KEPT_FOR);
        k.iter().find(|(x, _, _)| *x == key).map(|(_, _, t)| t.clone())
    };
    let (t, cached) = match kept {
        Some(t) => (t, true),
        None => {
            let (ds, providers, _) = sources(root)?;
            let refs = providers.refs();
            let cx = FlowContext { sources: &ds, providers: &refs };
            let a = flow.analyze(&cx);
            let mut read = |source: &str, columns: &[String]| -> Result<cobolt_insight::exec::Rows, String> {
                let d = ds.iter().find(|d| d.name == source).ok_or_else(|| format!("There is no data source {source}."))?;
                let p = crate::tools::insight::rows(host, root, d, SAMPLE_ROWS)?;
                let at: Vec<usize> = columns.iter().map(|c| p.columns.iter().position(|n| n == c).ok_or_else(|| format!("{source} has no column {c}"))).collect::<Result<_, _>>()?;
                Ok(p.rows.iter().map(|r| at.iter().map(|&i| r.get(i).filter(|v| !v.is_empty()).cloned()).collect()).collect())
            };
            let today = cobolt_insight::formula::EvalContext::now();
            let t = std::sync::Arc::new(cobolt_insight::flow::run(&flow, &a, &cx, Some(node), &mut read, &today).map_err(|e| failed(e.to_string()))?);
            let mut k = KEPT.lock().unwrap_or_else(|e| e.into_inner());
            k.retain(|(x, at, _)| *x != key && at.elapsed() < KEPT_FOR);
            k.push((key, std::time::Instant::now(), t.clone()));
            let excess = k.len().saturating_sub(8);
            k.drain(..excess);
            (t, false)
        }
    };
    let sort = page.sort.filter(|&i| i < t.columns.len());
    let mut order: Vec<usize> = (0..t.rows.len()).collect();
    if let Some(i) = sort {
        let ty = t.columns[i].ty;
        order.sort_by(|&a, &b| compare_cells(ty, t.rows[a].get(i).and_then(Option::as_deref), t.rows[b].get(i).and_then(Option::as_deref), page.desc));
    }
    let offset = page.offset.min(t.rows.len());
    let rows: Vec<&Vec<Option<String>>> = order.iter().skip(offset).take(PREVIEW_LIMIT).map(|&r| &t.rows[r]).collect();
    Ok(json!({
        "node": node,
        "columns": t.columns.iter().map(|c| json!({"name": c.name, "type": c.ty})).collect::<Vec<_>>(),
        "rows": rows,
        "total": t.rows.len(),
        "offset": offset,
        "limit": PREVIEW_LIMIT,
        "sort": sort.map(|i| json!({"column": i, "desc": page.desc})),
        "sampleRows": SAMPLE_ROWS,
        "ms": started.elapsed().as_millis() as u64,
        "kept": cached,
    }))
}

/// Two values of a column of type `ty` in the order a sort shows them: numbers by value, dates and the rest as text
/// (case aside first), NULL last whichever way.
fn compare_cells(ty: cobolt_insight::model::ColumnType, a: Option<&str>, b: Option<&str>, desc: bool) -> std::cmp::Ordering {
    use cobolt_insight::model::ColumnType;
    use std::cmp::Ordering;
    let (a, b) = match (a, b) {
        (None, None) => return Ordering::Equal,
        (None, Some(_)) => return Ordering::Greater,
        (Some(_), None) => return Ordering::Less,
        (Some(a), Some(b)) => (a, b),
    };
    let o = match ty {
        ColumnType::Integer | ColumnType::Decimal => match (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
            (Ok(x), Ok(y)) => x.partial_cmp(&y).unwrap_or(Ordering::Equal),
            (Ok(_), Err(_)) => Ordering::Less,
            (Err(_), Ok(_)) => Ordering::Greater,
            (Err(_), Err(_)) => a.cmp(b),
        },
        _ => a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b)),
    };
    if desc {
        o.reverse()
    } else {
        o
    }
}
