// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T28, T30 — the commands of an insight's context menu, carried out on the UI thread.
//!
//! The menu ([`crate::panels::insight_versions::menu`]) and the dialogs
//! ([`crate::panels::insight_versions::InsightDialog`]) decide nothing: every action goes through
//! `cobolt_project_tools::insight` (T26), the one place that changes a record, a draft or a
//! version, exactly as the agent tools and `rcrun` do. The IDE passes it [`UiHost`], so a file
//! with unsaved changes is refused and the project model stays the only writer of its manifest.

use std::path::{Path, PathBuf};

use cobolt_insight::state::{Actor, State, DEVELOPMENT};
use cobolt_project_tools::host::{FileList, NoProject, ProjectHost};
use cobolt_project_tools::insight::{self, InsightError, Outcome, PublishOptions};
use cobolt_project_tools::{insight_definition, insight_package, ProjectRoot};

use super::CoboltApp;
use crate::i18n::Tr;
use crate::panels::insight_versions::{rule_text, InsightAction, InsightDialog, Kind, Request};
use crate::project_model::CoboltProject;
use crate::ui_text::ide;

/// The host the insight actions get on the UI thread. The IDE's own `IdeHost` asks the UI thread
/// and waits for it, so it cannot be used from the UI thread itself; this one acts on the open
/// project directly, as `HostRequest::Record` and `HostRequest::Relist` do.
pub(super) struct UiHost<'a> {
    pub root: ProjectRoot,
    pub manifest: PathBuf,
    pub project: &'a mut CoboltProject,
    /// The files the IDE holds unsaved changes for.
    pub unsaved: Vec<PathBuf>,
    pub written: Vec<PathBuf>,
    /// Files that left the project: their tabs and designers close.
    pub removed: Vec<PathBuf>,
    pub version: String,
}

/// The insights of `project`, in `dir`, whose draft is on a semantic model and may be changed (spec 118 T27).
pub(crate) fn insights_on_models(project: &CoboltProject, dir: &Path) -> Vec<String> {
    if project.files.models.is_empty() {
        return Vec::new();
    }
    let Ok(root) = ProjectRoot::open(dir) else { return Vec::new() };
    let mut read = project.clone();
    let host = UiHost { manifest: root.manifest().to_path_buf(), root: root.clone(), project: &mut read, unsaved: Vec::new(), written: Vec::new(), removed: Vec::new(), version: crate::version::VERSION.to_string() };
    let (who, when) = (insight::local_user(), cobolt_insight::state::now_utc());
    cobolt_project_tools::insight_convert::on_models(&host, &root, &project.files.insights, &Actor { who: &who, when: &when })
}

/// Moves each of [`insights_on_models`] to queries: what to look at, an insight that could not move among it. An error
/// when none moved, so nothing of the project changed.
pub(crate) fn insights_to_queries(project: &mut CoboltProject, dir: &Path) -> Result<Vec<String>, String> {
    let ids = insights_on_models(project, dir);
    let root = ProjectRoot::open(dir)?;
    let mut host = UiHost { manifest: root.manifest().to_path_buf(), root: root.clone(), project, unsaved: Vec::new(), written: Vec::new(), removed: Vec::new(), version: crate::version::VERSION.to_string() };
    let (who, when) = (insight::local_user(), cobolt_insight::state::now_utc());
    let (mut moved, mut notes, mut failed) = (0, Vec::new(), Vec::new());
    for (id, done) in cobolt_project_tools::insight_convert::all_to_queries(&mut host, &root, &ids, &Actor { who: &who, when: &when }) {
        match done {
            Ok(o) => {
                moved += 1;
                notes.extend(o.made.iter().flat_map(|m| m.notes.iter().map(move |n| format!("{}: {n}", m.flow))));
            }
            Err(e) => failed.push(format!("{id}: {e}")),
        }
    }
    if moved == 0 && !failed.is_empty() {
        return Err(failed.join(" · "));
    }
    notes.extend(failed);
    Ok(notes)
}

impl UiHost<'_> {
    /// `p` spelled as the IDE spells its paths: under the manifest's folder as the IDE opened it.
    /// `ProjectRoot` canonicalizes (`/private/var/…` on macOS); the IDE's tabs do not.
    fn ide_path(&self, p: &Path) -> PathBuf {
        match (p.strip_prefix(self.root.dir()), self.manifest.parent()) {
            (Ok(rel), Some(dir)) => dir.join(rel),
            _ => p.to_path_buf(),
        }
    }
}

impl ProjectHost for UiHost<'_> {
    fn project(&self) -> Result<ProjectRoot, NoProject> {
        ProjectRoot::open(&self.manifest).map_err(|_| NoProject::NoneOpen)
    }

    fn record(&mut self, rel: &str, list: FileList) -> Result<(), String> {
        let manifest = self.manifest.clone();
        crate::agent_kit::ide_host::handle_record(Some(self.project), rel, list, |p| crate::project_model::save_project(p, &manifest).map_err(|e| e.to_string()))
    }

    fn unsaved(&self, abs: &Path) -> bool {
        let same = |p: &PathBuf| p == abs || (p.canonicalize().ok().is_some_and(|c| abs.canonicalize().ok().is_some_and(|a| a == c)));
        self.unsaved.iter().any(same)
    }

    fn written(&mut self, abs: &[PathBuf]) {
        let mine: Vec<PathBuf> = abs.iter().map(|p| self.ide_path(p)).collect();
        self.written.extend(mine);
    }

    fn external_crates(&self) -> Vec<String> {
        self.project.crates.iter().map(|c| c.lib_name()).collect()
    }

    fn version(&self) -> String {
        self.version.clone()
    }

    /// Only a removal is asked for (Delete Permanently).
    fn relist(&mut self, from: &str, to: Option<&str>) -> Result<(), String> {
        let from = from.replace('\\', "/");
        match to {
            None => {
                self.project.remove_file(&from);
                let _ = self.project.drain_under(&from);
                let gone = self.manifest.parent().map_or_else(|| self.root.dir().join(&from), |d| d.join(&from));
                self.removed.push(gone);
            }
            Some(to) => self.project.move_entry(&from, &to.replace('\\', "/")),
        }
        crate::project_model::save_project(self.project, &self.manifest).map_err(|e| e.to_string())
    }
}

/// A done action: its outcome, the files it wrote and the files it took out of the project.
type Done = (Outcome, Vec<PathBuf>, Vec<PathBuf>);

/// An action's failure in the IDE's language.
pub(crate) fn error_text(tr: &Tr, e: &InsightError) -> String {
    match e {
        InsightError::Refused(r) => rule_text(tr, r.rule).to_string(),
        InsightError::Invalid(problems) => problems.join("\n"),
        InsightError::Failed(text) => text.clone(),
    }
}

/// Is `path` an insight file nobody may change: a published version's file, or the draft of an
/// archived or removed insight (§8.2: "Archived — read-only")?
pub(crate) fn insight_read_only(project_dir: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(project_dir) else { return false };
    let parts: Vec<_> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    match parts.as_slice() {
        [ins, _, versions, ..] if ins == "insights" && versions == insight::VERSIONS => true,
        [ins, id, draft] if ins == "insights" && draft == insight::DRAFT => ProjectRoot::open(project_dir)
            .ok()
            .and_then(|root| insight::read_state(&root, id).ok().flatten())
            .is_some_and(|s| matches!(s.state, State::Archived | State::Removed)),
        _ => false,
    }
}

impl CoboltApp {
    /// The files the IDE holds unsaved changes for: dirty designers, dirty editor tabs, the
    /// inspect designer. A writing tool refuses them.
    pub(super) fn unsaved_paths(&self) -> Vec<PathBuf> {
        let mut unsaved: Vec<PathBuf> = self.designers.iter().filter(|(_, d)| d.dirty).map(|(p, _)| p.clone()).collect();
        unsaved.extend(self.editor.tabs.iter().filter(|t| t.dirty && !t.read_only).map(|t| t.path.clone()));
        if let Some(st) = &self.inspect {
            if st.designer.dirty {
                unsaved.push(st.path.clone());
            }
        }
        unsaved
    }

    pub(super) fn insight_root(&self) -> Option<ProjectRoot> {
        self.project_path.as_ref().and_then(|p| ProjectRoot::open(p).ok())
    }

    /// *New Insight…* (spec 117 §3.1, T33): the dialog that names it.
    pub(super) fn new_insight_dialog(&mut self) {
        self.insight_dialog = Some(InsightDialog::new("", "", Kind::NewInsight { name: String::new() }));
    }

    /// *New Flow…* (spec 118 R11): the dialog that names it.
    pub(super) fn new_flow_dialog(&mut self) {
        self.insight_dialog = Some(InsightDialog::new("", "", Kind::NewFlow { name: String::new(), label: String::new(), from_model: None }));
    }

    /// *Convert to Flow…* on the model `rel` (spec 118 R29, T24): the dialog that names the flow, `<model>_flow`
    /// proposed.
    pub(super) fn convert_model_dialog(&mut self, rel: &str) {
        // The file is what converts: a model with unsaved changes in a tab is saved first.
        if self.insight_root().is_some_and(|root| self.unsaved_paths().iter().any(|p| p.ends_with(rel) && root.dir().join(rel).exists())) {
            self.output.push_status(crate::ui_text::idef("{} has unsaved changes; save or revert them first", &[&rel]));
            return;
        }
        let stem = std::path::Path::new(rel).file_stem().and_then(|s| s.to_str()).unwrap_or("model").to_ascii_lowercase();
        let proposed: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        let proposed = if proposed.starts_with(|c: char| c.is_ascii_lowercase()) { format!("{proposed}_flow") } else { format!("flow_{proposed}") };
        self.insight_dialog = Some(InsightDialog::new("", &stem, Kind::NewFlow { name: proposed, label: String::new(), from_model: Some(rel.to_string()) }));
    }

    /// Creates the blank flow `name` and opens the Studio's Data mode on it (spec 118 R11). A refusal keeps the
    /// dialog open, saying why.
    /// With `from_model`, the model's flow (*Convert to Flow*, R29): each join it says may repeat rows goes to the
    /// Output panel, to be checked.
    fn create_flow(&mut self, name: &str, label: &str, from_model: Option<&str>) {
        let tr = self.lang.tr();
        let Some(root) = self.insight_root() else { return };
        let Some(mut host) = self.ui_probe_host(&root) else { return };
        let made = match from_model {
            Some(model) => cobolt_project_tools::insight_flow::from_model(&mut host, &root, model, name, label),
            None => cobolt_project_tools::insight_flow::create(&mut host, &root, name, label),
        };
        match made {
            Ok(v) => {
                self.insight_dialog = None;
                self.project.refresh_insights();
                if let Some(model) = from_model {
                    self.output.push_status(crate::ui_text::idef("{} converted to the query {}.", &[&model, &name]));
                    for note in v["notes"].as_array().into_iter().flatten().filter_map(|n| n.as_str()) {
                        self.output.push_line(format!("⚠ {note}"));
                    }
                }
                self.open_flow_in_studio(name);
            }
            Err(e) => dialog_error(&mut self.insight_dialog, error_text(&tr, &e)),
        }
    }

    /// *Convert to Queries…* on an insight made on a semantic model (spec 118 T27). The output lists the queries written and
    /// what to check. An open Studio reads the draft again when it is opened from here.
    fn convert_insight(&mut self, id: &str, name: &str) {
        let tr = self.lang.tr();
        let Some(root) = self.insight_root() else { return };
        let Some(mut host) = self.ui_probe_host(&root) else { return };
        let who = insight::local_user();
        let when = cobolt_insight::state::now_utc();
        let mut history = cobolt_project_tools::insight_draft::History::default();
        let done = cobolt_project_tools::insight_convert::to_queries(&mut host, &root, id, &Actor { who: &who, when: &when }, &mut history);
        match done {
            Ok(done) => {
                self.insight_dialog = None;
                self.output.push_status(crate::ui_text::idef("{} now reads queries: {}.", &[&name, &done.made.iter().map(|m| m.flow.as_str()).collect::<Vec<_>>().join(", ")]));
                for m in &done.made {
                    for note in &m.notes {
                        self.output.push_line(format!("⚠ {}: {note}", m.flow));
                    }
                }
                for w in &done.changed.written {
                    self.editor.reload_file(&root.dir().join(w));
                }
                if let (Some(server), Some(project)) = (&self.insight_studio, self.studio_project()) {
                    server.set_project(project);
                }
                self.project.refresh_insights();
            }
            Err(e) => dialog_error(&mut self.insight_dialog, error_text(&tr, &e)),
        }
    }

    /// *Open in Visual Insight Studio* on a flow (spec 118 R11): the Studio's Data mode on it, with no insight.
    pub(super) fn open_flow_in_studio(&mut self, flow: &str) {
        let tr = self.lang.tr();
        if self.studio_project().is_none() {
            return;
        }
        match self.studio_launch_at(None, Some(flow), true) {
            Ok(_) => self.output.push_status(tr.ins_studio_opened.replacen("{}", flow, 1)),
            Err(e) => self.output.push_status(tr.ins_studio_failed.replacen("{}", &e, 1)),
        }
    }

    /// *Add Reference Table…* (spec 118 T18) on the open project.
    pub(super) fn open_reference_dialog(&mut self) {
        let Some(root) = self.insight_root() else { return };
        self.reference_dialog = Some(crate::panels::insight_reference::ReferenceDialog::new(root.dir()));
    }

    /// Draw Add Reference Table…, and write the table it asks to add with the agents' `reference_add`.
    pub(super) fn show_reference_dialog(&mut self, ctx: &egui::Context) {
        use crate::panels::insight_reference::{added_text, installed_text, ReferenceRequest};
        let tr = self.lang.tr();
        let Some(root) = self.insight_root() else {
            self.reference_dialog = None;
            return;
        };
        let Some(dialog) = self.reference_dialog.as_mut() else { return };
        match dialog.show(ctx, root.dir(), &tr) {
            ReferenceRequest::None => {}
            ReferenceRequest::Close => self.reference_dialog = None,
            request @ (ReferenceRequest::Add(_) | ReferenceRequest::Install(_)) => {
                use cobolt_project_tools::insight_reference::{add, install_list};
                let Some(mut host) = self.ui_probe_host(&root) else { return };
                let result = match &request {
                    ReferenceRequest::Install(list) => install_list(&mut host, &root, list).map(|a| installed_text(&a)),
                    ReferenceRequest::Add(table) => add(&mut host, &root, table).map(|a| added_text(&a)),
                    _ => return,
                };
                let written = std::mem::take(&mut host.written);
                drop(host);
                match result {
                    Ok(said) => {
                        self.output.push_status(said);
                        for w in written {
                            self.editor.reload_file(&w);
                        }
                        self.reference_dialog = None;
                        self.project.refresh_insights();
                    }
                    Err(e) => {
                        if let Some(d) = self.reference_dialog.as_mut() {
                            d.error = Some(error_text(&tr, &e));
                        }
                    }
                }
            }
        }
    }

    /// Draw Add Outside Service…, and write the connector it asks to add with the agents' `connector_add`; its file
    /// opens in the editor.
    pub(super) fn show_connector_dialog(&mut self, ctx: &egui::Context) {
        use crate::panels::insight_connector::ConnectorRequest;
        let tr = self.lang.tr();
        let Some(dialog) = self.connector_dialog.as_mut() else { return };
        let preset = match dialog.show(ctx, &tr) {
            ConnectorRequest::None => return,
            ConnectorRequest::Close => {
                self.connector_dialog = None;
                return;
            }
            ConnectorRequest::Add(p) => p,
        };
        let Some(root) = self.insight_root() else {
            self.connector_dialog = None;
            return;
        };
        let Some(mut host) = self.ui_probe_host(&root) else { return };
        match cobolt_project_tools::insight_reference::add_connector(&mut host, &root, preset.text) {
            Ok(answer) => {
                self.connector_dialog = None;
                self.output.push_status(crate::ui_text::idef("Outside service {} added. Nothing is sent until a query that uses it is refreshed.", &[&answer["provider"].as_str().unwrap_or_default()]));
                self.project.refresh_insights();
                if let Some(rel) = answer["rel"].as_str() {
                    self.open_in_editor(root.dir().join(rel));
                }
            }
            Err(e) => {
                if let Some(d) = self.connector_dialog.as_mut() {
                    d.error = Some(error_text(&tr, &e));
                }
            }
        }
    }

    /// Creates the blank insight `name` and opens it in the Studio (§4.1). A refusal keeps the dialog open.
    fn create_insight(&mut self, name: &str) {
        let tr = self.lang.tr();
        let Some(root) = self.insight_root() else { return };
        let Some(mut host) = self.ui_probe_host(&root) else { return };
        match cobolt_project_tools::insight_draft::create(&mut host, &root, name, tr.ins_first_page) {
            Ok(id) => {
                self.insight_dialog = None;
                self.project.refresh_insights();
                self.open_insight_studio(Some(&id), name);
            }
            Err(e) => dialog_error(&mut self.insight_dialog, error_text(&tr, &e)),
        }
    }

    /// Once a frame, while the Studio is open (T35): its canvas's calls go to the relay of the project's Backend when it
    /// listens; a call that finds none has the Backend started here, as §4.1 says the IDE does, or hears why it cannot be.
    pub(super) fn sync_studio_link(&mut self, ctx: &egui::Context) {
        use crate::studio_link::{LinkTexts, StudioLink};
        // The Studio's canvas and the agents' insight_render (T37) read the development Backend through
        // the link, so it lives while a project is open; the Backend starts only on a first call.
        if self.project_path.is_none() {
            return;
        }
        let tr = self.lang.tr();
        let texts = LinkTexts { stopped: tr.ins_studio_backend_stopped.to_string(), slow: tr.ins_studio_backend_slow.to_string(), no_answer: ide("The model did not answer in time.").to_string() };
        let link = match &self.studio_link {
            Some(link) => {
                link.set_texts(texts);
                link.clone()
            }
            None => {
                let wake = ctx.clone();
                let link = StudioLink::new(texts, move || wake.request_repaint());
                if let Some(server) = &self.insight_studio {
                    server.set_caller(Some(link.caller()));
                    server.set_model(Some(link.model()));
                }
                self.agent_tools.set_insight_data(Some(link.caller()));
                self.studio_link = Some(link.clone());
                link
            }
        };
        let project_dir = self.project_path.as_ref().and_then(|p| p.parent()).map(|p| p.to_path_buf());
        // The Studio's Ask (T86), on Grace's model: she is who the project's agents are led by.
        for (ask, reply) in link.take_questions() {
            let started = match project_dir.as_deref().and_then(|d| crate::grace_host::grace_connection(d, &self.llm)) {
                Some(cfg) => Ok(crate::llm::spawn_insight_question(&cfg, &ask.system, &ask.turns)),
                None => Err(ide("Ask needs a model. Give Grace one in the Models Manager.").to_string()),
            };
            let _ = reply.send(started);
        }
        let relay = self
            .backend_run
            .as_ref()
            .filter(|r| r.is_running() && r.url().is_some() && Some(&r.project_dir) == project_dir.as_ref())
            .map(|r| r.relay());
        let up = relay.is_some();
        link.set_relay(relay);
        if up {
            self.studio_backend_starting = false;
            self.studio_backend_failed_at = None;
            return;
        }
        // The Backend started for the Studio ended before it listened: the Output panel has its lines.
        if self.studio_backend_starting && self.backend_run.is_none() {
            self.studio_backend_starting = false;
            self.studio_backend_failed_at = Some(std::time::Instant::now());
            link.refuse(tr.ins_studio_backend_failed.to_string());
        }
        if link.take_wanted() && self.backend_run.is_none() {
            if self.backend_project_dir().or_else(|| self.insight_backend_dir()).is_none() {
                link.refuse(tr.ins_studio_no_backend.to_string());
                return;
            }
            // A start that just failed is not repeated for each visual and each redraw (T45): the calls give up
            // with the reason the Output panel already has, until the pause is over.
            if !crate::studio_link::may_start(self.studio_backend_failed_at, std::time::Instant::now()) {
                link.refuse(tr.ins_studio_backend_failed.to_string());
                return;
            }
            self.output.push_status(tr.ins_studio_backend_starting.to_string());
            self.start_backend();
            if self.backend_run.is_some() {
                self.studio_backend_starting = true;
            } else {
                self.studio_backend_failed_at = Some(std::time::Instant::now());
                link.refuse(tr.ins_studio_backend_failed.to_string());
            }
        }
    }

    /// What the Studio answers for: the open project, its insights and the IDE's language.
    fn studio_project(&self) -> Option<cobolt_project_tools::insight_studio::StudioProject> {
        let p = self.cobolt_project.as_ref()?;
        let dir = self.project_path.as_ref()?.parent()?.to_path_buf();
        Some(cobolt_project_tools::insight_studio::StudioProject {
            dir,
            name: p.project.name.clone(),
            lang: self.lang.code().to_string(),
            insights: p.files.insights.clone(),
        })
    }

    /// Spec 117 §4.1 (T32): Visual Insight Studio in the browser, on `id` (or the picker). The IDE serves
    /// it on loopback for as long as the project is open, and every launch is a new one-time token.
    pub(super) fn open_insight_studio(&mut self, id: Option<&str>, name: &str) {
        let tr = self.lang.tr();
        if self.studio_project().is_none() {
            return;
        }
        match self.studio_launch(id, true) {
            Ok(_) => self.output.push_status(tr.ins_studio_opened.replacen("{}", name, 1)),
            Err(e) => self.output.push_status(tr.ins_studio_failed.replacen("{}", &e, 1)),
        }
    }

    /// The Studio's server for the open project, started when it is not yet, and a new one-time launch address for
    /// `id` (an insight's id; `None` lists them). With `browse`, the address is opened in the project's Preview
    /// browser, as the insight's menu does; without, it is only answered (the agents' `open_insight_studio`, T45).
    pub(super) fn studio_launch(&mut self, id: Option<&str>, browse: bool) -> Result<String, String> {
        self.studio_launch_at(id, None, browse)
    }

    /// [`Self::studio_launch`], its Data mode on `flow` when one is given (spec 118 R11).
    pub(super) fn studio_launch_at(&mut self, id: Option<&str>, flow: Option<&str>, browse: bool) -> Result<String, String> {
        use cobolt_project_tools::insight_studio as studio;
        use cobolt_project_tools::web::preview::{open_in_browser, BrowserChoice};
        let tr = self.lang.tr();
        let project = self.studio_project().ok_or_else(|| "no project is open in the IDE".to_owned())?;
        match &self.insight_studio {
            Some(server) => server.set_project(project),
            None => {
                let texts = studio::StudioTexts { not_launched: tr.ins_studio_not_launched.to_string(), no_data: tr.ins_studio_no_data.to_string() };
                // The Studio's writes go through the IDE as an agent's do (T33): refused for a file
                // with unsaved changes, and what is written is reloaded.
                let shared = self.agent_tools.clone();
                let host: studio::HostFactory = std::sync::Arc::new(move || {
                    Box::new(crate::agent_kit::ide_host::IdeHost::new(shared.clone())) as Box<dyn ProjectHost + Send>
                });
                let server = studio::start(&studio::studio_dir()?, project, texts, host)?;
                if let Some(link) = &self.studio_link {
                    server.set_caller(Some(link.caller()));
                    server.set_model(Some(link.model()));
                }
                self.insight_studio = Some(server);
            }
        }
        let url = self.insight_studio.as_ref().expect("started above").launch_url_at(id, flow)?;
        if browse {
            // The browser the project's Preview uses, unless that is a program's path, which the
            // Preview confirms before it runs and the Studio does not ask about.
            let setting = self.cobolt_project.as_ref().map(|p| p.web_settings().preview_browser).unwrap_or_default();
            let choice = match BrowserChoice::parse(&setting) {
                BrowserChoice::Path(_) => BrowserChoice::System,
                c => c,
            };
            open_in_browser(&url, &choice)?;
        }
        Ok(url)
    }

    /// A command of an insight's menu: one that opens a dialog opens it; the others act at once.
    pub(super) fn insight_command(&mut self, id: String, name: String, action: InsightAction) {
        let tr = self.lang.tr();
        let Some(root) = self.insight_root() else { return };
        let record = insight::read_state(&root, &id);
        let pointers = record.as_ref().ok().and_then(|r| r.as_ref()).map(|r| r.live.clone()).unwrap_or_default();
        let live = pointers.get(DEVELOPMENT).copied();
        let last = record.as_ref().ok().and_then(|r| r.as_ref()).map_or(0, |r| r.last_version);
        let state = record.as_ref().ok().and_then(|r| r.as_ref()).map_or(State::Created, |r| r.state);
        let versions = || insight::versions(&root, &id);
        let kind = match action {
            InsightAction::OpenInStudio => {
                self.open_insight_studio(Some(&id), &name);
                return;
            }
            InsightAction::Publish => {
                let host = self.ui_probe_host(&root);
                match host.as_ref().map(|h| insight::validate(h, &root, &id)) {
                    Some(Ok(validation)) => Ok(Kind::Publish { validation, label: String::new(), notes: String::new(), reason: String::new(), outcome: None }),
                    Some(Err(e)) => Err(e),
                    None => return,
                }
            }
            InsightAction::Discard => Ok(Kind::ConfirmDiscard { live: live.unwrap_or(last) }),
            InsightAction::ConvertToQueries => Ok(Kind::ConfirmConvert),
            InsightAction::VersionHistory => versions().map(|versions| Kind::History { versions, live: pointers.clone(), state, confirm_copy: None }),
            InsightAction::Promote => versions().map(|versions| Kind::Promote { live: pointers.clone(), versions, reason: String::new() }),
            InsightAction::RestoreLive => versions().map(|versions| Kind::Choose { reactivate: false, choice: live.unwrap_or(last), versions }),
            InsightAction::Reactivate => versions().map(|versions| Kind::Choose { reactivate: true, choice: last, versions }),
            InsightAction::DeletePermanently => versions().map(|v| Kind::ConfirmDelete { versions: v.iter().map(|l| l.number).collect() }),
            InsightAction::Duplicate => Ok(Kind::Duplicate { id: free_id(&root, &id), name: format!("{name} (2)") }),
            InsightAction::Rename => Ok(Kind::Rename { name: name.clone() }),
            InsightAction::Archive | InsightAction::Reopen | InsightAction::Remove | InsightAction::Restore => {
                let who = insight::local_user();
                let when = cobolt_insight::state::now_utc();
                let actor = Actor { who: &who, when: &when };
                let result = match action {
                    InsightAction::Archive => insight::archive(&root, &id, &actor, None),
                    InsightAction::Reopen => insight::reopen(&root, &id, &actor),
                    InsightAction::Remove => insight::remove(&root, &id, &actor, None),
                    _ => insight::restore_removed(&root, &id, &actor),
                };
                self.insight_done(&name, action.label(&tr), result.map(|o| (o, Vec::new(), Vec::new())));
                return;
            }
        };
        match kind {
            Ok(kind) => self.insight_dialog = Some(InsightDialog::new(&id, &name, kind)),
            Err(e) => self.output.push_status(tr.ins_failed.replacen("{}", action.label(&tr).trim_end_matches('…'), 1).replacen("{}", &error_text(&tr, &e), 1)),
        }
    }

    /// *Export Version…* (M15): writes the signed package, and says which key signed it.
    pub(super) fn export_insight_to(&mut self, id: &str, name: &str, number: u32, path: &Path) {
        let tr = self.lang.tr();
        let Some(root) = self.insight_root() else { return };
        let done = insight_package::signing_key(&crate::llm::base_dir()).and_then(|key| {
            let bytes = insight_package::export(&root, id, number, &key)?;
            std::fs::write(path, bytes).map_err(|e| InsightError::Failed(format!("{}: {e}", path.display())))?;
            Ok(insight_package::fingerprint_of(&key))
        });
        match done {
            Ok(key) => self.output.push_status(crate::ui_text::idef("{} v{} was exported to {}. Your signing key: {}", &[&name, &number, &path.display(), &key])),
            Err(e) => self.output.push_status(tr.ins_failed.replacen("{}", crate::ui_text::ide("Export…").trim_end_matches('…'), 1).replacen("{}", &error_text(&tr, &e), 1)),
        }
    }

    /// *Definition…* of a version: writes what it is made of where the developer chose, as that file's ending says.
    pub(super) fn export_definition_to(&mut self, id: &str, name: &str, number: u32, path: &Path) {
        let tr = self.lang.tr();
        let Some(root) = self.insight_root() else { return };
        let done = insight_definition::text(&root, id, number, insight_definition::Format::of(path))
            .and_then(|text| std::fs::write(path, text).map_err(|e| InsightError::Failed(format!("{}: {e}", path.display()))));
        match done {
            Ok(()) => self.output.push_status(crate::ui_text::idef("The definition of {} v{} was saved to {}.", &[&name, &number, &path.display()])),
            Err(e) => self.output.push_status(tr.ins_failed.replacen("{}", crate::ui_text::ide("Definition…").trim_end_matches('…'), 1).replacen("{}", &error_text(&tr, &e), 1)),
        }
    }

    /// *Import Insight…* (M15): chooses the package.
    pub(super) fn choose_insight_package(&mut self) {
        let spec = crate::file_dialog::DialogSpec::open().filter(crate::ui_text::ide("Insight package"), &[insight_package::EXTENSION]);
        self.begin_file_dialog(super::FileRequest::ImportInsight, spec);
    }

    /// The chosen package, read and checked: the dialog says what it holds before anything is written.
    pub(super) fn read_insight_package(&mut self, path: &Path) {
        let tr = self.lang.tr();
        let read = std::fs::read(path).map_err(|e| InsightError::Failed(format!("{}: {e}", path.display()))).and_then(|b| insight_package::read(&b));
        match read {
            Ok(p) => self.insight_dialog = Some(InsightDialog::new(&p.insight.clone(), &p.name.clone(), Kind::Import { package: Box::new(p), notes: None })),
            Err(e) => self.output.push_status(tr.ins_failed.replacen("{}", crate::ui_text::ide("Import Insight…").trim_end_matches('…'), 1).replacen("{}", &error_text(&tr, &e), 1)),
        }
    }

    /// A host to read with (validation); `None` without an open project.
    fn ui_probe_host(&mut self, root: &ProjectRoot) -> Option<UiHost<'_>> {
        let unsaved = self.unsaved_paths();
        let manifest = self.project_path.clone()?;
        let project = self.cobolt_project.as_mut()?;
        Some(UiHost { root: root.clone(), manifest, project, unsaved, written: Vec::new(), removed: Vec::new(), version: crate::version::VERSION.to_string() })
    }

    /// Run `act` with a [`UiHost`]; answers its outcome with the files it wrote and removed.
    fn with_ui_host(&mut self, act: impl FnOnce(&mut UiHost<'_>, &ProjectRoot) -> Result<Outcome, InsightError>) -> Option<Result<Done, InsightError>> {
        let root = self.insight_root()?;
        let mut host = self.ui_probe_host(&root)?;
        let result = act(&mut host, &root);
        Some(result.map(|o| (o, std::mem::take(&mut host.written), std::mem::take(&mut host.removed))))
    }

    /// Draw the open insight dialog and carry out what it asks.
    pub(super) fn show_insight_dialog(&mut self, ctx: &egui::Context) {
        let tr = self.lang.tr();
        let Some(dialog) = self.insight_dialog.as_mut() else { return };
        let Some(request) = dialog.show(ctx, &tr) else { return };
        let (id, name) = (dialog.id.clone(), dialog.name.clone());
        let who = insight::local_user();
        let when = cobolt_insight::state::now_utc();
        let actor = Actor { who: &who, when: &when };
        let opt = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
        let (label, result) = match request {
            Request::Close => {
                self.insight_dialog = None;
                return;
            }
            Request::OpenVersion(n) => {
                if let Some(root) = self.insight_root() {
                    match insight::version_draft(&root, &id, n) {
                        Ok(path) => {
                            self.insight_dialog = None;
                            self.asset_preview = None;
                            self.editor.open_file_ro(path, true);
                        }
                        Err(e) => dialog_error(&mut self.insight_dialog, error_text(&tr, &e)),
                    }
                }
                return;
            }
            Request::Compare { from, to } => {
                if let Some(root) = self.insight_root() {
                    let compared = cobolt_project_tools::insight_compare::compare(&root, &id, from, to).and_then(|result| Ok((result, insight::versions(&root, &id)?)));
                    match compared {
                        Ok((result, versions)) => self.insight_dialog = Some(InsightDialog::new(&id, &name, Kind::Compare { versions, from, to, result })),
                        Err(e) => dialog_error(&mut self.insight_dialog, error_text(&tr, &e)),
                    }
                }
                return;
            }
            Request::History => {
                self.insight_command(id, name, InsightAction::VersionHistory);
                return;
            }
            Request::Export(number) => {
                let spec = crate::file_dialog::DialogSpec::save()
                    .filter(crate::ui_text::ide("Insight package"), &[insight_package::EXTENSION])
                    .file_name(insight_package::file_name(&id, number));
                self.begin_file_dialog(super::FileRequest::ExportInsight { id, name, number }, spec);
                return;
            }
            Request::Definition(number) => {
                let spec = crate::file_dialog::DialogSpec::save().filter("JSON, XML", &["json", "xml"]).file_name(insight_definition::file_name(&id, number));
                self.begin_file_dialog(super::FileRequest::ExportDefinition { id, name, number }, spec);
                return;
            }
            Request::Import => {
                let Kind::Import { package, .. } = &dialog.kind else { return };
                let package = package.clone();
                let mut said = Vec::new();
                let result = self.with_ui_host(|h, root| {
                    let done = insight_package::import(h, root, &package, &actor)?;
                    said = done.notes;
                    Ok(done.outcome)
                });
                match result {
                    None => {}
                    Some(Err(e)) => dialog_error(&mut self.insight_dialog, error_text(&tr, &e)),
                    Some(Ok(done)) => {
                        // The dialog stays open on what to look at.
                        self.insight_dialog = Some(InsightDialog::new(&id, &name, Kind::Import { package, notes: Some(said) }));
                        self.insight_done(&name, crate::ui_text::ide("Import Insight…"), Ok(done));
                    }
                }
                return;
            }
            Request::Publish { label, notes, reason } => {
                let options = PublishOptions { label: opt(&label), notes: notes.trim().to_string(), reason: opt(&reason) };
                let result = self.with_ui_host(|h, root| insight::publish(h, root, &id, &actor, &options));
                // The dialog stays open on its outcome: each step and its time (T26).
                if let (Some(d), Some(r)) = (self.insight_dialog.as_mut(), result.as_ref()) {
                    if let Kind::Publish { outcome, .. } = &mut d.kind {
                        *outcome = Some(r.as_ref().map(|(o, _, _)| Box::new(o.clone())).map_err(|e| error_text(&tr, e)));
                    }
                }
                if let Some(result) = result {
                    self.insight_done(&name, tr.ins_cmd_publish, result);
                }
                return;
            }
            Request::RestoreLive(n) => (tr.ins_cmd_restore_live, self.insight_root().map(|root| insight::restore(&root, &id, &actor, n, None).map(|o| (o, Vec::new(), Vec::new())))),
            Request::Promote { target, version, reason } => (
                tr.ins_cmd_promote,
                self.insight_root().map(|root| insight::promote(&root, &id, &actor, &target, version, opt(&reason).as_deref()).map(|o| (o, Vec::new(), Vec::new()))),
            ),
            Request::Reactivate(n) => (tr.ins_cmd_reactivate, self.with_ui_host(|h, root| insight::reactivate(h, root, &id, &actor, n, None))),
            Request::CopyToDraft(n) => (tr.ins_btn_copy, self.with_ui_host(|h, root| insight::copy_to_draft(h, root, &id, &actor, n))),
            Request::Discard => (tr.ins_cmd_discard, self.with_ui_host(|h, root| insight::discard(h, root, &id, &actor))),
            Request::ConvertToQueries => {
                self.convert_insight(&id, &name);
                return;
            }
            Request::DeletePermanently => (tr.ins_cmd_delete, self.with_ui_host(|h, root| insight::delete_permanently(h, root, &id, &actor))),
            Request::Rename(new) => (tr.ins_cmd_rename, self.with_ui_host(|h, root| insight::rename(h, root, &id, &actor, &new))),
            Request::Duplicate { id: new_id, name: new_name } => (tr.ins_cmd_duplicate, self.with_ui_host(|h, root| insight::duplicate(h, root, &id, &new_id, &new_name))),
            Request::Create(new_name) => {
                self.create_insight(&new_name);
                return;
            }
            Request::CreateFlow { name: new_name, label: new_label, from_model } => {
                self.create_flow(&new_name, &new_label, from_model.as_deref());
                return;
            }
        };
        let Some(result) = result else { return };
        match result {
            Ok(done) => {
                self.insight_dialog = None;
                self.insight_done(&name, label, Ok(done));
            }
            // A refused or failed action keeps its dialog open, saying why.
            Err(e) => dialog_error(&mut self.insight_dialog, error_text(&tr, &e)),
        }
    }

    /// After an action: the status line, the tabs of the files it wrote or removed, the read-only
    /// flag of the insight drafts, and the tree.
    fn insight_done(&mut self, name: &str, label: &str, result: Result<Done, InsightError>) {
        let tr = self.lang.tr();
        // An open Studio lists the project's insights as they are now (a rename, a duplicate, a delete).
        if let (Some(server), Some(project)) = (&self.insight_studio, self.studio_project()) {
            server.set_project(project);
        }
        let what = label.trim_end_matches('…');
        match result {
            Ok((outcome, written, removed)) => {
                let mut line = format!("{} — {}", what, ins_state_text(&tr, outcome.state.state));
                if let Some(v) = outcome.state.live.get(DEVELOPMENT) {
                    line.push_str(&format!(" · {} v{v}", tr.ins_live_mark));
                }
                for t in [cobolt_insight::state::TEST, cobolt_insight::state::PRODUCTION] {
                    if let Some(v) = outcome.state.live.get(t) {
                        line.push_str(&format!(" · {} v{v}", crate::panels::insight_versions::target_text(&tr, t)));
                    }
                }
                self.output.push_status(tr.ins_status.replacen("{}", name, 1).replacen("{}", &line, 1));
                let root = self.project_dir();
                for w in outcome.written.iter().filter_map(|r| root.as_ref().map(|d| d.join(r))).chain(written) {
                    self.editor.reload_file(&w);
                }
                for gone in removed {
                    self.close_views_under(&gone);
                    self.editor.tabs.retain(|t| t.path != gone);
                    if self.editor.active >= self.editor.tabs.len() && !self.editor.tabs.is_empty() {
                        self.editor.active = self.editor.tabs.len() - 1;
                    }
                }
                if let Some(dir) = root {
                    for tab in self.editor.tabs.iter_mut() {
                        if tab.path.starts_with(dir.join("insights")) {
                            tab.read_only = insight_read_only(&dir, &tab.path);
                        }
                    }
                }
            }
            Err(e) => {
                self.output.push_status(tr.ins_failed.replacen("{}", what, 1).replacen("{}", &error_text(&tr, &e), 1));
            }
        }
        self.project.refresh_insights();
    }
}

impl CoboltApp {
    /// The credentials the IDE keeps for the open project's SQL and REST connections, by the environment variable a
    /// built application reads each from: for the data-source wizard (T29) and the agents' data-source tools
    /// (T37). They reach only the database driver and the connection's own service.
    pub(crate) fn sql_credentials(&self) -> crate::panels::insight_datasource::Credentials {
        let mut credentials = crate::panels::insight_datasource::Credentials::new();
        let Some(project) = self.cobolt_project.as_ref() else { return credentials };
        let app = project.project.name.clone();
        for c in &project.sql_connections {
            for (part, var) in [("user", "USER"), ("password", "PASSWORD")] {
                let slot = cobolt_forms::connections::sql_credential_slot(&app, &c.name, part);
                if let Some(v) = self.llm.api_keys.get(&slot).filter(|v| !v.is_empty()) {
                    credentials.insert(cobolt_forms::connections::sql_env_var(&app, &c.name, var), v.clone());
                }
            }
        }
        for (_, var, key) in self.service_keys() {
            credentials.insert(var, key);
        }
        credentials
    }

    /// The keys the IDE keeps for the open project's REST connections: each connection's name, the variable a program
    /// reads its key from, and the key.
    pub(crate) fn service_keys(&self) -> Vec<(String, String, String)> {
        use cobolt_forms::connections::{connection_key_env, connection_key_slot};
        let rest = self.cobolt_project.iter().flat_map(|p| &p.integrations.rest_connections);
        rest.filter_map(|c| {
            let key = self.llm.api_keys.get(&connection_key_slot(&c.id)).filter(|k| !k.trim().is_empty())?;
            Some((c.name.clone(), connection_key_env(&c.id), key.clone()))
        })
        .collect()
    }

    /// Spec 117 T29, T51 — open Add Data Source… on the open project. The window reads a SQL source with
    /// the credentials the IDE keeps for each connection, as a built application reads them from
    /// its environment; they reach only the database driver.
    pub(super) fn open_datasource_wizard(&mut self) {
        let credentials = self.sql_credentials();
        let (Some(root), Some(project)) = (self.insight_root(), self.cobolt_project.as_ref()) else { return };
        let connections = project.sql_connections.iter().map(|c| c.name.clone()).collect();
        // The project's sources: their names are taken, and a table one of them reads says so.
        let existing = project
            .files
            .datasources
            .iter()
            .filter_map(|r| std::fs::read_to_string(root.dir().join(r)).ok())
            .filter_map(|t| cobolt_insight::model::DataSource::from_toml(&t).ok())
            .collect();
        self.datasource_wizard = Some(crate::panels::insight_datasource::DataSourceWizard::new(root, connections, credentials, existing));
    }

    /// Draw the window, and write what it asks to add: one source per ticked table.
    pub(super) fn show_datasource_wizard(&mut self, ctx: &egui::Context) {
        use crate::panels::insight_datasource::WizardRequest;
        let tr = self.lang.tr();
        // A connection added from the window (New SQL connection…) is listed at once, with its credentials.
        let names: Vec<String> = self.cobolt_project.as_ref().map(|p| p.sql_connections.iter().map(|c| c.name.clone()).collect()).unwrap_or_default();
        if self.datasource_wizard.as_ref().is_some_and(|w| w.connections != names) {
            let credentials = self.sql_credentials();
            if let Some(w) = self.datasource_wizard.as_mut() {
                w.set_connections(names, credentials);
            }
        }
        let Some(wizard) = self.datasource_wizard.as_mut() else { return };
        match wizard.show(ctx, &tr) {
            WizardRequest::None => {}
            WizardRequest::Close => self.datasource_wizard = None,
            WizardRequest::NewConnection => self.open_sql_editor(None),
            WizardRequest::Add(sources) => {
                let Some(root) = self.insight_root() else { return };
                let Some(mut host) = self.ui_probe_host(&root) else { return };
                let mut problems = Vec::new();
                let mut added = Vec::new();
                let mut said = Vec::new();
                for ds in sources {
                    match cobolt_project_tools::insight_source::add_source(&mut host, &root, &ds) {
                        Ok(a) => {
                            said.push(tr.dsw_added.replacen("{}", &ds.name, 1).replacen("{}", &a.rel, 1));
                            added.push(ds);
                        }
                        Err(e) => problems.push(format!("{}: {e}", ds.name)),
                    }
                }
                let written = std::mem::take(&mut host.written);
                drop(host);
                for line in said {
                    self.output.push_status(line);
                }
                for w in written {
                    self.editor.reload_file(&w);
                }
                if !added.is_empty() {
                    self.project.refresh_insights();
                }
                if problems.is_empty() {
                    self.datasource_wizard = None;
                } else if let Some(w) = self.datasource_wizard.as_mut() {
                    // What was written stays written; the window says what was not, and keeps those tables ticked.
                    for ds in added {
                        w.added(ds);
                    }
                    w.problems = problems;
                }
            }
        }
    }
}

fn dialog_error(dialog: &mut Option<InsightDialog>, text: String) {
    if let Some(d) = dialog.as_mut() {
        d.error = Some(text);
    }
}

fn ins_state_text(tr: &Tr, state: State) -> &'static str {
    match state {
        State::Created => tr.ins_state_created,
        State::Edited => tr.ins_state_edited,
        State::Published => tr.ins_state_published,
        State::Archived => tr.ins_state_archived,
        State::Removed => tr.ins_state_removed,
    }
}

/// The first `<id>-2`, `<id>-3`, … that has no folder yet, kept within the 64 characters of an id.
fn free_id(root: &ProjectRoot, id: &str) -> String {
    let base: String = id.chars().take(60).collect();
    (2..1000).map(|n| format!("{base}-{n}")).find(|c| !root.dir().join("insights").join(c).exists()).unwrap_or_else(|| format!("{base}-copy"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights");
    const ID: &str = "sales-performance-2026";

    fn copy(src: &Path, dst: &Path) {
        std::fs::create_dir_all(dst).unwrap();
        for e in std::fs::read_dir(src).unwrap().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if ["dist", "bin", "debug", "temp", "Knowledge Base", "versions", "state.toml"].contains(&n.as_str()) {
                continue;
            }
            let to = dst.join(&n);
            if e.path().is_dir() {
                copy(&e.path(), &to);
            } else {
                std::fs::copy(e.path(), to).unwrap();
            }
        }
    }

    /// M15: a version exported from one project is imported through the UI host into another: the IDE's own project model
    /// lists what came, and saves it, and the project gains its Backend.
    #[test]
    fn an_imported_insight_joins_the_open_project() {
        let base = std::env::temp_dir().join(format!("prc-117-m15-ui-{}", std::process::id()));
        if base.exists() {
            cobolt_insight::version::make_writable(&base);
            std::fs::remove_dir_all(&base).unwrap();
        }
        let actor = Actor { who: "ana", when: "2026-12-24T10:00:00Z" };
        copy(Path::new(EXAMPLE), &base.join("from"));
        let from = ProjectRoot::open(&base.join("from")).unwrap();
        insight::publish(&mut cobolt_project_tools::HeadlessHost::new(from.dir(), "test"), &from, ID, &actor, &PublishOptions::default()).unwrap();
        let package = insight_package::read(&insight_package::export(&from, ID, 1, &[7; 32]).unwrap()).unwrap();

        let dir = base.join("to");
        let mut tools = cobolt_project_tools::ProjectTools::new(cobolt_project_tools::HeadlessHost::new(base.join("nothing-here"), "test"));
        tools.call("create_project", &serde_json::json!({"folder": dir.to_string_lossy(), "name": "Receiver"})).unwrap();
        let root = ProjectRoot::open(&dir).unwrap();
        let manifest = dir.join(root.manifest().file_name().unwrap());
        let mut project = crate::project_model::load_project(&manifest).unwrap();
        let mut host = UiHost { root: root.clone(), manifest: manifest.clone(), project: &mut project, unsaved: vec![], written: vec![], removed: vec![], version: "t".into() };
        let done = insight_package::import(&mut host, &root, &package, &actor).unwrap();
        drop(host);
        assert_eq!(done.outcome.version, Some(1));
        let saved = crate::project_model::load_project(&manifest).unwrap();
        for p in [&project, &saved] {
            assert_eq!(p.files.insights, [format!("insights/{ID}/insight.cins")]);
            assert_eq!((p.files.datasources.len(), p.files.models.len()), (4, 1));
            assert!(!p.files.backend.is_empty(), "the project gained a Backend");
        }
        assert!(insight_read_only(&dir, &dir.join(format!("insights/{ID}/versions/v0001/insight.cins"))));
        cobolt_insight::version::make_writable(&base);
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// T30: the UI thread's host. Publish, then Archive makes the draft read-only, a version is
    /// read-only, an unsaved draft is refused, and Delete Permanently takes the draft out of the
    /// IDE's own project model (the manifest's only writer), not only out of the file.
    #[test]
    fn the_ui_host_keeps_the_open_project_in_step() {
        let dir = std::env::temp_dir().join(format!("prc-117-t30-ui-{}", std::process::id()));
        if dir.exists() {
            cobolt_insight::version::make_writable(&dir);
            std::fs::remove_dir_all(&dir).unwrap();
        }
        copy(Path::new(EXAMPLE), &dir);
        let root = ProjectRoot::open(&dir).unwrap();
        // As the IDE opened it: not canonicalized, unlike `ProjectRoot`.
        let manifest = dir.join(root.manifest().file_name().unwrap());
        let mut project = crate::project_model::load_project(&manifest).unwrap();
        let draft_rel = format!("insights/{ID}/insight.cins");
        let draft = dir.join(&draft_rel);
        assert!(project.files.insights.contains(&draft_rel));
        let actor = Actor { who: "ana", when: "2026-12-10T10:00:00Z" };
        fn host<'a>(root: &ProjectRoot, manifest: &Path, project: &'a mut CoboltProject, unsaved: Vec<PathBuf>) -> UiHost<'a> {
            UiHost { root: root.clone(), manifest: manifest.to_path_buf(), project, unsaved, written: vec![], removed: vec![], version: "t".into() }
        }

        // An unsaved draft is refused.
        let refused = insight::publish(&mut host(&root, &manifest, &mut project, vec![draft.clone()]), &root, ID, &actor, &PublishOptions::default());
        assert!(matches!(refused, Err(InsightError::Failed(_))), "{refused:?}");

        let mut h = host(&root, &manifest, &mut project, vec![]);
        insight::publish(&mut h, &root, ID, &actor, &PublishOptions::default()).unwrap();
        drop(h);
        assert!(insight_read_only(&dir, &dir.join(format!("insights/{ID}/versions/v0001/insight.cins"))));
        assert!(!insight_read_only(&dir, &draft), "a published draft is editable");
        insight::archive(&root, ID, &actor, None).unwrap();
        assert!(insight_read_only(&dir, &draft), "an archived draft is read-only");
        assert!(!insight_read_only(&dir, &dir.join("forms/Main.cfrm")));

        // T29: a data source added through the UI host joins the IDE's own model, and is saved.
        let (found, _) = cobolt_project_tools::insight_source::csv_columns(&dir, "data/targets-2026.csv", ',', true).unwrap();
        let ds = cobolt_project_tools::insight_source::Choice {
            name: "TARGETS-UI".into(),
            table: "targets_ui".into(),
            origin: cobolt_project_tools::insight_source::Origin::Csv { path: "data/targets-2026.csv".into(), delimiter: ',', header: true },
            picks: found.into_iter().map(cobolt_project_tools::insight_source::Pick::new).collect(),
        }
        .source()
        .unwrap();
        let mut h = host(&root, &manifest, &mut project, vec![]);
        let added = cobolt_project_tools::insight_source::add_source(&mut h, &root, &ds).unwrap();
        assert!(h.written.iter().all(|p| p.starts_with(&dir)), "spelled as the IDE spells them: {:?}", h.written);
        drop(h);
        assert!(project.files.datasources.contains(&added.rel));
        assert!(std::fs::read_to_string(&manifest).unwrap().contains(&added.rel));

        // T33: New Insight lists its draft through the IDE's model, and the draft it writes is a blank insight.
        let mut h = host(&root, &manifest, &mut project, vec![]);
        let new_id = cobolt_project_tools::insight_draft::create(&mut h, &root, "Board pack", "Page 1").unwrap();
        drop(h);
        let new_rel = format!("insights/{new_id}/insight.cins");
        assert_eq!(new_id, "board-pack");
        assert!(project.files.insights.contains(&new_rel), "{:?}", project.files.insights);
        assert!(std::fs::read_to_string(&manifest).unwrap().contains(&new_rel));

        // Its first insight gives a Desktop project its Backend, listed in the IDE's model too.
        let plain = std::env::temp_dir().join(format!("prc-124-t8-ide-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&plain);
        cobolt_project_tools::create::create_project(&plain, "Plain").unwrap();
        let plain_root = ProjectRoot::open(&plain).unwrap();
        let plain_manifest = plain_root.manifest().to_path_buf();
        let mut desktop = crate::project_model::load_project(&plain_manifest).unwrap();
        assert!(!desktop.needs_backend());
        let mut h = host(&plain_root, &plain_manifest, &mut desktop, vec![]);
        cobolt_project_tools::insight_draft::create(&mut h, &plain_root, "First", "Page 1").unwrap();
        drop(h);
        assert!(plain.join("backend/exports.toml").exists() && desktop.needs_backend());
        assert!(!desktop.files.backend.is_empty(), "the Backend's COBOL is listed");
        let _ = std::fs::remove_dir_all(&plain);

        // T34: New Model lists its model through the IDE's model too, over every source (the UI's one included).
        let mut h = host(&root, &manifest, &mut project, vec![]);
        let model_rel = cobolt_project_tools::insight_model::create(&mut h, &root, "Board").unwrap();
        drop(h);
        assert_eq!(model_rel, "insights/models/board.csem");
        assert!(project.files.models.contains(&model_rel), "{:?}", project.files.models);
        assert!(std::fs::read_to_string(&manifest).unwrap().contains(&model_rel));
        let starter = cobolt_insight::model::semantic::SemanticModel::from_toml(&std::fs::read_to_string(dir.join(&model_rel)).unwrap()).unwrap();
        assert!(!starter.dimensions.is_empty() && !starter.measures.is_empty(), "{starter:?}");
        assert!(starter.dimensions.iter().any(|d| d.table == "targets_ui") || starter.measures.iter().any(|m| m.table == "targets_ui"), "the source added through the UI is in it");

        insight::remove(&root, ID, &actor, None).unwrap();
        let mut h = host(&root, &manifest, &mut project, vec![]);
        insight::delete_permanently(&mut h, &root, ID, &actor).unwrap();
        assert_eq!(h.removed, std::slice::from_ref(&draft));
        drop(h);
        assert!(!project.files.insights.contains(&draft_rel), "the IDE's model no longer lists it");
        let saved = std::fs::read_to_string(&manifest).unwrap();
        assert!(!saved.contains(&draft_rel), "nor does the saved manifest");
        assert!(!dir.join("insights").join(ID).exists());
        cobolt_insight::version::make_writable(&dir);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
