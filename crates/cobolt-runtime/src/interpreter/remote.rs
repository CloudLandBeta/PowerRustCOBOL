// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! `CALL … WITH WEBSOCKET LINKAGE` (WASM-005): the interpreter's half.
//!
//! The statement's arguments are groups. This module reads each one out of the
//! environment into a `cobolt_wire::Node` tree shaped like its declaration,
//! hands the tree to the mapping, passes the JSON to the run's
//! [`Transport`], and writes what comes back into the groups — all of it
//! decoded and validated before any of it is written, so a reply that does not
//! fit leaves every group as it was (WASM-005 R6).
//!
//! The layout of an argument comes from its **declaration in the program's
//! AST**, not from the environment: the environment upper-cases every name,
//! and the wire key is the data-name *as declared*. The environment is where
//! the values are.

/// What a refused insight request named, for the server's `audit` record (spec 117 T65).
pub use cobolt_insight::service::About as InsightAbout;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use cobolt_ast::data::DataDecl;
use cobolt_ast::expr::Expr;
use cobolt_ast::program::{DataSection, Program};
use cobolt_ast::stmt::{CallArg, Stmt};
use cobolt_lexer::Span;
use cobolt_wire::call::{ArgMode, ArgPayload, BackendFiles, CallObserver, CallReply, CallRequest, DownloadRequest, StreamNote, Transport, UploadRequest};
use cobolt_wire::error::{codes, CallError, ErrorClass};
use cobolt_wire::layout::{self, Item, Kind};
use cobolt_wire::mapping::{self, DEFAULT_MAX_BYTES};
use cobolt_wire::node::Node;
use cobolt_wire::number;

use super::{call_arg_expr, collect_quals, Interpreter};
use crate::environment::{base_name, subscript_key, CobolEnvironment};
use crate::error::RuntimeError;
use crate::value::{CobolNumeric, CobolValue};

/// What the host of an exported program gives the interpreter (the backend does
/// this per call): where progress and stream items go, the files the caller may
/// reach, and the flag a cancel request sets (WASM-014).
#[derive(Default)]
pub struct BackendHooks {
    pub progress: Option<Box<dyn Fn(u8, &str) + Send>>,
    /// Send one stream item (the JSON of a group). `false` means nobody wants more.
    pub emit: Option<Box<dyn Fn(&str) -> bool + Send>>,
    pub files: Option<Arc<dyn BackendFiles>>,
    /// Set when the caller asks to cancel; the program reaches it with
    /// `COBOL::"WS-CANCELLED"` and `COBOL::"WS-PROGRESS"`.
    pub cancel_requested: Arc<AtomicBool>,
    /// The identity service, set only when the backend's `/auth/*` routes run
    /// one of the generated `AUTH-*` programs (WASM-009 D4, D15).
    pub identity: Option<Arc<dyn IdentityHook>>,
    /// A request refused for the caller (`code`, a fixed-vocabulary note, and the names the request gave), reported as
    /// it happens for the server's `refused` and `audit` records (spec 117 T16d, T65).
    pub refused: Option<Box<dyn Fn(u32, &'static str, &InsightAbout) + Send>>,
    /// Whether `COBOL::"INSIGHT-SQL-PARSE"` serves an insight's draft: a development run's Backend only. A release
    /// Backend serves published versions only (spec 117 §8.3, T58).
    pub drafts: bool,
    /// Whether this call may ask a materialized flow's refresh: the server's own scheduler's, and the operator's
    /// `insight refresh` (spec 118 T19). A development run allows any caller's.
    pub refreshes: bool,
    /// How that refresh's connectors reach their services (spec 118 T22): given by the server to its own refreshes only.
    pub outside: Option<Arc<dyn cobolt_insight::enrich::connector::Outside>>,
    /// The reader of a data program's JSON, Excel and Parquet files (`COBOL::"INSIGHT-FILE-ROWS"`, spec 117 T69). The host brings
    /// it, so an application that has no Backend links no spreadsheet reader.
    pub files_reader: Option<cobolt_insight::files::ReadRows>,
    /// What `COBOL::"INSIGHT-FETCH"` asks a service with (spec 117 T70), brought by the host for the same reason.
    pub fetcher: Option<cobolt_insight::files::FetchFile>,
    /// What INSIGHT-PRINT writes its files with (`COBOL::"INSIGHT-PRINT-WRITE"`, spec 117 T83), brought by the host for the
    /// same reason.
    pub write_pages: Option<cobolt_insight::print::WritePages>,
}

/// What `COBOL::"AUTH-OP"` reaches: one identity operation, its `AUTH-REQUEST`
/// group as JSON in, its `AUTH-RESULT` group as JSON out (WASM-009 D4). The
/// backend's identity service implements it; nothing else does.
pub trait IdentityHook: Send + Sync {
    fn run(&self, operation: &str, request_json: &str) -> Result<String, CallError>;
}

/// The run-time error of `COBOL::"AUTH-OP"` anywhere but the backend (D15):
/// the same words in `rcrun run-form`, an embedded child form and a compiled
/// desktop binary.
pub const AUTH_OP_OUTSIDE_BACKEND: &str = "COBOL::\"AUTH-OP\": identity operations run in the Backend";

/// An application failure a backend program reported with `COBOL::"WS-FAIL"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppFailure {
    pub code: u32,
    pub message: String,
    pub detail: Option<String>,
}

/// Things that happen to a pending call, for a host that shows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteEvent {
    Progress { percent: u8, message: String },
    /// A call's reply carried a warning (a deprecated program, an older application).
    Warning { program: String, message: String },
    /// The backend's hello was not ok (WASM-014 R2): `state` is `warn` or `refused`.
    Version { state: String, message: String, update_to: String },
}

type DefaultTransport = Box<dyn Fn() -> Option<Box<dyn Transport>> + Send + Sync>;
static DEFAULT_TRANSPORT: OnceLock<DefaultTransport> = OnceLock::new();

/// Register, once per process, how a run gets the transport for a remote call
/// when its host installed none: every interpreter of the process - the root
/// form's, the child forms', the backend's own - asks this the first time it
/// calls. Returns false if one was registered already.
pub fn set_default_transport_factory(f: impl Fn() -> Option<Box<dyn Transport>> + Send + Sync + 'static) -> bool {
    DEFAULT_TRANSPORT.set(Box::new(f)).is_ok()
}

/// A transport from the process-wide factory, for a host that calls the backend itself rather
/// than through an interpreter: the insight page's data requests (spec 117 T40). `None` when no
/// backend is configured.
pub fn default_transport() -> Option<Box<dyn Transport>> {
    DEFAULT_TRANSPORT.get().and_then(|f| f())
}

/// The token of a signed-in user, read each time a call is made (spec 117 T66): `None` while no one
/// is signed in.
pub type IdentityToken = std::sync::Arc<dyn Fn() -> Option<String> + Send + Sync>;

type IdentityTransports = Box<dyn Fn(&str, IdentityToken) -> Option<Box<dyn Transport>> + Send + Sync>;
static IDENTITY_TRANSPORT: OnceLock<IdentityTransports> = OnceLock::new();

/// Register, once per process, how a host calls the same Backend as a user signed in through one of
/// the form's controls rather than as the application (spec 117 T66, an insight's `InsightIdentity`).
/// The factory is given a key naming the identity and its token: every call it carries must send
/// that token, read when the call is made, and must fail rather than go out without one. Returns
/// false if one was registered already.
pub fn set_identity_transport_factory(f: impl Fn(&str, IdentityToken) -> Option<Box<dyn Transport>> + Send + Sync + 'static) -> bool {
    IDENTITY_TRANSPORT.set(Box::new(f)).is_ok()
}

/// A transport whose every call is made as the user `token` reads, for the identity `key`. `None`
/// when no Backend is configured.
pub fn identity_transport(key: &str, token: IdentityToken) -> Option<Box<dyn Transport>> {
    IDENTITY_TRANSPORT.get().and_then(|f| f(key, token))
}

/// The Backends a host may call besides the application's own, each by the name its deployment gave it (spec 117 M15, a
/// Viewer's `InsightBackendConfig`). A key is the name as [`crate::insight_call::backend_key`] spells it.
pub trait NamedBackends: Send + Sync {
    /// Whether the deployment says where `key` is.
    fn configured(&self, key: &str) -> bool;
    /// A transport to `key`: as the application, with the token that Backend was configured with, or as the signed-in user
    /// `identity` (its key and token, as for [`identity_transport`]). `None` when it is not configured.
    fn transport(&self, key: &str, identity: Option<(&str, IdentityToken)>) -> Option<Box<dyn Transport>>;
}

static NAMED_BACKENDS: OnceLock<Box<dyn NamedBackends>> = OnceLock::new();

/// Register, once per process, the named Backends. Returns false if some were registered already.
pub fn set_named_backends(b: impl NamedBackends + 'static) -> bool {
    NAMED_BACKENDS.set(Box::new(b)).is_ok()
}

/// The named Backends of this process, when its host registered them.
pub fn named_backends() -> Option<&'static dyn NamedBackends> {
    NAMED_BACKENDS.get().map(|b| b.as_ref())
}

/// Where the application's MAIN form hears of the backend's version and warnings (WASM-014 T9), for every
/// interpreter of the process: the root form's, the child forms', the compiled binary's. Registered once by the
/// host that runs the main form; the events are `onBackendVersion` and `onBackendWarning`.
static MAIN_FORM_EVENTS: std::sync::Mutex<Option<(std::sync::mpsc::Sender<crate::FormEvent>, String)>> = std::sync::Mutex::new(None);

/// Register (or replace) where the main form named `form` is sent the backend events.
pub fn set_main_form_events(tx: std::sync::mpsc::Sender<crate::FormEvent>, form: &str) {
    if let Ok(mut g) = MAIN_FORM_EVENTS.lock() {
        *g = Some((tx, form.to_string()));
    }
}

fn send_to_main_form(event: &str, value: String) {
    if let Ok(g) = MAIN_FORM_EVENTS.lock() {
        if let Some((tx, form)) = g.as_ref() {
            let _ = tx.send(crate::FormEvent::new(form.clone(), event).with_value(value));
        }
    }
}

type EventSink = Box<dyn FnMut(RemoteEvent) + Send>;

/// The run's remote-call state.
#[derive(Default)]
pub struct RemoteState {
    /// What carries a `WEBSOCKET` call. `None` until a host installs one.
    pub(crate) transport: Option<Box<dyn Transport>>,
    /// How the last remote call failed, for `COBOL::"WS-LAST-ERROR"`.
    pub(crate) last_error: Option<CallError>,
    /// Warnings the backend attached to the last successful call.
    pub(crate) warnings: Vec<String>,
    /// The program whose reply carried the latest warning (set when `onBackendWarning` reaches this form).
    pub(crate) warning_program: String,
    /// The latest hello that was not ok, as `onBackendVersion` delivered it: state, message, update-to.
    pub(crate) version: Option<(String, String, String)>,
    /// The caller's claims, on the backend (`COBOL::"WS-CLAIM"`); read-only to
    /// the program.
    pub(crate) claims: HashMap<String, String>,
    /// The caller's roles, on the backend, as the server resolved them from its identity settings: the groups a
    /// Visual Insights column policy is checked against (`COBOL::"INSIGHT-SQL-PARSE"`, T19).
    pub(crate) roles: Vec<String>,
    /// Where a host wants to see progress and warnings of a pending call.
    pub(crate) events: Option<EventSink>,
    /// A host sets this to cancel the pending call (the interpreter's thread is
    /// blocked in it, so a button's own handler cannot).
    pub(crate) cancel: Arc<AtomicBool>,
    /// Present when this interpreter runs a program the backend exports.
    pub(crate) hooks: Option<BackendHooks>,
    pub(crate) app_failure: Option<AppFailure>,
    /// The program was ended because the caller asked it to cancel.
    pub(crate) cancelled: bool,
    /// The last call that failed with the backend perhaps having run it, and the
    /// key it carried: the same call made again right after reuses the key, so the
    /// backend answers from its store instead of running it twice (WASM-014 R10).
    pub(crate) retry: Option<(u64, String)>,
    /// Where the next remote call's progress is shown (`COBOL::"WS-SHOW-PROGRESS"`); spent when that call ends.
    pub(crate) show_progress: Option<ShowProgress>,
    /// The stream subscriptions this run holds (WASM-014 R14), by the transport's id; ended when the run ends.
    pub(crate) streams: Vec<u64>,
    /// What the streams said, in the order their events were queued; each is taken when its event is presented.
    pub(crate) stream_events: std::collections::VecDeque<StreamEvent>,
    /// The latest item each stream delivered, for `COBOL::"WS-STREAM-ITEM"`: json and whether it is the first after a re-subscription.
    pub(crate) stream_last: HashMap<u64, (String, bool)>,
    /// The subscription whose event is being handled now.
    pub(crate) stream_current: Option<(u64, String)>,
    /// The Visual Insights call being served (spec 117 T16b): the plan `INSIGHT-SQL-PARSE` made,
    /// the requests asked, and the rows the data programs handed back. Each parse starts it again.
    pub(crate) insight: Option<cobolt_insight::exec::Run>,
    /// The report INSIGHT-PRINT is printing in this call (spec 117 T83).
    pub(crate) print: Option<cobolt_insight::print::Called>,
    /// A subscription that was re-made after a lost connection and has not delivered its first item yet.
    pub(crate) stream_restarted: Vec<u64>,
}

/// One thing a stream said, waiting to be presented as `onStreamItem` or `onStreamEnd`.
#[derive(Debug, Clone)]
pub(crate) struct StreamEvent {
    pub sub: u64,
    /// `Some(reason)` for the end of the stream.
    pub end: Option<String>,
    pub json: String,
    pub restart: bool,
}

impl Drop for RemoteState {
    /// Subscriptions belong to the run: when it ends (the form closes) the backend stops the programs and keeps nothing for them.
    fn drop(&mut self) {
        if let Some(t) = self.transport.as_mut() {
            for id in self.streams.drain(..) {
                t.unsubscribe(id);
            }
        }
    }
}

/// The controls a call's progress is shown in (WASM-014 R13, D-Progress): a progress bar, a label for its message, and a button that cancels.
#[derive(Debug, Clone, Default)]
pub(crate) struct ShowProgress {
    pub progress: String,
    pub label: String,
    pub cancel: String,
}

/// A cancel button a form declared, by form and control: while the interpreter's thread is blocked in the call, the host that paints the
/// form sees the click and answers it (no handler can run).
static CANCEL_CONTROLS: std::sync::Mutex<Vec<(String, String, Arc<AtomicBool>)>> = std::sync::Mutex::new(Vec::new());

/// A host tells the runtime that `event` was raised on `control` of `form`: a click on a declared cancel control asks the pending call to
/// cancel. Answers whether the click was one. Cheap when nothing is declared (the common case).
pub fn cancel_control_clicked(form: &str, control: &str, event: &str) -> bool {
    if !event.eq_ignore_ascii_case("onClick") {
        return false;
    }
    let Ok(g) = CANCEL_CONTROLS.lock() else { return false };
    for (f, c, flag) in g.iter() {
        if f.eq_ignore_ascii_case(form) && c.eq_ignore_ascii_case(control) {
            flag.store(true, Ordering::SeqCst);
            return true;
        }
    }
    false
}

/// Feeds a transport's reports to the host and to the interpreter's own state.
struct Observer<'a> {
    /// The program being called (empty for a file transfer).
    program: &'a str,
    /// Where progress is shown while the call is pending: the form's state channel and the declared controls.
    shown: Option<(std::sync::mpsc::Sender<crate::StateUpdate>, ShowProgress)>,
    /// The last progress the call reported, to leave in the controls' own state when it ends.
    last: Option<(u8, String)>,
    events: &'a mut Option<EventSink>,
    warnings: &'a mut Vec<String>,
    cancel: &'a Arc<AtomicBool>,
}

impl CallObserver for Observer<'_> {
    fn progress(&mut self, percent: u8, message: &str) {
        self.last = Some((percent, message.to_string()));
        if let Some((tx, s)) = &self.shown {
            if !s.progress.is_empty() {
                let _ = tx.send(crate::StateUpdate::new(s.progress.clone(), "Value".to_string(), percent.to_string()));
            }
            if !s.label.is_empty() {
                let _ = tx.send(crate::StateUpdate::new(s.label.clone(), "Caption".to_string(), message.to_string()));
            }
        }
        if let Some(f) = self.events.as_mut() {
            f(RemoteEvent::Progress { percent, message: message.to_string() });
        }
    }

    fn warning(&mut self, message: &str) {
        self.warnings.push(message.to_string());
        if let Some(f) = self.events.as_mut() {
            f(RemoteEvent::Warning { program: self.program.to_string(), message: message.to_string() });
        }
        send_to_main_form("onBackendWarning", format!("{}\t{}", self.program, message));
    }

    fn backend_version(&mut self, state: &str, message: &str, update_to: &str) {
        if let Some(f) = self.events.as_mut() {
            f(RemoteEvent::Version { state: state.to_string(), message: message.to_string(), update_to: update_to.to_string() });
        }
        send_to_main_form("onBackendVersion", format!("{state}\t{message}\t{update_to}"));
    }

    fn cancel_requested(&mut self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
}

/// A fingerprint of a request, to recognise the same call made again.
fn fingerprint(r: &CallRequest) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    r.program.hash(&mut h);
    for a in &r.args {
        (a.mode == ArgMode::Reference).hash(&mut h);
        a.json.hash(&mut h);
    }
    r.wants_returning.hash(&mut h);
    h.finish()
}

/// A fresh idempotency key: 128 random bits from the standard library's randomly seeded hasher.
fn fresh_key() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::with_capacity(32);
    for salt in 0u64..2 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(salt);
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

impl Interpreter {
    /// Ask the process-wide factory for a transport if this run has none.
    fn ensure_transport(&mut self) {
        if self.remote.transport.is_none() {
            if let Some(f) = DEFAULT_TRANSPORT.get() {
                self.remote.transport = f();
            }
        }
    }

    /// Make this interpreter the run of an exported program (the backend does
    /// this for each call).
    pub fn set_backend_hooks(&mut self, hooks: BackendHooks) {
        self.remote.hooks = Some(hooks);
    }

    /// Give this run a Visual Insights run already made: a developer's look at one data program
    /// (`cobolt_insight::exec::Run::sample`), which no `INSIGHT-SQL-PARSE` begins.
    pub fn set_insight_run(&mut self, run: cobolt_insight::exec::Run) {
        self.remote.insight = Some(run);
    }

    /// The Visual Insights run this program drove, with the rows its data programs handed back.
    pub fn take_insight_run(&mut self) -> Option<cobolt_insight::exec::Run> {
        self.remote.insight.take()
    }

    /// The failure the program reported with `WS-FAIL`, if it did.
    pub fn take_app_failure(&mut self) -> Option<AppFailure> {
        self.remote.app_failure.take()
    }

    /// Was the program ended because the caller asked it to cancel?
    pub fn remote_cancelled(&self) -> bool {
        self.remote.cancelled
    }

    /// Where progress and warnings of a pending remote call are reported.
    pub fn set_remote_events(&mut self, sink: Box<dyn FnMut(RemoteEvent) + Send>) {
        self.remote.events = Some(sink);
    }

    /// Setting this flag cancels the remote call that is pending.
    pub fn remote_cancel_handle(&self) -> Arc<AtomicBool> {
        self.remote.cancel.clone()
    }

    /// Install what carries `CALL … WITH WEBSOCKET LINKAGE` for this run: the
    /// real WebSocket client, a loopback double in a test.
    pub fn set_remote_transport(&mut self, transport: Box<dyn Transport>) {
        self.remote.transport = Some(transport);
    }

    /// Is a transport installed?
    pub fn has_remote_transport(&self) -> bool {
        self.remote.transport.is_some()
    }

    /// How the last remote call failed, if it did.
    pub fn remote_last_error(&self) -> Option<&CallError> {
        self.remote.last_error.as_ref()
    }

    /// Warnings the backend attached to the last remote call.
    pub fn remote_warnings(&self) -> &[String] {
        &self.remote.warnings
    }

    /// Give the program the caller's claims (the backend does this per call).
    pub fn set_remote_claims(&mut self, claims: HashMap<String, String>) {
        self.remote.claims = claims;
    }

    /// Give the program the caller's roles as the server resolved them (the backend does this per call).
    pub fn set_remote_roles(&mut self, roles: Vec<String>) {
        self.remote.roles = roles;
    }

    // ── groups as JSON, for a host that is not a CALL statement ─────────────────

    /// The layout and the current value of the data item `name` (declared in
    /// this program or one containing it), as the mapping sees them. The
    /// backend uses this to read what an exported program left in its
    /// parameters; the golden-vector runner uses it to compare states.
    pub fn read_group(&mut self, name: &str) -> Result<(Item, Node), CallError> {
        let expr = Expr::Identifier(name.to_string(), Span::new(0, 0, 0, 0));
        let b = self.bind_group(&expr, Span::new(0, 0, 0, 0))?;
        Ok((b.item, b.node))
    }

    /// The JSON text of the data item `name` (WASM-005 R5).
    pub fn group_to_json(&mut self, name: &str) -> Result<String, CallError> {
        let (item, node) = self.read_group(name)?;
        mapping::encode(&item, &node).map_err(|e| CallError::validation(e.to_string(), e.path))
    }

    /// Read `json` into the data item `name`, by name (WASM-005 R6). Either the
    /// whole text is accepted and the changed leaves are written, or the item is
    /// left exactly as it was and the error names the member.
    pub fn group_from_json(&mut self, name: &str, json: &str) -> Result<(), CallError> {
        let expr = Expr::Identifier(name.to_string(), Span::new(0, 0, 0, 0));
        let b = self.bind_group(&expr, Span::new(0, 0, 0, 0))?;
        let new = mapping::decode(&b.item, &b.node, json, DEFAULT_MAX_BYTES)
            .map_err(|e| CallError::validation(e.to_string(), e.path))?;
        self.write_group(&b, &new);
        Ok(())
    }

    /// Write one elementary leaf of the data item `name` from its stored text,
    /// where `path` is the dotted path the vectors use (`REC.LINES(2).QTY`).
    /// Test and tooling support: it is the inverse of what [`Self::read_group`]
    /// dumps.
    pub fn set_group_leaf(&mut self, name: &str, path: &str, text: &str) -> Result<(), CallError> {
        let (item, mut node) = self.read_group(name)?;
        cobolt_wire::node::set_by_path(&item, &mut node, path, text).map_err(|m| CallError::validation(m, path.to_string()))?;
        let expr = Expr::Identifier(name.to_string(), Span::new(0, 0, 0, 0));
        let b = self.bind_group(&expr, Span::new(0, 0, 0, 0))?;
        self.write_group(&b, &node);
        Ok(())
    }

    // ── the statement ────────────────────────────────────────────────────────

    pub(super) fn exec_remote_call(
        &mut self,
        program: &Expr,
        using: &[CallArg],
        returning: Option<&Expr>,
        on_exception: &[Stmt],
        not_on_exception: &[Stmt],
        span: Span,
    ) -> Result<(), RuntimeError> {
        let name = self.eval_expr(program, span)?.as_display_string().trim().to_ascii_uppercase();

        let outcome = self.remote_round_trip(&name, using, returning, span);
        // The second way to read the failure (Q7): `RETURN-CODE` holds the
        // same numeric code `WS-LAST-ERROR` reports, 0 after a success. Only
        // the code — the class and the message are the built-in's.
        let code = outcome.as_ref().err().map_or(0, |e| e.code as i64);
        self.env.set("RETURN-CODE", CobolValue::from_i64(code));
        match outcome {
            Ok(()) => {
                self.remote.last_error = None;
                if !not_on_exception.is_empty() {
                    self.exec_stmts(not_on_exception)?;
                }
                Ok(())
            }
            Err(err) => {
                tracing::warn!(target: "remote", "CALL \"{name}\" WITH WEBSOCKET LINKAGE failed: {err}");
                self.remote.last_error = Some(err.clone());
                if on_exception.is_empty() {
                    // Without ON EXCEPTION a failed call is a run-time error: a
                    // statement that silently did nothing would let the program
                    // carry on with data it never received.
                    return Err(RuntimeError::General {
                        message: format!("CALL \"{name}\" WITH WEBSOCKET LINKAGE failed: {err}"),
                    });
                }
                self.exec_stmts(on_exception)
            }
        }
    }

    /// Read the groups, call, decode and write back.
    fn remote_round_trip(
        &mut self,
        name: &str,
        using: &[CallArg],
        returning: Option<&Expr>,
        span: Span,
    ) -> Result<(), CallError> {
        // 1. The groups out of the environment, as JSON.
        let mut bound: Vec<Bound> = Vec::with_capacity(using.len());
        let mut request = CallRequest { program: name.to_string(), ..CallRequest::default() };
        for arg in using {
            let (expr, mode) = match arg {
                CallArg::ByReference(e) => (e, ArgMode::Reference),
                CallArg::ByValue(e) | CallArg::ByContent(e) => (e, ArgMode::Value),
            };
            let b = self.bind_group(expr, span)?;
            let json = mapping::encode(&b.item, &b.node).map_err(|e| CallError::validation(e.to_string(), e.path.clone()))?;
            request.args.push(ArgPayload { mode, json });
            bound.push(b);
        }
        let ret = match returning {
            Some(e) => {
                request.wants_returning = true;
                Some(self.bind_group(e, span)?)
            }
            None => None,
        };

        // 2. The call.
        let reply = self.send_request(&mut request)?;

        // 3. Decode everything first. Nothing is written until all of it fits.
        let mut staged: Vec<(usize, Node)> = Vec::new();
        for (i, (b, a)) in bound.iter().zip(request.args.iter()).enumerate() {
            if a.mode != ArgMode::Reference {
                continue;
            }
            if let Some(Some(json)) = reply.args.get(i) {
                let new = mapping::decode(&b.item, &b.node, json, DEFAULT_MAX_BYTES)
                    .map_err(|e| bad_reply(&format!("the answer for argument {} does not fit its group: {e}", i + 1), &e.path))?;
                staged.push((i, new));
            }
        }
        let mut staged_ret: Option<Node> = None;
        if let (Some(b), Some(json)) = (&ret, &reply.returning) {
            let new = mapping::decode(&b.item, &b.node, json, DEFAULT_MAX_BYTES)
                .map_err(|e| bad_reply(&format!("the RETURNING answer does not fit its group: {e}"), &e.path))?;
            staged_ret = Some(new);
        }

        // 4. Write.
        for (i, new) in staged {
            let b = &bound[i];
            self.write_group(b, &new);
        }
        if let (Some(b), Some(new)) = (&ret, staged_ret) {
            self.write_group(b, &new);
        }
        Ok(())
    }

    /// Send one request over the run's transport and answer its reply — the one
    /// door to the transport, which the `CALL` statement and a bound grid's reads
    /// and saves (WASM-005 R13, `remote_binding`) both go through.
    ///
    /// The same call made again right after one the backend may have run carries
    /// the same idempotency key, so the backend answers from its store (WASM-014
    /// R10); any other call gets a key of its own. The reply's warnings join the
    /// run's.
    pub(super) fn send_request(&mut self, request: &mut CallRequest) -> Result<CallReply, CallError> {
        self.ensure_transport();
        let fp = fingerprint(request);
        let key = match self.remote.retry.take() {
            Some((f, k)) if f == fp => k,
            _ => fresh_key(),
        };
        request.idempotency_key = Some(key.clone());
        self.remote.cancel.store(false, Ordering::SeqCst);
        self.remote.warnings.clear();
        // The declaration of `WS-SHOW-PROGRESS` is for this call alone, whether it succeeds or fails.
        let declared = self.remote.show_progress.take();
        if let Some(d) = &declared {
            for (what, name) in [("progress control", &d.progress), ("label control", &d.label), ("cancel control", &d.cancel)] {
                if !name.is_empty() && !self.objects.contains(name) {
                    return Err(CallError::validation(format!("COBOL::\"WS-SHOW-PROGRESS\": the {what} {name} is not a control of this form"), name.clone()));
                }
            }
        }
        let shown = declared.as_ref().and_then(|d| self.state_tx.clone().map(|tx| (tx, d.clone())));
        let cancel_key = declared.as_ref().filter(|d| !d.cancel.is_empty()).map(|d| (self.self_form_object.clone().unwrap_or_default(), d.cancel.clone()));
        let RemoteState { transport, events, warnings, cancel, .. } = &mut self.remote;
        let Some(transport) = transport.as_mut() else {
            return Err(CallError::transport(
                codes::NOT_CONFIGURED,
                "no backend is configured for this run (the host installs one when the project names a backend)",
            )
            .may_have_run(false));
        };
        let program = request.program.clone();
        if let Some((form, ctrl)) = &cancel_key {
            if let Ok(mut g) = CANCEL_CONTROLS.lock() {
                g.push((form.clone(), ctrl.clone(), cancel.clone()));
            }
        }
        let mut observer = Observer { program: &program, shown, last: None, events, warnings, cancel };
        let outcome = transport.call_observed(request, &mut observer);
        let last = observer.last.take();
        // The declaration is spent: the cancel control is no longer listened to, and the controls keep what the call last showed.
        if let Some((form, ctrl)) = &cancel_key {
            if let Ok(mut g) = CANCEL_CONTROLS.lock() {
                g.retain(|(f, c, flag)| !(f == form && c == ctrl && Arc::ptr_eq(flag, &self.remote.cancel)));
            }
        }
        if let (Some(d), Some((percent, message))) = (&declared, last) {
            if !d.progress.is_empty() {
                self.objects.set_property(&d.progress, "Value", percent.to_string());
            }
            if !d.label.is_empty() {
                self.objects.set_property(&d.label, "Caption", message);
            }
        }
        let reply = match outcome {
            Ok(r) => r,
            Err(e) => {
                if e.class == ErrorClass::Transport && e.may_have_run != Some(false) {
                    self.remote.retry = Some((fp, key));
                }
                return Err(e);
            }
        };
        for w in &reply.warnings {
            if !self.remote.warnings.contains(w) {
                self.remote.warnings.push(w.clone());
            }
        }
        Ok(reply)
    }

    // ── an argument: declaration, layout, value ──────────────────────────────

    fn bind_group(&mut self, expr: &Expr, _span: Span) -> Result<Bound, CallError> {
        let (leaf, quals): (String, Vec<String>) = match expr {
            Expr::Identifier(n, _) => (n.clone(), Vec::new()),
            Expr::Qualified { name, of, .. } => (name.clone(), collect_quals(of)),
            _ => {
                return Err(CallError::validation(
                    "an argument of a WEBSOCKET call must be a data item, written as its name (no subscript, reference modification, literal or expression)",
                    String::new(),
                ))
            }
        };
        let key = self.env.resolve_name(&leaf, &quals);
        let Some(sym) = self.env.symbol(&key).cloned() else {
            return Err(CallError::validation(format!("{leaf} is not a declared data item"), leaf));
        };
        let origin = sym.origin.clone();
        let Some(decl) = find_decl(&self.program, &origin, &sym.quals, &leaf) else {
            return Err(CallError::validation(
                format!("the declaration of {leaf} was not found in the program that declares it"),
                leaf,
            ));
        };
        let decl = decl.clone();
        let item = layout::from_decl(&decl).map_err(|e| CallError::validation(e.to_string(), e.path.clone()))?;
        let mut anc: Vec<String> = sym.quals.clone();
        let mut subs: Vec<i64> = Vec::new();
        let node = read_node(&self.env, &decl, &item, &mut anc, &mut subs)
            .map_err(|(p, m)| CallError::validation(m, p))?;
        Ok(Bound { decl, item, node, quals: sym.quals })
    }

    fn write_group(&mut self, b: &Bound, new: &Node) {
        let mut anc: Vec<String> = b.quals.clone();
        let mut subs: Vec<i64> = Vec::new();
        write_node(&mut self.env, &b.decl, &b.item, &b.node, new, &mut anc, &mut subs);
    }

    // ── the built-ins ────────────────────────────────────────────────────────

    /// `COBOL::"WS-LAST-ERROR"( class code message [detail] )`.
    pub(super) fn builtin_ws_last_error(&mut self, using: &[CallArg]) {
        let (class, code, message, detail) = match &self.remote.last_error {
            Some(e) => (e.class.word().to_string(), e.code as i64, e.message.clone(), e.detail.clone().unwrap_or_default()),
            None => (String::new(), 0, String::new(), String::new()),
        };
        if let Some(a) = using.first() {
            let n = self.expr_to_name(call_arg_expr(a));
            self.env.set_str(&n, &class);
        }
        if let Some(a) = using.get(1) {
            let n = self.expr_to_name(call_arg_expr(a));
            self.env.set(&n, CobolValue::from_i64(code));
        }
        if let Some(a) = using.get(2) {
            let n = self.expr_to_name(call_arg_expr(a));
            self.env.set_str(&n, &message);
        }
        if let Some(a) = using.get(3) {
            let n = self.expr_to_name(call_arg_expr(a));
            self.env.set_str(&n, &detail);
        }
    }

    /// `COBOL::"WS-CLAIM"( name value )`: a claim of the caller's validated
    /// token, spaces when it has none. Read-only; there is no way to set one.
    pub(super) fn builtin_ws_claim(&mut self, using: &[CallArg], span: Span) -> Result<(), RuntimeError> {
        if using.len() < 2 {
            return Ok(());
        }
        let wanted = self.eval_call_arg(&using[0], span)?.as_display_string().trim().to_string();
        let value = self.remote.claims.get(&wanted).cloned().unwrap_or_default();
        let n = self.expr_to_name(call_arg_expr(&using[1]));
        self.env.set_str(&n, &value);
        Ok(())
    }

    /// `COBOL::"INSIGHT-SQL-PARSE"( query root max-rows groups-claims status message statement )`
    /// (spec 117 §7.4, T13, T39b): the statement of the visual the `INSIGHT-QUERY` group names,
    /// built from the version's frozen query and the filters the page sent, checked, and given the
    /// caller's policies, by `cobolt_insight::service::answer`, which the WebAssembly runner calls
    /// too. A Backend program's only; the claims are the caller's.
    pub(super) fn builtin_insight_sql_parse(&mut self, using: &[CallArg], span: Span) -> Result<(), RuntimeError> {
        self.in_backend("INSIGHT-SQL-PARSE")?;
        if using.len() < 7 {
            return Err(RuntimeError::General {
                message: "COBOL::\"INSIGHT-SQL-PARSE\" needs a query, a root, a row cap, the groups claims, a status, a message and a statement".into(),
            });
        }
        let record = self.eval_call_arg(&using[0], span)?.as_display_string().into_bytes();
        // A relative root (the generated service's `.`) is the Backend's folder, as every file it opens (spec 117 P5).
        let root = super::anchor_relative_path(self.eval_call_arg(&using[1], span)?.as_display_string().trim());
        let max_rows = self.eval_call_arg(&using[2], span)?.as_f64().max(0.0) as u64;
        let groups = self.eval_call_arg(&using[3], span)?.as_display_string().trim().to_string();
        let claims = self.remote.claims.clone();
        let claim = move |name: &str| claims.get(name).cloned().unwrap_or_default();
        // Without hooks there is no server to say it is a development run: published versions only.
        let drafts = if self.remote.hooks.as_ref().is_some_and(|h| h.drafts) { cobolt_insight::service::Drafts::Served } else { cobolt_insight::service::Drafts::Refused };
        let refreshes = if self.remote.hooks.as_ref().is_some_and(|h| h.refreshes) { cobolt_insight::service::Refreshes::Allowed } else { cobolt_insight::service::Refreshes::Refused };
        let (a, run) = cobolt_insight::service::answer_run_with(std::path::Path::new(&root), &record, &claim, &self.remote.roles, &groups, max_rows, drafts, refreshes);
        self.remote.insight = run;
        if let Some(run) = self.remote.insight.as_mut() {
            run.reach(self.remote.hooks.as_ref().filter(|h| h.refreshes || run.asks_a_model()).and_then(|h| h.outside.clone()));
        }
        // A refusal is audited by the runtime, so no service, generated or written by hand, can leave it out.
        if let (Some(note), Some(report)) = (a.refused, self.remote.hooks.as_ref().and_then(|h| h.refused.as_ref())) {
            report(a.status.parse().unwrap_or(90), note, &a.about);
        }
        for (arg, value) in [(&using[4], a.status), (&using[5], a.message.as_str()), (&using[6], a.statement.as_str())] {
            let n = self.expr_to_name(call_arg_expr(arg));
            self.env.set_str(&n, value);
        }
        Ok(())
    }

    /// The call's Visual Insights run, or the error a built-in used before a statement to run.
    fn insight_run(&mut self, what: &str) -> Result<&mut cobolt_insight::exec::Run, RuntimeError> {
        self.in_backend(what)?;
        self.remote.insight.as_mut().ok_or_else(|| RuntimeError::General {
            message: format!("COBOL::\"{what}\" follows a COBOL::\"INSIGHT-SQL-PARSE\" that answered 00 in the same call"),
        })
    }

    /// `COBOL::"INSIGHT-NEXT-REQUEST"( request out, handle out )` (spec 117 T16b): the next data
    /// program's `INSIGHT-REQUEST`, and the handle its rows go to; handle 0 (and the request
    /// blank) when every source has been asked. `IR-USER` is the caller's `sub` claim.
    pub(super) fn builtin_insight_next_request(&mut self, using: &[CallArg], _span: Span) -> Result<(), RuntimeError> {
        if using.len() < 2 {
            return Err(RuntimeError::General { message: "COBOL::\"INSIGHT-NEXT-REQUEST\" needs a request and a handle".into() });
        }
        let user = self.remote.claims.get("sub").cloned().unwrap_or_default();
        let next = self.insight_run("INSIGHT-NEXT-REQUEST")?.next_request(&user);
        let (handle, record) = next.unwrap_or((0, Vec::new()));
        let request = self.expr_to_name(call_arg_expr(&using[0]));
        self.env.set_str(&request, &String::from_utf8_lossy(&record));
        let h = self.expr_to_name(call_arg_expr(&using[1]));
        self.env.set_str(&h, &handle.to_string());
        Ok(())
    }

    /// `COBOL::"INSIGHT-ROW"( handle in, row in, status out )` (spec 117 T16b): one row of a data
    /// program, its values in its request's field order separated by `X"09"`. Status `00`, or
    /// `90` for an unknown handle or too many rows, whose reason `INSIGHT-ANSWER` then answers.
    pub(super) fn builtin_insight_row(&mut self, using: &[CallArg], span: Span) -> Result<(), RuntimeError> {
        if using.len() < 3 {
            return Err(RuntimeError::General { message: "COBOL::\"INSIGHT-ROW\" needs a handle, a row and a status".into() });
        }
        let handle = self.eval_call_arg(&using[0], span)?.as_f64().max(0.0) as usize;
        let row = self.eval_call_arg(&using[1], span)?.as_display_string();
        let outcome = self.insight_run("INSIGHT-ROW")?.add_row(handle, &row);
        let status = self.expr_to_name(call_arg_expr(&using[2]));
        // A refused row does not end the call: the data program sees 90 and stops, and
        // INSIGHT-ANSWER answers 90 with the reason.
        self.env.set_str(&status, if outcome.is_ok() { "00" } else { "90" });
        Ok(())
    }

    /// `COBOL::"INSIGHT-FETCH"( request file status message )` (spec 117 T70): what a service answers, kept in `file` as
    /// long as the request says. Status `00`, or `90` with the reason, which never holds a key.
    pub(super) fn builtin_insight_fetch(&mut self, using: &[CallArg], span: Span) -> Result<(), RuntimeError> {
        if using.len() < 4 {
            return Err(RuntimeError::General { message: "COBOL::\"INSIGHT-FETCH\" needs a request, a file, a status and a message".into() });
        }
        let request = self.eval_call_arg(&using[0], span)?.as_display_string();
        let file = self.eval_call_arg(&using[1], span)?.as_display_string();
        let fetch = self.remote.hooks.as_ref().and_then(|h| h.fetcher);
        let outcome = cobolt_insight::files::fetch_operands(&request, &file, fetch, super::anchor_relative_path);
        let status = self.expr_to_name(call_arg_expr(&using[2]));
        self.env.set_str(&status, if outcome.is_ok() { "00" } else { "90" });
        let message = self.expr_to_name(call_arg_expr(&using[3]));
        self.env.set_str(&message, &outcome.err().unwrap_or_default());
        Ok(())
    }

    /// `COBOL::"INSIGHT-PRINT-OPEN"( insight page format request root query status message )` (spec 117 T83): the report to
    /// print, and the `INSIGHT-QUERY` that asks its first rows. Status `00` ask INSIGHT-SERVICE, `10` it needs no rows,
    /// `90` refused with the reason.
    pub(super) fn builtin_insight_print_open(&mut self, using: &[CallArg], span: Span) -> Result<(), RuntimeError> {
        self.in_backend("INSIGHT-PRINT-OPEN")?;
        if using.len() < 8 {
            return Err(RuntimeError::General {
                message: "COBOL::\"INSIGHT-PRINT-OPEN\" needs an insight, a page, a format, a request, a root, a query, a status and a message".into(),
            });
        }
        let mut text = Vec::with_capacity(5);
        for a in &using[..5] {
            text.push(self.eval_call_arg(a, span)?.as_display_string());
        }
        let drafts = if self.remote.hooks.as_ref().is_some_and(|h| h.drafts) { cobolt_insight::service::Drafts::Served } else { cobolt_insight::service::Drafts::Refused };
        let (job, step) = cobolt_insight::print::open(&text[0], &text[1], &text[2], text[3].as_bytes(), &text[4], drafts, &crate::test_pins::now().format("%Y-%m-%dT%H:%M:%S").to_string(), super::anchor_relative_path);
        self.remote.print = job;
        self.print_step(step, &using[5..8]);
        Ok(())
    }

    /// `COBOL::"INSIGHT-PRINT-ROWS"( ia-status ia-message ia-json query status message )`: the answer of INSIGHT-SERVICE
    /// taken into the report, and the next query. Status `00` ask again, `10` every row is here, `90` with the reason.
    pub(super) fn builtin_insight_print_rows(&mut self, using: &[CallArg], span: Span) -> Result<(), RuntimeError> {
        self.in_backend("INSIGHT-PRINT-ROWS")?;
        if using.len() < 6 {
            return Err(RuntimeError::General { message: "COBOL::\"INSIGHT-PRINT-ROWS\" needs an answer's status, message and JSON, a query, a status and a message".into() });
        }
        let mut text = Vec::with_capacity(3);
        for a in &using[..3] {
            text.push(self.eval_call_arg(a, span)?.as_display_string());
        }
        let step = self.print_job("INSIGHT-PRINT-ROWS")?.rows(&text[0], &text[1], &text[2]);
        self.print_step(step, &using[3..6]);
        Ok(())
    }

    /// `COBOL::"INSIGHT-PRINT-WRITE"( status message sheets files path )`: the report's files, written with the host's
    /// writer. Status `00`, `20` a split had no rows, `90` with the reason.
    pub(super) fn builtin_insight_print_write(&mut self, using: &[CallArg], _span: Span) -> Result<(), RuntimeError> {
        self.in_backend("INSIGHT-PRINT-WRITE")?;
        if using.len() < 5 {
            return Err(RuntimeError::General { message: "COBOL::\"INSIGHT-PRINT-WRITE\" needs a status, a message, the sheets, the files and a path".into() });
        }
        let by = self.remote.hooks.as_ref().and_then(|h| h.write_pages);
        let user = self.remote.claims.get("sub").cloned().unwrap_or_default();
        let done = self.print_job("INSIGHT-PRINT-WRITE")?.write(by, &user);
        self.remote.print = None;
        self.report_print(&done.audit);
        for (arg, value) in using.iter().zip([done.status.to_string(), done.message, done.sheets.to_string(), done.files.to_string(), done.path]) {
            let n = self.expr_to_name(call_arg_expr(arg));
            self.env.set_str(&n, &value);
        }
        Ok(())
    }

    /// The report an INSIGHT-PRINT-OPEN of this call began, or the error of a built-in used before one.
    fn print_job(&mut self, what: &str) -> Result<&mut cobolt_insight::print::Called, RuntimeError> {
        self.remote.print.as_mut().ok_or_else(|| RuntimeError::General { message: format!("COBOL::\"{what}\" follows a COBOL::\"INSIGHT-PRINT-OPEN\" that was not refused in the same call") })
    }

    /// Puts a step's query, status and message into their receivers.
    fn print_step(&mut self, step: cobolt_insight::print::Step, using: &[CallArg]) {
        self.report_print(&step.audit);
        for (arg, value) in using.iter().zip([String::from_utf8_lossy(&step.query).into_owned(), step.status.to_string(), step.message]) {
            let n = self.expr_to_name(call_arg_expr(arg));
            self.env.set_str(&n, &value);
        }
    }

    /// A report printed or refused is audited by the runtime, as a refused query is.
    fn report_print(&self, audit: &cobolt_insight::print::Audit) {
        if let (Some((code, note, about)), Some(report)) = (audit, self.remote.hooks.as_ref().and_then(|h| h.refused.as_ref())) {
            report(*code, note, about);
        }
    }

    /// `COBOL::"INSIGHT-FILE-ROWS"( handle path format table header columns status message )` (spec 117 T69): the rows of
    /// a table of a JSON file, an Excel workbook or a Parquet file, read natively into the data program's batch. Status `00`, or `90`
    /// with the reason. A relative path is the Backend's folder's, as every file it opens.
    pub(super) fn builtin_insight_file_rows(&mut self, using: &[CallArg], span: Span) -> Result<(), RuntimeError> {
        if using.len() < 8 {
            return Err(RuntimeError::General {
                message: "COBOL::\"INSIGHT-FILE-ROWS\" needs a handle, a path, a format, a table, whether it has a header, the columns, a status and a message".into(),
            });
        }
        let handle = self.eval_call_arg(&using[0], span)?.as_f64().max(0.0) as usize;
        let mut text = Vec::with_capacity(5);
        for a in &using[1..6] {
            text.push(self.eval_call_arg(a, span)?.as_display_string());
        }
        let path = super::anchor_relative_path(text[0].trim());
        let read = self.remote.hooks.as_ref().and_then(|h| h.files_reader);
        let run = self.insight_run("INSIGHT-FILE-ROWS")?;
        let outcome = cobolt_insight::files::FileAsk::of_operands(path.into(), &text[1], &text[2], &text[3], &text[4]).and_then(|ask| run.add_file(handle, &ask, read));
        let status = self.expr_to_name(call_arg_expr(&using[6]));
        self.env.set_str(&status, if outcome.is_ok() { "00" } else { "90" });
        let message = self.expr_to_name(call_arg_expr(&using[7]));
        self.env.set_str(&message, &outcome.err().unwrap_or_default());
        Ok(())
    }

    /// `COBOL::"INSIGHT-ANSWER"( status out, message out, json out, json-length out )` (spec 117
    /// T16b): the rows of every data program combined (joined, filtered, grouped, sorted,
    /// limited) into the answer, as JSON that fits `json`. Status `00`; `10` when whole rows were
    /// left out to fit (the message says so); `90` with the reason.
    pub(super) fn builtin_insight_answer(&mut self, using: &[CallArg], _span: Span) -> Result<(), RuntimeError> {
        if using.len() < 4 {
            return Err(RuntimeError::General { message: "COBOL::\"INSIGHT-ANSWER\" needs a status, a message, the JSON and its length".into() });
        }
        let json_name = self.expr_to_name(call_arg_expr(&using[2]));
        let cap = self.env.stored_width(&json_name);
        let outcome = self.insight_run("INSIGHT-ANSWER")?.answer(cap);
        let (status, message, json) = match outcome {
            Ok((json, false)) => ("00", String::new(), json),
            Ok((json, true)) => ("10", format!("Rows were left out to fit the answer's {cap} bytes. Filter or aggregate the query."), json),
            Err(message) => ("90", message, String::new()),
        };
        let len = json.len();
        for (arg, value) in [(&using[0], status.to_string()), (&using[1], message), (&using[2], json), (&using[3], len.to_string())] {
            let n = self.expr_to_name(call_arg_expr(arg));
            self.env.set_str(&n, &value);
        }
        Ok(())
    }

    // ── the backend's side of the contract (WASM-014) ────────────────────────

    fn in_backend(&self, what: &str) -> Result<(), RuntimeError> {
        if self.remote.hooks.is_some() {
            Ok(())
        } else {
            Err(RuntimeError::General { message: cobolt_wire::verbs::not_serving(what) })
        }
    }

    /// `COBOL::"WS-FAIL"( code message [detail] )`: end the call with the
    /// program's own failure. The code is 1 to 7999; the parameters the program
    /// changed are not sent back.
    pub(super) fn builtin_ws_fail(&mut self, using: &[CallArg], span: Span) -> Result<(), RuntimeError> {
        self.in_backend("WS-FAIL")?;
        if using.len() < 2 {
            return Err(RuntimeError::General { message: "COBOL::\"WS-FAIL\" needs a code and a message".into() });
        }
        let code = cobolt_wire::verbs::fail_code(self.eval_call_arg(&using[0], span)?.as_f64()).map_err(|message| RuntimeError::General { message })?;
        let message = cobolt_wire::verbs::fail_message(&self.eval_call_arg(&using[1], span)?.as_display_string());
        let detail = match using.get(2) {
            Some(a) => cobolt_wire::verbs::fail_detail(&self.eval_call_arg(a, span)?.as_display_string()),
            None => None,
        };
        self.remote.app_failure = Some(AppFailure { code, message, detail });
        Err(RuntimeError::StopRun)
    }

    /// `COBOL::"AUTH-OP"( operation request result )`: one identity operation of
    /// a generated `AUTH-*` program (WASM-009 D4). The request group goes to the
    /// identity service as JSON and its answer is read back into the result group.
    /// Only the backend's `/auth/*` routes set the hook; everywhere else this is
    /// [`AUTH_OP_OUTSIDE_BACKEND`].
    pub(super) fn builtin_auth_op(&mut self, using: &[CallArg], span: Span) -> Result<(), RuntimeError> {
        let Some(hooks) = &self.remote.hooks else {
            return Err(RuntimeError::General { message: AUTH_OP_OUTSIDE_BACKEND.into() });
        };
        let Some(identity) = hooks.identity.clone() else {
            return Err(RuntimeError::General {
                message: format!("{AUTH_OP_OUTSIDE_BACKEND}, through its /auth routes: this call did not come through them (or backend.toml has no [identity])"),
            });
        };
        if using.len() < 3 {
            return Err(RuntimeError::General { message: "COBOL::\"AUTH-OP\" needs an operation, a request group and a result group".into() });
        }
        let op = self.eval_call_arg(&using[0], span)?.as_display_string().trim().to_string();
        let request = self.expr_to_name(call_arg_expr(&using[1]));
        let result = self.expr_to_name(call_arg_expr(&using[2]));
        let json = self.group_to_json(&request).map_err(|e| RuntimeError::General { message: format!("COBOL::\"AUTH-OP\": {e}") })?;
        let answer = identity.run(&op, &json).map_err(|e| RuntimeError::General { message: format!("COBOL::\"AUTH-OP\" {op}: {}", e.message) })?;
        self.group_from_json(&result, &answer).map_err(|e| RuntimeError::General { message: format!("COBOL::\"AUTH-OP\": {e}") })
    }

    /// `COBOL::"WS-PROGRESS"( percent message )`: report progress. A safe point:
    /// when the caller has asked to cancel, the call ends here.
    pub(super) fn builtin_ws_progress(&mut self, using: &[CallArg], span: Span) -> Result<(), RuntimeError> {
        if self.remote.hooks.is_none() || using.is_empty() {
            return Ok(());
        }
        let pct = cobolt_wire::verbs::progress_percent(self.eval_call_arg(&using[0], span)?.as_f64());
        let message = match using.get(1) {
            Some(a) => cobolt_wire::verbs::progress_message(&self.eval_call_arg(a, span)?.as_display_string()),
            None => String::new(),
        };
        if let Some(h) = &self.remote.hooks {
            if let Some(f) = &h.progress {
                f(pct, &message);
            }
            if h.cancel_requested.load(Ordering::SeqCst) {
                self.remote.cancelled = true;
                return Err(RuntimeError::StopRun);
            }
        }
        Ok(())
    }

    /// `COBOL::"WS-CANCELLED"( flag )`: `Y` when the caller has asked to cancel.
    pub(super) fn builtin_ws_cancelled(&mut self, using: &[CallArg]) {
        let asked = self.remote.hooks.as_ref().is_some_and(|h| h.cancel_requested.load(Ordering::SeqCst));
        if let Some(a) = using.first() {
            let n = self.expr_to_name(call_arg_expr(a));
            self.env.set_str(&n, if asked { "Y" } else { "N" });
        }
    }

    /// `COBOL::"WS-PAUSE"( milliseconds )`: wait, in slices, ending early when the
    /// caller asks to cancel and stopping at once when the call is cut off.
    pub(super) fn builtin_ws_pause(&mut self, using: &[CallArg], span: Span) -> Result<(), RuntimeError> {
        let Some(a) = using.first() else { return Ok(()) };
        let ms = cobolt_wire::verbs::pause_ms(self.eval_call_arg(a, span)?.as_f64());
        let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        loop {
            if self.cancel.as_ref().is_some_and(|c| c.load(Ordering::SeqCst)) {
                return Err(RuntimeError::Cancelled);
            }
            if self.remote.hooks.as_ref().is_some_and(|h| h.cancel_requested.load(Ordering::SeqCst)) {
                return Ok(());
            }
            let now = std::time::Instant::now();
            if now >= end {
                return Ok(());
            }
            std::thread::sleep((end - now).min(std::time::Duration::from_millis(cobolt_wire::verbs::PAUSE_SLICE_MS)));
        }
    }

    /// `COBOL::"WS-EMIT"( group )`: a stream program sends the group as its next item.
    pub(super) fn builtin_ws_emit(&mut self, using: &[CallArg]) -> Result<(), RuntimeError> {
        self.in_backend("WS-EMIT")?;
        let Some(a) = using.first() else { return Ok(()) };
        let name = self.expr_to_name(call_arg_expr(a));
        let json = self.group_to_json(&name).map_err(|e| RuntimeError::General { message: cobolt_wire::verbs::emit_unwritable(&e.to_string()) })?;
        let (sent, asked) = match &self.remote.hooks {
            Some(h) => (h.emit.as_ref().map(|f| f(&json)), h.cancel_requested.load(Ordering::SeqCst)),
            None => (None, false),
        };
        match sent {
            None => Err(RuntimeError::General { message: cobolt_wire::verbs::EMIT_NOT_A_STREAM.into() }),
            Some(true) if !asked => Ok(()),
            Some(_) => {
                self.remote.cancelled = true;
                Err(RuntimeError::StopRun)
            }
        }
    }

    /// `COBOL::"WS-FILE-PATH"( file-id path status )`.
    pub(super) fn builtin_ws_file_path(&mut self, using: &[CallArg], span: Span) -> Result<(), RuntimeError> {
        if using.len() < 3 {
            return Ok(());
        }
        let id = self.eval_call_arg(&using[0], span)?.as_display_string().trim().to_string();
        let (path, status) = match self.remote.hooks.as_ref().and_then(|h| h.files.as_ref()) {
            None => (String::new(), cobolt_wire::verbs::FILE_NOBACKEND),
            Some(files) => match files.resolve(&id) {
                Some(p) => (p.display().to_string(), cobolt_wire::verbs::FILE_OK),
                None => (String::new(), cobolt_wire::verbs::FILE_NOFILE),
            },
        };
        let (np, ns) = (self.expr_to_name(call_arg_expr(&using[1])), self.expr_to_name(call_arg_expr(&using[2])));
        self.env.set_str(&np, &path);
        self.env.set_str(&ns, status);
        Ok(())
    }

    /// `COBOL::"WS-FILE-PUBLISH"( path file-id status )`.
    pub(super) fn builtin_ws_file_publish(&mut self, using: &[CallArg], span: Span) -> Result<(), RuntimeError> {
        if using.len() < 3 {
            return Ok(());
        }
        let path = self.eval_call_arg(&using[0], span)?.as_display_string().trim().to_string();
        let (id, status) = match self.remote.hooks.as_ref().and_then(|h| h.files.as_ref()) {
            None => (String::new(), cobolt_wire::verbs::FILE_NOBACKEND),
            Some(files) => match files.publish(std::path::Path::new(&path)) {
                Ok(id) => (id, cobolt_wire::verbs::FILE_OK),
                Err(_) => (String::new(), cobolt_wire::verbs::FILE_NOFILE),
            },
        };
        let (ni, ns) = (self.expr_to_name(call_arg_expr(&using[1])), self.expr_to_name(call_arg_expr(&using[2])));
        self.env.set_str(&ni, &id);
        self.env.set_str(&ns, status);
        Ok(())
    }

    // ── the frontend's side ──────────────────────────────────────────────────

    /// `COBOL::"WS-WARNING"( message [program] )`: the most recent warning the backend attached, and the program whose reply carried it.
    pub(super) fn builtin_ws_warning(&mut self, using: &[CallArg]) {
        let w = self.remote.warnings.last().cloned().unwrap_or_default();
        if let Some(a) = using.first() {
            let n = self.expr_to_name(call_arg_expr(a));
            self.env.set_str(&n, &w);
        }
        if let Some(a) = using.get(1) {
            let n = self.expr_to_name(call_arg_expr(a));
            let p = self.remote.warning_program.clone();
            self.env.set_str(&n, &p);
        }
    }

    /// `COBOL::"WS-SHOW-PROGRESS"( progress-control [label-control [cancel-control]] )`: where the NEXT remote call shows its progress
    /// (WASM-014 R13, D-Progress). The host sets the progress control's `Value` and the label's `Caption` from each progress frame, and a
    /// click on the cancel control asks the call to cancel; no COBOL runs meanwhile. The declaration is spent when that call ends. A control
    /// is written as its name or as a literal; one the form does not have fails the call with `validation`, naming it.
    pub(super) fn builtin_ws_show_progress(&mut self, using: &[CallArg], span: Span) -> Result<(), RuntimeError> {
        let mut names = Vec::new();
        for a in using.iter().take(3) {
            let n = match call_arg_expr(a) {
                Expr::Literal(..) => self.eval_call_arg(a, span)?.as_display_string().trim().to_string(),
                e => self.expr_to_name(e),
            };
            names.push(self.form_spelling(n.trim()));
        }
        let mut it = names.into_iter();
        self.remote.show_progress = Some(ShowProgress { progress: it.next().unwrap_or_default(), label: it.next().unwrap_or_default(), cancel: it.next().unwrap_or_default() });
        Ok(())
    }

    /// `COBOL::"WS-VERSION"( state message update-to )`: what the backend said about this application's version in the latest
    /// `hello` that was not ok - `warn` or `refused`, its message, and the contract to update to; spaces when it said nothing.
    pub(super) fn builtin_ws_version(&mut self, using: &[CallArg]) {
        let (s, m, u) = self.remote.version.clone().unwrap_or_default();
        for (a, v) in using.iter().zip([s, m, u]) {
            let n = self.expr_to_name(call_arg_expr(a));
            self.env.set_str(&n, &v);
        }
    }

    /// The backend events reach the main form as ordinary form events; keep what they carry where `WS-WARNING` and `WS-VERSION` read it.
    pub(super) fn note_backend_event(&mut self, event: &str, value: &str) {
        if event.eq_ignore_ascii_case("onBackendWarning") {
            let (program, message) = value.split_once('\t').unwrap_or(("", value));
            self.remote.warning_program = program.to_string();
            self.remote.warnings = vec![message.to_string()];
        } else if event.eq_ignore_ascii_case("onBackendVersion") {
            let mut p = value.splitn(3, '\t').map(str::to_string);
            self.remote.version = Some((p.next().unwrap_or_default(), p.next().unwrap_or_default(), p.next().unwrap_or_default()));
        }
    }

    // ── streams (WASM-014 R14) ───────────────────────────────────────────────

    /// `COBOL::"WS-SUBSCRIBE"( program sub-id status [group …] )`: start a stream program. `sub-id` receives the number that names the
    /// subscription; `status` is `OK`, `REFUSED` (the backend said no), `FAILED` (no connection) or `NOBACKEND`. Each item then raises
    /// `onStreamItem` on this form, and the end raises `onStreamEnd`.
    pub(super) fn builtin_ws_subscribe(&mut self, using: &[CallArg], span: Span) -> Result<(), RuntimeError> {
        if using.len() < 3 {
            return Ok(());
        }
        let program = self.eval_call_arg(&using[0], span)?.as_display_string().trim().to_ascii_uppercase();
        let sub_name = self.expr_to_name(call_arg_expr(&using[1]));
        let st_name = self.expr_to_name(call_arg_expr(&using[2]));
        let mut request = CallRequest { program, ..CallRequest::default() };
        for arg in &using[3..] {
            let encoded = self.bind_group(call_arg_expr(arg), span).and_then(|b| mapping::encode(&b.item, &b.node).map_err(|e| CallError::validation(e.to_string(), e.path.clone())));
            match encoded {
                Ok(json) => request.args.push(ArgPayload { mode: ArgMode::Value, json }),
                Err(e) => {
                    let word = self.transfer_status(Err(e));
                    self.env.set_str(&st_name, word);
                    return Ok(());
                }
            }
        }
        self.ensure_transport();
        let started = match self.remote.transport.as_mut() {
            None => {
                self.env.set_str(&st_name, "NOBACKEND");
                return Ok(());
            }
            Some(t) => t.subscribe(&request),
        };
        match started {
            Ok(id) => {
                self.remote.streams.push(id);
                self.remote.last_error = None;
                self.env.set_str(&sub_name, &id.to_string());
                self.env.set_str(&st_name, "OK");
            }
            Err(e) => {
                let word = self.transfer_status(Err(e));
                self.env.set_str(&st_name, word);
            }
        }
        Ok(())
    }

    /// `COBOL::"WS-UNSUBSCRIBE"( sub-id )`: end a subscription. The backend stops the program; `onStreamEnd` follows with the reason `unsubscribed`.
    pub(super) fn builtin_ws_unsubscribe(&mut self, using: &[CallArg], span: Span) -> Result<(), RuntimeError> {
        let Some(a) = using.first() else { return Ok(()) };
        let Ok(id) = self.eval_call_arg(a, span)?.as_display_string().trim().parse::<u64>() else { return Ok(()) };
        if let Some(pos) = self.remote.streams.iter().position(|s| *s == id) {
            self.remote.streams.remove(pos);
            if let Some(t) = self.remote.transport.as_mut() {
                t.unsubscribe(id);
            }
            self.queue_stream_event(StreamEvent { sub: id, end: Some("unsubscribed".into()), json: String::new(), restart: false });
        }
        Ok(())
    }

    /// `COBOL::"WS-STREAM-ITEM"( sub-id group [restart [reason]] )`: read the latest item of a stream into `group`. A blank `sub-id` means the
    /// subscription whose event is being handled (and receives its number). `restart` is `Y` when the item is the first after the
    /// connection was lost and the stream subscribed again; `reason` is why the stream ended, spaces while it runs.
    pub(super) fn builtin_ws_stream_item(&mut self, using: &[CallArg], span: Span) -> Result<(), RuntimeError> {
        if using.len() < 2 {
            return Ok(());
        }
        let sub_name = self.expr_to_name(call_arg_expr(&using[0]));
        let given = self.eval_call_arg(&using[0], span)?.as_display_string().trim().to_string();
        let (id, reason) = match (given.parse::<u64>(), self.remote.stream_current.clone()) {
            (Ok(id), cur) => (Some(id), cur.filter(|(s, _)| *s == id).map(|(_, r)| r).unwrap_or_default()),
            (Err(_), Some((s, r))) => {
                self.env.set_str(&sub_name, &s.to_string());
                (Some(s), r)
            }
            (Err(_), None) => (None, String::new()),
        };
        let latest = id.and_then(|i| self.remote.stream_last.get(&i).cloned());
        if let Some((json, _)) = &latest {
            let group = self.expr_to_name(call_arg_expr(&using[1]));
            self.remote.last_error = self.group_from_json(&group, json).err();
        }
        if let Some(a) = using.get(2) {
            let n = self.expr_to_name(call_arg_expr(a));
            self.env.set_str(&n, if latest.as_ref().is_some_and(|(_, restart)| *restart) { "Y" } else { "N" });
        }
        if let Some(a) = using.get(3) {
            let n = self.expr_to_name(call_arg_expr(a));
            self.env.set_str(&n, &reason);
        }
        Ok(())
    }

    fn queue_stream_event(&mut self, ev: StreamEvent) {
        let form = self.self_form_object.clone().unwrap_or_default();
        let ctrl = self.form_spelling(&form);
        let name = if ev.end.is_some() { "onStreamEnd" } else { "onStreamItem" };
        self.remote.stream_events.push_back(ev);
        self.async_dispatch_queue.push_back((ctrl, name.to_string()));
    }

    /// Take in what the subscriptions have said since the last look. Called while the form waits for its next event, so an item is
    /// presented only once the instance's running task is done.
    pub(super) fn drain_streams(&mut self) {
        const BACKLOG: usize = 1000;
        if self.remote.streams.is_empty() {
            return;
        }
        for id in self.remote.streams.clone() {
            while self.remote.stream_events.len() < BACKLOG {
                let Some(note) = self.remote.transport.as_mut().and_then(|t| t.next_item(id)) else { break };
                match note {
                    StreamNote::Item { json, .. } => {
                        let restart = match self.remote.stream_restarted.iter().position(|s| *s == id) {
                            Some(p) => {
                                self.remote.stream_restarted.remove(p);
                                true
                            }
                            None => false,
                        };
                        self.queue_stream_event(StreamEvent { sub: id, end: None, json, restart });
                    }
                    StreamNote::Restarted => self.remote.stream_restarted.push(id),
                    StreamNote::Ended | StreamNote::Failed(_) => {
                        let reason = match &note {
                            StreamNote::Failed(e) => e.to_string(),
                            _ => "ended".to_string(),
                        };
                        self.remote.streams.retain(|s| *s != id);
                        if let Some(t) = self.remote.transport.as_mut() {
                            t.unsubscribe(id);
                        }
                        self.queue_stream_event(StreamEvent { sub: id, end: Some(reason), json: String::new(), restart: false });
                        break;
                    }
                }
            }
        }
    }

    /// The event about to be presented is a stream's: make what it carries readable by `COBOL::"WS-STREAM-ITEM"`.
    pub(super) fn stream_apply_payload(&mut self, event: &str) {
        if event != "onStreamItem" && event != "onStreamEnd" {
            return;
        }
        let Some(ev) = self.remote.stream_events.pop_front() else { return };
        if ev.end.is_none() {
            self.remote.stream_last.insert(ev.sub, (ev.json, ev.restart));
        }
        self.remote.stream_current = Some((ev.sub, ev.end.unwrap_or_default()));
    }

    /// The status word of a file transfer, and `WS-LAST-ERROR`'s record of why.
    fn transfer_status(&mut self, result: Result<(), CallError>) -> &'static str {
        match result {
            Ok(()) => "OK",
            Err(e) => {
                let word = if e.class == ErrorClass::Transport { "FAILED" } else { "REFUSED" };
                self.remote.last_error = Some(e);
                word
            }
        }
    }

    /// `COBOL::"WS-UPLOAD"( slot path mime file-id status )`.
    pub(super) fn builtin_ws_upload(&mut self, using: &[CallArg], span: Span) -> Result<(), RuntimeError> {
        if using.len() < 5 {
            return Ok(());
        }
        let slot = self.eval_call_arg(&using[0], span)?.as_display_string().trim().to_string();
        let path = self.eval_call_arg(&using[1], span)?.as_display_string().trim().to_string();
        let mime = self.eval_call_arg(&using[2], span)?.as_display_string().trim().to_string();
        let (id_name, st_name) = (self.expr_to_name(call_arg_expr(&using[3])), self.expr_to_name(call_arg_expr(&using[4])));
        let p = std::path::PathBuf::from(super::anchor_relative_path(&path));
        let (file, status) = if !p.is_file() {
            (String::new(), "NOFILE")
        } else {
            self.ensure_transport();
            self.remote.cancel.store(false, Ordering::SeqCst);
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
            let RemoteState { transport, events, warnings, cancel, .. } = &mut self.remote;
            match transport.as_mut() {
                None => (String::new(), "NOBACKEND"),
                Some(t) => {
                    let mut observer = Observer { program: "", shown: None, last: None, events, warnings, cancel };
                    let r = t.upload(&UploadRequest { slot, path: p, name, mime }, &mut observer);
                    match r {
                        Ok(done) => (done.file, "OK"),
                        Err(e) => {
                            let word = if e.class == ErrorClass::Transport { "FAILED" } else { "REFUSED" };
                            self.remote.last_error = Some(e);
                            (String::new(), word)
                        }
                    }
                }
            }
        };
        self.env.set_str(&id_name, &file);
        self.env.set_str(&st_name, status);
        Ok(())
    }

    /// `COBOL::"WS-DOWNLOAD"( file-id path status )`.
    pub(super) fn builtin_ws_download(&mut self, using: &[CallArg], span: Span) -> Result<(), RuntimeError> {
        if using.len() < 3 {
            return Ok(());
        }
        let file = self.eval_call_arg(&using[0], span)?.as_display_string().trim().to_string();
        let path = self.eval_call_arg(&using[1], span)?.as_display_string().trim().to_string();
        let st_name = self.expr_to_name(call_arg_expr(&using[2]));
        let dest = std::path::PathBuf::from(super::anchor_relative_path(&path));
        self.ensure_transport();
        self.remote.cancel.store(false, Ordering::SeqCst);
        let RemoteState { transport, events, warnings, cancel, .. } = &mut self.remote;
        let outcome: Result<(), CallError> = match transport.as_mut() {
            None => {
                self.env.set_str(&st_name, "NOBACKEND");
                return Ok(());
            }
            Some(t) => {
                let mut observer = Observer { program: "", shown: None, last: None, events, warnings, cancel };
                t.download(&DownloadRequest { file, dest }, &mut observer).map(|_| ())
            }
        };
        let word = self.transfer_status(outcome);
        self.env.set_str(&st_name, word);
        Ok(())
    }
}

/// An argument read out of the environment.
struct Bound {
    decl: DataDecl,
    item: Item,
    node: Node,
    /// The declaration's ancestors within its record, outermost first.
    quals: Vec<String>,
}

fn bad_reply(message: &str, path: &str) -> CallError {
    CallError::new(ErrorClass::Validation, codes::INVALID_PAYLOAD, message.to_string()).with_detail(path.to_string())
}

// ── finding the declaration ───────────────────────────────────────────────────

/// The declaration of the item named `leaf`, within the program `origin`
/// (anywhere in the tree), under the ancestors `quals` (outermost first).
fn find_decl<'a>(root: &'a Program, origin: &str, quals: &[String], leaf: &str) -> Option<&'a DataDecl> {
    fn programs<'a>(p: &'a Program, out: &mut Vec<&'a Program>) {
        out.push(p);
        for n in &p.nested_programs {
            programs(n, out);
        }
    }
    let mut all = Vec::new();
    programs(root, &mut all);
    let named = |decl: &DataDecl, n: &str| decl.name.as_deref().is_some_and(|d| d.eq_ignore_ascii_case(n));
    let search = |prog: &'a Program| -> Option<&'a DataDecl> {
        let data = prog.data.as_ref()?;
        let tops: Vec<&'a DataDecl> = data
            .sections
            .iter()
            .flat_map(|s| -> Vec<&'a DataDecl> {
                match s {
                    DataSection::WorkingStorage(v) | DataSection::LocalStorage(v) | DataSection::Linkage(v) => v.iter().collect(),
                    DataSection::FileSection(fds) => fds.iter().flat_map(|fd| fd.records.iter()).collect(),
                    DataSection::Screen(_) => Vec::new(),
                }
            })
            .collect();
        let mut path: Vec<&str> = quals.iter().map(String::as_str).collect();
        path.push(leaf);
        let mut level: Vec<&'a DataDecl> = tops;
        let mut found: Option<&'a DataDecl> = None;
        for (i, step) in path.iter().enumerate() {
            let hit = level.iter().copied().find(|d| named(d, step))?;
            if i + 1 == path.len() {
                found = Some(hit);
            } else {
                level = hit.children.iter().collect();
            }
        }
        found
    };
    // The program that declared it first; any other program that has it, after.
    all.iter()
        .copied()
        .filter(|p| p.identification.program_id.eq_ignore_ascii_case(origin))
        .find_map(search)
        .or_else(|| all.iter().copied().find_map(search))
}

// ── environment <-> Node ──────────────────────────────────────────────────────

fn data_children(decl: &DataDecl) -> Vec<&DataDecl> {
    decl.children.iter().filter(|c| c.level != 88 && c.level != 66).collect()
}

fn key_of(env: &CobolEnvironment, decl: &DataDecl, anc: &[String], subs: &[i64]) -> String {
    let name = decl.name.as_deref().unwrap_or("FILLER");
    let quals: Vec<String> = anc.iter().rev().cloned().collect();
    let key = env.resolve_name(name, &quals);
    if subs.is_empty() {
        key
    } else {
        subscript_key(&key, subs)
    }
}

/// Read the value of an item (and its table) out of the environment.
fn read_node(
    env: &CobolEnvironment,
    decl: &DataDecl,
    item: &Item,
    anc: &mut Vec<String>,
    subs: &mut Vec<i64>,
) -> Result<Node, (String, String)> {
    match &item.occurs {
        None => read_base(env, decl, item, anc, subs),
        Some(o) => {
            let mut elems = Vec::with_capacity(o.max);
            for i in 1..=o.max {
                subs.push(i as i64);
                let r = read_base(env, decl, item, anc, subs);
                subs.pop();
                elems.push(r?);
            }
            Ok(Node::Table(elems))
        }
    }
}

fn read_base(
    env: &CobolEnvironment,
    decl: &DataDecl,
    item: &Item,
    anc: &mut Vec<String>,
    subs: &mut Vec<i64>,
) -> Result<Node, (String, String)> {
    match &item.kind {
        Kind::Group { children } => {
            let decls = data_children(decl);
            let mut nodes = Vec::with_capacity(children.len());
            let own = decl.name.clone().unwrap_or_default().to_ascii_uppercase();
            anc.push(own);
            let mut result = Ok(());
            for (c, d) in children.iter().zip(decls.iter()) {
                if !c.is_member() {
                    nodes.push(Node::initial(c));
                    continue;
                }
                match read_node(env, d, c, anc, subs) {
                    Ok(n) => nodes.push(n),
                    Err(e) => {
                        result = Err(e);
                        break;
                    }
                }
            }
            anc.pop();
            result?;
            Ok(Node::Group(nodes))
        }
        kind => {
            let key = key_of(env, decl, anc, subs);
            let val = env.get(&key);
            match kind {
                Kind::Numeric { digits, scale, signed } => {
                    let mantissa = match val {
                        Some(CobolValue::Numeric(n)) => {
                            if n.decimals as u16 == *scale {
                                n.mantissa
                            } else {
                                n.truncate_to(*scale as u8).mantissa
                            }
                        }
                        Some(CobolValue::String { bytes, .. }) => {
                            if bytes.iter().all(|b| *b == b' ') {
                                0
                            } else {
                                match val.and_then(|v| v.as_exact()) {
                                    Some(n) => n.truncate_to(*scale as u8).mantissa,
                                    None => {
                                        return Err((
                                            display_path(anc, decl, subs),
                                            format!("{} does not hold a number", decl.name.as_deref().unwrap_or("?")),
                                        ))
                                    }
                                }
                            }
                        }
                        _ => 0,
                    };
                    let text = number::from_mantissa(mantissa, *scale);
                    if !number::is_canonical(&text, *digits, *scale, *signed) {
                        return Err((
                            display_path(anc, decl, subs),
                            format!("{} holds {text}, which does not fit its PICTURE", decl.name.as_deref().unwrap_or("?")),
                        ));
                    }
                    Ok(Node::Leaf(text.into_bytes()))
                }
                _ => {
                    let bytes = match val {
                        Some(CobolValue::String { bytes, .. }) => bytes.clone(),
                        Some(other) => other.as_display_string().into_bytes(),
                        None => Vec::new(),
                    };
                    Ok(Node::Leaf(layout_pad(kind, bytes)))
                }
            }
        }
    }
}

/// Fit stored bytes to the item's declared width (a slot normally already is).
fn layout_pad(kind: &Kind, mut bytes: Vec<u8>) -> Vec<u8> {
    let width = match kind {
        Kind::Alphanumeric { len, .. } | Kind::Edited { len } => Some(*len),
        _ => None,
    };
    if let Some(w) = width {
        bytes.truncate(w);
        bytes.resize(w, b' ');
        return bytes;
    }
    cobolt_wire::node::pad_text(kind, &bytes)
}

fn display_path(anc: &[String], decl: &DataDecl, subs: &[i64]) -> String {
    let mut p = anc.join(".");
    if !p.is_empty() {
        p.push('.');
    }
    p.push_str(decl.name.as_deref().unwrap_or("FILLER"));
    if !subs.is_empty() {
        p.push_str(&format!("({})", subs.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",")));
    }
    p
}

/// Write the leaves that differ between `old` and `new` into the environment.
fn write_node(
    env: &mut CobolEnvironment,
    decl: &DataDecl,
    item: &Item,
    old: &Node,
    new: &Node,
    anc: &mut Vec<String>,
    subs: &mut Vec<i64>,
) {
    if old == new {
        return;
    }
    match (&item.occurs, old, new) {
        (Some(_), Node::Table(o), Node::Table(n)) => {
            for (i, (oe, ne)) in o.iter().zip(n.iter()).enumerate() {
                subs.push(i as i64 + 1);
                write_base(env, decl, item, oe, ne, anc, subs);
                subs.pop();
            }
        }
        _ => write_base(env, decl, item, old, new, anc, subs),
    }
}

fn write_base(
    env: &mut CobolEnvironment,
    decl: &DataDecl,
    item: &Item,
    old: &Node,
    new: &Node,
    anc: &mut Vec<String>,
    subs: &mut Vec<i64>,
) {
    if old == new {
        return;
    }
    match (&item.kind, old, new) {
        (Kind::Group { children }, Node::Group(o), Node::Group(n)) => {
            let decls = data_children(decl);
            anc.push(decl.name.clone().unwrap_or_default().to_ascii_uppercase());
            for (((c, d), oc), nc) in children.iter().zip(decls.iter()).zip(o.iter()).zip(n.iter()) {
                if c.is_member() {
                    write_node(env, d, c, oc, nc, anc, subs);
                }
            }
            anc.pop();
        }
        (kind, _, Node::Leaf(bytes)) => {
            let key = key_of(env, decl, anc, subs);
            match kind {
                Kind::Numeric { scale, .. } => {
                    let text = String::from_utf8_lossy(bytes);
                    if let Some(m) = number::to_mantissa(&text) {
                        env.set(&key, CobolValue::Numeric(CobolNumeric::new(m, *scale as u8)));
                    }
                }
                Kind::National { .. } | Kind::Utf8 { .. } => {
                    // The slot of a national or UTF-8 item holds its text.
                    let text = String::from_utf8_lossy(bytes).into_owned();
                    env.set(&key, CobolValue::String { bytes: text.as_bytes().to_vec(), capacity: text.len() });
                }
                _ => env.set_verbatim_bytes(&key, bytes),
            }
        }
        _ => {}
    }
}

/// The root name of an item's table key, used by tests.
#[allow(dead_code)]
pub(crate) fn root_of(key: &str) -> &str {
    base_name(key)
}
