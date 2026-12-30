// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **An insight's lifecycle, one call per action** (spec 117 §8, §9; R5–R7, A5, A6; T26).
//!
//! The IDE's menus and modals (T28, T30) and the MCP tools (T37) call these functions; none of
//! them edits `state.toml` or a version folder itself. Each action reads `insights/<id>/state.toml`
//! (an insight with no record yet is Created, owned by whoever acts first), asks the state machine
//! ([`cobolt_insight::state`]) whether it is allowed, does the files' part, and writes the new
//! record with the transition in its history.
//!
//! **Publish** is the one long action:
//!
//! 1. **validate** — the draft, its model and the project's data sources read; the definition
//!    resolves against them ([`cobolt_insight::validate`]); the project's Check has no error.
//!    Contrast below 4.5:1 is a warning (spec §4.4).
//! 2. **regenerate** — `backend/generated/insights/` follows the data sources (T19).
//! 3. **bundle** — the page, the part and the frozen definition, scanned for secrets and physical
//!    names (T25).
//! 4. **snapshot** — `versions/vNNNN/` with the definition, the model, the sources, the generated
//!    programs and the bundle, hashed and read-only (T7). Written aside and renamed, so a failed
//!    publish leaves no half version and no record of one.
//! 5. **live pointer** — Development serves the new version (D5) and the history records it.
//!
//! The reply lists each step with the milliseconds it took.
//!
//! **The draft** is `insights/<id>/insight.cins`. Discard and Reactivate put a version's definition
//! back there. The model and the data sources are the project's, shared by its insights, so no
//! action rewrites them; each version keeps its own frozen copies.
//!
//! **A version is checked before it is served again**: Restore, Reactivate and Discard verify the
//! folder against its `SHA256SUMS` (A8) and refuse a changed one.

use std::path::{Path, PathBuf};
use std::time::Instant;

use cobolt_insight::fields::Catalog;
use cobolt_insight::model::{DataSource, Insight, SemanticModel};
use cobolt_insight::player::{PlayerDoc, QUERY_CONTRACT};
use cobolt_insight::state::{is_insight_id, Actor, Read, Refusal, State, StateFile, DEVELOPMENT};
use cobolt_insight::version::{self, VersionInfo, VERSION_FORMAT};
use serde_json::{json, Value};

use crate::host::ProjectHost;
use crate::root::ProjectRoot;

/// The draft's file in an insight's folder.
pub const DRAFT: &str = "insight.cins";
/// The record of an insight's state, beside its draft.
pub const STATE: &str = "state.toml";
/// The folder of an insight's versions.
pub const VERSIONS: &str = "versions";

/// Why an action did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InsightError {
    /// The state machine refused it (§8.2), naming the rule.
    Refused(Refusal),
    /// Validation, Check or the bundle's scan found problems; nothing was written.
    Invalid(Vec<String>),
    /// A file could not be read or written, or the record is not to be trusted.
    Failed(String),
}

impl std::fmt::Display for InsightError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InsightError::Refused(r) => write!(f, "{r}"),
            InsightError::Invalid(problems) => write!(f, "The insight is not published:\n- {}", problems.join("\n- ")),
            InsightError::Failed(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for InsightError {}

impl From<Refusal> for InsightError {
    fn from(r: Refusal) -> Self {
        InsightError::Refused(r)
    }
}

pub(crate) fn failed(e: impl std::fmt::Display) -> InsightError {
    InsightError::Failed(e.to_string())
}

/// One step of an action and how long it took.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub name: &'static str,
    pub ms: u128,
}

/// What an action did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub id: String,
    /// The record as written (for Delete Permanently: the last record, the folder being gone).
    pub state: StateFile,
    /// The version the action published, restored, reactivated or reset the draft to.
    pub version: Option<u32>,
    /// The folder of a version Publish wrote, project-relative.
    pub folder: Option<String>,
    pub steps: Vec<Step>,
    /// What validation warns about; Publish went on.
    pub warnings: Vec<String>,
    /// Files written or removed outside the record, project-relative.
    pub written: Vec<String>,
}

impl Outcome {
    /// The reply of the MCP tools and the IDE's result block.
    pub fn to_json(&self) -> Value {
        let live: serde_json::Map<String, Value> = self.state.live.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
        let mut v = json!({
            "id": self.id,
            "state": self.state.state.word(),
            "live": live,
            "last_version": self.state.last_version,
            "steps": self.steps.iter().map(|s| json!({ "step": s.name, "ms": s.ms as u64 })).collect::<Vec<_>>(),
        });
        if let Some(n) = self.version {
            v["version"] = json!(n);
        }
        if let Some(f) = &self.folder {
            v["folder"] = json!(f);
        }
        if !self.warnings.is_empty() {
            v["warnings"] = json!(self.warnings);
        }
        if !self.written.is_empty() {
            v["written"] = json!(self.written);
        }
        v
    }
}

/// Publish's choices (§9.1): the label (default `v<n>`), the release notes and the reason the
/// history keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PublishOptions {
    pub label: Option<String>,
    pub notes: String,
    pub reason: Option<String>,
}

/// What validation found: errors stop Publish, warnings do not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Validation {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

impl Validation {
    pub fn to_json(&self) -> Value {
        json!({ "ok": self.errors.is_empty(), "errors": self.errors, "warnings": self.warnings })
    }
}

// ---------------------------------------------------------------------------------------------
// Reading an insight

/// `insights/<id>/` under the project, for an id that is a safe folder name.
pub fn folder(root: &ProjectRoot, id: &str) -> Result<PathBuf, InsightError> {
    if !is_insight_id(id) {
        return Err(failed(format!("“{id}” is not an insight id: 1 to 64 letters, digits, - and _.")));
    }
    Ok(root.dir().join("insights").join(id))
}

pub(crate) fn rel(root: &ProjectRoot, abs: &Path) -> String {
    root.relative(abs).unwrap_or_else(|| abs.display().to_string())
}

/// The insight's record: `None` when it has none yet. A record whose hash says it was edited by
/// hand is refused: its owner and live pointer cannot be trusted, and Check reports it.
pub fn read_state(root: &ProjectRoot, id: &str) -> Result<Option<StateFile>, InsightError> {
    let path = folder(root, id)?.join(STATE);
    read_state_file(&path, &rel(root, &path), id).map_err(failed)
}

/// [`read_state`] of the file at `path`, named `shown` in messages.
fn read_state_file(path: &Path, shown: &str, id: &str) -> Result<Option<StateFile>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{shown}: {e}")),
    };
    let Read { mut file, edited } = StateFile::from_toml(&text).map_err(|e| format!("{shown}: {e}"))?;
    if edited {
        return Err(format!("{shown} was edited outside the IDE, so its owner and live versions cannot be trusted. Restore it from version control, then try again."));
    }
    if file.id != id {
        return Err(format!("{shown} is the record of “{}”, not of “{id}”.", file.id));
    }
    // The hash is the file's, written by `to_toml`; in memory it is unset.
    file.hash = None;
    Ok(Some(file))
}

/// The record, or a new one (Created, owned by `actor`) for a draft that has none yet: one written
/// by an agent, by hand or by an example. The draft must exist.
pub(crate) fn state_or_created(root: &ProjectRoot, id: &str, actor: &Actor) -> Result<StateFile, InsightError> {
    if let Some(s) = read_state(root, id)? {
        return Ok(s);
    }
    let draft = folder(root, id)?.join(DRAFT);
    if !draft.is_file() {
        return Err(failed(format!("There is no insight “{id}”: {} does not exist.", rel(root, &draft))));
    }
    Ok(StateFile::create(id, actor))
}

pub(crate) fn write_state(root: &ProjectRoot, id: &str, state: &StateFile) -> Result<(), InsightError> {
    let path = folder(root, id)?.join(STATE);
    write_atomically(&path, state.to_toml().as_bytes()).map_err(|e| failed(format!("{}: {e}", rel(root, &path))))
}

/// Writes beside and renames, so a reader never sees half a file.
pub(crate) fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = path.with_file_name(format!(".{name}.partial"));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// The draft, its model and the project's data sources, read and parsed.
pub(crate) struct Draft {
    pub(crate) insight: Insight,
    /// The model the insight names, for one made before queries (spec 124 R17).
    pub(crate) model: Option<SemanticModel>,
    pub(crate) sources: Vec<DataSource>,
    /// The project's prep flows that check (spec 118), and those that do not, with their problems.
    pub(crate) curated: Vec<cobolt_insight::flow::Curated>,
    broken: Vec<(String, Vec<cobolt_insight::flow::Problem>)>,
    /// `(path in the version folder, bytes)`: `insight.cins`, `model.csem`, `datasources/*.cdsrc`, `flows/*.cflow`.
    pub(crate) files: Vec<(String, Vec<u8>)>,
    /// The project files read, for the IDE's unsaved-changes check.
    read: Vec<PathBuf>,
}

/// The draft's file.
pub(crate) fn draft_path(root: &ProjectRoot, id: &str) -> Result<PathBuf, InsightError> {
    Ok(folder(root, id)?.join(DRAFT))
}

pub(crate) fn read_draft(root: &ProjectRoot, id: &str) -> Result<Draft, Vec<String>> {
    let view = cobolt_compiler::project_manifest_view(root.manifest()).map_err(|e| vec![e])?;
    let mut problems = Vec::new();
    let dir = folder(root, id).map_err(|e| vec![e.to_string()])?;
    let draft_path = dir.join(DRAFT);
    let read = |p: &Path| std::fs::read(p).map_err(|e| format!("{}: {e}", rel(root, p)));
    let draft_bytes = read(&draft_path).map_err(|e| vec![e])?;
    let text = String::from_utf8_lossy(&draft_bytes);
    let insight = Insight::from_json(&text).map_err(|e| vec![format!("{}: {e}", rel(root, &draft_path))])?;
    if insight.id != id {
        problems.push(format!("{}: its id is “{}”; an insight's id is its folder's name, “{id}”.", rel(root, &draft_path), insight.id));
    }
    let listed = view.insights.iter().any(|r| root.resolve(r).ok().as_deref() == Some(draft_path.as_path()));
    if !listed {
        problems.push(format!("{} is not in the project's insights list.", rel(root, &draft_path)));
    }
    let mut files = vec![(DRAFT.to_string(), draft_bytes)];
    let mut read_paths = vec![draft_path];
    // The model, when the insight names one: a project path under `insights/models/`, where the Backend reads a
    // draft's. An insight without one freezes none (spec 124 R18).
    let model = match insight.model.as_deref() {
        None => None,
        Some(named) => {
            let model_path = match root.resolve(named) {
                Ok(p) if Path::new(named).starts_with("insights/models") => p,
                _ => return Err(vec![format!("The insight names the model “{named}”, which is not under insights/models/.")]),
            };
            let model_bytes = read(&model_path).map_err(|e| vec![e])?;
            let model = SemanticModel::from_toml(&String::from_utf8_lossy(&model_bytes)).map_err(|e| vec![format!("{}: {e}", rel(root, &model_path))])?;
            files.push(("model.csem".to_string(), model_bytes));
            read_paths.push(model_path);
            Some(model)
        }
    };
    let mut sources = Vec::new();
    for r in &view.datasources {
        let p = match root.resolve(r) {
            Ok(p) => p,
            Err(e) => {
                problems.push(e);
                continue;
            }
        };
        match read(&p) {
            Ok(bytes) => match DataSource::from_toml(&String::from_utf8_lossy(&bytes)) {
                Ok(ds) => {
                    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
                    files.push((format!("datasources/{name}"), bytes));
                    sources.push(ds);
                }
                Err(e) => problems.push(format!("{r}: {e}")),
            },
            Err(e) => problems.push(e),
        }
        read_paths.push(p);
    }
    // The prep flows (spec 118 R15): frozen with the version, as its sources are, so a version answers as it did.
    let mut flows = Vec::new();
    for r in &view.flows {
        let p = match root.resolve(r) {
            Ok(p) => p,
            Err(e) => {
                problems.push(e);
                continue;
            }
        };
        match read(&p) {
            Ok(bytes) => match cobolt_insight::flow::Flow::from_json(&String::from_utf8_lossy(&bytes)) {
                Ok(f) => {
                    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
                    files.push((format!("flows/{name}"), bytes));
                    flows.push(f);
                }
                Err(e) => problems.push(format!("{r}: {e}")),
            },
            Err(e) => problems.push(e),
        }
        read_paths.push(p);
    }
    // The reference tables (spec 118 T11): both files of each frozen under reference/, as the Backend reads them.
    let (tables, table_problems) = crate::insight_reference::load(root).map_err(|e| vec![e.to_string()])?;
    problems.extend(table_problems);
    for t in &tables {
        for (name, bytes) in &t.files {
            files.push((format!("reference/{name}"), bytes.clone()));
        }
        if let Ok(p) = root.resolve(&t.rel) {
            read_paths.push(p);
        }
    }
    // The connectors (spec 118 T22): a published version asks what it was published to ask.
    let (connectors, connector_problems) = crate::insight_reference::connectors(root).map_err(|e| vec![e.to_string()])?;
    problems.extend(connector_problems);
    for c in &connectors {
        files.push((format!("reference/{}", c.file.0), c.file.1.clone()));
        if let Ok(p) = root.resolve(&c.rel) {
            read_paths.push(p);
        }
    }
    let providers = cobolt_insight::enrich::Providers::with(tables.into_iter().map(|t| t.table).collect(), connectors.into_iter().map(|c| c.connector).collect());
    let (curated, broken) = cobolt_insight::flow::Curated::all(flows, &sources, &providers);
    if problems.is_empty() {
        Ok(Draft { insight, model, sources, curated, broken, files, read: read_paths })
    } else {
        Err(problems)
    }
}

pub(crate) fn refuse_unsaved<H: ProjectHost + ?Sized>(host: &H, root: &ProjectRoot, paths: &[PathBuf]) -> Result<(), InsightError> {
    match paths.iter().find(|p| host.unsaved(p)) {
        Some(p) => Err(failed(format!("{} has unsaved changes in the IDE; save or close it, then try again.", rel(root, p)))),
        None => Ok(()),
    }
}

// ---------------------------------------------------------------------------------------------
// Validate

/// The checks Publish runs first (§9.1 step 1): the draft resolves against the model and the
/// sources, and the project's Check has no error. Writes nothing.
pub fn validate<H: ProjectHost + ?Sized>(host: &H, root: &ProjectRoot, id: &str) -> Result<Validation, InsightError> {
    let mut out = Validation::default();
    match read_draft(root, id) {
        Err(problems) => out.errors.extend(problems),
        Ok(d) => check_draft(&d, &mut out),
    }
    check_errors(host, root, &mut out)?;
    Ok(out)
}

/// The project's Check: its errors, as validation errors.
fn check_errors<H: ProjectHost + ?Sized>(host: &H, root: &ProjectRoot, out: &mut Validation) -> Result<(), InsightError> {
    let report = crate::tools::check::check_project(host, root).map_err(failed)?;
    for f in report.findings.iter().filter(|f| f.severity == crate::validate_source::Severity::Error) {
        let at = if f.line > 0 { format!("{}:{}", f.file, f.line) } else { f.file.clone() };
        out.errors.push(format!("Check: {at}: {}", f.message));
    }
    Ok(())
}

/// What the Studio shows beside a draft (T33): the problems `validate` finds (the draft resolves against
/// the model and the sources, every query and slot) and the contrast warnings. Check is not run: it reads
/// the whole project, and Publish runs it.
pub(crate) fn draft_issues(root: &ProjectRoot, id: &str) -> Validation {
    let mut out = Validation::default();
    match read_draft(root, id) {
        Err(problems) => out.errors.extend(problems),
        Ok(d) => check_draft(&d, &mut out),
    }
    out
}

impl Draft {
    /// The catalog the draft is read against: the sources, the model and the flows that check.
    pub(crate) fn catalog(&self) -> Result<Catalog<'_>, cobolt_insight::fields::FieldError> {
        Catalog::new(&self.sources, self.model.as_ref())?.with_curated(&self.curated, cobolt_insight::formula::EvalContext::now())
    }
}

/// Each query of the draft with its fields, in its order; a query that does not check has none.
pub(crate) fn draft_fields(root: &ProjectRoot, id: &str) -> Result<Vec<(String, Vec<cobolt_insight::fields::QueryField>)>, InsightError> {
    let d = read_draft(root, id).map_err(InsightError::Invalid)?;
    let catalog = d.catalog().map_err(|e| InsightError::Invalid(vec![e.message]))?;
    Ok(d.insight.queries.iter().map(|q| (q.id.clone(), cobolt_insight::fields::query_fields(q, &catalog).unwrap_or_default())).collect())
}

/// The draft and the fields of each of its queries that checks, for a question in words ([`cobolt_insight::ask`]).
pub(crate) fn draft_to_ask(root: &ProjectRoot, id: &str) -> Result<(Insight, std::collections::BTreeMap<String, Vec<cobolt_insight::fields::QueryField>>), InsightError> {
    let fields = draft_fields(root, id)?.into_iter().filter(|(_, f)| !f.is_empty()).collect();
    Ok((read_draft(root, id).map_err(InsightError::Invalid)?.insight, fields))
}

/// The queries of an insight without a model that read a data source's table rather than a query (spec 124 R19).
fn raw_reads(insight: &Insight, catalog: &Catalog) -> Vec<String> {
    let mut out = Vec::new();
    for q in &insight.queries {
        let Ok(parsed) = q.parsed() else { continue };
        for t in std::iter::once(&parsed.from).chain(parsed.joins.iter().map(|j| &j.table)) {
            if catalog.curated_of(&t.table).is_none() {
                out.push(format!("The query {} reads the table {} directly. An insight without a model reads queries only, where the policies are: read it through one.", q.name, t.table));
            }
        }
    }
    out
}

fn check_draft(d: &Draft, out: &mut Validation) {
    // A version freezes every flow, so every flow must check before one is published (spec 118 R10).
    for (name, problems) in &d.broken {
        out.errors.extend(problems.iter().map(|p| format!("insights/flows/{name}.cflow: {p}")));
    }
    let catalog = match d.catalog() {
        Ok(c) => c,
        Err(e) => {
            out.errors.push(e.message);
            return;
        }
    };
    out.errors.extend(cobolt_insight::validate::validate(&d.insight, &catalog).iter().map(|i| format!("{DRAFT}: {i}")));
    // The model across files (T37): a field or a policy on a table or column no source has would publish and fail at run time.
    if let (Some(model), Some(named)) = (&d.model, &d.insight.model) {
        out.errors.extend(crate::insight_model::unresolved(model, &d.sources).iter().map(|p| format!("{named}: {p}")));
    } else {
        // Without a model, every query reads queries only (spec 124 R19), as the Backend will insist.
        out.errors.extend(raw_reads(&d.insight, &catalog).iter().map(|i| format!("{DRAFT}: {i}")));
    }
    out.warnings.extend(cobolt_insight::validate::contrast_warnings(&d.insight).iter().map(|i| format!("{DRAFT}: {i}")));
}

// ---------------------------------------------------------------------------------------------
// Publish

/// The player the bundle is built for: the project's pin (`[web] player`) or the current one.
fn player(root: &ProjectRoot) -> Result<(PathBuf, String), InsightError> {
    let view = cobolt_compiler::project_manifest_view(root.manifest()).map_err(failed)?;
    let current = crate::web::generator::player_dir().map_err(failed)?;
    let pin = view.web.as_ref().and_then(|w| w.player.as_deref());
    let dir = crate::web::generator::select_player(&current, pin).map_err(failed)?;
    let build: Value = std::fs::read_to_string(dir.join("player-build.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .ok_or_else(|| failed(format!("{}: player-build.json cannot be read", dir.display())))?;
    let version = build["versions"]["player"].as_str().unwrap_or_default().to_string();
    if version.is_empty() {
        return Err(failed(format!("{}: player-build.json names no player version", dir.display())));
    }
    Ok((dir, version))
}

/// Publish (§9.1): validate, regenerate, bundle, snapshot, live pointer. Nothing is recorded
/// unless every step succeeds.
///
/// A Published insight whose draft differs from its last version (changed in the editor, not
/// through the Studio) is first recorded as Edited, by `actor`, so the change is published rather
/// than refused as "no changes".
pub fn publish<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, id: &str, actor: &Actor, options: &PublishOptions) -> Result<Outcome, InsightError> {
    let dir = folder(root, id)?;
    let mut state = state_or_created(root, id, actor)?;
    let mut steps = Vec::new();

    // 1. Validate.
    let t = Instant::now();
    let draft = read_draft(root, id).map_err(InsightError::Invalid)?;
    refuse_unsaved(host, root, &draft.read)?;
    let draft_hash = format!("sha256:{}", version::sha256_hex(&draft.files[0].1));
    if state.state == State::Published && last_draft_hash(&dir, &state).as_deref() != Some(draft_hash.as_str()) {
        state = state.edit(actor)?;
    }
    let next = state.publish(actor, options.reason.as_deref())?;
    let number = next.last_version;
    let mut checked = Validation::default();
    check_draft(&draft, &mut checked);
    check_errors(host, root, &mut checked)?;
    if !checked.errors.is_empty() {
        return Err(InsightError::Invalid(checked.errors));
    }
    steps.push(Step { name: "validate", ms: t.elapsed().as_millis() });

    // 2. Regenerate the insight programs (T19).
    let t = Instant::now();
    let changed = cobolt_compiler::backend_build::regenerate_insights(root.dir()).map_err(failed)?;
    host.written(&changed);
    let view = cobolt_compiler::project_manifest_view(root.manifest()).map_err(failed)?;
    let backend = cobolt_codegen::insights::project_files(&cobolt_codegen::insights::ProjectInsights {
        project_dir: root.dir().to_path_buf(),
        datasources: view.datasources.clone(),
        max_rows: view.insights_settings.max_rows_per_query,
        rest: cobolt_compiler::project_connections(root.manifest()).rest,
        aws: cobolt_compiler::project_connections(root.manifest()).aws,
    })
    .map_err(|e| InsightError::Invalid(vec![e]))?;
    steps.push(Step { name: "regenerate", ms: t.elapsed().as_millis() });

    // 3. The bundle (T25).
    let t = Instant::now();
    let (bundle, player_version) = bundle_of(root, &draft, number)?;
    steps.push(Step { name: "bundle", ms: t.elapsed().as_millis() });

    // 4. The version folder (T7).
    let t = Instant::now();
    let mut files = draft.files.clone();
    files.extend(backend.into_iter().map(|(name, text)| (format!("backend/{name}"), text.into_bytes())));
    files.extend(bundle.files.iter().map(|f| (format!("bundle/{}", f.path), f.bytes.clone())));
    let info = VersionInfo {
        format: VERSION_FORMAT,
        insight: id.to_string(),
        number,
        label: options.label.clone().filter(|l| !l.trim().is_empty()).unwrap_or_else(|| format!("v{number}")),
        notes: options.notes.clone(),
        author: actor.who.to_string(),
        time: actor.when.to_string(),
        draft_hash,
        player: player_version,
        contract: QUERY_CONTRACT,
    };
    let written = version::publish_snapshot(&dir.join(VERSIONS), &info, &files).map_err(failed)?;
    steps.push(Step { name: "snapshot", ms: t.elapsed().as_millis() });

    // 5. The live pointer and the history.
    let t = Instant::now();
    write_state(root, id, &next)?;
    steps.push(Step { name: "live pointer", ms: t.elapsed().as_millis() });

    let mut out = outcome(id, next, Some(number), steps);
    out.folder = Some(rel(root, &written));
    out.warnings = checked.warnings;
    out.written = changed.iter().map(|p| rel(root, p)).collect();
    Ok(out)
}

/// The bundle `draft` would be published in as version `number` (T25), and the player it needs.
fn bundle_of(root: &ProjectRoot, draft: &Draft, number: u32) -> Result<(cobolt_web_bundle::insight::InsightBundle, String), InsightError> {
    let catalog = draft.catalog().map_err(|e| InsightError::Invalid(vec![e.message]))?;
    let doc = PlayerDoc::freeze(&draft.insight, &catalog).map_err(|e| InsightError::Invalid(vec![e.to_string()]))?;
    let (player_dir, player_version) = player(root)?;
    let part = player_dir.join("parts/insight");
    let part_js = std::fs::read(part.join("insight.js")).map_err(|e| failed(format!("{}: {e}", part.join("insight.js").display())))?;
    let part_wasm = std::fs::read(part.join("insight_bg.wasm")).map_err(|e| failed(format!("{}: {e}", part.join("insight_bg.wasm").display())))?;
    let bundle = cobolt_web_bundle::insight::assemble_insight_bundle(&cobolt_web_bundle::insight::InsightBundleInput {
        doc: &doc,
        sources: &draft.sources,
        queries: &draft.insight.queries,
        version: number,
        player: &player_version,
        part_js: &part_js,
        part_wasm: &part_wasm,
        entropy_len: cobolt_web_bundle::secrets::DEFAULT_ENTROPY_LEN,
    })
    .map_err(|e| InsightError::Invalid(e.problems))?;
    Ok((bundle, player_version))
}

/// The bundle of the draft as Publish would make it (with the same scans), numbered 0, written nowhere: what
/// `insight_render` (T37) shows. The files it read, for the IDE's unsaved-changes note.
pub fn draft_bundle(root: &ProjectRoot, id: &str) -> Result<(Vec<cobolt_web_bundle::BundleFile>, Vec<PathBuf>), InsightError> {
    let draft = read_draft(root, id).map_err(InsightError::Invalid)?;
    let (bundle, _) = bundle_of(root, &draft, 0)?;
    Ok((bundle.files, draft.read))
}

/// The bundle of published version `number`, read from its folder once the folder is verified against its hashes (A8).
pub fn version_bundle(root: &ProjectRoot, id: &str, number: u32) -> Result<Vec<cobolt_web_bundle::BundleFile>, InsightError> {
    let dir = verified(root, id, number)?.join("bundle");
    let mut files = Vec::new();
    let rd = std::fs::read_dir(&dir).map_err(|e| failed(format!("{}: {e}", rel(root, &dir))))?;
    for e in rd.flatten() {
        if e.path().is_file() {
            let path = e.file_name().to_string_lossy().into_owned();
            let bytes = std::fs::read(e.path()).map_err(|err| failed(format!("{}: {err}", rel(root, &e.path()))))?;
            files.push(cobolt_web_bundle::BundleFile { path, bytes });
        }
    }
    Ok(files)
}

/// The version the draft is the same as, when nothing changed since it was published: Publish refuses it.
pub fn unchanged_since(root: &ProjectRoot, id: &str) -> Result<Option<u32>, InsightError> {
    let Some(state) = read_state(root, id)?.filter(|s| s.state == State::Published) else { return Ok(None) };
    let dir = folder(root, id)?;
    let Ok(draft) = std::fs::read(dir.join(DRAFT)) else { return Ok(None) };
    let same = last_draft_hash(&dir, &state).is_some_and(|h| h == format!("sha256:{}", version::sha256_hex(&draft)));
    // A version keeps the page it was published with: one that this product would make another way can be published again.
    let bundle = dir.join(VERSIONS).join(version::folder_name(state.last_version)).join("bundle");
    let made = |file: &str, now: String| std::fs::read(bundle.join(file)).is_ok_and(|b| b == now.as_bytes());
    let same = same && made("index.js", cobolt_web_bundle::insight::page::index_js()) && made("insight.css", cobolt_web_bundle::insight::page::insight_css());
    Ok(same.then_some(state.last_version))
}

/// The draft hash the last published version was made from, if that version is there.
fn last_draft_hash(dir: &Path, state: &StateFile) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(VERSIONS).join(version::folder_name(state.last_version)).join("version.toml")).ok()?;
    VersionInfo::from_toml(&text).ok().map(|i| i.draft_hash)
}

pub(crate) fn outcome(id: &str, state: StateFile, version: Option<u32>, steps: Vec<Step>) -> Outcome {
    Outcome { id: id.to_string(), state, version, folder: None, steps, warnings: Vec::new(), written: Vec::new() }
}

/// Runs a transition that touches no file but the record.
fn transition(root: &ProjectRoot, id: &str, actor: &Actor, name: &'static str, f: impl FnOnce(&StateFile) -> Result<StateFile, Refusal>) -> Result<Outcome, InsightError> {
    let t = Instant::now();
    let state = state_or_created(root, id, actor)?;
    let next = f(&state)?;
    write_state(root, id, &next)?;
    let version = next.history.last().and_then(|e| e.version);
    Ok(outcome(id, next, version, vec![Step { name, ms: t.elapsed().as_millis() }]))
}

/// Checks version `number` against its hashes (A8) before it is served again.
pub(crate) fn verified(root: &ProjectRoot, id: &str, number: u32) -> Result<PathBuf, InsightError> {
    let dir = folder(root, id)?.join(VERSIONS).join(version::folder_name(number));
    if !dir.is_dir() {
        return Err(failed(format!("{id} has no version {number}.")));
    }
    let info = version::verify(&dir).map_err(|e| failed(format!("Version {number} of {id} cannot be served: {e}")))?;
    if info.insight != id || info.number != number {
        return Err(failed(format!("{} holds version {} of {}, not version {number} of {id}.", rel(root, &dir), info.number, info.insight)));
    }
    Ok(dir)
}

/// Puts version `number`'s definition back as the draft. Refused while the IDE holds unsaved
/// changes to it.
fn reset_draft<H: ProjectHost>(host: &mut H, root: &ProjectRoot, id: &str, number: u32) -> Result<PathBuf, InsightError> {
    let from = verified(root, id, number)?.join(DRAFT);
    let to = folder(root, id)?.join(DRAFT);
    refuse_unsaved(host, root, std::slice::from_ref(&to))?;
    let bytes = std::fs::read(&from).map_err(|e| failed(format!("{}: {e}", rel(root, &from))))?;
    write_atomically(&to, &bytes).map_err(|e| failed(format!("{}: {e}", rel(root, &to))))?;
    host.written(std::slice::from_ref(&to));
    Ok(to)
}

/// A transition that resets the draft to the version it names: the version is verified and the
/// transition allowed before the draft is touched, and the record is written after.
fn transition_with_draft<H: ProjectHost>(
    host: &mut H,
    root: &ProjectRoot,
    id: &str,
    actor: &Actor,
    name: &'static str,
    f: impl FnOnce(&StateFile) -> Result<StateFile, Refusal>,
) -> Result<Outcome, InsightError> {
    let t = Instant::now();
    let state = state_or_created(root, id, actor)?;
    let next = f(&state)?;
    let number = next.history.last().and_then(|e| e.version).ok_or_else(|| failed("the transition named no version"))?;
    let draft = reset_draft(host, root, id, number)?;
    write_state(root, id, &next)?;
    let mut out = outcome(id, next, Some(number), vec![Step { name, ms: t.elapsed().as_millis() }]);
    out.written = vec![rel(root, &draft)];
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// The other actions of §8.2

/// A saved change to the draft (the Studio's save, T33): Created and Published become Edited.
pub fn edit(root: &ProjectRoot, id: &str, actor: &Actor) -> Result<Outcome, InsightError> {
    transition(root, id, actor, "edit", |s| s.edit(actor))
}

/// Restore to Production (vN) (§9.3): Development serves version `number`. The draft and the
/// state are unchanged; the version is verified first.
pub fn restore(root: &ProjectRoot, id: &str, actor: &Actor, number: u32, reason: Option<&str>) -> Result<Outcome, InsightError> {
    let state = state_or_created(root, id, actor)?;
    // The state machine's refusal first: a Removed or Archived insight is refused as such.
    state.restore_live(actor, DEVELOPMENT, number, reason)?;
    verified(root, id, number)?;
    transition(root, id, actor, "restore", |s| s.restore_live(actor, DEVELOPMENT, number, reason))
}

/// Promote (vN) to `target` (M8, T57): the version live on the target before it goes live on `target` too, Development
/// to Test, Test to Production. The draft and the state are unchanged; the state machine's refusal comes first, then
/// the version is verified (A8), then the record is written.
///
/// `[insights] publish_requires_role` is not checked here: the IDE has no signed-in role. A deployed target checks it
/// when the operator moves its pointer (T64); the record names who promoted, either way.
pub fn promote(root: &ProjectRoot, id: &str, actor: &Actor, target: &str, number: u32, reason: Option<&str>) -> Result<Outcome, InsightError> {
    let state = state_or_created(root, id, actor)?;
    state.promote(actor, target, number, reason)?;
    verified(root, id, number)?;
    transition(root, id, actor, "promote", |s| s.promote(actor, target, number, reason))
}

/// Archive: nothing is served; the draft becomes read-only.
pub fn archive(root: &ProjectRoot, id: &str, actor: &Actor, reason: Option<&str>) -> Result<Outcome, InsightError> {
    transition(root, id, actor, "archive", |s| s.archive(actor, reason))
}

/// Reactivate (vN): version `number` goes live on Development and the draft is reset to it.
pub fn reactivate<H: ProjectHost>(host: &mut H, root: &ProjectRoot, id: &str, actor: &Actor, number: u32, reason: Option<&str>) -> Result<Outcome, InsightError> {
    transition_with_draft(host, root, id, actor, "reactivate", |s| s.reactivate(actor, number, reason))
}

/// Reopen for Editing: Archived becomes Edited; nothing is served until the next publish.
pub fn reopen(root: &ProjectRoot, id: &str, actor: &Actor) -> Result<Outcome, InsightError> {
    transition(root, id, actor, "reopen", |s| s.reopen(actor))
}

/// Discard Draft Changes: the draft is reset to the live version, and the insight is Published.
///
/// A Published insight whose draft was changed in an editor (no save recorded) is recorded as
/// Edited first, as Publish does, so its change can be discarded.
pub fn discard<H: ProjectHost>(host: &mut H, root: &ProjectRoot, id: &str, actor: &Actor) -> Result<Outcome, InsightError> {
    let changed = draft_differs(root, id)?;
    transition_with_draft(host, root, id, actor, "discard", |s| {
        let s = if s.state == State::Published && changed { s.edit(actor)? } else { s.clone() };
        s.discard(actor)
    })
}

/// Does the draft differ from the version Development serves? False when nothing is served.
fn draft_differs(root: &ProjectRoot, id: &str) -> Result<bool, InsightError> {
    let dir = folder(root, id)?;
    let Some(state) = read_state(root, id)? else { return Ok(false) };
    let Some(live) = state.live.get(DEVELOPMENT).copied() else { return Ok(false) };
    let draft = std::fs::read(dir.join(DRAFT)).map_err(|e| failed(format!("{}: {e}", rel(root, &dir.join(DRAFT)))))?;
    let served = std::fs::read_to_string(dir.join(VERSIONS).join(version::folder_name(live)).join("version.toml")).ok().and_then(|t| VersionInfo::from_toml(&t).ok());
    Ok(served.is_some_and(|i| i.draft_hash != format!("sha256:{}", version::sha256_hex(&draft))))
}

/// Remove: hidden, restorable for `[insights] removed_retention_days`. Only when nothing is served.
pub fn remove(root: &ProjectRoot, id: &str, actor: &Actor, reason: Option<&str>) -> Result<Outcome, InsightError> {
    transition(root, id, actor, "remove", |s| s.remove(actor, reason))
}

/// Restore a Removed insight to the state it was removed from, within the retention period.
pub fn restore_removed(root: &ProjectRoot, id: &str, actor: &Actor) -> Result<Outcome, InsightError> {
    let view = cobolt_compiler::project_manifest_view(root.manifest()).map_err(failed)?;
    let days = view.insights_settings.removed_retention_days;
    transition(root, id, actor, "restore removed", |s| s.restore(actor, days))
}

/// Delete Permanently: a Removed insight, by its owner. The folder (draft, record and every
/// version) is deleted, the draft leaves the project's insights list and the insight programs are
/// regenerated. The outcome carries the last record, history included, for the caller to keep
/// (the audit log, plan P3): nothing in the project holds it afterwards.
pub fn delete_permanently<H: ProjectHost>(host: &mut H, root: &ProjectRoot, id: &str, actor: &Actor) -> Result<Outcome, InsightError> {
    let t = Instant::now();
    let dir = folder(root, id)?;
    let state = read_state(root, id)?.ok_or_else(|| failed(format!("“{id}” has no record, so it was never removed.")))?;
    let last = state.delete_permanently(actor)?;
    let draft = dir.join(DRAFT);
    refuse_unsaved(host, root, std::slice::from_ref(&draft))?;
    let draft_rel = rel(root, &draft);
    host.relist(&draft_rel, None).map_err(failed)?;
    version::make_writable(&dir);
    std::fs::remove_dir_all(&dir).map_err(|e| failed(format!("{}: {e}", rel(root, &dir))))?;
    let mut written = vec![draft_rel];
    let changed = cobolt_compiler::backend_build::regenerate_insights(root.dir()).map_err(failed)?;
    host.written(&changed);
    written.extend(changed.iter().map(|p| rel(root, p)));
    let mut out = outcome(id, last, None, vec![Step { name: "delete permanently", ms: t.elapsed().as_millis() }]);
    out.written = written;
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// What the project tree shows (spec §3.1; T27)

/// A data source's row: its name and kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRow {
    /// The `.cdsrc`, project-relative.
    pub rel: String,
    pub name: String,
    /// `None` when the file cannot be read; [`SourceRow::problem`] says why.
    pub kind: Option<cobolt_insight::model::SourceKind>,
    pub problem: Option<String>,
}

/// A semantic model's row: its name, how many sources it reads and how many fields it offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRow {
    pub rel: String,
    pub name: String,
    /// The distinct logical tables (one per data source) its fields and joins name.
    pub sources: usize,
    /// Dimensions and measures.
    pub fields: usize,
    pub problem: Option<String>,
}

/// An insight's row: its name, state, live version and whether the draft differs from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InsightRow {
    /// The draft, project-relative.
    pub rel: String,
    pub id: String,
    /// The draft's name, or its id when the draft cannot be read.
    pub name: String,
    /// Created when the insight has no record yet.
    pub state: State,
    /// The version Development serves.
    pub live: Option<u32>,
    /// The version served last, for an insight that serves none now (Archived, reopened, Removed).
    pub last_live: Option<u32>,
    /// The draft differs from the live version.
    pub draft_changed: bool,
    /// The draft or the record cannot be read or trusted.
    pub problem: Option<String>,
    /// The draft is on a semantic model: *Convert to Queries…* applies to it (spec 118 T27).
    pub on_model: bool,
    /// The record, when it was read and can be trusted: what the menu asks the state machine.
    pub record: Option<StateFile>,
}

/// The rows of the *Visual Insights* category, from the project's three lists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overview {
    pub sources: Vec<SourceRow>,
    pub models: Vec<ModelRow>,
    pub insights: Vec<InsightRow>,
}

/// Reads what the tree shows of every data source, model and insight the project lists. Never
/// fails: an unreadable file is a row with its problem.
pub fn overview(project_dir: &Path, insights: &[String], datasources: &[String], models: &[String]) -> Overview {
    let read = |rel: &str| std::fs::read_to_string(project_dir.join(rel)).map_err(|e| format!("{rel}: {e}"));
    let stem = |rel: &str| Path::new(rel).file_stem().and_then(|s| s.to_str()).unwrap_or(rel).to_string();
    let sources = datasources
        .iter()
        .map(|rel| match read(rel).and_then(|t| DataSource::from_toml(&t).map_err(|e| format!("{rel}: {e}"))) {
            Ok(ds) => SourceRow { rel: rel.clone(), name: ds.name, kind: Some(ds.kind), problem: None },
            Err(e) => SourceRow { rel: rel.clone(), name: stem(rel), kind: None, problem: Some(e) },
        })
        .collect();
    let models = models
        .iter()
        .map(|rel| match read(rel).and_then(|t| SemanticModel::from_toml(&t).map_err(|e| format!("{rel}: {e}"))) {
            Ok(m) => {
                let mut tables: Vec<String> = m.dimensions.iter().map(|d| d.table.to_ascii_lowercase()).chain(m.measures.iter().map(|x| x.table.to_ascii_lowercase())).collect();
                tables.sort();
                tables.dedup();
                ModelRow { rel: rel.clone(), name: m.name, sources: tables.len(), fields: m.dimensions.len() + m.measures.len(), problem: None }
            }
            Err(e) => ModelRow { rel: rel.clone(), name: stem(rel), sources: 0, fields: 0, problem: Some(e) },
        })
        .collect();
    let insights = insights.iter().map(|rel| insight_row(project_dir, rel)).collect();
    Overview { sources, models, insights }
}

fn insight_row(project_dir: &Path, rel: &str) -> InsightRow {
    let draft = project_dir.join(rel);
    let dir = draft.parent().unwrap_or(project_dir).to_path_buf();
    let id = dir.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
    let mut row = InsightRow { rel: rel.to_string(), id: id.clone(), name: id.clone(), state: State::Created, live: None, last_live: None, draft_changed: false, problem: None, on_model: false, record: None };
    let bytes = match std::fs::read(&draft) {
        Ok(b) => b,
        Err(e) => {
            row.problem = Some(format!("{rel}: {e}"));
            return row;
        }
    };
    match Insight::from_json(&String::from_utf8_lossy(&bytes)) {
        Ok(i) => {
            row.name = i.name;
            row.on_model = i.model.is_some();
        }
        Err(e) => row.problem = Some(format!("{rel}: {e}")),
    }
    let state_rel = format!("{}/{STATE}", Path::new(rel).parent().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default());
    let state = match read_state_file(&dir.join(STATE), &state_rel, &id) {
        Ok(Some(s)) => s,
        Ok(None) => return row,
        Err(e) => {
            row.problem.get_or_insert(e);
            return row;
        }
    };
    row.state = state.state;
    row.live = state.live.get(DEVELOPMENT).copied();
    row.record = Some(state.clone());
    row.last_live = state
        .history
        .iter()
        .rev()
        // What Development served last: a Restore to Production on another target (M8) does not count.
        .find(|e| matches!(e.action, cobolt_insight::state::Action::Publish | cobolt_insight::state::Action::RestoreLive | cobolt_insight::state::Action::Reactivate) && e.target.as_deref().is_none_or(|t| t == DEVELOPMENT))
        .and_then(|e| e.version);
    if let Some(live) = row.live {
        let hash = format!("sha256:{}", version::sha256_hex(&bytes));
        let served = std::fs::read_to_string(dir.join(VERSIONS).join(version::folder_name(live)).join("version.toml")).ok().and_then(|t| VersionInfo::from_toml(&t).ok());
        row.draft_changed = served.is_some_and(|i| i.draft_hash != hash);
    }
    row
}

// ---------------------------------------------------------------------------------------------
// Versions, Copy to Draft, Rename and Duplicate (spec §3.1, §9.2; T30)

/// The person acting in the IDE: the computer's account name. The history records it; the owner
/// (the one who may delete permanently) is whoever acted first.
pub fn local_user() -> String {
    ["USER", "USERNAME", "LOGNAME"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .map(|v| v.trim().to_string())
        .find(|v| !v.is_empty())
        .unwrap_or_else(|| "developer".to_string())
}

/// One published version, as Version History lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionLine {
    pub number: u32,
    /// `version.toml`, when it can be read.
    pub info: Option<VersionInfo>,
    /// Its files against `SHA256SUMS` (A8): `Err` names the first problem.
    pub verified: Result<(), String>,
}

/// Every version of the insight, newest first, each checked against its hashes.
pub fn versions(root: &ProjectRoot, id: &str) -> Result<Vec<VersionLine>, InsightError> {
    let dir = folder(root, id)?.join(VERSIONS);
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(&dir) else { return Ok(out) };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(number) = name.strip_prefix('v').and_then(|n| n.parse::<u32>().ok()) else { continue };
        if !e.path().is_dir() || name != version::folder_name(number) {
            continue;
        }
        let info = std::fs::read_to_string(e.path().join("version.toml")).ok().and_then(|t| VersionInfo::from_toml(&t).ok());
        let verified = version::verify(&e.path()).map(|_| ()).map_err(|e| e.to_string());
        out.push(VersionLine { number, info, verified });
    }
    out.sort_by_key(|v| std::cmp::Reverse(v.number));
    Ok(out)
}

/// The draft of version `number`'s definition, to open read-only.
pub fn version_draft(root: &ProjectRoot, id: &str, number: u32) -> Result<PathBuf, InsightError> {
    Ok(verified(root, id, number)?.join(DRAFT))
}

/// Copy to Draft (§9.2): version `number`'s definition replaces the draft, a saved change like any
/// other (Created and Published become Edited). The version is verified first.
pub fn copy_to_draft<H: ProjectHost>(host: &mut H, root: &ProjectRoot, id: &str, actor: &Actor, number: u32) -> Result<Outcome, InsightError> {
    let t = Instant::now();
    let state = state_or_created(root, id, actor)?;
    let next = state.edit(actor)?;
    let draft = reset_draft(host, root, id, number)?;
    write_state(root, id, &next)?;
    let mut out = outcome(id, next, Some(number), vec![Step { name: "copy to draft", ms: t.elapsed().as_millis() }]);
    out.written = vec![rel(root, &draft)];
    Ok(out)
}

/// Rename: the insight's display name, a saved change to the draft. Its id, folder and versions keep
/// theirs.
pub fn rename<H: ProjectHost>(host: &mut H, root: &ProjectRoot, id: &str, actor: &Actor, name: &str) -> Result<Outcome, InsightError> {
    let t = Instant::now();
    let name = name.trim();
    if name.is_empty() {
        return Err(failed("An insight needs a name."));
    }
    let state = state_or_created(root, id, actor)?;
    let next = state.edit(actor)?;
    let path = folder(root, id)?.join(DRAFT);
    refuse_unsaved(host, root, std::slice::from_ref(&path))?;
    let mut insight = Insight::from_json(&std::fs::read_to_string(&path).map_err(|e| failed(format!("{}: {e}", rel(root, &path))))?).map_err(|e| failed(format!("{}: {e}", rel(root, &path))))?;
    insight.name = name.to_string();
    write_atomically(&path, insight.to_json().as_bytes()).map_err(|e| failed(format!("{}: {e}", rel(root, &path))))?;
    host.written(std::slice::from_ref(&path));
    write_state(root, id, &next)?;
    let mut out = outcome(id, next, None, vec![Step { name: "rename", ms: t.elapsed().as_millis() }]);
    out.written = vec![rel(root, &path)];
    Ok(out)
}

/// Duplicate: a new insight `new_id` named `name`, with this one's draft and no versions or record
/// (Created, owned by whoever acts on it first). Its draft joins the project's insights list
/// through the host.
pub fn duplicate<H: ProjectHost>(host: &mut H, root: &ProjectRoot, id: &str, new_id: &str, name: &str) -> Result<Outcome, InsightError> {
    let t = Instant::now();
    let from = folder(root, id)?.join(DRAFT);
    let to_dir = folder(root, new_id)?;
    if to_dir.exists() {
        return Err(failed(format!("{} already exists; choose another id.", rel(root, &to_dir))));
    }
    let name = name.trim();
    if name.is_empty() {
        return Err(failed("An insight needs a name."));
    }
    let mut insight = Insight::from_json(&std::fs::read_to_string(&from).map_err(|e| failed(format!("{}: {e}", rel(root, &from))))?).map_err(|e| failed(format!("{}: {e}", rel(root, &from))))?;
    insight.id = new_id.to_string();
    insight.name = name.to_string();
    std::fs::create_dir_all(&to_dir).map_err(|e| failed(format!("{}: {e}", rel(root, &to_dir))))?;
    let to = to_dir.join(DRAFT);
    write_atomically(&to, insight.to_json().as_bytes()).map_err(|e| failed(format!("{}: {e}", rel(root, &to))))?;
    let to_rel = rel(root, &to);
    host.record(&to_rel, crate::host::FileList::Insights).map_err(failed)?;
    let actor = Actor { who: "", when: "" };
    let mut out = outcome(new_id, StateFile::create(new_id, &actor), None, vec![Step { name: "duplicate", ms: t.elapsed().as_millis() }]);
    // Not written: the new insight has no record until someone acts on it.
    out.state.history.clear();
    out.written = vec![to_rel];
    Ok(out)
}
