// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **An insight's draft, as the Studio and the agents change it** (spec 117 R6, R8, §3.4; T33).
//!
//! - [`open`] reads the draft or a published version, with whether it may be changed and why not, and the
//!   problems `cobolt-insight::validate` finds in it.
//! - [`apply_patch`] applies a JSON Patch ([`crate::json_patch`]) to the **draft only**. A version is
//!   read-only (R8), and an Archived or Removed insight's draft is refused by the state machine (T6), with
//!   its rule. The patch is applied whole or not at all; the result must be a well-formed insight with the
//!   same id, and is written in its canonical form. A change is a saved edit: Created and Published become
//!   Edited, so the live version is served unchanged until the next Publish (R6). The problems `validate`
//!   finds are answered with the result, not refused: a draft may be unfinished, and Publish refuses it.
//! - [`undo`] and [`redo`] step through the changes made in this session ([`History`]), through the same
//!   checks. A draft changed elsewhere since (the editor, another tool) ends the history rather than
//!   overwriting that change.
//! - [`create`] is *New Insight…*: a blank insight on the project's first model, Created.
//!
//! Nothing here holds the IDE's state: the host answers what it holds unsaved and records new files.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use cobolt_insight::model::insight::{Insight, FORMAT};
use cobolt_insight::state::{Action, Actor, Refusal, State, StateFile};
use serde_json::{json, Value};

use crate::host::{FileList, ProjectHost};
use crate::root::ProjectRoot;
use crate::insight::{draft_issues, failed, folder, refuse_unsaved, rel, state_or_created, version_draft, write_atomically, write_state, InsightError, DRAFT};

/// R8: a published version is never changed.
pub const VERSION_READ_ONLY: &str = "a published version is read-only; copy it to the draft to change it";
/// The changes [`History`] keeps for each insight.
pub const MAX_UNDO: usize = 100;

/// The draft, or published version N.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Draft,
    Version(u32),
}

/// An insight as the Studio opens it.
#[derive(Debug, Clone, PartialEq)]
pub struct Opened {
    pub id: String,
    pub target: Target,
    /// The definition, as JSON.
    pub insight: Value,
    pub state: State,
    /// Why it cannot be changed (a state machine rule, or [`VERSION_READ_ONLY`]); `None` when it can.
    pub read_only: Option<&'static str>,
    /// What `validate` finds (empty for a version, which was valid when published).
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

impl Opened {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "version": match self.target { Target::Draft => Value::Null, Target::Version(n) => json!(n) },
            "insight": self.insight,
            "state": self.state,
            "readOnly": self.read_only,
            "errors": self.errors,
            "warnings": self.warnings,
        })
    }
}

/// A change made: the draft as it is now, and what can be undone or redone.
#[derive(Debug, Clone, PartialEq)]
pub struct Changed {
    pub opened: Opened,
    /// False when the patch left the draft as it was (nothing written, nothing recorded).
    pub changed: bool,
    pub undo: usize,
    pub redo: usize,
    /// The files written, project-relative.
    pub written: Vec<String>,
}

impl Changed {
    pub fn to_json(&self) -> Value {
        let mut v = self.opened.to_json();
        v["changed"] = json!(self.changed);
        v["undo"] = json!(self.undo);
        v["redo"] = json!(self.redo);
        v["written"] = json!(self.written);
        v
    }
}

/// One change: the draft's bytes before and after.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    before: String,
    after: String,
}

#[derive(Debug, Default)]
struct Stack {
    undo: Vec<Step>,
    redo: Vec<Step>,
}

/// The changes made to each insight's draft in this session, for undo and redo.
#[derive(Debug, Default)]
pub struct History {
    stacks: HashMap<String, Stack>,
}

impl History {
    pub fn counts(&self, id: &str) -> (usize, usize) {
        self.stacks.get(id).map_or((0, 0), |s| (s.undo.len(), s.redo.len()))
    }

    fn push(&mut self, id: &str, step: Step) {
        let s = self.stacks.entry(id.to_string()).or_default();
        s.redo.clear();
        s.undo.push(step);
        if s.undo.len() > MAX_UNDO {
            s.undo.remove(0);
        }
    }

    /// Forgets an insight's changes (its draft changed elsewhere, or it was deleted).
    pub fn forget(&mut self, id: &str) {
        self.stacks.remove(id);
    }
    /// Records a change of another file the Studio edits (a flow, T14), under its own key.
    pub(crate) fn record(&mut self, key: &str, before: String, after: String) {
        self.push(key, Step { before, after });
    }

    /// The text the last change (`back`) or the last change undone expects the file to hold, and the text it writes.
    pub(crate) fn next_step(&self, key: &str, back: bool) -> Option<(String, String)> {
        let s = self.stacks.get(key)?;
        let step = if back { s.undo.last() } else { s.redo.last() }?;
        Some(if back { (step.after.clone(), step.before.clone()) } else { (step.before.clone(), step.after.clone()) })
    }

    /// Moves the last change from undo to redo (`back`), or back.
    pub(crate) fn stepped(&mut self, key: &str, back: bool) {
        if let Some(s) = self.stacks.get_mut(key) {
            let (from, to) = if back { (&mut s.undo, &mut s.redo) } else { (&mut s.redo, &mut s.undo) };
            if let Some(step) = from.pop() {
                to.push(step);
            }
        }
    }
}

fn draft_path(root: &ProjectRoot, id: &str) -> Result<PathBuf, InsightError> {
    Ok(folder(root, id)?.join(DRAFT))
}

fn read_text(root: &ProjectRoot, p: &Path) -> Result<String, InsightError> {
    std::fs::read_to_string(p).map_err(|e| failed(format!("{}: {e}", rel(root, p))))
}

/// Why the draft of an insight in `state` cannot be changed, if it cannot.
fn draft_rule(state: &StateFile, actor: &Actor) -> Option<&'static str> {
    state.edit(actor).err().map(|r| r.rule)
}

/// Opens the draft or a version.
pub fn open(root: &ProjectRoot, id: &str, target: Target) -> Result<Opened, InsightError> {
    let actor = Actor { who: "", when: "" };
    let record = state_or_created(root, id, &actor)?;
    let (path, read_only) = match target {
        Target::Draft => (draft_path(root, id)?, draft_rule(&record, &actor)),
        Target::Version(n) => (version_draft(root, id, n)?, Some(VERSION_READ_ONLY)),
    };
    let text = read_text(root, &path)?;
    let insight = Insight::from_json(&text).map_err(|e| InsightError::Invalid(vec![format!("{}: {e}", rel(root, &path))]))?;
    let (errors, warnings) = match target {
        Target::Draft => {
            let v = draft_issues(root, id);
            (v.errors, v.warnings)
        }
        Target::Version(_) => (Vec::new(), Vec::new()),
    };
    let insight = serde_json::from_str(&insight.to_json()).map_err(failed)?;
    Ok(Opened { id: id.to_string(), target, insight, state: record.state, read_only, errors, warnings })
}

/// Checks that the draft may be changed now, and answers the record it becomes.
fn may_change<H: ProjectHost + ?Sized>(host: &H, root: &ProjectRoot, id: &str, target: Target, actor: &Actor) -> Result<(StateFile, StateFile, PathBuf), InsightError> {
    let record = state_or_created(root, id, actor)?;
    if let Target::Version(_) = target {
        return Err(InsightError::Refused(Refusal { action: Action::Edit, state: record.state, rule: VERSION_READ_ONLY }));
    }
    let next = record.edit(actor)?;
    let path = draft_path(root, id)?;
    refuse_unsaved(host, root, std::slice::from_ref(&path))?;
    Ok((record, next, path))
}

/// Whether the draft may be changed now; if not, why.
pub(crate) fn changeable<H: ProjectHost + ?Sized>(host: &H, root: &ProjectRoot, id: &str, actor: &Actor) -> Result<(), InsightError> {
    may_change(host, root, id, Target::Draft, actor).map(|_| ())
}

/// Writes `text` as the draft and the record, if it changed, and answers the draft as it is now.
fn write<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, id: &str, path: &Path, text: &str, record: &StateFile, next: &StateFile) -> Result<Vec<String>, InsightError> {
    write_atomically(path, text.as_bytes()).map_err(|e| failed(format!("{}: {e}", rel(root, path))))?;
    let mut written = vec![rel(root, path)];
    if next != record {
        write_state(root, id, next)?;
        written.push(rel(root, &folder(root, id)?.join(crate::insight::STATE)));
    }
    host.written(&[path.to_path_buf()]);
    Ok(written)
}

/// The canonical text of a patched definition, or why it is not an insight of `id`.
fn canonical(root: &ProjectRoot, path: &Path, id: &str, doc: &Value) -> Result<String, InsightError> {
    let mut insight = Insight::from_json(&doc.to_string()).map_err(|e| InsightError::Invalid(vec![format!("{}: {e}", rel(root, path))]))?;
    // A query the Studio sent as a dataset is stored as its text (T52); one that is not a query says why.
    let mut problems = Vec::new();
    for (i, q) in insight.queries.iter_mut().enumerate() {
        q.settle();
        if let Some(ds) = &q.dataset {
            problems.push(format!("queries[{i}] ({}): {}", q.name, ds.query().err().unwrap_or_default()));
        }
    }
    // The picture behind the page is stored cleaned, whoever sent it (§4.4).
    if let Some(image) = insight.theme.canvas.image.as_mut() {
        match cobolt_insight::look::svg::clean(&image.svg) {
            Ok(c) => image.svg = c.svg,
            Err(e) => problems.push(format!("theme.canvas.image.svg: {e}")),
        }
    }
    if !problems.is_empty() {
        return Err(InsightError::Invalid(problems));
    }
    if insight.id != id {
        return Err(InsightError::Invalid(vec![format!("id: an insight's id is its folder's name, “{id}”; it cannot be changed (Duplicate makes a copy under another id)")]));
    }
    Ok(insight.to_json())
}

/// Applies `patch` to the draft of `id`.
pub fn apply_patch<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, id: &str, actor: &Actor, target: Target, patch: &Value, history: &mut History) -> Result<Changed, InsightError> {
    let (record, next, path) = may_change(host, root, id, target, actor)?;
    let before = read_text(root, &path)?;
    let doc: Value = serde_json::from_str(&before).map_err(|e| InsightError::Invalid(vec![format!("{}: {e}", rel(root, &path))]))?;
    let patched = crate::json_patch::apply(&doc, patch).map_err(|e| InsightError::Invalid(vec![e]))?;
    let after = canonical(root, &path, id, &patched)?;
    if after == before {
        return finish(root, id, false, Vec::new(), history);
    }
    let written = write(host, root, id, &path, &after, &record, &next)?;
    history.push(id, Step { before, after });
    finish(root, id, true, written, history)
}

fn finish(root: &ProjectRoot, id: &str, changed: bool, written: Vec<String>, history: &History) -> Result<Changed, InsightError> {
    let opened = open(root, id, Target::Draft)?;
    let (undo, redo) = history.counts(id);
    Ok(Changed { opened, changed, undo, redo, written })
}

/// Undoes the last change made to the draft in this session.
pub fn undo<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, id: &str, actor: &Actor, history: &mut History) -> Result<Changed, InsightError> {
    step(host, root, id, actor, history, true)
}

/// Makes again the last change undone.
pub fn redo<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, id: &str, actor: &Actor, history: &mut History) -> Result<Changed, InsightError> {
    step(host, root, id, actor, history, false)
}

fn step<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, id: &str, actor: &Actor, history: &mut History, back: bool) -> Result<Changed, InsightError> {
    let (record, next, path) = may_change(host, root, id, Target::Draft, actor)?;
    let Some(stack) = history.stacks.get_mut(id) else {
        return Err(failed(if back { "There is nothing to undo." } else { "There is nothing to redo." }));
    };
    let Some(s) = (if back { stack.undo.last() } else { stack.redo.last() }).cloned() else {
        return Err(failed(if back { "There is nothing to undo." } else { "There is nothing to redo." }));
    };
    let (expected, wanted) = if back { (&s.after, &s.before) } else { (&s.before, &s.after) };
    if read_text(root, &path)? != *expected {
        history.forget(id);
        return Err(failed(format!("{} changed outside the Studio since; its undo history is cleared so that change is kept.", rel(root, &path))));
    }
    let written = write(host, root, id, &path, wanted, &record, &next)?;
    let stack = history.stacks.get_mut(id).expect("present above");
    if back {
        stack.undo.pop();
        stack.redo.push(s);
    } else {
        stack.redo.pop();
        stack.undo.push(s);
    }
    finish(root, id, true, written, history)
}

/// The insight's query of the project's query (prep flow) `flow`, as the IDE writes it (spec 124 D3): `SELECT *` of
/// the flow, which the Backend, a version and the player read like any query. The browser sends the flow's name only.
pub fn query_of_flow(id: &str, name: &str, flow: &str) -> Value {
    json!({"id": id, "name": name, "source": flow, "lang": "sql", "text": format!("SELECT *\nFROM {flow}")})
}

/// Whether the insight's query `q` reads the project's query `flow` and nothing else (spec 124 T3).
fn reads_flow(q: &Value, flow: &str) -> bool {
    q["source"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(flow))
        && serde_json::from_value::<cobolt_insight::model::insight::Query>(q.clone())
            .ok()
            .and_then(|q| q.parsed().ok())
            .is_some_and(|p| p.joins.is_empty() && p.from.table.eq_ignore_ascii_case(flow))
}

/// *Use in this insight* (spec 124 T3, R9): with `used`, the insight gains a query of the project's query `flow` (none
/// when it has one already); without, its queries of `flow` are taken out, refused while a visual reads one. Through
/// [`apply_patch`], so the Studio's undo takes it back.
pub fn use_query<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, id: &str, actor: &Actor, flow: &str, used: bool, history: &mut History) -> Result<Changed, InsightError> {
    let label = crate::insight_flow::names(root)?
        .into_iter()
        .find(|(n, _)| n == flow)
        .map(|(n, label)| if label.trim().is_empty() { n } else { label })
        .ok_or_else(|| failed(format!("The project has no query {flow}.")))?;
    let path = draft_path(root, id)?;
    let doc: Value = serde_json::from_str(&read_text(root, &path)?).map_err(|e| InsightError::Invalid(vec![format!("{}: {e}", rel(root, &path))]))?;
    let queries = doc["queries"].as_array().cloned().unwrap_or_default();
    let reading: Vec<(usize, &Value)> = queries.iter().enumerate().filter(|(_, q)| reads_flow(q, flow)).collect();
    let patch = if used {
        if !reading.is_empty() {
            json!([])
        } else {
            let taken = |c: &str| queries.iter().any(|q| q["id"].as_str() == Some(c));
            let mut qid = format!("q-{}", flow.replace('_', "-"));
            let mut n = 2;
            while taken(&qid) {
                qid = format!("q-{}-{n}", flow.replace('_', "-"));
                n += 1;
            }
            let entry = query_of_flow(&qid, &label, flow);
            if doc.get("queries").is_some() {
                json!([{"op": "add", "path": "/queries/-", "value": entry}])
            } else {
                json!([{"op": "add", "path": "/queries", "value": [entry]}])
            }
        }
    } else {
        let ids: Vec<&str> = reading.iter().filter_map(|(_, q)| q["id"].as_str()).collect();
        let readers: Vec<String> = doc["pages"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|p| p["visuals"].as_array().into_iter().flatten())
            .filter(|v| v["query"].as_str().is_some_and(|q| ids.contains(&q)))
            .map(|v| v["title"].as_str().filter(|t| !t.is_empty()).or(v["id"].as_str()).unwrap_or_default().to_string())
            .collect();
        if !readers.is_empty() {
            return Err(failed(format!("{label} is read by {}. Remove those visuals, or move them to another query, first.", readers.join(", "))));
        }
        // A filter needs a query with its field (spec 124 R10): taking out the last one that has it would leave it on none.
        let orphans = orphaned_filters(root, id, &doc, &ids);
        if !orphans.is_empty() {
            return Err(failed(format!("The filter {} is on a field that only {label} has. Remove the filter first.", orphans.join(", "))));
        }
        json!(reading.iter().rev().map(|(i, _)| json!({"op": "remove", "path": format!("/queries/{i}")})).collect::<Vec<_>>())
    };
    apply_patch(host, root, id, actor, Target::Draft, &patch, history)
}

/// Adds a filter to the insight (spec 124 R10, R22): `new`, checked against the fields of its queries as they are now.
pub fn add_filter<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, id: &str, actor: &Actor, new: cobolt_insight::filters::New, history: &mut History) -> Result<Changed, InsightError> {
    let path = draft_path(root, id)?;
    let insight = Insight::from_json(&read_text(root, &path)?).map_err(|e| InsightError::Invalid(vec![format!("{}: {e}", rel(root, &path))]))?;
    let fields: Vec<_> = crate::insight::draft_fields(root, id)?.into_iter().flat_map(|(_, f)| f).collect();
    let filter = cobolt_insight::filters::make(&insight, &fields, new).map_err(failed)?;
    apply_patch(host, root, id, actor, Target::Draft, &cobolt_insight::filters::add_patch(&insight, &filter), history)
}

/// Adds the parameter `new` to the insight; with `filter`, a filter's field or id, that filter's `part` (`value`, `from` or
/// `to`) starts with it.
#[allow(clippy::too_many_arguments)]
pub fn add_parameter<H: ProjectHost + ?Sized>(
    host: &mut H, root: &ProjectRoot, id: &str, actor: &Actor, mut new: cobolt_insight::parameters::Parameter, filter: Option<&str>, part: &str, history: &mut History,
) -> Result<Changed, InsightError> {
    use cobolt_insight::parameters::{add_patch, filter_problems, name_problem};
    let path = draft_path(root, id)?;
    let mut insight = Insight::from_json(&read_text(root, &path)?).map_err(|e| InsightError::Invalid(vec![format!("{}: {e}", rel(root, &path))]))?;
    if let Some(why) = name_problem(&new.name, &insight.parameters) {
        return Err(failed(why));
    }
    new.default = new.read(&new.default).map_err(failed)?;
    let mut patch = add_patch(&insight, &new).as_array().cloned().unwrap_or_default();
    if let Some(wanted) = filter {
        let i = insight.filters.iter().position(|f| f.id == wanted || f.field == wanted).ok_or_else(|| failed(format!("{wanted} is not a filter of the insight. Add it with insight_add_filter first.")))?;
        let mut link = insight.filters[i].param.take().unwrap_or_default();
        match part {
            "value" => link.value = Some(new.name.clone()),
            "from" => link.from = Some(new.name.clone()),
            "to" => link.to = Some(new.name.clone()),
            other => return Err(failed(format!("'part' is value, from or to, not {other}"))),
        }
        insight.filters[i].param = Some(link.clone());
        insight.parameters.push(new);
        if let Some((_, why)) = filter_problems(&insight.filters[i], &insight.parameters).into_iter().next() {
            return Err(failed(why));
        }
        patch.push(json!({ "op": "add", "path": format!("/filters/{i}/param"), "value": link }));
    }
    apply_patch(host, root, id, actor, Target::Draft, &json!(patch), history)
}

/// The filters of the draft `doc` whose field no query but those in `ids` has, by label. None when the queries cannot
/// be resolved: the draft's own problems say why.
fn orphaned_filters(root: &ProjectRoot, id: &str, doc: &Value, ids: &[&str]) -> Vec<String> {
    let Ok(insight) = Insight::from_json(&doc.to_string()) else { return Vec::new() };
    if insight.filters.is_empty() {
        return Vec::new();
    }
    let Ok(fields) = crate::insight::draft_fields(root, id) else { return Vec::new() };
    let has = |field: &str, taken: bool| fields.iter().any(|(q, names)| ids.contains(&q.as_str()) == taken && names.iter().any(|n| n.name == field));
    insight.filters.iter().filter(|f| has(&f.field, true) && !has(&f.field, false)).map(|f| f.label.clone()).collect()
}

/// What the Studio resolves an insight's queries against (T34): the model the insight names and every
/// data source the project lists, in the project's order (the first is the *Default*, §7.4). A file that
/// cannot be read is a problem in the answer, not a failure, so the Data pane still shows the others.
/// The semantic model an insight names (none for an insight that reads queries only, spec 124), or why it cannot be
/// read.
fn model_of(root: &ProjectRoot, insight: &Insight) -> Result<Option<cobolt_insight::model::semantic::SemanticModel>, String> {
    let Some(named) = insight.model.as_deref() else { return Ok(None) };
    match root.resolve(named) {
        Ok(p) if Path::new(named).starts_with("insights/models") => std::fs::read_to_string(&p)
            .map_err(|e| e.to_string())
            .and_then(|t| cobolt_insight::model::semantic::SemanticModel::from_toml(&t).map_err(|e| e.to_string()))
            .map(Some)
            .map_err(|e| format!("{named}: {e}")),
        _ => Err(format!("The insight names the model “{named}”, which is not under insights/models/.")),
    }
}

/// The developer's claims for the draft of `id` (spec 117 §4.3: in the IDE, an Owner): each row policy's claim, the
/// model's and those of the queries the insight uses, set to its value for every row, where the policy gives one, as the
/// Studio's canvas runs the insight. A policy with none still applies; a model or a query that cannot be read gives
/// none, and the service then says why.
pub fn developer_claims(root: &ProjectRoot, id: &str) -> Result<std::collections::BTreeMap<String, String>, InsightError> {
    let path = draft_path(root, id)?;
    let insight = Insight::from_json(&read_text(root, &path)?).map_err(|e| InsightError::Invalid(vec![format!("{}: {e}", rel(root, &path))]))?;
    let view = cobolt_compiler::project_manifest_view(root.manifest()).map_err(failed)?;
    let used: Vec<cobolt_insight::flow::Flow> = view
        .flows
        .iter()
        .filter_map(|r| std::fs::read_to_string(root.resolve(r).ok()?).ok())
        .filter_map(|t| cobolt_insight::flow::Flow::from_json(&t).ok())
        .filter(|f| insight.queries.iter().any(|q| q.source.eq_ignore_ascii_case(&f.name)))
        .collect();
    let model = model_of(root, &insight).ok().flatten();
    let identity = crate::insight_statements::developer(model.as_ref(), used.iter());
    Ok(identity.claims.into_iter().map(|(claim, values)| (claim, values.join(","))).collect())
}

pub fn catalog(root: &ProjectRoot, id: &str) -> Result<Value, InsightError> {
    let path = draft_path(root, id)?;
    let insight = Insight::from_json(&read_text(root, &path)?).map_err(|e| InsightError::Invalid(vec![format!("{}: {e}", rel(root, &path))]))?;
    let view = cobolt_compiler::project_manifest_view(root.manifest()).map_err(failed)?;
    let mut problems = Vec::new();
    let model = match model_of(root, &insight) {
        Ok(m) => serde_json::to_value(m).map_err(failed)?,
        Err(problem) => {
            problems.push(problem);
            Value::Null
        }
    };
    let mut sources = Vec::new();
    for r in &view.datasources {
        let text = root.resolve(r).map_err(|e| e.to_string()).and_then(|p| std::fs::read_to_string(p).map_err(|e| e.to_string()));
        match text.and_then(|t| cobolt_insight::model::datasource::DataSource::from_toml(&t).map_err(|e| e.to_string())) {
            Ok(mut ds) => {
                // The types a developer reads beside the fields: a COBOL field's is its picture.
                crate::insight_source::declare_pictures(root.dir(), std::slice::from_mut(&mut ds));
                sources.push(json!({"rel": r, "source": serde_json::to_value(ds).map_err(failed)?}));
            }
            Err(e) => problems.push(format!("{r}: {e}")),
        }
    }
    // The project's queries (spec 124 T2): the flows that check, with their fields, so the Studio resolves a visual that
    // reads one; a flow with a problem is said here and in the Queries step.
    let (queries, query_problems) = crate::insight_flow::catalog_entries(root, &view.datasources, &view.flows, &view.references);
    for p in query_problems {
        if !problems.contains(&p) {
            problems.push(p);
        }
    }
    Ok(json!({"model": model, "sources": sources, "queries": queries, "problems": problems, "maxRows": view.insights_settings.max_rows_per_query}))
}

/// An id from a name: lower-case letters and digits, other runs as `-`, at most 48 characters.
pub fn id_for(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out: String = out.trim_end_matches('-').chars().take(48).collect();
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() {
        "insight".to_string()
    } else {
        out
    }
}

/// `base`, or `base-2`, `base-3`… : the first id with no folder under `insights/`.
pub fn free_id(root: &ProjectRoot, base: &str) -> String {
    let taken = |c: &str| root.dir().join("insights").join(c).exists();
    if !taken(base) {
        return base.to_string();
    }
    (2..10_000).map(|n| format!("{base}-{n}")).find(|c| !taken(c)).unwrap_or_else(|| format!("{base}-new"))
}

/// *New Insight…* (blank): `insights/<id>/insight.cins` named `name`, on the project's first model, with
/// one empty page. Created with no record yet, as a duplicate is; it joins the project's insights through
/// the host. Answers its id.
pub fn create<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, name: &str, page_name: &str) -> Result<String, InsightError> {
    Ok(create_on(host, root, name, page_name, None)?.id)
}

/// A new insight, and the Backend files a Desktop project gained with its first one (spec 117 D3), as project paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Created {
    pub id: String,
    pub backend: Vec<String>,
}

/// [`create`] on the model `model` (a project path the project lists), or on none when `None` (the agents'
/// `insight_create`, T37). An insight on no model reads queries only (spec 124 R17): a new insight needs no model.
pub fn create_on<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, name: &str, page_name: &str, model: Option<&str>) -> Result<Created, InsightError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(failed("An insight needs a name."));
    }
    let view = cobolt_compiler::project_manifest_view(root.manifest()).map_err(failed)?;
    let model = match model {
        Some(m) => Some(view.models.iter().find(|r| r.as_str() == m).cloned().ok_or_else(|| failed(format!("The project lists no model {m}.")))?),
        None => None,
    };
    let id = free_id(root, &id_for(name));
    let dir = folder(root, &id)?;
    let mut doc = json!({
        "format": FORMAT,
        "id": id,
        "name": name,
        "pages": [{"id": "page-1", "name": page_name, "visuals": []}],
    });
    if let Some(model) = model {
        doc["model"] = json!(model);
    }
    let path = dir.join(DRAFT);
    let text = canonical(root, &path, &id, &doc)?;
    std::fs::create_dir_all(&dir).map_err(|e| failed(format!("{}: {e}", rel(root, &dir))))?;
    write_atomically(&path, text.as_bytes()).map_err(|e| failed(format!("{}: {e}", rel(root, &path))))?;
    if let Err(e) = host.record(&rel(root, &path), FileList::Insights) {
        // Not listed, so not an insight: take the folder back rather than leave a stray.
        let _ = std::fs::remove_dir_all(&dir);
        return Err(failed(e));
    }
    let backend = crate::host::gain_backend_for_insight(host, root, FileList::Insights)
        .map_err(|e| failed(format!("The insight {id} was made, but the project's Backend, which it reads its data through, was not: {e}")))?;
    Ok(Created { id, backend })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_made_from_the_name() {
        assert_eq!(id_for("Sales performance 2026"), "sales-performance-2026");
        assert_eq!(id_for("  Q3 — Board pack!! "), "q3-board-pack");
        assert_eq!(id_for("Ação Ñ"), "a-o");
        assert_eq!(id_for("日本"), "insight");
        assert_eq!(id_for(&"x".repeat(80)).len(), 48);
    }
}
