// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The one seam where the IDE and the headless server differ** (spec 080
//! plan §1.5).
//!
//! The tools never write a project manifest themselves. They ask the host to
//! *record* a file, and the host does it the way its owner of the manifest
//! would: the IDE through its in-memory project and its own save (so the next
//! IDE save cannot clobber the agent's work), `rcrun mcp` by editing the file
//! and re-sealing the main-form designation exactly as an IDE save does.

use std::path::{Path, PathBuf};

use cobolt_compiler::ExternalCrate;

use crate::root::ProjectRoot;

/// Why a tool has no project to act on (spec 080 R14).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoProject {
    /// Nothing is open, or the manifest cannot be read.
    NoneOpen,
    /// The IDE has another project open than the one this kit belongs to.
    Different,
}

impl NoProject {
    /// What every tool answers in this state.
    pub fn message(&self) -> &'static str {
        match self {
            NoProject::NoneOpen => "no project open",
            NoProject::Different => {
                "the IDE has a different project open; open this kit's project in the IDE, \
                 or use the `powerrustcobol` server"
            }
        }
    }
}

/// A file list of the project manifest (`[files] <list>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileList {
    Sources,
    Forms,
    Indexed,
    Assets,
    Documentation,
    Generated,
    /// The Backend part of a Web or Mobile project (WASM-001): the programs and
    /// copybooks under `backend/`.
    Backend,
    /// Visual Insights (spec 117 §3.2): insight drafts (`.cins`), data sources (`.cdsrc`) and
    /// semantic models (`.csem`).
    Insights,
    Datasources,
    Models,
    /// Prep flows (`.cflow`, spec 118 R1): curated datasets built as graphs.
    Flows,
    /// Reference tables (spec 118 T11): each a `.cref` and the CSV it names, in `insights/reference/`.
    References,
}

/// The folder of the reference tables (spec 118 T11).
pub const REFERENCE_DIR: &str = "insights/reference";

/// Is `rel` a file directly in [`REFERENCE_DIR`]?
pub fn is_reference_data(rel: &str) -> bool {
    let rel = rel.replace('\\', "/");
    rel.strip_prefix(REFERENCE_DIR).and_then(|r| r.strip_prefix('/')).is_some_and(|name| !name.is_empty() && !name.contains('/'))
}

impl FileList {
    /// Every list, in the order `list_files` reports them.
    pub const ALL: [FileList; 12] = [
        FileList::Forms,
        FileList::Indexed,
        FileList::Sources,
        FileList::Generated,
        FileList::Assets,
        FileList::Documentation,
        FileList::Backend,
        FileList::Insights,
        FileList::Datasources,
        FileList::Models,
        FileList::Flows,
        FileList::References,
    ];

    /// The manifest key.
    pub fn key(self) -> &'static str {
        match self {
            FileList::Sources => "sources",
            FileList::Forms => "forms",
            FileList::Indexed => "indexed",
            FileList::Assets => "assets",
            FileList::Documentation => "documentation",
            FileList::Generated => "generated",
            FileList::Backend => "backend",
            FileList::Insights => "insights",
            FileList::Datasources => "datasources",
            FileList::Models => "models",
            FileList::Flows => "flows",
            FileList::References => "references",
        }
    }

    /// Where a file of a project of `kind` belongs: its extension's list
    /// ([`FileList::of_path`]), except that under `backend/` in a project that has
    /// a Backend (a Web or Mobile one, or a Desktop one with an insight, spec 117
    /// T14: `ManifestView::has_backend`) a COBOL file is the Backend's, not Common Code.
    pub fn of_path_in(rel: &str, has_backend: bool) -> FileList {
        let top = rel.replace('\\', "/");
        let in_backend = top
            .split('/')
            .next()
            .is_some_and(|seg| seg.eq_ignore_ascii_case(cobolt_compiler::project_kind::BACKEND_FOLDER))
            && top.contains('/');
        match FileList::of_path(rel) {
            FileList::Sources if has_backend && in_backend => FileList::Backend,
            other => other,
        }
    }

    pub fn from_key(key: &str) -> Option<FileList> {
        FileList::ALL.into_iter().find(|l| l.key() == key.trim())
    }

    /// Where a file belongs by its extension — the IDE's `FileKind::from_path`
    /// routing (Common Code, Forms, Indexed Files, Documentation, Assets).
    /// Generated code is never routed here: only `regenerate` records it.
    pub fn of_path(rel: &str) -> FileList {
        let ext = Path::new(rel)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "cbl" | "cob" | "cpy" => FileList::Sources,
            e if cobolt_compiler::project_kind::is_form_extension(e) => FileList::Forms,
            "cidx" => FileList::Indexed,
            "cins" => FileList::Insights,
            "cdsrc" => FileList::Datasources,
            "csem" => FileList::Models,
            "cflow" => FileList::Flows,
            "cref" | "cconn" => FileList::References,
            // A reference table's data travels with its descriptor.
            "csv" if is_reference_data(rel) => FileList::References,
            "md" | "markdown" | "txt" | "rst" | "adoc" | "pdf" | "html" | "htm" => {
                FileList::Documentation
            }
            _ => FileList::Assets,
        }
    }
}

/// What a host provides to the tools.
pub trait ProjectHost: Send {
    /// The project the tools act on, or why there is none (R14).
    fn project(&self) -> Result<ProjectRoot, NoProject>;

    /// Record `rel` in the manifest's `list`, re-sealing the main-form
    /// designation exactly as an IDE save does.
    fn record(&mut self, rel: &str, list: FileList) -> Result<(), String>;

    /// A file the IDE holds unsaved changes for — a writing tool refuses it.
    fn unsaved(&self, _abs: &Path) -> bool {
        false
    }

    /// Tell the host what was written (the IDE reloads tabs and re-lights the
    /// tree).
    fn written(&mut self, _abs: &[PathBuf]) {}

    /// The SDK root a build uses; never revealed by any tool.
    fn workspace_root(&self) -> Option<PathBuf> {
        None
    }

    /// The `use`-line names of the project's registered External Crates.
    fn external_crates(&self) -> Vec<String>;

    /// The project's External Crates in full — what `add_crate` and
    /// `remove_crate` work from, where [`ProjectHost::external_crates`] carries
    /// only the `use`-line names. Read from the manifest on disk.
    fn crate_pins(&self) -> Result<Vec<ExternalCrate>, String> {
        let root = self.project().map_err(|e| e.message().to_owned())?;
        read_crate_pins(root.manifest())
    }

    /// Record the project's External Crates as `pins` — the whole list. The
    /// default writes the manifest, keeping every byte the tools do not own;
    /// the IDE records through its project model instead, so that it stays the
    /// only writer of its manifest while it is open.
    fn record_crates(&mut self, pins: &[ExternalCrate]) -> Result<(), String> {
        let root = self.project().map_err(|e| e.message().to_owned())?;
        write_crate_pins(root.manifest(), pins)
    }

    /// The registry crates are searched and downloaded from: the IDE-wide
    /// setting in the IDE, crates.io when headless. Never revealed by a tool
    /// (R13).
    fn crates_registry(&self) -> String {
        crate::external_crates::DEFAULT_REGISTRY.to_owned()
    }

    /// Why a build may not start now (the IDE is building), if it may not.
    fn build_blocked(&self) -> Option<String> {
        None
    }

    /// The version this server reports in `initialize`.
    fn version(&self) -> String;

    /// Create a new project in `folder` (spec 084 R15, R18) — exactly what
    /// New Project writes. A host that can also OPEN it does so.
    fn create_project(
        &mut self,
        folder: &Path,
        request: &crate::create::CreateRequest,
    ) -> Result<serde_json::Value, String> {
        crate::create::create_project_with(folder, request)
    }

    /// Open the project at `path` — a project folder or its manifest — as the
    /// one the tools act on (spec 084 R16).
    fn open_project(&mut self, _path: &Path) -> Result<serde_json::Value, String> {
        Err("this host cannot open a project".to_owned())
    }

    /// The project follows a rename or move of `from` to `to`, or its removal
    /// (`to: None`): its manifest lists and, in the IDE, the open tabs (spec 084
    /// R51, R52). The default edits the manifest; the IDE goes through its
    /// project model, so it stays the only writer of its manifest.
    fn relist(&mut self, from: &str, to: Option<&str>) -> Result<(), String> {
        let root = self.project().map_err(|e| e.message().to_owned())?;
        relist_in_manifest(root.manifest(), from, to).map(|_| ())
    }

    /// Run a tool that needs the running IDE (spec 084 Phase D, R45, R66): the
    /// Form Designer, Project Settings, run and debug, the IDE's windows. The
    /// IDE answers on its UI thread; a host without the IDE says so.
    fn ide_tool(&mut self, name: &str, _args: &serde_json::Value) -> Result<serde_json::Value, String> {
        Err(needs_ide(name))
    }

    /// Spec 084 R66 — a host that is not the IDE passes the call to the
    /// running IDE when it has this project open, and answers with its answer;
    /// `None` = serve it here.
    fn forward_call(&mut self, _name: &str, _args: &serde_json::Value) -> Option<Result<serde_json::Value, String>> {
        None
    }

    /// Spec 117 T37 — how `insight_render` reads an insight's data: the IDE's development Backend, the one
    /// the Studio's canvas reads (started on the first call when it is not running). `None` where there is
    /// none: the page is laid out and each visual says it has no data.
    fn insight_data(&self) -> Option<crate::insight_studio::DataCaller> {
        None
    }

    /// Spec 117 T37 — the credentials this host keeps for the project's data sources, by the environment variable a built
    /// application reads them from (`<APP>_<CONN>_USER`, `…_PASSWORD`, and a REST connection's `COBOLT_CONNECTION_KEY_…`),
    /// for `datasource_add`, `datasource_test` and `datasource_sample`. They reach only the database driver and the
    /// connection's own service; the process environment is read after them. The IDE answers from its key store; a headless host keeps none.
    fn sql_credentials(&self) -> std::collections::HashMap<String, String> {
        std::collections::HashMap::new()
    }
}

/// What a tool that needs the running IDE answers where the IDE is not
/// running (spec 084 R66).
pub fn needs_ide(name: &str) -> String {
    format!(
        "{name} needs PowerRustCOBOL AI running with this project open. Call open_project with the \
         project's folder to start it, then call {name} again."
    )
}

// ── HeadlessHost (rcrun mcp) ────────────────────────────────────────────────

/// The host of `rcrun mcp`: the project is the manifest it was started with.
pub struct HeadlessHost {
    start: PathBuf,
    version: String,
    /// Called with the manifest after `create_project` / `open_project`
    /// switched to it; what it returns is added to the answer as `ide`.
    /// `rcrun` uses it to open the project in PowerRustCOBOL AI (spec 084
    /// R20a).
    on_switch: Option<Box<dyn Fn(&Path) -> String + Send>>,
    /// Where the running IDE serves its tools, when `rcrun` was told (spec 084
    /// R66): the tools only the IDE answers are handed to it.
    ide: Option<crate::forward::IdeAddress>,
}

impl HeadlessHost {
    /// A host for the project at `manifest_or_dir`. Nothing is read yet: a
    /// manifest that cannot be read makes every tool answer "no project open"
    /// rather than failing the server's start.
    pub fn new(manifest_or_dir: impl Into<PathBuf>, version: impl Into<String>) -> Self {
        Self {
            start: manifest_or_dir.into(),
            version: version.into(),
            on_switch: None,
            ide: None,
        }
    }

    /// Hand the tools only the IDE answers to the IDE at `at` (spec 084 R66).
    pub fn forward_to(mut self, at: Option<crate::forward::IdeAddress>) -> Self {
        self.ide = at;
        self
    }
}

impl HeadlessHost {
    /// Run `hook` with the manifest each time a tool switches project.
    pub fn on_switch(mut self, hook: impl Fn(&Path) -> String + Send + 'static) -> Self {
        self.on_switch = Some(Box::new(hook));
        self
    }

    fn switched(&self, mut answer: serde_json::Value, manifest: &Path) -> serde_json::Value {
        if let (Some(hook), Some(map)) = (&self.on_switch, answer.as_object_mut()) {
            map.insert("ide".into(), serde_json::Value::String(hook(manifest)));
        }
        answer
    }
}

impl ProjectHost for HeadlessHost {
    fn project(&self) -> Result<ProjectRoot, NoProject> {
        let root = ProjectRoot::open(&self.start).map_err(|_| NoProject::NoneOpen)?;
        // Readable AND parseable, or there is no project.
        cobolt_compiler::project_manifest_view(root.manifest()).map_err(|_| NoProject::NoneOpen)?;
        Ok(root)
    }

    fn record(&mut self, rel: &str, list: FileList) -> Result<(), String> {
        let root = self.project().map_err(|e| e.message().to_owned())?;
        record_in_manifest(root.manifest(), rel, list)
    }

    fn external_crates(&self) -> Vec<String> {
        self.project()
            .ok()
            .and_then(|r| cobolt_compiler::project_manifest_view(r.manifest()).ok())
            .map(|v| v.crates)
            .unwrap_or_default()
    }

    /// The new project becomes the one this server acts on.
    fn create_project(
        &mut self,
        folder: &Path,
        request: &crate::create::CreateRequest,
    ) -> Result<serde_json::Value, String> {
        let answer = crate::create::create_project_with(folder, request)?;
        let manifest = folder.join(answer["project"].as_str().unwrap_or_default());
        self.start = manifest.clone();
        Ok(self.switched(answer, &manifest))
    }

    /// Switch this server to another project. The IDE is not involved here;
    /// launching it for the project is `rcrun`'s (spec 084 R20a).
    fn open_project(&mut self, path: &Path) -> Result<serde_json::Value, String> {
        let root = ProjectRoot::open(path).map_err(|_| "no PowerRustCOBOL project there".to_owned())?;
        self.start = root.manifest().to_path_buf();
        let answer = serde_json::json!({ "opened": true, "project": root.manifest_name() });
        Ok(self.switched(answer, root.manifest()))
    }

    fn version(&self) -> String {
        self.version.clone()
    }

    /// The IDE's own tools go to the running IDE when it has this project
    /// open (spec 084 R66); otherwise the answer says to open it.
    fn ide_tool(&mut self, name: &str, args: &serde_json::Value) -> Result<serde_json::Value, String> {
        let Some(at) = &self.ide else {
            return Err(needs_ide(name));
        };
        let manifest = self.project().ok().map(|r| r.manifest().to_path_buf());
        let free = crate::tools::ide::project_free(name);
        match crate::forward::call_ide(at, name, args, manifest.as_deref(), free) {
            Ok(v) => Ok(v),
            Err(crate::forward::ForwardError::NotRunning) => Err(needs_ide(name)),
            Err(crate::forward::ForwardError::OtherProject(why) | crate::forward::ForwardError::Answer(why)) => Err(why),
        }
    }

    /// Every call goes to the running IDE when it has this project open, so
    /// the IDE stays the only writer and sees every call (R66). Creating and
    /// opening a project stay here: they choose which project that is.
    fn forward_call(&mut self, name: &str, args: &serde_json::Value) -> Option<Result<serde_json::Value, String>> {
        let at = self.ide.as_ref()?;
        if matches!(name, "create_project" | "open_project") {
            return None;
        }
        let manifest = self.project().ok().map(|r| r.manifest().to_path_buf());
        let free = crate::tools::ide::project_free(name) || matches!(name, "kb_lookup" | "kb_search");
        match crate::forward::call_ide(at, name, args, manifest.as_deref(), free) {
            Ok(v) => Some(Ok(v)),
            Err(crate::forward::ForwardError::NotRunning | crate::forward::ForwardError::OtherProject(_)) => None,
            Err(crate::forward::ForwardError::Answer(why)) => Some(Err(why)),
        }
    }
}

/// After `list` gained a file: a Desktop project that now has an insight and no Backend gains one (spec 117 D3, T14),
/// written by [`crate::create::add_backend`] and its COBOL recorded in `[files] backend` through `host`, so the IDE's
/// model learns of it as of any recorded file. A project with `backend/exports.toml` already, a Web or Mobile one, and
/// a file of any other list are left alone. Returns the files recorded.
pub fn gain_backend_for_insight<H: ProjectHost + ?Sized>(host: &mut H, root: &ProjectRoot, list: FileList) -> Result<Vec<String>, String> {
    if list != FileList::Insights {
        return Ok(Vec::new());
    }
    let view = cobolt_compiler::project_manifest_view(root.manifest())?;
    let dir = root.manifest().parent().unwrap_or(Path::new("."));
    let exports = dir.join(cobolt_compiler::project_kind::BACKEND_FOLDER).join("exports.toml");
    if !view.kind.is_desktop() || !view.has_backend || exports.exists() {
        return Ok(Vec::new());
    }
    let listed = crate::create::add_backend(dir, &view.name)?;
    for rel in &listed {
        host.record(rel, FileList::Backend)?;
    }
    host.written(&listed.iter().map(|r| dir.join(r)).collect::<Vec<_>>());
    Ok(listed)
}

/// Add `rel` to `[files] <list>` of the manifest at `manifest` (deduplicated,
/// `/` separators — the IDE's `add_file_to`; a generated file also leaves
/// `sources`, as `add_generated` does), re-seal the main-form designation
/// with `designation_record`, and write the file back.
///
/// **The developer's project file is theirs.** The edit goes through
/// `toml_edit`, and only the keys a tool owns are touched — the one
/// `[files]` list (plus `sources` for a generated file), `[forms] main-form`
/// and `main-form-seal`. Every other byte — comments, key order, blank lines,
/// tables the tools know nothing of — is written back exactly as it was read.
/// Nothing is written when nothing changed.
pub fn record_in_manifest(manifest: &Path, rel: &str, list: FileList) -> Result<(), String> {
    use toml_edit::{value, Array, DocumentMut, Item, Table};

    let text = std::fs::read_to_string(manifest)
        .map_err(|e| format!("the project file cannot be read ({e})"))?;
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|e| format!("the project file cannot be parsed ({e})"))?;
    let rel = rel.replace('\\', "/");
    let mut changed = false;

    {
        if !doc.contains_key("files") {
            doc.insert("files", Item::Table(Table::new()));
        }
        let files = doc["files"]
            .as_table_like_mut()
            .ok_or_else(|| "[files] is not a table".to_owned())?;
        if list == FileList::Generated {
            if let Some(src) = files.get_mut("sources").and_then(|i| i.as_array_mut()) {
                let before = src.len();
                src.retain(|v| v.as_str() != Some(rel.as_str()));
                changed |= src.len() != before;
            }
        }
        if files.get(list.key()).is_none() {
            files.insert(list.key(), value(Array::new()));
        }
        let entries = files
            .get_mut(list.key())
            .and_then(|i| i.as_array_mut())
            .ok_or_else(|| format!("[files] {} is not a list", list.key()))?;
        if !entries.iter().any(|v| v.as_str() == Some(rel.as_str())) {
            entries.push(rel.as_str());
            changed = true;
        }
    }

    changed |= reseal(&mut doc, manifest)?;
    if !changed {
        return Ok(());
    }
    std::fs::write(manifest, doc.to_string())
        .map_err(|e| format!("the project file cannot be written ({e})"))
}

/// Follow a rename or move of `from` to `to` — or its removal, `to: None` —
/// in every `[files]` list of the manifest at `manifest`, and re-seal (spec
/// 084 R51, R52). `from` may be a file or a folder: every entry under a folder
/// follows it. Only the keys the tools own are touched, as in
/// [`record_in_manifest`]. Answers whether the manifest named it.
pub fn relist_in_manifest(manifest: &Path, from: &str, to: Option<&str>) -> Result<bool, String> {
    use toml_edit::DocumentMut;

    let text = std::fs::read_to_string(manifest)
        .map_err(|e| format!("the project file cannot be read ({e})"))?;
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|e| format!("the project file cannot be parsed ({e})"))?;
    let from = from.replace('\\', "/").trim_end_matches('/').to_owned();
    let to = to.map(|t| t.replace('\\', "/").trim_end_matches('/').to_owned());
    let under = format!("{from}/");
    let mut named = false;
    if let Some(files) = doc.get_mut("files").and_then(|f| f.as_table_like_mut()) {
        let keys: Vec<String> = files.iter().map(|(k, _)| k.to_owned()).collect();
        for key in keys {
            let Some(list) = files.get_mut(&key).and_then(|i| i.as_array_mut()) else { continue };
            let old: Vec<String> = list.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect();
            if !old.iter().any(|e| *e == from || e.starts_with(&under)) {
                continue;
            }
            named = true;
            let mut new = toml_edit::Array::new();
            for entry in old {
                let moved = if entry == from {
                    to.clone()
                } else if let Some(rest) = entry.strip_prefix(&under) {
                    to.as_ref().map(|t| format!("{t}/{rest}"))
                } else {
                    Some(entry)
                };
                if let Some(m) = moved {
                    if !new.iter().any(|v| v.as_str() == Some(m.as_str())) {
                        new.push(m);
                    }
                }
            }
            *list = new;
        }
    }
    if !named {
        return Ok(false);
    }
    reseal(&mut doc, manifest)?;
    std::fs::write(manifest, doc.to_string())
        .map_err(|e| format!("the project file cannot be written ({e})"))?;
    Ok(true)
}

/// The re-seal: what an IDE save restates on every save — `[forms] main-form`
/// and `main-form-seal` for the forms the manifest now lists. Answers whether
/// it changed anything.
fn reseal(doc: &mut toml_edit::DocumentMut, manifest: &Path) -> Result<bool, String> {
    use toml_edit::{value, Item, Table};
    let mut changed = false;
    let forms: Vec<String> = doc
        .get("files")
        .and_then(|f| f.get("forms"))
        .and_then(|i| i.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    let project = doc
        .get("project")
        .and_then(|i| i.as_table_like())
        .ok_or_else(|| "the project file has no [project] table".to_owned())?;
    let name = project
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_owned();
    let structure = project
        .get("structure")
        .and_then(|v| v.as_integer())
        .unwrap_or(0)
        .max(0) as u32;
    if let Some((main, seal)) = cobolt_compiler::main_form_guard::designation_record(
        structure,
        manifest.parent(),
        &name,
        &forms,
    ) {
        for (key, new) in [("main-form", main), ("main-form-seal", seal)] {
            let current = doc.get("forms").and_then(|f| f.get(key)).and_then(|v| v.as_str());
            if current == Some(new.as_str()) || (current.is_none() && new.is_empty()) {
                continue;
            }
            if !doc.contains_key("forms") {
                doc.insert("forms", Item::Table(Table::new()));
            }
            let forms_tbl = doc["forms"]
                .as_table_like_mut()
                .ok_or_else(|| "[forms] is not a table".to_owned())?;
            match forms_tbl.get_mut(key).and_then(|i| i.as_value_mut()) {
                // Keep the key's own spacing and any trailing comment.
                Some(v) => {
                    let decor = v.decor().clone();
                    *v = toml_edit::Value::from(new);
                    *v.decor_mut() = decor;
                }
                None => {
                    forms_tbl.insert(key, value(new));
                }
            }
            changed = true;
        }
    }
    Ok(changed)
}

/// One `[[crates]]` entry as a pin (spec 044 R8); `None` for a table that
/// names no crate or no version, which a build would not accept either.
fn pin_from_table(table: &toml_edit::Table) -> Option<ExternalCrate> {
    let text = |key: &str| table.get(key).and_then(|v| v.as_str()).map(str::to_owned);
    Some(ExternalCrate {
        name: text("name")?,
        requirement: text("requirement").unwrap_or_default(),
        version: text("version")?,
        features: table
            .get("features")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
            .unwrap_or_default(),
        url: text("url").unwrap_or_default(),
        alias: text("alias"),
    })
}

/// The project's External Crates as the manifest at `manifest` pins them, in
/// file order (spec 044 R8).
pub fn read_crate_pins(manifest: &Path) -> Result<Vec<ExternalCrate>, String> {
    let text = std::fs::read_to_string(manifest)
        .map_err(|e| format!("the project file cannot be read ({e})"))?;
    let doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|e| format!("the project file cannot be parsed ({e})"))?;
    let Some(tables) = doc.get("crates").and_then(|item| item.as_array_of_tables()) else {
        return Ok(Vec::new());
    };
    tables
        .iter()
        .map(|t| pin_from_table(t).ok_or_else(|| "a [[crates]] entry has no name or no version".to_owned()))
        .collect()
}

/// Record `pins` as the manifest's `[[crates]]` — the whole list, replacing what
/// was there (spec 044 R8, R19).
///
/// **The developer's project file is theirs**, as for [`record_in_manifest`]:
/// the edit goes through `toml_edit`, a pin that is already there unchanged
/// keeps its own table — comments and all — and every other byte is written
/// back exactly as it was read. Nothing is written when nothing changed, and an
/// empty list removes the key.
pub fn write_crate_pins(manifest: &Path, pins: &[ExternalCrate]) -> Result<(), String> {
    use toml_edit::{value, Array, ArrayOfTables, DocumentMut, Item, Table};

    let text = std::fs::read_to_string(manifest)
        .map_err(|e| format!("the project file cannot be read ({e})"))?;
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|e| format!("the project file cannot be parsed ({e})"))?;
    let existing: Vec<Table> = doc
        .get("crates")
        .and_then(|item| item.as_array_of_tables())
        .map(|a| a.iter().cloned().collect())
        .unwrap_or_default();

    if pins.is_empty() {
        doc.remove("crates");
    } else {
        let mut list = ArrayOfTables::new();
        for pin in pins {
            let kept = existing.iter().find(|t| pin_from_table(t).as_ref() == Some(pin));
            list.push(kept.cloned().unwrap_or_else(|| {
                let mut t = Table::new();
                t.insert("name", value(pin.name.clone()));
                t.insert("requirement", value(pin.requirement.clone()));
                t.insert("version", value(pin.version.clone()));
                let mut features = Array::new();
                for f in &pin.features {
                    features.push(f.as_str());
                }
                t.insert("features", value(features));
                t.insert("url", value(pin.url.clone()));
                if let Some(alias) = &pin.alias {
                    t.insert("alias", value(alias.clone()));
                }
                t
            }));
        }
        doc.insert("crates", Item::ArrayOfTables(list));
    }

    let out = doc.to_string();
    if out == text {
        return Ok(());
    }
    std::fs::write(manifest, out).map_err(|e| format!("the project file cannot be written ({e})"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cobolt_compiler::main_form_guard::{authorize_form_start, StartVerdict};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("prc-080-host-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("forms")).unwrap();
        d
    }

    fn form(dir: &Path, id: &str, main: bool) {
        let mut f = cobolt_forms::Form::new(id, id, 400, 300);
        f.main_form = main;
        cobolt_forms::save_form(&f, &dir.join(format!("forms/{id}.cfrm"))).unwrap();
    }

    #[test]
    fn host_records_a_form_and_the_seal_verifies() {
        let dir = tmp("record");
        form(&dir, "MAIN", true);
        form(&dir, "SECOND", false);
        let manifest = dir.join("Demo.project.toml");
        std::fs::write(
            &manifest,
            "[project]\nname = \"Demo\"\nstructure = 1\nversion = \"1.0.0\"\nmain = \"\"\n\
             [files]\nforms = [\"forms/MAIN.cfrm\"]\nsources = [\"generated/MAIN.cbl\"]\n\
             [ide]\ntheme = \"nord\"\n[custom-table]\nkeep = \"me\"\n",
        )
        .unwrap();
        let mut host = HeadlessHost::new(&dir, "test");
        assert!(host.project().is_ok());

        host.record("forms\\SECOND.cfrm", FileList::Forms).unwrap();
        host.record("generated/MAIN.cbl", FileList::Generated).unwrap();
        let v = cobolt_compiler::project_manifest_view(&manifest).unwrap();
        assert_eq!(v.forms, ["forms/MAIN.cfrm", "forms/SECOND.cfrm"]);
        assert_eq!(v.generated, ["generated/MAIN.cbl"]);
        assert!(v.sources.is_empty(), "a generated file leaves sources");

        let text = std::fs::read_to_string(&manifest).unwrap();
        assert!(text.contains("keep = \"me\""), "an unknown table survives:\n{text}");
        assert!(text.contains("theme = \"nord\""));
        assert_eq!(
            authorize_form_start(&dir.join("forms/MAIN.cfrm"), None),
            StartVerdict::Allowed,
            "the re-seal verifies:\n{text}"
        );
        // A second record of the same file writes nothing.
        let before = std::fs::metadata(&manifest).unwrap().modified().unwrap();
        host.record("forms/SECOND.cfrm", FileList::Forms).unwrap();
        assert_eq!(std::fs::read_to_string(&manifest).unwrap(), text);
        let _ = before;
        println!("host: 2 records (form, generated), seal verifies (Allowed), 2 foreign keys kept, 1 duplicate record wrote nothing");
    }

    /// Spec 117 T8: the three Visual Insights lists are recorded like any other, created on
    /// their first entry, read back by the view, and followed by a rename; the rest of the
    /// manifest is kept byte for byte.
    #[test]
    fn host_records_the_insights_lists() {
        assert_eq!(FileList::of_path("insights/sales/insight.cins"), FileList::Insights);
        assert_eq!(FileList::of_path("insights/datasources/LEDGER-PG.CDSRC"), FileList::Datasources);
        assert_eq!(FileList::of_path("insights/models/sales.csem"), FileList::Models);
        for key in ["insights", "datasources", "models"] {
            assert_eq!(FileList::from_key(key).map(FileList::key), Some(key));
        }

        let dir = tmp("insights");
        form(&dir, "MAIN", true);
        let manifest = dir.join("Demo.project.toml");
        let head = "# kept\n[project]\nname = \"Demo\"\nstructure = 1\nversion = \"1.0.0\"\nmain = \"\"\n\n";
        let tail = "\n[insights]\nremoved_retention_days = 30   # a month\n";
        std::fs::write(&manifest, format!("{head}[files]\nforms = [\"forms/MAIN.cfrm\"]\n{tail}")).unwrap();
        let mut host = HeadlessHost::new(&dir, "test");
        host.record("insights/sales/insight.cins", FileList::Insights).unwrap();
        host.record("insights\\datasources\\LEDGER-PG.cdsrc", FileList::Datasources).unwrap();
        host.record("insights/models/sales.csem", FileList::Models).unwrap();
        let v = cobolt_compiler::project_manifest_view(&manifest).unwrap();
        assert_eq!(v.insights, ["insights/sales/insight.cins"]);
        assert_eq!(v.datasources, ["insights/datasources/LEDGER-PG.cdsrc"]);
        assert_eq!(v.models, ["insights/models/sales.csem"]);
        assert_eq!(v.insights_settings.removed_retention_days, 30);
        let text = std::fs::read_to_string(&manifest).unwrap();
        // (The re-seal adds `[forms]` after them, as for any structure-1 record.)
        assert!(text.starts_with(head) && text.contains(tail), "the bytes the tools do not own are kept:\n{text}");

        assert!(relist_in_manifest(&manifest, "insights/models", Some("insights/semantic")).unwrap());
        let v = cobolt_compiler::project_manifest_view(&manifest).unwrap();
        assert_eq!(v.models, ["insights/semantic/sales.csem"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The developer's project file is theirs: comments, key order, blank
    /// lines and unrelated tables survive a record byte for byte; only the
    /// edited keys change, and the seal they carry verifies.
    #[test]
    fn host_keeps_every_byte_it_does_not_own() {
        let dir = tmp("bytes");
        form(&dir, "MAIN", true);
        form(&dir, "ORDERS", false);
        let manifest = dir.join("Shop.project.toml");
        let before = "\
# Shop — the developer's own notes, kept at the top.
[project]
version = \"2.1.0\"   # bumped by hand
name = \"Shop\"
main = \"\"
structure = 1

# The zebra table sorts last alphabetically but sits here on purpose.
[zebra]
stripes = 12

[files]
# forms first, my way
forms = [\"forms/MAIN.cfrm\"]   # the door
sources = [\"src/a.cbl\", \"generated/MAIN.cbl\"]

[forms]
theme = \"nord\"
main-form = \"STALE\"   # keep this comment
main-form-seal = \"0000\"

[ide]
theme = \"dark-glass\"
";
        std::fs::write(&manifest, before).unwrap();
        record_in_manifest(&manifest, "forms/ORDERS.cfrm", FileList::Forms).unwrap();
        record_in_manifest(&manifest, "generated/MAIN.cbl", FileList::Generated).unwrap();
        let after = std::fs::read_to_string(&manifest).unwrap();

        let d = cobolt_compiler::main_form_guard::read_designation(
            &dir,
            &["forms/MAIN.cfrm".to_owned(), "forms/ORDERS.cfrm".to_owned()],
        )
        .unwrap()
        .unwrap();
        let seal = cobolt_compiler::main_form_guard::seal("Shop", &d.main_form_id, &d.form_ids);
        // What the file must be: the original with exactly the owned keys edited.
        let expected = before
            .replace(
                "forms = [\"forms/MAIN.cfrm\"]   # the door",
                "forms = [\"forms/MAIN.cfrm\", \"forms/ORDERS.cfrm\"]   # the door",
            )
            .replace(
                "sources = [\"src/a.cbl\", \"generated/MAIN.cbl\"]",
                "sources = [\"src/a.cbl\"]\ngenerated = [\"generated/MAIN.cbl\"]",
            )
            .replace("main-form = \"STALE\"", "main-form = \"MAIN\"")
            .replace("main-form-seal = \"0000\"", &format!("main-form-seal = \"{seal}\""));
        assert_eq!(after, expected, "only the owned keys may change");
        assert_eq!(
            authorize_form_start(&dir.join("forms/MAIN.cfrm"), None),
            StartVerdict::Allowed,
            "the written seal verifies"
        );
        let kept = before.lines().filter(|l| after.lines().any(|a| a == *l)).count();
        let edited = before.lines().count() - kept;
        println!(
            "host: {} bytes in, {} bytes out; {kept} of {} lines byte-identical, {edited} edited \
             (forms, sources, main-form, main-form-seal), 1 added (generated); seal verifies",
            before.len(),
            after.len(),
            before.lines().count()
        );
    }

    #[test]
    fn host_with_an_unreadable_manifest_has_no_project() {
        let dir = tmp("unreadable");
        let manifest = dir.join("Demo.project.toml");
        std::fs::write(&manifest, "this is = [not toml").unwrap();
        let mut host = HeadlessHost::new(&manifest, "test");
        assert_eq!(host.project().unwrap_err(), NoProject::NoneOpen);
        assert!(host.record("forms/X.cfrm", FileList::Forms).is_err());
        let missing = HeadlessHost::new(dir.join("missing.project.toml"), "test");
        assert_eq!(missing.project().unwrap_err(), NoProject::NoneOpen);
        println!("host: unparseable and missing manifests → NoProject (2 cases)");
    }

    #[test]
    fn file_lists_route_by_extension() {
        let cases = [
            ("forms/A.cfrm", FileList::Forms),
            ("indexed/a.cidx", FileList::Indexed),
            ("src/x.cbl", FileList::Sources),
            ("COPYBOOKS/a.cpy", FileList::Sources),
            ("docs/a.md", FileList::Documentation),
            ("assets/a.png", FileList::Assets),
        ];
        for (p, l) in cases {
            assert_eq!(FileList::of_path(p), l, "{p}");
        }
        println!("host: {} extension routes checked", cases.len());
    }
}

#[cfg(test)]
mod crate_pin_tests {
    use super::*;

    fn pin(name: &str, version: &str, alias: Option<&str>) -> ExternalCrate {
        ExternalCrate {
            name: name.into(),
            requirement: "1".into(),
            version: version.into(),
            features: vec!["rt".into()],
            url: format!("https://crates.io/crates/{name}"),
            alias: alias.map(str::to_owned),
        }
    }

    fn manifest(tag: &str, text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("prc-crates-pins-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Zap.project.toml");
        std::fs::write(&path, text).unwrap();
        path
    }

    const BEFORE: &str = "\
# Zap — the developer's own notes.
[project]
name = \"Zap\"   # by hand
main = \"\"
structure = 1

[files]
forms = [\"forms/MAIN.cfrm\"]

# Registered by hand-written note: keep this comment with its crate.
[[crates]]
name = \"csv\"
requirement = \"1\"
version = \"1.4.0\"
features = [\"rt\"]
url = \"https://crates.io/crates/csv\"

[zebra]
stripes = 12
";

    /// A pin is read the way the IDE's project model writes it, an alias and
    /// features included; a manifest with none reads as empty.
    #[test]
    fn pins_are_read_as_the_project_model_writes_them() {
        let path = manifest("read", BEFORE);
        assert_eq!(read_crate_pins(&path).unwrap(), [pin("csv", "1.4.0", None)]);
        let none = manifest("none", "[project]\nname = \"Zap\"\n");
        assert!(read_crate_pins(&none).unwrap().is_empty());
        let bad = manifest("bad", "[[crates]]\nrequirement = \"1\"\n");
        assert!(read_crate_pins(&bad).is_err(), "a pin with no name is an error, not a skipped row");
    }

    /// The developer's project file is theirs: adding a crate leaves every byte
    /// it does not own — comments, order, other tables — and the pin already
    /// there keeps its own comment.
    #[test]
    fn recording_a_pin_keeps_every_other_byte_and_the_pins_already_there() {
        let path = manifest("add", BEFORE);
        let mut pins = read_crate_pins(&path).unwrap();
        pins.push(pin("tokio", "1.40.0", None));
        write_crate_pins(&path, &pins).unwrap();

        let after = std::fs::read_to_string(&path).unwrap();
        assert!(after.starts_with(&BEFORE[..BEFORE.find("[zebra]").unwrap()]), "everything before the new pin is untouched:\n{after}");
        assert!(after.contains("# Registered by hand-written note: keep this comment with its crate."));
        assert!(after.contains("[zebra]\nstripes = 12"), "an unrelated table survives:\n{after}");
        assert_eq!(read_crate_pins(&path).unwrap(), pins, "what was written reads back");

        // Recording the same list again writes nothing.
        write_crate_pins(&path, &pins).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), after);
    }

    /// An aliased pin round-trips, and removing the last pin removes the key
    /// rather than leaving an empty table behind.
    #[test]
    fn an_alias_round_trips_and_an_empty_list_removes_the_key() {
        let path = manifest("alias", BEFORE);
        write_crate_pins(&path, &[pin("serde_json", "1.0.133", Some("sjson"))]).unwrap();
        assert_eq!(read_crate_pins(&path).unwrap(), [pin("serde_json", "1.0.133", Some("sjson"))]);
        write_crate_pins(&path, &[]).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("[[crates]]"), "{text}");
        assert!(text.contains("[zebra]"), "the rest is untouched:\n{text}");
    }
}
