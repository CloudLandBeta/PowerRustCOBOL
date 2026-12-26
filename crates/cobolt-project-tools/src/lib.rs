// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The coding-agent tools** (spec 080).
//!
//! One tool set over one PowerRustCOBOL project, implemented once and served
//! through two front doors: `rcrun mcp` (stdio, headless) and the IDE (HTTP on
//! `127.0.0.1`). Neither is a special case of the other; the only thing that
//! differs between them is the [`host::ProjectHost`] — who owns the project
//! manifest while the tools run.
//!
//! ```text
//!   rcrun mcp ──stdio──▶ cobolt_mcp::serve ─┐
//!                                           ├─▶ ProjectTools<H: ProjectHost>
//!   IDE ───HTTP──▶ http::serve_http ─▶ dispatch ─┘      list_files · check · regenerate
//!                                                       add_to_project · build
//!                                                       validate · kb_lookup
//! ```
//!
//! The tools reuse the IDE's own code paths, moved down rather than copied:
//! [`gen_paths`] (where generated COBOL goes), [`validate_source`] (form and
//! source validation) and [`binding_guardian`] (the data-binding gate).

pub mod binding_guardian;
/// What a coding agent is told, independent of which agent (spec 080 R20).
pub mod content;
/// A new project, exactly as the IDE's New Project makes it (spec 084 R15).
pub mod create;
/// The External Crates registry client and actions (spec 044), shared by the
/// IDE's Project's Crates dialog and the `add_crate` / `remove_crate` tools.
pub mod external_crates;
pub mod fonts;
/// `rcrun mcp` hands the tools only the IDE answers to the running IDE (spec 084 R66).
pub mod forward;
pub mod gen_paths;
pub mod host;
pub mod http;
/// Opening a project in PowerRustCOBOL AI from `rcrun mcp` (spec 084 R20a).
pub mod ide_launch;
/// Spec 117 T26: an insight's lifecycle, one call per action.
pub mod insight;
/// Spec 117 T29 — finding, previewing and writing a data source (the IDE's wizard, the agent tools).
pub mod insight_source;
pub mod insight_definition;
pub mod insight_deploy;
pub mod insight_connector;
pub mod insight_compare;
pub mod insight_package;
pub mod insight_convert;
pub mod insight_draft;
pub mod insight_flow;
pub mod insight_model;
pub mod insight_reference;
pub mod sanctions;
pub mod insight_render;
/// Spec 117 — what each visual runs, for an agent (`insight_describe`), never for the browser.
pub mod insight_statements;
pub mod insight_studio;
pub mod json_patch;
/// The reference documents a coding agent reads (spec 080 R7, spec 084 R13).
pub mod patterns;
pub mod powerchat;
pub mod reference;
pub mod root;
/// The script of `run_form` as one type (WASM-015 T1).
pub mod script;
/// The New Project templates as data (WASM-001 R2).
pub mod templates;
pub mod tools;
pub mod validate_source;
/// Building, serving and previewing a Web or Mobile project (WASM-002, WASM-008).
pub mod web;

pub use host::{FileList, HeadlessHost, NoProject, ProjectHost};
pub use root::ProjectRoot;
pub use tools::ProjectTools;
