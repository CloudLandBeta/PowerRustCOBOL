// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Cobolt COBOL runtime — tree-walking interpreter.
//!
//! # Architecture
//!
//! ```text
//! Program (AST)
//!   └─► Interpreter::run()
//!         ├─► CobolEnvironment  (data store: COBOL name → CobolValue)
//!         ├─► exec_stmt()       (statement dispatcher)
//!         │     ├─► exec_move / exec_add / exec_if / …
//!         │     └─► exec_exec_rust()  ← EXEC RUST block executor
//!         └─► ObjectRegistry    (form/control state)
//! ```
//!
//! # Entry point
//!
//! ```rust,no_run
//! use cobolt_ast::program::Program;
//! use cobolt_runtime::Interpreter;
//!
//! # let program: Program = unimplemented!();
//! let mut interp = Interpreter::new(program);
//! match interp.run() {
//!     Ok(()) => println!("Program completed normally."),
//!     Err(e) => eprintln!("Runtime error: {e}"),
//! }
//! ```

pub mod agent_runtime;
/// WASM-018 T18 — Canvas2D pictures from the interpreter to the form host.
#[cfg(feature = "graphics")]
pub mod canvas_frames;
/// WASM-018 T18 — the window's wgpu device, and Canvas3D render targets, shared with the form host.
#[cfg(feature = "graphics")]
pub mod gpu_share;
/// Spec 072 — AgentObject tool calling: the pure half.
pub mod agent_tools;
/// The built-in CALLs — the `COBOL` object's methods (`COBOL::"NAME"( … )`).
pub mod builtins;
pub mod async_op;
/// Spec 092 — sound: the `AUDIO-…` built-ins (the device behind `audio`).
pub mod audio_runtime;
#[cfg(feature = "aws")]
pub mod aws;
/// The rows an AWS operation leaves on its control, as `GetRow` and `GetField` read them, in every
/// build and for every host (DESKTOP-WASM-001 T48).
pub mod aws_rows;
pub mod channels;
pub mod collation;
pub mod compress;
#[cfg(feature = "sql")]
pub(crate) mod db_connect;
pub mod db_runtime;
pub mod debug_eval;
pub mod debug_session;
pub mod debug_view;
pub mod debugger;
pub mod diag_path;
pub mod environment;
pub mod error;
pub mod esql;
pub mod exec_rust;
/// DESKTOP-WASM-001 T38 — the file verbs on an open file, shared with the native runner.
pub mod file_core;
pub mod files;
// Spec 106 — the record image of a DataGrid row a Button column was clicked on.
pub(crate) mod datagrid_row;
pub mod form_host;
pub mod http_runtime;
pub mod image_runtime;
pub mod indexed;
pub mod indexed_disk;
pub mod indexed_ide;
pub mod indexed_import;
pub mod indexed_log;
pub mod indexed_redb;
pub mod interpreter;
/// How a control narrates what it did on the program's `DISPLAY` output (`[aws X] label: text`), for
/// the interpreter and the desktop runner alike (DESKTOP-WASM-001 T48).
pub mod narration;
pub mod national;
pub mod partiql;
#[cfg(feature = "kb")]
pub mod kb_transport;
#[cfg(feature = "kb")]
pub(crate) mod kb_runtime;
/// The KnowledgeBase control's own rules, for the interpreter and the desktop runner alike
/// (DESKTOP-WASM-001 T47b). Its methods need the `kb` feature; what a report raises does not.
pub mod kb_door;
/// The AgentObject's own rules (an `Ask`, its streamed reply, its continuations and its tool loop),
/// for the interpreter and the desktop runner alike (DESKTOP-WASM-001 T47c).
pub mod agent_door;

/// The variable naming a folder that already holds the built-in model, which
/// a KnowledgeBase then uses before looking beside the application — for a
/// host that has the model elsewhere (Run Form: the IDE's own copy).
#[cfg(feature = "kb")]
pub fn kb_models_env() -> &'static str {
    cobolt_kb::model::MODELS_ENV
}

/// Whether `models_dir` holds every file of the built-in model.
#[cfg(feature = "kb")]
pub fn kb_model_is_cached(models_dir: &std::path::Path) -> bool {
    cobolt_kb::model::model_is_cached(models_dir)
}
pub mod maps_bridge;
/// The Maps control's own rules, for the interpreter and the desktop runner alike
/// (DESKTOP-WASM-001 T48).
pub mod maps_door;
/// Spec 065 — the indexed-file tool served over MCP.
pub mod mcp_tool;
/// Indexed files registered by path while a program runs (spec 075).
pub mod registered_file;
/// `smb://` addresses for registered files (spec 075).
pub mod smb_source;
/// The application's model list, handed over by its program (spec 076).
pub mod model_list;
pub mod model_door;
pub mod providers;
/// The application's key store, behind a seam (spec 076).
pub mod key_store;
pub mod viewer_report;
/// The Viewer's own rules (spec 058), for the interpreter and the desktop runner alike
/// (DESKTOP-WASM-001 T50).
pub mod viewer_door;
/// The calls an insight's host makes to the Backend (spec 117 T40, T66, T78).
pub mod insight_call;
pub mod ors_bridge;
/// The numeric-edited PICTURE engine, which now lives in `cobolt-forms` so a
/// TextBox with a `Picture` edits its display exactly as the interpreter does.
/// Re-exported here so every `crate::numedit::…` call site is unchanged.
pub use cobolt_forms::numedit;
pub mod objects;
pub mod relative;
pub mod rest_door;
pub mod rust_bridge;
/// The WebSearch control's own rules, for the interpreter and the desktop runner alike
/// (DESKTOP-WASM-001 T47a).
pub mod search_door;
pub mod search_runtime;
pub mod seqfile;
pub mod sort_core;
pub mod stack_guard;
pub mod switches;
pub mod test_pins;
pub mod value;

pub use channels::{FormEvent, FormIpcMessage, StateUpdate};
pub use db_runtime::DbRegistry;
pub use debug_view::{render as render_value, ValueView};
pub use debug_session::{
    DebugFrame, FrameKind, ScopeKind, StepDecision, StepMode, StopReason, VarRef, VarRefTable,
};
pub use debugger::{
    debug_session_requested, new_breakpoint_specs, new_breakpoints, BreakpointSpec, BreakpointSpecs, OutputChannel, new_user_scope, Breakpoints, DebugAnswer, DebugCmd,
    DebugEvent, DebugQuery, DebugUserScope, DebugWire, RemoteDebugCmd, RemoteDebugMsg, ScopeInfo,
    SpecialValue, UserScope, VarInfo, VarSnapshot, DEBUG_SESSION_ENV,
};
pub use environment::{new_external_store, publish_format_currency, publish_format_locale, CobolEnvironment, ExternalStore};
pub use error::RuntimeError;
pub use http_runtime::HttpClient;
pub use indexed::{
    IndexedEngine, IndexedFileInfo, KeyDescriptor, KeyEncoding, KeyList, KeyOrdering, KeyPart,
    RecordFormat,
};
pub use indexed_ide::{
    compare_schema, create_empty_from_definition, key_specs_from_def, GridSession, SchemaDrift,
};
pub use indexed_import::{definition_from_inspect, fields_from_definition, inspect_any_path};
pub use interpreter::Interpreter;
pub use switches::{external_switch, external_switches_from_env};
pub use objects::ObjectRegistry;
pub use rust_bridge::{BridgeError, BridgeValue, RustBridge};
pub use value::CobolValue;

/// Stop every child process this runtime started — today, the AWS MCP servers
/// (spec 078 R9). Each host calls it on its way out: `rcrun run` and `run-form`,
/// and a built application's `main`. A no-op without the `aws` feature.
pub fn shutdown_child_processes() {
    #[cfg(feature = "aws")]
    aws::pool::shutdown();
}
