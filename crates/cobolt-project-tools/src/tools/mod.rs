// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The seven tools (spec 080 plan §1.6) and the MCP front of them.
//!
//! Every answer is one text block holding compact JSON, so an agent can parse
//! it. Every path argument is project-relative and goes through
//! [`crate::root::ProjectRoot::resolve`]. No tool reads or writes anything
//! outside the project: not the IDE's settings, not API keys, not the SDK
//! (R13).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use cobolt_mcp::{Content, McpHandler, ServerInfo, Tool, ToolResult};
use serde_json::{json, Value};

use crate::host::ProjectHost;
use crate::root::ProjectRoot;

pub mod build;
pub mod check;
pub mod definitions;
pub mod crates;
pub mod files;
pub mod git;
pub mod ide;
pub mod indexed_edit;
pub mod insight;
pub mod kb;
pub mod list;
pub mod list_controls;
pub mod regenerate;
pub mod register;
pub mod powerchat;
pub mod render;
pub mod run;
pub mod validate;
pub mod web_form;

/// What every handler serving one project shares: the lock that serialises
/// writing tools, and the build in flight (so a repeated `build` joins it
/// instead of starting a second one). One `Shared` per server; the HTTP
/// transport hands the same one to every connection.
pub struct Shared {
    pub(crate) write_lock: Mutex<()>,
    pub(crate) build: build::BuildSlot,
    pub(crate) builder: build::Builder,
    pub(crate) build_wait: Duration,
    /// Pictures a form (`render_form`); `None` in a host that cannot.
    pub(crate) renderer: Option<render::Renderer>,
    /// Runs a form off screen (`run_form`); `None` in a host that cannot.
    pub(crate) runner: Option<run::FormRunner>,
}

impl Shared {
    /// The real builder (`cobolt_compiler::build_project`), waiting at most
    /// [`build::DEFAULT_BUILD_WAIT`] per call.
    pub fn new() -> Self {
        Self::with_builder(build::compiler_builder(), build::DEFAULT_BUILD_WAIT)
    }

    /// A shared state with another builder and wait — tests use a stub.
    pub fn with_builder(builder: build::Builder, build_wait: Duration) -> Self {
        Self {
            write_lock: Mutex::new(()),
            build: build::BuildSlot::default(),
            builder,
            build_wait,
            renderer: None,
            runner: None,
        }
    }

    /// Give `run_form` its runner (spec 084 R31).
    pub fn with_runner(mut self, runner: run::FormRunner) -> Self {
        self.runner = Some(runner);
        self
    }

    /// Give `render_form` its renderer (spec 084 R30).
    pub fn with_renderer(mut self, renderer: render::Renderer) -> Self {
        self.renderer = Some(renderer);
        self
    }
}

impl Default for Shared {
    fn default() -> Self {
        Self::new()
    }
}

/// The tool set over one host's project.
pub struct ProjectTools<H: ProjectHost> {
    host: H,
    shared: Arc<Shared>,
}

impl<H: ProjectHost> ProjectTools<H> {
    /// Tools with their own shared state (one stdio session).
    pub fn new(host: H) -> Self {
        Self::with_shared(host, Arc::new(Shared::new()))
    }

    /// Tools that share state with other handlers of the same server.
    pub fn with_shared(host: H, shared: Arc<Shared>) -> Self {
        Self { host, shared }
    }

    /// A tool's answer as MCP content: its JSON as text, a picture
    /// (`png_base64`, from `ide_picture` or a forwarded `render_form`) as
    /// image content.
    fn answer_content(answer: Result<Value, String>) -> ToolResult {
        match answer {
            Ok(Value::Object(mut map)) if map.contains_key("png_base64") => {
                let data = map.remove("png_base64").and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
                ToolResult::ok(vec![
                    Content::Image { data, mime_type: "image/png".into() },
                    Content::text(Value::Object(map).to_string()),
                ])
            }
            Ok(v) => ToolResult::ok(vec![Content::text(v.to_string())]),
            Err(e) => ToolResult::failed(e),
        }
    }

    pub fn host(&self) -> &H {
        &self.host
    }

    pub fn host_mut(&mut self) -> &mut H {
        &mut self.host
    }

    /// The tools on offer — static, so a client can list them before a
    /// project is open.
    pub fn tool_list() -> Vec<Tool> {
        let path_arg = |desc: &str| json!({ "type": "string", "description": desc });
        let none = json!({ "type": "object", "properties": {}, "additionalProperties": false });
        let mut tools = vec![
            Tool {
                name: "list_files".into(),
                description: Some(
                    "List the project's files as its manifest tracks them (forms, indexed, sources, \
                     generated, assets, documentation), each with whether it exists on disk, plus the \
                     gap reports in docs/compiler-requests/. Read-only."
                        .into(),
                ),
                input_schema: none.clone(),
                annotations: None,
            },
            Tool {
                name: "check".into(),
                description: Some(
                    "Check the whole project, or one file, exactly as the IDE's Check and Build gate do: \
                     every form's generated program (validated in memory, nothing written), every \
                     source, every .cfrm/.cidx, the main-form designation and data-binding blockers. \
                     A form diagnostic names the .cfrm, the code site (control ▸ event) and the line \
                     inside that handler. A Web project's stylesheet notes are listed with the rest \
                     (thousands, on a large project): `severity` \"error\" or \"warning\" lists only those and says \
                     in `hidden` how many notes it left out. Read-only."
                        .into(),
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "path": path_arg("Optional project-relative form (.cfrm, .wcfrm or .mcfrm), .cidx or COBOL source; omit for the whole project."),
                        "severity": { "type": "string", "enum": ["error", "warning", "info"], "description": "Optional: the lowest severity to list. Absent or \"info\": every diagnostic. \"warning\": warnings and errors. \"error\": errors only. The counts are always the whole project's." }
                    },
                    "additionalProperties": false
                }),
                annotations: None,
            },
            Tool {
                name: "describe".into(),
                description: Some(
                    "Describe the project, or one form (.cfrm, .wcfrm, .mcfrm) or indexed file (.cidx), with the \
                     \"Definition for AI\" of every element: the form, its layers, each control (visual or not, its \
                     parent and layer, its events and animations), animations and data bindings; for an indexed \
                     file, the file and each field (and whether it is part of a key). A definition is what the \
                     developer wrote about the element as if to someone who does not know the application. Read \
                     the definitions before changing anything, and keep them true when you change it. Without a \
                     'path' you get the overview: every form and indexed file and how many elements have no \
                     definition. Read-only."
                        .into(),
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": { "path": path_arg("Optional project-relative form (.cfrm, .wcfrm or .mcfrm) or .cidx; omit for the project overview.") },
                    "additionalProperties": false
                }),
                annotations: None,
            },
            list_controls::tool(),
            Tool {
                name: "set_definition".into(),
                description: Some(
                    "Write the \"Definition for AI\" of one element, or clear it with an empty text. 'element' is one of \
                     form, control, layer, animation, binding (in a form file), indexed-file, indexed-field (in a \
                     .cidx) or sql-connection (the project file; its id is the connection name); 'id' names it (a control's id, a layer's name, an animation as CONTROL::name or \
                     FORM::name, a binding's id, a field's name; not needed for form or indexed-file). Write it as \
                     if talking to someone who does not know the application: what the element is for, in which \
                     unit or format, and when it applies. Good: \"This field contains the value of the discount \
                     applied to the goods when purchases are over the percentual defined in the field MIN-AMOUNT\". \
                     Bad: \"Discount\". Check warns about an element with none, or one under 20 characters."
                        .into(),
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "path": path_arg("Project-relative form (.cfrm, .wcfrm or .mcfrm) or .cidx."),
                        "element": json!({ "type": "string", "enum": ["form", "control", "layer", "animation", "binding", "indexed-file", "indexed-field"], "description": "What the definition belongs to." }),
                        "id": path_arg("The element's name; see above."),
                        "text": json!({ "type": "string", "description": "The definition; empty clears it." })
                    },
                    "required": ["path", "element", "text"],
                    "additionalProperties": false
                }),
                annotations: None,
            },
            Tool {
                name: "regenerate".into(),
                description: Some(
                    "Regenerate the COBOL of one form (.cfrm) or indexed-file definition (.cidx), or of \
                     all of them, with the IDE's own generator, write it where the IDE writes it and \
                     record it in the manifest as generated. All of them, or a data source (.cdsrc), insight \
                     (.cins) or semantic model (.csem), also rewrites the Visual Insights service and its data \
                     programs in backend/generated/insights/, as a Build does. Never edit generated .cbl by hand."
                        .into(),
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": { "path": path_arg("Optional project-relative form (.cfrm, .wcfrm or .mcfrm), .cidx, .cdsrc, .cins or .csem; omit for all.") },
                    "additionalProperties": false
                }),
                annotations: None,
            },
            Tool {
                name: "add_to_project".into(),
                description: Some(
                    "Add an existing project file to its manifest list (routed by extension, or the \
                     list named), re-sealing the main-form designation as the IDE does. The only way to \
                     add a form or indexed file: never edit the project manifest by hand."
                        .into(),
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "path": path_arg("Project-relative path of the file to add."),
                        "list": { "type": "string", "enum": ["forms", "indexed", "sources", "assets", "documentation", "insights", "datasources", "models"],
                                  "description": "Optional manifest list; by default chosen from the extension." }
                    },
                    "required": ["path"],
                    "additionalProperties": false
                }),
                annotations: None,
            },
            Tool {
                name: "add_crate".into(),
                description: Some(
                    "Register a third-party Rust crate in the project so that EXEC RUST blocks can `use` \
                     it — what the IDE's Project's Crates dialog does. Resolves the newest stable release \
                     (or the newest matching `version`) on the registry, downloads its source into the \
                     project's crates/ folder, lets cargo's resolver judge whether it clashes with what the \
                     application links or with the project's other crates, and records the pin. Builds \
                     nothing. Refused, changing nothing, for a name already registered, a crate the registry \
                     does not know, one the application links directly (a block can already use it), or a \
                     clash; a crate named like one the application links directly at a version it cannot \
                     share can be added under an `alias`. A crate the application only carries as a \
                     dependency of one it links — tokio, serde_json — is added like any other: a block \
                     cannot `use` it until the project registers it. Third-party code is \
                     compiled into the application: add only what the task needs, and tell the developer \
                     which crates you added and why. Takes seconds to a minute: it downloads and resolves."
                        .into(),
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "name": { "type": "string", "description": "The crate's name on the registry, e.g. csv or serde_json." },
                        "version": { "type": "string",
                                     "description": "Optional Cargo version requirement, e.g. \"1\", \"^0.7\" or \"=1.2.3\"; the newest stable release by default." },
                        "features": { "type": "array", "items": { "type": "string" },
                                      "description": "Optional extra Cargo features to enable, e.g. [\"rt\", \"macros\"]." },
                        "alias": { "type": "string",
                                   "description": "Optional: the name blocks will `use`, only for a crate named like one the application links directly." }
                    },
                    "required": ["name"],
                    "additionalProperties": false
                }),
                annotations: None,
            },
            Tool {
                name: "remove_crate".into(),
                description: Some(
                    "Unregister a crate: delete its pin and its vendored source under crates/. A block \
                     that still uses it fails check as unregistered. Never touches COBOL."
                        .into(),
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "name": { "type": "string", "description": "The registered crate's name." }
                    },
                    "required": ["name"],
                    "additionalProperties": false
                }),
                annotations: None,
            },
            Tool {
                name: "build".into(),
                description: Some(
                    "Regenerate everything, refuse on any check error, then build the binary. Waits at \
                     most 40 seconds: if the build is still running it answers {\"status\":\"running\"} \
                     — call build again to keep waiting on the same build. A Desktop build answers the \
                     path it took (\"path\": \"WebAssembly\", which needs no Rust, or \"Cargo\"); on the Cargo \
                     path, why (\"reason\": its \"kind\" and \"text\", and for an EXEC RUST block or a construct \
                     the WebAssembly path does not take yet the \"file\" and \"line\"); each phase's time \
                     (\"phases\": [{\"phase\", \"ms\"}]); and the peak memory (\"peak_bytes\"). A Desktop build \
                     that stopped because its program needs Cargo and no Rust toolchain was found answers \
                     \"needs_rust\": true with that \"reason\". A Mobile project for Android \
                     also builds its package (dist/mobile/android/<Name>-debug.apk) in the same way: \
                     while it builds, \"package\" answers {\"status\":\"running\"} — call build again."
                        .into(),
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "full": { "type": "boolean", "description": "Discard cached build artefacts first." },
                        "release": { "type": "boolean", "description": "Mobile: build the release package, signed with the keystore of [mobile.signing]; the passwords come from PRC_ANDROID_STORE_PASSWORD and PRC_ANDROID_KEY_PASSWORD. Default: the debug package." }
                    },
                    "additionalProperties": false
                }),
                annotations: None,
            },
            Tool {
                name: "validate".into(),
                description: Some(
                    "Validate one .cfrm (it loads) or .cidx (it loads, its structure is valid; warnings \
                     listed). Read-only."
                        .into(),
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": { "path": path_arg("Project-relative form (.cfrm, .wcfrm or .mcfrm) or .cidx.") },
                    "required": ["path"],
                    "additionalProperties": false
                }),
                annotations: None,
            },
            Tool {
                name: "kb_lookup".into(),
                description: Some(
                    "Look a control, property, method, event or built-in up in the PowerRustCOBOL \
                     reference this binary carries. A name it does not find does not exist: write a gap \
                     report instead of inventing it."
                        .into(),
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "name": { "type": "string", "description": "e.g. Button, Caption, onClick, AddRow, HTTP-GET" },
                        "kind": { "type": "string", "enum": ["control", "property", "method", "event", "builtin"],
                                  "description": "Optional: narrow the lookup." }
                    },
                    "required": ["name"],
                    "additionalProperties": false
                }),
                annotations: None,
            },
            Tool {
                name: "render_form".into(),
                description: Some(
                    "A picture (PNG) of a form as Run Form draws it when it opens — its theme, \
                     backdrop, controls and images — so you can see what you built: layout, \
                     overlaps, text that does not fit. Before any event handler runs. With width \
                     and height, the form is laid out for a window of that size — a responsive \
                     form on a smaller or a bigger screen — never below its minimum. A \
                     see-through theme (Spatial) is pictured over a dim stand-in for the desktop \
                     its window shows. With \
                     in_shell, a form the application loads into its ContentPane is pictured \
                     there, beside the side menu — the application runs to get there, so the main \
                     form's and this form's opening handlers run, with their real effects."
                        .into(),
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Project-relative form, e.g. forms/ORDERS.cfrm (webforms/*.wcfrm and mobileforms/*.mcfrm in a Web or Mobile project)" },
                        "scale": { "type": "number", "minimum": 0.25, "maximum": 3,
                                   "description": "Picture scale, 1 = one pixel per designed point (default 1)." },
                        "width": { "type": "number", "minimum": 64, "maximum": 8000,
                                   "description": "Picture the form in a window this wide, in points, laid out for it as a responsive form is (default: its designed width). Use it with height to see the form on another screen." },
                        "height": { "type": "number", "minimum": 64, "maximum": 8000,
                                    "description": "The window's height, in points (default: its designed height)." },
                        "color_scheme": { "type": "string", "enum": ["light", "dark"],
                                          "description": "A Web or Mobile form: the colour scheme the page is pictured in, which decides its prefers-color-scheme rules (default light)." },
                        "in_shell": { "type": "boolean",
                                      "description": "Picture the form inside the project's application shell (main form with a SideMenu)." }
                    },
                    "required": ["path"],
                    "additionalProperties": false
                }),
                annotations: None,
            },
            Tool {
                name: "run_form".into(),
                description: Some(
                    "Run a form off screen, with its real program, through a script of steps — \
                     {\"set\": {control, property, value}} as if typed, {\"event\": {control, name}} \
                     as if clicked, {\"click\": {control}} for a real pointer click on the control (a desktop form), {\"wait_ms\": n}, {\"read\": {control, property}}, \
                     {\"dump\": true} for every control's live properties at that point, and in an \
                     application shell {\"open_form\": name} to load a form into the ContentPane \
                     (set, event and read then act on it) — and answer \
                     with what the program DISPLAYed, the values read, any runtime error and a \
                     picture of the final state. The program's real effects happen (its files, its \
                     web calls). Nothing is shown on screen."
                        .into(),
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Project-relative form (.cfrm, .wcfrm or .mcfrm)" },
                        "steps": { "type": "array", "items": { "type": "object" },
                                   "description": "The script, in order." },
                        "time_limit_s": { "type": "integer", "minimum": 1, "maximum": 120,
                                          "description": "Stop the run after this long (default 20)." }
                    },
                    "required": ["path", "steps"],
                    "additionalProperties": false
                }),
                annotations: None,
            },
            Tool {
                name: "add_powerchat".into(),
                description: Some(
                    "Add PowerChat — a complete AI chat with topics, documents, prompts and its own \
                     settings — to the open project, only when the developer asks for it. It is copied \
                     into folders of its own (forms/powerchat, Assets/powerchat, data/powerchat), wears \
                     the application's theme and name, is registered, generated and checked, and an \
                     Assistant item is added to the main form's side menu: it opens PowerChat as a \
                     window of its own, modeless. Refused, changing nothing, when PowerChat is already \
                     there or a form of the project has one of its names."
                        .into(),
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "menu_label": { "type": "string",
                                        "description": "The side-menu item's label (default \"Assistant\")." }
                    },
                    "additionalProperties": false
                }),
                annotations: None,
            },
            Tool {
                name: "create_project".into(),
                description: Some(
                    "Create a new PowerRustCOBOL project in an empty or new folder — exactly what the \
                     IDE's New Project makes: the manifest, the standard folders and a runnable main \
                     program or main form — and make it the project these tools act on. Refuses a \
                     folder that already holds files. The `kind` picks what the project builds: \
                     `desktop` (the default; a native application), `web` (a WebAssembly application \
                     for the browser; forms in `webforms/`) or `mobile` (an Android or iOS \
                     application: give `platform` and `device`; forms in `mobileforms/`). A web or \
                     mobile project also has a Backend part (`backend/`, a health program it \
                     exports) unless `options.backend` is \"false\". `template` names one of the New \
                     Project templates directly (desktop, web, android-phone, android-tablet, iphone, \
                     ipad; the others are listed in the IDE but cannot be created yet); `options` \
                     sets the template's options (style: spa or standalone; orientation: auto, \
                     portrait or landscape; min_os; backend, sample: \"true\" or \"false\"). Add what \
                     else a project needs with the other tools, never by editing the manifest."
                        .into(),
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "folder": { "type": "string", "description": "Absolute path of the new project's folder." },
                        "name": { "type": "string", "description": "The project's name, e.g. Inventory." },
                        "kind": { "type": "string", "enum": ["desktop", "web", "mobile"],
                                  "description": "What the project builds (default desktop)." },
                        "platform": { "type": "string", "enum": ["android", "ios"],
                                      "description": "For kind mobile: the operating system." },
                        "device": { "type": "string", "enum": ["phone", "tablet"],
                                    "description": "For kind mobile: the class of device." },
                        "template": { "type": "string",
                                      "description": "A New Project template id instead of kind/platform/device: desktop, web, android-phone, android-tablet, iphone, ipad." },
                        "options": { "type": "object",
                                     "description": "The template's options by id, e.g. {\"style\":\"standalone\",\"backend\":\"false\"}. Values are strings; flags are \"true\" or \"false\"." },
                        "version": { "type": "string", "description": "Optional major.minor.fix (default 1.0.0)." },
                        "description": { "type": "string", "description": "Optional one-line description." },
                        "locale": { "type": "string", "description": "Optional default locale such as en-US or pt-BR." }
                    },
                    "required": ["folder", "name"],
                    "additionalProperties": false
                }),
                annotations: None,
            },
            Tool {
                name: "open_project".into(),
                description: Some(
                    "Open an existing PowerRustCOBOL project — its folder or its manifest — as the project \
                     these tools act on (in PowerRustCOBOL AI, as File → Open Project does)."
                        .into(),
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Absolute path of the project folder or its .project.toml." }
                    },
                    "required": ["path"],
                    "additionalProperties": false
                }),
                annotations: None,
            },
            Tool {
                name: "kb_search".into(),
                description: Some(
                    "Search the PowerRustCOBOL Knowledge Base in free text — the same store the IDE's \
                     assistant searches — when you do not know the exact name: 'navigation rail with forms \
                     in a pane', 'read an indexed file backwards'. Returns the best-matching subjects with \
                     their text. Use kb_lookup when you know the name."
                        .into(),
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Words to search for." },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 25,
                                   "description": "Most subjects to return (default 8)." }
                    },
                    "required": ["query"],
                    "additionalProperties": false
                }),
                annotations: None,
            },
            Tool {
                name: "app_kb_search".into(),
                description: Some(
                    "Search the application's own Knowledge Base — the collections in the project's assets/KB, \
                     what the built application's KnowledgeBase controls and agents read — and answer the \
                     matching passages. Read-only."
                        .into(),
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "What to look for." },
                        "collection": { "type": "string", "description": "Optional: one collection; every collection when absent." },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 50,
                                   "description": "Most passages (default 8)." }
                    },
                    "required": ["query"],
                    "additionalProperties": false
                }),
                annotations: None,
            },
        ];
        // Spec 084 Phase D: the files, then the tools that need the running IDE.
        tools.push(indexed_edit::tool());
        tools.extend(files::tools());
        tools.extend(git::tools());
        // Spec 117 T37: insights, data sources and models.
        tools.extend(insight::tools());
        tools.extend(ide::tools());
        tools
    }

    /// The tool list, every PROJECT tool also taking the optional `project`
    /// argument (spec 084 R20). The knowledge tools need no project.
    pub fn tool_list_with_project() -> Vec<Tool> {
        let mut tools = Self::tool_list();
        for tool in tools.iter_mut().filter(|t| !project_free(&t.name)) {
            if let Some(props) = tool.input_schema.get_mut("properties").and_then(Value::as_object_mut) {
                props.insert(
                    "project".into(),
                    json!({ "type": "string", "description": "Optional: the project this call is for — its folder (your working directory), its manifest or its name. A call for any project other than the one open is refused." }),
                );
            }
        }
        tools
    }

    /// Run one tool by name. `Ok` is the JSON answer; `Err` is a tool-level
    /// failure, said in words.
    pub fn call(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        if !Self::tool_list().iter().any(|t| t.name == name) {
            return Err(format!("no such tool: {name}"));
        }
        // Knowledge needs no open project (spec 084): answered before the
        // project is resolved.
        match name {
            "kb_lookup" => {
                let n = opt_str(args, "name").ok_or("kb_lookup needs a 'name'")?;
                return kb::run(&n, opt_str(args, "kind").as_deref());
            }
            "kb_search" => {
                let q = opt_str(args, "query").ok_or("kb_search needs a 'query'")?;
                return kb::search(&q, args.get("limit").and_then(Value::as_u64));
            }
            // Spec 084 R15/R16 — they make or choose the project, so none need be open.
            "create_project" => {
                let folder = absolute_arg(args, "folder", "create_project")?;
                let request = create_request(args)?;
                return self.host.create_project(&folder, &request);
            }
            "open_project" => {
                let path = absolute_arg(args, "path", "open_project")?;
                return self.host.open_project(&path);
            }
            // Spec 084 R69–R72: the IDE-wide tools and the IDE's own windows need no project.
            n if ide::is_ide_tool(n) && ide::project_free(n) => return self.host.ide_tool(name, args),
            _ => {}
        }
        let root: ProjectRoot = self.host.project().map_err(|e| e.message().to_owned())?;
        // Spec 084 R20: a call for another project is refused, never applied
        // to the one that happens to be open.
        if let Some(asked) = opt_str(args, "project") {
            if !names_project(&root, &asked) {
                return Err(format!(
                    "this call is for project '{asked}', but the project open is '{}'. \
                     Open the right one with open_project, or ask the developer.",
                    root.manifest_name()
                ));
            }
        }
        let shared = Arc::clone(&self.shared);
        let answer = self.run_project_tool(name, args, &root, &shared)?;
        // Spec 084 R19: every answer names the project it acted on.
        Ok(match answer {
            Value::Object(mut map) => {
                map.entry("project").or_insert_with(|| Value::String(root.manifest_name()));
                Value::Object(map)
            }
            other => json!({ "project": root.manifest_name(), "result": other }),
        })
    }

    /// `render_form` with its picture: the project checks of [`Self::call`],
    /// then the PNG and what the agent is told about it.
    pub fn render_form(&mut self, args: &Value) -> Result<(Vec<u8>, Value), String> {
        let root: ProjectRoot = self.host.project().map_err(|e| e.message().to_owned())?;
        if let Some(asked) = opt_str(args, "project") {
            if !names_project(&root, &asked) {
                return Err(format!(
                    "this call is for project '{asked}', but the project open is '{}'. \
                     Open the right one with open_project, or ask the developer.",
                    root.manifest_name()
                ));
            }
        }
        let (png, mut meta) = self.render(args, &root)?;
        meta["project"] = json!(root.manifest_name());
        Ok((png, meta))
    }

    /// `insight_render` with its picture (spec 117 T37): the project checks of [`Self::call`], then the PNG and
    /// what the agent is told about it.
    pub fn insight_render(&mut self, args: &Value) -> Result<(Vec<u8>, Value), String> {
        let root: ProjectRoot = self.host.project().map_err(|e| e.message().to_owned())?;
        if let Some(asked) = opt_str(args, "project") {
            if !names_project(&root, &asked) {
                return Err(format!(
                    "this call is for project '{asked}', but the project open is '{}'. \
                     Open the right one with open_project, or ask the developer.",
                    root.manifest_name()
                ));
            }
        }
        let (png, mut meta) = insight::render(&self.host, &root, args)?;
        meta["project"] = json!(root.manifest_name());
        Ok((png, meta))
    }

    /// `run_form` with its picture (see `call_tool`).
    pub fn run_form(&mut self, args: &Value) -> Result<(Option<Vec<u8>>, Value), String> {
        let root: ProjectRoot = self.host.project().map_err(|e| e.message().to_owned())?;
        if let Some(asked) = opt_str(args, "project") {
            if !names_project(&root, &asked) {
                return Err(format!(
                    "this call is for project '{asked}', but the project open is '{}'. \
                     Open the right one with open_project, or ask the developer.",
                    root.manifest_name()
                ));
            }
        }
        let (png, mut meta) = self.run_form_in(args, &root)?;
        meta["project"] = json!(root.manifest_name());
        Ok((png, meta))
    }

    fn run_form_in(&mut self, args: &Value, root: &ProjectRoot) -> Result<(Option<Vec<u8>>, Value), String> {
        let path = opt_str(args, "path").ok_or("run_form needs a 'path'")?;
        let steps: Vec<Value> = args.get("steps").and_then(Value::as_array).cloned().unwrap_or_default();
        let limit = args.get("time_limit_s").and_then(Value::as_u64).unwrap_or(20).clamp(1, 120);
        if web_form::is_web_form(&path) {
            // The web view draws a web form (WASM-008 T43); it writes nothing into the project.
            return web_form::run(root, &path, &steps, limit);
        }
        let runner = self.shared.runner.clone();
        // A run writes the generated program: one writer at a time.
        let shared = Arc::clone(&self.shared);
        let _w = shared.write_lock.lock().unwrap_or_else(|p| p.into_inner());
        run::run(&mut self.host, root, runner.as_ref(), &path, &steps, limit)
    }

    fn render(&mut self, args: &Value, root: &ProjectRoot) -> Result<(Vec<u8>, Value), String> {
        let path = opt_str(args, "path").ok_or("render_form needs a 'path'")?;
        let scale = args.get("scale").and_then(Value::as_f64).unwrap_or(1.0).clamp(0.25, 3.0) as f32;
        let web = web_form::is_web_form(&path);
        if args.get("in_shell").and_then(Value::as_bool).unwrap_or(false) {
            if web {
                return Err("in_shell is for a desktop form; a web form is drawn as the browser shows it".to_owned());
            }
            let runner = self.shared.runner.clone();
            let shared = Arc::clone(&self.shared);
            let _w = shared.write_lock.lock().unwrap_or_else(|p| p.into_inner());
            return run::in_shell(&mut self.host, root, runner.as_ref(), &path);
        }
        let window = match (args.get("width").and_then(Value::as_f64), args.get("height").and_then(Value::as_f64)) {
            (None, None) => None,
            (w, h) => Some([w.unwrap_or(0.0) as f32, h.unwrap_or(0.0) as f32]),
        };
        if web {
            // WASM-036 R17: `light` when absent — the page is asked for the scheme, never left to the system's.
            let dark = match args.get("color_scheme").and_then(Value::as_str).map(str::trim) {
                None | Some("") => Some(false),
                Some(s) if s.eq_ignore_ascii_case("light") => Some(false),
                Some(s) if s.eq_ignore_ascii_case("dark") => Some(true),
                Some(other) => return Err(format!("color_scheme is 'light' or 'dark', not '{other}'")),
            };
            return web_form::render(&self.host, root, &path, scale, window, dark);
        }
        render::run(&self.host, root, self.shared.renderer.as_ref(), &path, scale, window)
    }

    fn run_project_tool(&mut self, name: &str, args: &Value, root: &ProjectRoot, shared: &Arc<Shared>) -> Result<Value, String> {
        let root = root.clone();
        let shared = Arc::clone(shared);
        match name {
            "list_files" => list::run(&root),
            "describe" => definitions::describe(&root, opt_str(args, "path").as_deref()),
            "list_controls" => list_controls::run(&root, args),
            "set_definition" => {
                let path = opt_str(args, "path").ok_or("set_definition needs a 'path'")?;
                let element = opt_str(args, "element").ok_or("set_definition needs an 'element'")?;
                let text = args.get("text").and_then(Value::as_str).ok_or("set_definition needs a 'text' (empty clears it)")?;
                // Spec 084 R55: never over a file the IDE holds unsaved — the form, or
                // the manifest for a SQL connection's definition.
                let target = if element == "sql-connection" { root.manifest().to_path_buf() } else { root.resolve(&path)? };
                if self.host.unsaved(&target) {
                    let shown = root.relative(&target).unwrap_or(path.clone());
                    return Err(format!(
                        "'{shown}' has unsaved changes in the IDE; ask the developer to save or close it, then try again"
                    ));
                }
                let _w = shared.write_lock.lock().unwrap_or_else(|p| p.into_inner());
                let answer = definitions::set_definition(&root, &path, &element, opt_str(args, "id").as_deref(), text)?;
                self.host.written(std::slice::from_ref(&target));
                Ok(answer)
            }
            "read_file" => files::read_file(&root, args),
            "list_folder" => files::list_folder(&root, args),
            "search_files" => files::search_files(&root, args),
            "write_file" => {
                let _w = shared.write_lock.lock().unwrap_or_else(|p| p.into_inner());
                files::write_file(&mut self.host, &root, args)
            }
            "edit_file" => {
                let _w = shared.write_lock.lock().unwrap_or_else(|p| p.into_inner());
                files::edit_file(&mut self.host, &root, args)
            }
            "rename_file" => {
                let _w = shared.write_lock.lock().unwrap_or_else(|p| p.into_inner());
                files::rename_file(&mut self.host, &root, args)
            }
            "remove_file" => {
                let _w = shared.write_lock.lock().unwrap_or_else(|p| p.into_inner());
                files::remove_file(&mut self.host, &root, args)
            }
            "import_file" => {
                let _w = shared.write_lock.lock().unwrap_or_else(|p| p.into_inner());
                files::import_file(&mut self.host, &root, args)
            }
            "edit_indexed" => {
                let _w = shared.write_lock.lock().unwrap_or_else(|p| p.into_inner());
                indexed_edit::run(&mut self.host, &root, args)
            }
            "write_gap_report" => {
                let _w = shared.write_lock.lock().unwrap_or_else(|p| p.into_inner());
                files::write_gap_report(&mut self.host, &root, args)
            }
            "git" => git::run(&mut self.host, &root, args),
            "app_kb_search" => {
                let q = opt_str(args, "query").ok_or("app_kb_search needs a 'query'")?;
                kb::app_search(root.dir(), &q, opt_str(args, "collection").as_deref(), args.get("limit").and_then(Value::as_u64))
            }
            n if ide::is_ide_tool(n) => self.host.ide_tool(name, args),
            "check" => check::run(&self.host, &root, opt_str(args, "path").as_deref(), opt_str(args, "severity").as_deref()),
            "regenerate" => {
                let _w = shared.write_lock.lock().unwrap_or_else(|p| p.into_inner());
                regenerate::run(&mut self.host, &root, opt_str(args, "path").as_deref())
            }
            "add_to_project" => {
                let path = opt_str(args, "path").ok_or("add_to_project needs a 'path'")?;
                let _w = shared.write_lock.lock().unwrap_or_else(|p| p.into_inner());
                register::run(&mut self.host, &root, &path, opt_str(args, "list").as_deref())
            }
            "add_crate" => {
                let _w = shared.write_lock.lock().unwrap_or_else(|p| p.into_inner());
                crates::add(&mut self.host, &root, args)
            }
            "remove_crate" => {
                let _w = shared.write_lock.lock().unwrap_or_else(|p| p.into_inner());
                crates::remove(&mut self.host, &root, args)
            }
            "build" => build::run(
                &mut self.host,
                &root,
                &shared,
                args.get("full").and_then(Value::as_bool).unwrap_or(false),
                args.get("release").and_then(Value::as_bool).unwrap_or(false),
            ),
            "validate" => {
                let path = opt_str(args, "path").ok_or("validate needs a 'path'")?;
                validate::run(&root, &path)
            }
            "run_form" => {
                let (png, mut meta) = self.run_form_in(args, &root)?;
                meta["png_bytes"] = json!(png.map(|p| p.len()).unwrap_or(0));
                Ok(meta)
            }
            "add_powerchat" => {
                let _w = shared.write_lock.lock().unwrap_or_else(|p| p.into_inner());
                powerchat::run(&mut self.host, &root, opt_str(args, "menu_label").as_deref())
            }
            "render_form" => {
                // The picture travels as image content: see `call_tool`.
                let (png, mut meta) = self.render(args, &root)?;
                meta["png_bytes"] = json!(png.len());
                Ok(meta)
            }
            // Spec 117 T37: the picture travels as image content, see `call_tool`.
            "insight_render" => {
                let (png, mut meta) = insight::render(&self.host, &root, args)?;
                meta["png_bytes"] = json!(png.len());
                Ok(meta)
            }
            n if insight::is_insight_tool(n) => {
                let _w = insight::writes(n).then(|| shared.write_lock.lock().unwrap_or_else(|p| p.into_inner()));
                insight::run(&mut self.host, &root, n, args)
            }
            _ => unreachable!("listed above"),
        }
    }
}

/// Tools that need no open project: the knowledge tools, and the two that
/// make or choose one.
pub fn project_free(name: &str) -> bool {
    name.starts_with("kb_") || name == "create_project" || name == "open_project" || ide::project_free(name)
}

/// The [`crate::create::CreateRequest`] a `create_project` call describes
/// (WASM-001 R10): the template named, or the one `kind` (with `platform` and
/// `device` for a mobile project) resolves to, and the options. A project an
/// agent creates wears Spatial, as before.
fn create_request(args: &Value) -> Result<crate::create::CreateRequest, String> {
    use cobolt_compiler::project_kind::{DeviceClass, MobilePlatform, ProjectKind};
    let name = opt_str(args, "name").ok_or("create_project needs a 'name'")?;
    let catalogue = crate::templates::builtin();
    let kind = match opt_str(args, "kind") {
        Some(k) => Some(ProjectKind::parse(&k).ok_or_else(|| format!("'{k}' is not a project kind; use desktop, web or mobile"))?),
        None => None,
    };
    let template = match opt_str(args, "template") {
        Some(id) => {
            let t = crate::templates::find(&catalogue, &id)
                .ok_or_else(|| format!("no template '{id}'; the templates that can be created are: {}", crate::templates::creatable_ids(&catalogue).join(", ")))?;
            if kind.is_some_and(|k| k != t.kind) {
                return Err(format!("the template '{}' makes a {} project, not a {} one", t.id, t.kind.as_str(), kind.map_or("", ProjectKind::as_str)));
            }
            t.id.to_owned()
        }
        None => match kind.unwrap_or_default() {
            ProjectKind::Mobile => {
                let platform = match opt_str(args, "platform").as_deref() {
                    Some("android") => MobilePlatform::Android,
                    Some("ios") => MobilePlatform::Ios,
                    _ => return Err("a mobile project needs a 'platform': android or ios".to_owned()),
                };
                let device = match opt_str(args, "device").as_deref() {
                    Some("phone") => DeviceClass::Phone,
                    Some("tablet") => DeviceClass::Tablet,
                    _ => return Err("a mobile project needs a 'device': phone or tablet".to_owned()),
                };
                crate::templates::for_kind(&catalogue, ProjectKind::Mobile, Some((platform, device)))
                    .ok_or("no template for that platform and device")?
                    .id
                    .to_owned()
            }
            other => crate::templates::for_kind(&catalogue, other, None).ok_or("no template for that kind")?.id.to_owned(),
        },
    };
    let mut request = crate::create::CreateRequest::new(name).template(template);
    request.spatial = true;
    request.version = opt_str(args, "version").unwrap_or_default();
    request.description = opt_str(args, "description").unwrap_or_default();
    request.locale = opt_str(args, "locale").unwrap_or_default();
    match args.get("options") {
        None | Some(Value::Null) => {}
        Some(Value::Object(map)) => {
            for (key, value) in map {
                let text = match value {
                    Value::String(s) => s.clone(),
                    Value::Bool(b) => b.to_string(),
                    Value::Number(n) => n.to_string(),
                    other => return Err(format!("the option '{key}' must be a string, a boolean or a number, not {other}")),
                };
                request.options.insert(key.clone(), text);
            }
        }
        Some(_) => return Err("'options' must be an object".to_owned()),
    }
    Ok(request)
}

/// An argument that must be an absolute path.
fn absolute_arg(args: &Value, key: &str, tool: &str) -> Result<std::path::PathBuf, String> {
    let raw = opt_str(args, key).ok_or_else(|| format!("{tool} needs a '{key}'"))?;
    let path = std::path::PathBuf::from(&raw);
    if !path.is_absolute() {
        return Err(format!("{tool}: '{key}' must be an absolute path"));
    }
    Ok(path)
}

/// Whether `asked` names the open project: its folder or any folder inside it
/// (a coding agent's working directory), its manifest, or its name.
fn names_project(root: &ProjectRoot, asked: &str) -> bool {
    let asked = asked.trim();
    let path = std::path::Path::new(asked);
    if path.is_absolute() || asked.contains('/') || asked.contains('\\') {
        let canon = |p: &std::path::Path| std::fs::canonicalize(p).ok();
        return match (canon(path), canon(root.dir())) {
            (Some(given), Some(dir)) => given.starts_with(&dir) || canon(root.manifest()) == Some(given),
            _ => false,
        };
    }
    let manifest = root.manifest_name();
    let stem = manifest
        .strip_suffix(".project.toml")
        .or_else(|| manifest.strip_suffix(".toml"))
        .unwrap_or(&manifest);
    asked.eq_ignore_ascii_case(&manifest) || asked.eq_ignore_ascii_case(stem)
}

fn opt_str(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// The MCP front: every method delegates, so this impl holds no logic.
impl<H: ProjectHost> McpHandler for ProjectTools<H> {
    fn server_info(&self) -> ServerInfo {
        ServerInfo {
            name: "PowerRustCOBOL".into(),
            version: self.host.version(),
        }
    }

    fn list_tools(&mut self) -> Vec<Tool> {
        Self::tool_list_with_project()
    }

    fn call_tool(&mut self, name: &str, arguments: &Value) -> ToolResult {
        // Spec 084 R66: `rcrun mcp` passes the call to the running IDE that has
        // this project open, and answers with its answer.
        if let Some(answer) = self.host.forward_call(name, arguments) {
            return Self::answer_content(answer);
        }
        if name == "run_form" {
            return match self.run_form(arguments) {
                Ok((png, meta)) => {
                    let mut content = Vec::new();
                    if let Some(png) = png {
                        content.push(Content::png(&png));
                    }
                    content.push(Content::text(meta.to_string()));
                    ToolResult::ok(content)
                }
                Err(e) => ToolResult::failed(e),
            };
        }
        if name == "insight_render" {
            return match self.insight_render(arguments) {
                Ok((png, meta)) => ToolResult::ok(vec![Content::png(&png), Content::text(meta.to_string())]),
                Err(e) => ToolResult::failed(e),
            };
        }
        if name == "render_form" {
            return match self.render_form(arguments) {
                Ok((png, meta)) => ToolResult::ok(vec![Content::png(&png), Content::text(meta.to_string())]),
                Err(e) => ToolResult::failed(e),
            };
        }
        let answer = self.call(name, arguments);
        Self::answer_content(answer)
    }

    fn capabilities(&self) -> Value {
        serde_json::json!({ "tools": { "listChanged": false }, "resources": { "listChanged": false } })
    }

    /// The rules, served live (spec 084 R11) — never copied into a project.
    fn instructions(&self) -> Option<String> {
        Some(crate::content::server_instructions(&self.host.version()))
    }

    /// The reference pack, served live from this binary (spec 084 R13, R14).
    fn list_resources(&mut self) -> Vec<cobolt_mcp::Resource> {
        let resource = |prefix: &str, name: String, title: String| cobolt_mcp::Resource {
            uri: format!("{prefix}{name}"),
            name,
            title: Some(title),
            description: None,
            mime_type: Some("text/markdown".into()),
        };
        let mut out: Vec<_> = crate::reference::pack(&self.host.version())
            .into_iter()
            .map(|d| resource(crate::content::RESOURCE_PREFIX, d.name, d.title))
            .collect();
        // Spec 084 R33 — the patterns pack.
        out.extend(
            crate::patterns::resources()
                .into_iter()
                .map(|(name, title)| resource(crate::patterns::PATTERN_PREFIX, name, title)),
        );
        out
    }

    fn read_resource(&mut self, uri: &str) -> Option<cobolt_mcp::ResourceContents> {
        let text = if let Some(name) = uri.strip_prefix(crate::patterns::PATTERN_PREFIX) {
            crate::patterns::read(name)?
        } else {
            let name = uri.strip_prefix(crate::content::RESOURCE_PREFIX)?;
            crate::reference::pack(&self.host.version()).into_iter().find(|d| d.name == name)?.body
        };
        Some(cobolt_mcp::ResourceContents { uri: uri.to_owned(), mime_type: Some("text/markdown".into()), text })
    }
}
