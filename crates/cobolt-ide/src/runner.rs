// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Background run/stop integration for the IDE.
//!
//! `Runner` spawns the full pipeline (lex → parse → semantic → interpret) in
//! a dedicated thread, streams output lines back to the UI through an
//! `std::sync::mpsc` channel, and supports graceful cancellation via an
//! `AtomicBool` stop flag.
//!
//! # Usage
//!
//! ```rust,no_run
//! use cobolt_ide::runner::Runner;
//!
//! let mut runner = Runner::new();
//! runner.start("my_program.cbl", source_text);
//!
//! // In the UI update loop:
//! for msg in runner.drain_output() {
//!     println!("{msg}");
//! }
//! if runner.is_finished() {
//!     runner.clear();
//! }
//! ```

use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender},
    Arc,
};
use std::thread::JoinHandle;

use cobolt_lexer::{tokenize, SourceFormat};
use cobolt_parser::parse;
use cobolt_runtime::{new_breakpoints, Breakpoints, DebugCmd, DebugEvent, Interpreter};
// Spec 044 R20 — analysis goes through the service wrapper so registered
// External Crates are allowed in blocks on every surface.
use crate::external_crates_service::analyze_project as analyze;

// ── Debug instrumentation ─────────────────────────────────────────────────────

/// Append a timestamped line to `cobolt-debug.log` in the platform's
/// diagnostics directory (`/tmp` on Linux/macOS, `%TEMP%` on Windows).
/// Safe to call from any thread.  Silently no-ops if the file can't be opened.
/// The project's default indexed engine, as a process-wide setting the run
/// threads read when they build an interpreter.
///
/// A field on `Runner` would have to be threaded through `start` and every
/// caller of it, and the debug runner too, to carry a value that is a property
/// of the OPEN PROJECT rather than of any one run. It is set once when a
/// project loads or its settings are saved, and read where the interpreter is
/// constructed.
///
/// Empty means the runtime's own default decides, which is also what an
/// unrecognised name does — the runtime is the authority on which engines
/// exist, not the IDE.
static PROJECT_INDEXED_ENGINE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Record the open project's engine choice. Called when a project loads and
/// whenever its settings are saved.
pub fn set_project_indexed_engine(id: &str) {
    if let Ok(mut g) = PROJECT_INDEXED_ENGINE.lock() {
        *g = id.trim().to_ascii_lowercase();
    }
}

/// Apply the project's engine choice to an interpreter about to run.
fn apply_project_indexed_engine(interp: &mut Interpreter) {
    let id = PROJECT_INDEXED_ENGINE
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    if id.is_empty() {
        return;
    }
    if let Some(e) = cobolt_runtime::indexed::IndexedEngine::parse(&id) {
        interp.set_indexed_engine(e);
    }
}

/// The open project's file and name (spec 087 R33): an interpreter the IDE
/// runs in-process reads its SQL connections from that file when it starts,
/// so a run always sees what the project file says at that moment.
/// With them, the SQL connections' credentials from the IDE's vault, as the
/// `<APP>_SQL_<NAME>_*` values the catalog reads (never the IDE's own
/// process environment).
static PROJECT_SQL: std::sync::Mutex<Option<ProjectSql>> = std::sync::Mutex::new(None);

#[derive(Clone)]
struct ProjectSql {
    manifest: std::path::PathBuf,
    app: String,
    credentials: Vec<(String, String)>,
    /// The model providers with a key on file: address and key.
    models: Vec<(String, String)>,
    /// The REST connections with a key on file: name, variable and key.
    services: Vec<(String, String, String)>,
}

/// Record the open project's file, name, SQL credentials, model providers' keys and REST connections' keys. Called when a
/// project loads, whenever it is saved, and when an SQL connection's
/// credentials change.
pub fn set_project_sql(manifest: Option<&std::path::Path>, app: &str, credentials: Vec<(String, String)>, models: Vec<(String, String)>, services: Vec<(String, String, String)>) {
    cobolt_runtime::publish_format_locale(&manifest.map(cobolt_compiler::project_locale).unwrap_or_default());
    cobolt_runtime::publish_format_currency(&manifest.map(cobolt_compiler::project_currency).unwrap_or_default());
    if let Ok(mut g) = PROJECT_SQL.lock() {
        *g = manifest.map(|m| ProjectSql { manifest: m.to_path_buf(), app: app.to_string(), credentials, models, services });
    }
}

/// The SQL connections' vault credentials, as `<APP>_SQL_<NAME>_*` variables,
/// for a process the IDE starts in `project_dir` — the Backend's `rcrun
/// backend run` — when that folder is the open project's; nothing for any
/// other folder. A Backend started from the IDE used to see none of them and
/// could not connect unless the developer set the variables by hand.
pub fn project_sql_credentials_for(project_dir: &std::path::Path) -> Vec<(String, String)> {
    sql_credentials_for(PROJECT_SQL.lock().ok().and_then(|g| g.clone()), project_dir)
}

fn sql_credentials_for(recorded: Option<ProjectSql>, project_dir: &std::path::Path) -> Vec<(String, String)> {
    let Some(p) = recorded else {
        return Vec::new();
    };
    let same = |a: &std::path::Path, b: &std::path::Path| match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    };
    match p.manifest.parent() {
        Some(dir) if same(dir, project_dir) => {
            let mut out = p.credentials;
            out.extend(insight_model_keys(&p.manifest, &p.models));
            out.extend(insight_service_keys(&p.manifest, &p.services));
            out
        }
        _ => Vec::new(),
    }
}

/// The keys of the models the project's queries ask (spec 118 T21, R24): each goes in the variable its `.cconn` names,
/// and only a provider's own key to that provider's own address.
fn insight_model_keys(manifest: &std::path::Path, models: &[(String, String)]) -> Vec<(String, String)> {
    let Ok(view) = cobolt_compiler::project_manifest_view(manifest) else { return Vec::new() };
    if models.is_empty() || view.references.is_empty() {
        return Vec::new();
    }
    let Ok(root) = cobolt_project_tools::ProjectRoot::open(manifest) else { return Vec::new() };
    cobolt_project_tools::insight_reference::model_keys(&root, &view.references, |url| {
        let at = server_of(url)?;
        models.iter().find(|(endpoint, _)| server_of(endpoint).as_deref() == Some(at.as_str())).map(|(_, key)| key.clone())
    })
}

/// The keys of the services the project's REST data sources ask (spec 117 T70): only the connections a source names, so a
/// Backend is given no key it has no use for.
fn insight_service_keys(manifest: &std::path::Path, services: &[(String, String, String)]) -> Vec<(String, String)> {
    use cobolt_insight::model::{DataSource, SourceKind};
    if services.is_empty() {
        return Vec::new();
    }
    let Ok(view) = cobolt_compiler::project_manifest_view(manifest) else { return Vec::new() };
    let dir = manifest.parent().unwrap_or(std::path::Path::new("."));
    let sources = view.datasources.iter().filter_map(|rel| DataSource::from_toml(&std::fs::read_to_string(dir.join(rel)).ok()?).ok());
    let named: Vec<String> = sources.filter(|d| d.kind == SourceKind::Rest).filter_map(|d| d.connection).collect();
    services.iter().filter(|(name, ..)| named.iter().any(|n| n.trim() == name.trim())).map(|(_, var, key)| (var.clone(), key.clone())).collect()
}

/// An address's scheme, host and port, in lower case.
fn server_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let host = rest.split(['/', '?', '#']).next().filter(|h| !h.is_empty())?;
    Some(format!("{scheme}://{host}").to_ascii_lowercase())
}

/// Hand the project's SQL connections to an interpreter about to run. `Err`
/// says why the project file's SQL connections cannot be used.
fn apply_project_sql_catalog(interp: &mut Interpreter) -> Result<(), String> {
    let Some(p) = PROJECT_SQL.lock().ok().and_then(|g| g.clone()) else {
        return Ok(());
    };
    let mut catalog = cobolt_runtime::esql::catalog::SqlCatalog::from_project(&p.manifest, &p.app)?;
    catalog.injected_env = p
        .credentials
        .into_iter()
        .map(|(k, v)| (k, cobolt_runtime::esql::catalog::Secret::new(v)))
        .collect();
    interp.set_sql_catalog(catalog);
    Ok(())
}

pub fn dbg_log(msg: &str) {
    use std::io::Write;
    let path = cobolt_runtime::diag_path::diagnostics_file("cobolt-debug.log");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let _ = writeln!(f, "[{ms}] {msg}");
    }
}

// ── Message types ─────────────────────────────────────────────────────────────

/// A message produced by the background runner thread.
#[derive(Debug, Clone)]
pub enum RunMsg {
    /// A line of program output (DISPLAY statement).
    Output(String),
    /// A diagnostic from the parser or semantic analyser.
    Diagnostic(DiagMsg),
    /// The program finished successfully.
    Finished,
    /// The program was stopped by the user.
    Stopped,
    /// The program crashed with a runtime error.
    Error(String),
}

/// A diagnostic message (error or warning from parsing / semantic analysis).
#[derive(Debug, Clone)]
pub struct DiagMsg {
    pub severity: DiagSeverity,
    pub message: String,
    pub line: u32,
    pub col: u32,
    /// Where the diagnosed line actually lives (spec 053). `None` until the
    /// check path resolves it — every producer starts plain and behaves as
    /// before.
    pub origin: Option<DiagOrigin>,
}

impl DiagMsg {
    /// A diagnostic with no resolved origin — exactly what every producer
    /// emitted before spec 053. The check path may attach an origin later.
    pub fn plain(severity: DiagSeverity, message: impl Into<String>, line: u32, col: u32) -> Self {
        Self {
            severity,
            message: message.into(),
            line,
            col,
            origin: None,
        }
    }
}

/// Where a diagnostic's line actually lives (spec 053 R10/R12).
///
/// A diagnostic against a generated form `.cbl` resolves through the form's
/// [`cobolt_codegen::SourceMap`] into either the developer's own code site or
/// an explicit "codegen wrote this" — never a guess at a nearby site.
#[derive(Debug, Clone, PartialEq)]
pub enum DiagOrigin {
    /// The developer's code: the owning form, the site within it, and the
    /// line/col **within that site's own text**, plus the offending source
    /// line quoted so the message locates the fault on its own (R11).
    Site {
        form_name: String,
        /// The `.cfrm` that owns the site — the navigation target (R13).
        form_path: std::path::PathBuf,
        site: cobolt_forms::code_site::CodeSite,
        line: u32,
        col: u32,
        source_line: String,
    },
    /// A line codegen authored (R12): named explicitly and attributed to no
    /// developer site. The generated file itself is never a navigation
    /// target (R15); the construct the line was written for — a data binding,
    /// a control — is, when codegen recorded one.
    Generated {
        gen_path: std::path::PathBuf,
        line: u32,
        written_for: Option<WrittenFor>,
    },
    /// A hand-written file (Common Code): the file and line as reported (R14).
    File {
        path: std::path::PathBuf,
        line: u32,
    },
}

/// What a generated line was written for ([`cobolt_codegen::GenOwner`]), and
/// the form that owns it — where the developer is taken to put it right.
#[derive(Debug, Clone, PartialEq)]
pub struct WrittenFor {
    pub form_name: String,
    pub form_path: std::path::PathBuf,
    pub owner: cobolt_codegen::GenOwner,
}

impl WrittenFor {
    /// The construct, in words, for a message: `the data binding BIND-1 of
    /// GroupBox-1`, `RST-1`. The names stay as written; the words around them
    /// are in the IDE's language.
    pub fn describe(&self) -> String {
        match &self.owner {
            cobolt_codegen::GenOwner::DataBinding { binding_id, target } => {
                crate::ui_text::idef("the data binding {} of {}", &[binding_id, target])
            }
            cobolt_codegen::GenOwner::Control { control_id } => control_id.clone(),
        }
    }

    /// The control the developer is taken to: the binding's target, or the
    /// control itself.
    pub fn control(&self) -> &str {
        match &self.owner {
            cobolt_codegen::GenOwner::DataBinding { target, .. } => target,
            cobolt_codegen::GenOwner::Control { control_id } => control_id,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagSeverity {
    Error,
    Warning,
    Info,
}

// ── Runner ────────────────────────────────────────────────────────────────────

/// Manages the background execution thread.
pub struct Runner {
    /// Messages produced by the running thread.
    rx: Option<Receiver<RunMsg>>,
    /// Handle to the thread (for joining).
    handle: Option<JoinHandle<()>>,
    /// Set to `true` to ask the thread to stop.
    stop_flag: Arc<AtomicBool>,
    /// True while the thread is still running.
    running: bool,
}

impl Default for Runner {
    fn default() -> Self {
        Self::new()
    }
}

impl Runner {
    pub fn new() -> Self {
        Self {
            rx: None,
            handle: None,
            stop_flag: Arc::new(AtomicBool::new(false)),
            running: false,
        }
    }

    /// Start running `source` (labelled with `file_name` for diagnostics).
    ///
    /// If a previous run is still active it is stopped first.
    pub fn start(&mut self, file_name: impl Into<String>, source: impl Into<String>) {
        self.stop();

        let file_name = file_name.into();
        let source = source.into();

        self.stop_flag = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&self.stop_flag);

        let (tx, rx) = mpsc::channel::<RunMsg>();
        self.rx = Some(rx);
        self.running = true;

        // On the program stack, as every host runs a program (`stack_guard`).
        let handle = cobolt_runtime::stack_guard::spawn_program_thread("run", move || {
            run_pipeline(file_name, source, tx, stop_flag);
        })
        .expect("cannot start the program's thread");
        self.handle = Some(handle);
    }

    /// Ask the running thread to stop and wait for it (non-blocking: returns
    /// immediately, sets the stop flag, and cleans up lazily on next poll).
    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        // Don't block the UI — let is_finished() / drain_output() clean up.
        self.running = false;
    }

    /// Drain any pending messages from the output channel.
    ///
    /// Should be called each UI frame.  Automatically sets `running = false`
    /// when a `Finished`, `Stopped`, or `Error` message is received.
    pub fn drain_output(&mut self) -> Vec<RunMsg> {
        let mut out = Vec::new();
        let Some(rx) = &self.rx else {
            return out;
        };

        loop {
            match rx.try_recv() {
                Ok(msg) => {
                    match &msg {
                        RunMsg::Finished | RunMsg::Stopped | RunMsg::Error(_) => {
                            self.running = false;
                        }
                        _ => {}
                    }
                    out.push(msg);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.running = false;
                    break;
                }
            }
        }
        out
    }

    /// `true` while the run thread is active.
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// `true` after the thread finishes (or was stopped).
    pub fn is_finished(&self) -> bool {
        !self.running
            && self
                .handle
                .as_ref()
                .map(|h| h.is_finished())
                .unwrap_or(true)
    }

    /// Clean up finished thread handle.
    pub fn clear(&mut self) {
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        self.rx = None;
    }
}

// ── Pipeline ──────────────────────────────────────────────────────────────────

/// Run the full lex → parse → semantic → interpret pipeline.
///
/// Output is sent line-by-line through `tx`.  The `stop_flag` is checked
/// between paragraphs (via a custom IoBackend hook in the future; for now
/// the pipeline can only be stopped between statements via the flag).
fn run_pipeline(file_name: String, source: String, tx: Sender<RunMsg>, stop_flag: Arc<AtomicBool>) {
    // ── Lex ──────────────────────────────────────────────────────────────────
    let fmt = detect_format(&source);
    // COPY / REPLACE, as `rcrun run` expands them: from the file's folder,
    // then the project's (operator, 2026-09-27).
    let tokens = match cobolt_lexer::preprocess_program(&source, std::path::Path::new(&file_name), fmt) {
        Some(exp) => {
            for e in &exp.errors {
                let _ = tx.send(RunMsg::Output(format!("copybook error: {e}")));
            }
            cobolt_lexer::tokenize_expansion(&exp)
        }
        None => tokenize(&source, fmt),
    };

    // ── Parse ────────────────────────────────────────────────────────────────
    let parse_result = parse(tokens);

    // Forward parser diagnostics.
    for d in &parse_result.diagnostics {
        let severity = match d.severity {
            cobolt_parser::Severity::Error => DiagSeverity::Error,
            cobolt_parser::Severity::Warning => DiagSeverity::Warning,
        };
        let _ = tx.send(RunMsg::Diagnostic(DiagMsg::plain(
            severity,
            d.message.clone(),
            d.span.line,
            d.span.col,
        )));
    }

    let program = match parse_result.program {
        Some(p) => p,
        None => {
            let _ = tx.send(RunMsg::Error(
                "Parse failed — no program recovered.".to_owned(),
            ));
            return;
        }
    };

    // A recovered program that still carries hard parse errors (for example a
    // redeclared PROGRAM-ID or division) must not run until it is corrected.
    if parse_result
        .diagnostics
        .iter()
        .any(|d| d.severity == cobolt_parser::Severity::Error)
    {
        let _ = tx.send(RunMsg::Error("Aborting: parse errors found.".to_owned()));
        return;
    }

    // ── Semantic analysis ─────────────────────────────────────────────────────
    let sem = analyze(&program);
    for diag in &sem.diagnostics {
        use cobolt_semantic::Severity;
        let severity = match diag.severity {
            Severity::Error => DiagSeverity::Error,
            Severity::Warning => DiagSeverity::Warning,
            Severity::Info => DiagSeverity::Info,
        };
        let _ = tx.send(RunMsg::Diagnostic(DiagMsg::plain(
            severity,
            diag.message.clone(),
            diag.span.line,
            diag.span.col,
        )));
    }
    if !sem.is_ok() {
        let _ = tx.send(RunMsg::Error("Aborting: semantic errors found.".to_owned()));
        return;
    }

    // ── Execute ───────────────────────────────────────────────────────────────
    // Redirect stdout through our channel by replacing the global print mechanism.
    // For now we run the interpreter normally (it prints to real stdout)
    // and capture via a thread-local output interceptor.
    //
    // TODO: integrate IoBackend so DISPLAY goes through tx.send(RunMsg::Output(…)).

    let stop = Arc::clone(&stop_flag);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut interp = Interpreter::new(program);
        apply_project_indexed_engine(&mut interp);
        if let Err(e) = apply_project_sql_catalog(&mut interp) {
            let _ = tx.send(RunMsg::Output(format!("SQL connections: {e}")));
        }
        // Stop is a cancel: the program ends between two statements, and its
        // open SQL work is rolled back (spec 087 R38).
        interp.set_cancel_flag(Arc::clone(&stop));

        // Run — the interpreter's DISPLAY calls println!() for now.
        // Future: swap in a channel-backed IoBackend.
        if stop.load(Ordering::Relaxed) {
            return Err(cobolt_runtime::RuntimeError::GoBack); // signal stopped
        }
        interp.run()
    }));

    match result {
        // A cancelled run ends cleanly; Stop is what ended it.
        Ok(_) if stop_flag.load(Ordering::Relaxed) => {
            let _ = tx.send(RunMsg::Stopped);
        }
        Ok(Ok(())) => {
            let _ = tx.send(RunMsg::Finished);
        }
        Ok(Err(e)) if e.is_exit_signal() => {
            let _ = tx.send(RunMsg::Finished);
        }
        Ok(Err(e)) => {
            let _ = tx.send(RunMsg::Error(e.to_string()));
        }
        Err(_panic) => {
            let _ = tx.send(RunMsg::Error("Runtime panic".to_owned()));
        }
    }
}

// ── DebugRunner ───────────────────────────────────────────────────────────────

/// Manages a debug session: same pipeline as `Runner` but with debug channels.
///
/// The IDE sends `DebugCmd` to step/continue and receives `DebugEvent` (Paused,
/// Resumed, Finished) back each frame via `drain_events()`.
pub struct DebugRunner {
    /// Receives `RunMsg` (diagnostics, output, finished/error).
    run_rx: Option<Receiver<RunMsg>>,
    /// Receives `DebugEvent` from the interpreter (Paused, Resumed, Finished).
    event_rx: Option<Receiver<DebugEvent>>,
    /// Sends `DebugCmd` to the interpreter.
    cmd_tx: Option<mpsc::Sender<DebugCmd>>,
    /// Shared breakpoint set — IDE writes, interpreter reads.
    pub breakpoints: Breakpoints,
    /// Shared "only my code" scope — IDE writes, interpreter reads. Same shape
    /// as `breakpoints` so the toggle takes effect mid-session either way.
    pub user_scope: cobolt_runtime::DebugUserScope,
    /// Handle to the interpreter thread.
    handle: Option<JoinHandle<()>>,
    /// `true` while the thread is still running.
    running: bool,
}

impl Default for DebugRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl DebugRunner {
    pub fn new() -> Self {
        Self {
            run_rx: None,
            event_rx: None,
            cmd_tx: None,
            breakpoints: new_breakpoints(),
            user_scope: cobolt_runtime::new_user_scope(),
            handle: None,
            running: false,
        }
    }

    /// Start a debug session for `source`.
    pub fn start(&mut self, file_name: impl Into<String>, source: impl Into<String>) {
        dbg_log("DebugRunner::start() — calling stop() first");
        self.stop();
        dbg_log("DebugRunner::start() — stop() done, setting up channels");

        // Re-create breakpoints so the interpreter gets the current set.
        // (Breakpoints set by the editor before calling start() are preserved
        // because the caller should write to `self.breakpoints` before calling.)
        let bp = Arc::clone(&self.breakpoints);
        let scope = Arc::clone(&self.user_scope);

        let (run_tx, run_rx) = mpsc::channel::<RunMsg>();
        let (ev_tx, ev_rx) = mpsc::channel::<DebugEvent>();
        let (cmd_tx, cmd_rx) = mpsc::channel::<DebugCmd>();

        self.run_rx = Some(run_rx);
        self.event_rx = Some(ev_rx);
        self.cmd_tx = Some(cmd_tx);
        self.running = true;

        let file_name = file_name.into();
        let source = source.into();

        dbg_log(&format!(
            "DebugRunner::start() — spawning thread for {file_name}"
        ));
        // On the program stack, as every host runs a program (`stack_guard`).
        let handle = cobolt_runtime::stack_guard::spawn_program_thread("debug", move || {
            run_debug_pipeline(file_name, source, run_tx, ev_tx, cmd_rx, bp, scope);
        })
        .expect("cannot start the program's thread");
        self.handle = Some(handle);
        dbg_log("DebugRunner::start() — thread spawned, returning");
    }

    /// Send a debug command to the interpreter thread.
    pub fn send_cmd(&self, cmd: DebugCmd) {
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(cmd);
        }
    }

    /// Drain pending run messages (diagnostics, output, finished/stopped).
    pub fn drain_run(&mut self) -> Vec<RunMsg> {
        let mut out = Vec::new();
        let Some(rx) = &self.run_rx else {
            return out;
        };
        loop {
            match rx.try_recv() {
                Ok(msg) => {
                    match &msg {
                        RunMsg::Finished | RunMsg::Stopped | RunMsg::Error(_) => {
                            self.running = false;
                        }
                        _ => {}
                    }
                    out.push(msg);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.running = false;
                    break;
                }
            }
        }
        out
    }

    /// Drain pending debug events (Paused, Resumed, Finished).
    pub fn drain_events(&mut self) -> Vec<DebugEvent> {
        let mut out = Vec::new();
        let Some(rx) = &self.event_rx else {
            return out;
        };
        loop {
            match rx.try_recv() {
                Ok(ev) => {
                    if matches!(ev, DebugEvent::Finished) {
                        self.running = false;
                    }
                    out.push(ev);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.running = false;
                    break;
                }
            }
        }
        out
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    /// Stop the debug session (drops cmd_tx, which unblocks the interpreter).
    pub fn stop(&mut self) {
        let had_handle = self.handle.is_some();
        dbg_log(&format!("DebugRunner::stop() — had_handle={had_handle}"));
        self.cmd_tx = None; // dropping the sender unblocks recv() in the interpreter
        self.running = false;
        // Detach rather than join so we never block the UI thread: the interpreter
        // thread exits on its own once it sees cmd_rx is disconnected.
        let _ = self.handle.take();
        self.run_rx = None;
        self.event_rx = None;
        dbg_log("DebugRunner::stop() — done");
    }
}

/// Run the full pipeline with debug channels attached.
fn run_debug_pipeline(
    file_name: String,
    source: String,
    run_tx: Sender<RunMsg>,
    ev_tx: mpsc::Sender<DebugEvent>,
    cmd_rx: mpsc::Receiver<DebugCmd>,
    breakpoints: Breakpoints,
    user_scope: cobolt_runtime::DebugUserScope,
) {
    dbg_log(&format!(
        "pipeline: start file={file_name} source_len={}",
        source.len()
    ));
    let _ = run_tx.send(RunMsg::Output(format!(
        "[DBG] pipeline start — {file_name}"
    )));

    let fmt = detect_format(&source);
    dbg_log(&format!("pipeline: detected format={fmt:?}"));
    let _ = run_tx.send(RunMsg::Output(format!("[DBG] format={fmt:?}")));

    // COPY / REPLACE, as `rcrun run` expands them.
    let tokens = match cobolt_lexer::preprocess_program(&source, std::path::Path::new(&file_name), fmt) {
        Some(exp) => {
            for e in &exp.errors {
                let _ = run_tx.send(RunMsg::Output(format!("copybook error: {e}")));
            }
            cobolt_lexer::tokenize_expansion(&exp)
        }
        None => tokenize(&source, fmt),
    };
    dbg_log("pipeline: tokenize done");
    let _ = run_tx.send(RunMsg::Output("[DBG] tokenize done".to_owned()));

    let parse_result = parse(tokens);
    dbg_log(&format!(
        "pipeline: parse done — {} diagnostics, program={}",
        parse_result.diagnostics.len(),
        parse_result.program.is_some()
    ));
    let _ = run_tx.send(RunMsg::Output(format!(
        "[DBG] parse done — {} diag(s)",
        parse_result.diagnostics.len()
    )));

    for d in &parse_result.diagnostics {
        let severity = match d.severity {
            cobolt_parser::Severity::Error => DiagSeverity::Error,
            cobolt_parser::Severity::Warning => DiagSeverity::Warning,
        };
        let _ = run_tx.send(RunMsg::Diagnostic(DiagMsg::plain(
            severity,
            d.message.clone(),
            d.span.line,
            d.span.col,
        )));
    }

    let program = match parse_result.program {
        Some(p) => p,
        None => {
            dbg_log("pipeline: no program recovered — aborting");
            let _ = run_tx.send(RunMsg::Error(
                "Parse failed — no program recovered.".to_owned(),
            ));
            return;
        }
    };

    // Block debugging a program that still carries hard parse errors.
    if parse_result
        .diagnostics
        .iter()
        .any(|d| d.severity == cobolt_parser::Severity::Error)
    {
        dbg_log("pipeline: hard parse errors — aborting");
        let _ = run_tx.send(RunMsg::Error("Aborting: parse errors found.".to_owned()));
        return;
    }

    dbg_log("pipeline: semantic analysis starting");
    let _ = run_tx.send(RunMsg::Output("[DBG] semantic analysis…".to_owned()));
    let sem = analyze(&program);
    dbg_log(&format!(
        "pipeline: semantic done — {} diag(s) ok={}",
        sem.diagnostics.len(),
        sem.is_ok()
    ));
    let _ = run_tx.send(RunMsg::Output(format!(
        "[DBG] semantic done — {} diag(s)",
        sem.diagnostics.len()
    )));

    for diag in &sem.diagnostics {
        use cobolt_semantic::Severity;
        let severity = match diag.severity {
            Severity::Error => DiagSeverity::Error,
            Severity::Warning => DiagSeverity::Warning,
            Severity::Info => DiagSeverity::Info,
        };
        let _ = run_tx.send(RunMsg::Diagnostic(DiagMsg::plain(
            severity,
            diag.message.clone(),
            diag.span.line,
            diag.span.col,
        )));
    }
    if !sem.is_ok() {
        dbg_log("pipeline: semantic errors — aborting");
        let _ = run_tx.send(RunMsg::Error("Aborting: semantic errors found.".to_owned()));
        return;
    }

    dbg_log("pipeline: creating interpreter");
    let _ = run_tx.send(RunMsg::Output("[DBG] creating interpreter…".to_owned()));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut interp = Interpreter::new_with_debug_channels(program, cmd_rx, ev_tx, breakpoints);
        apply_project_indexed_engine(&mut interp);
        if let Err(e) = apply_project_sql_catalog(&mut interp) {
            let _ = run_tx.send(RunMsg::Output(format!("SQL connections: {e}")));
        }
        interp.set_debug_user_scope(user_scope);
        dbg_log("pipeline: interpreter created, calling run()");
        let r = interp.run();
        dbg_log(&format!("pipeline: run() returned ok={}", r.is_ok()));
        r
    }));

    match result {
        Ok(Ok(())) => {
            dbg_log("pipeline: finished ok");
            let _ = run_tx.send(RunMsg::Finished);
        }
        Ok(Err(e)) if e.is_exit_signal() => {
            dbg_log("pipeline: finished via exit signal");
            let _ = run_tx.send(RunMsg::Finished);
        }
        Ok(Err(e)) => {
            dbg_log(&format!("pipeline: runtime error — {e}"));
            let _ = run_tx.send(RunMsg::Error(e.to_string()));
        }
        Err(_) => {
            dbg_log("pipeline: runtime panic");
            let _ = run_tx.send(RunMsg::Error("Runtime panic".to_owned()));
        }
    }
    dbg_log("pipeline: thread exiting");
}

// ── Helpers ───────────────────────────────────────────────────────────────────

pub(crate) fn detect_format(source: &str) -> SourceFormat {
    SourceFormat::detect(source)
}

#[cfg(test)]
mod stop_tests {
    use super::*;

    /// Stop ends a console run that loops forever: the program stops between
    /// two statements and the run reports Stopped, not an error.
    #[test]
    fn stop_ends_a_looping_console_run() {
        let src = "       IDENTIFICATION DIVISION.\n       PROGRAM-ID. SPIN.\n       PROCEDURE DIVISION.\n\
                   \x20      MAIN-PARA.\n           PERFORM UNTIL 1 = 0\n               CONTINUE\n\
                   \x20          END-PERFORM\n           STOP RUN.\n";
        let (tx, rx) = std::sync::mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let run = std::thread::spawn(move || run_pipeline("spin.cbl".into(), src.into(), tx, flag));
        std::thread::sleep(std::time::Duration::from_millis(200));
        let pressed = std::time::Instant::now();
        stop.store(true, Ordering::Relaxed);
        let deadline = pressed + std::time::Duration::from_secs(5);
        let mut ended = None;
        while ended.is_none() && std::time::Instant::now() < deadline {
            match rx.recv_timeout(std::time::Duration::from_millis(100)) {
                Ok(m @ (RunMsg::Stopped | RunMsg::Finished | RunMsg::Error(_))) => ended = Some(m),
                _ => {}
            }
        }
        assert!(matches!(ended, Some(RunMsg::Stopped)), "Stop ends the run as Stopped: {ended:?}");
        run.join().unwrap();
        println!("Stop: a PERFORM UNTIL 1 = 0 loop ended {} ms after Stop, reported Stopped", pressed.elapsed().as_millis());
    }

    /// Spec 118 T21: a model's key goes in the variable its file names, from the provider at that address and no other.
    #[test]
    fn the_backend_gets_the_key_of_each_model_a_query_asks() {
        let dir = tempfile::tempdir().unwrap();
        let text = cobolt_project_tools::insight_connector::preset("claude_model").unwrap().text.replace("ANTHROPIC_API_KEY", "PRC_T21_TEST_KEY");
        std::fs::create_dir_all(dir.path().join("insights/reference")).unwrap();
        std::fs::write(dir.path().join("insights/reference/claude_model.cconn"), &text).unwrap();
        std::fs::write(dir.path().join("insights/reference/other.cconn"), text.replace("claude_model", "other").replace("api.anthropic.com", "api.anthropic.com.example").replace("PRC_T21_TEST_KEY", "PRC_T21_OTHER_KEY")).unwrap();
        let manifest = dir.path().join("cobolt.toml");
        std::fs::write(&manifest, "[project]\nname = \"T21\"\nversion = \"0.1.0\"\nmain = \"main.cbl\"\n\n[files]\nreferences = [\"insights/reference/claude_model.cconn\", \"insights/reference/other.cconn\"]\n").unwrap();
        let models = [("https://api.openai.com/v1".to_owned(), "wrong".to_owned()), ("https://api.anthropic.com/v1/messages".to_owned(), "right".to_owned())];
        assert_eq!(insight_model_keys(&manifest, &models), [("PRC_T21_TEST_KEY".to_owned(), "right".to_owned())]);
        assert!(insight_model_keys(&manifest, &[]).is_empty());
    }

    /// Spec 117 T70: the Backend gets the key of a REST connection a data source names, and of no other.
    #[test]
    fn a_rest_sources_key_reaches_the_backend_and_no_other_connections_does() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("insights/datasources")).unwrap();
        std::fs::write(
            dir.path().join("insights/datasources/ORDERS.cdsrc"),
            "format = 1\nname = \"ORDERS\"\nkind = \"rest\"\nconnection = \"Shop API\"\npath = \"/orders\"\n\n[table]\nname = \"orders\"\nfrom = \"$\"\n\n[[table.columns]]\nname = \"id\"\ntype = \"integer\"\n",
        )
        .unwrap();
        let manifest = dir.path().join("cobolt.toml");
        std::fs::write(&manifest, "[project]\nname = \"T70\"\nversion = \"0.1.0\"\nmain = \"main.cbl\"\n\n[files]\ndatasources = [\"insights/datasources/ORDERS.cdsrc\"]\n").unwrap();
        let services = [("Shop API", "KEY_SHOP", "one"), ("Billing", "KEY_BILLING", "two")].map(|(a, b, c)| (a.to_owned(), b.to_owned(), c.to_owned()));
        assert_eq!(insight_service_keys(&manifest, &services), [("KEY_SHOP".to_owned(), "one".to_owned())]);
        assert!(insight_service_keys(&manifest, &[]).is_empty());
    }

    /// The Backend the IDE starts gets the open project's SQL credentials from the vault (the Cnd_PRC report: it got
    /// none and could not connect until the developer set `CND_PRC_PROJECT_SQL_CONDOMINIO_USER` and `_PASSWORD` by hand);
    /// a process started in any other folder gets none.
    #[test]
    fn the_backend_of_the_open_project_gets_its_sql_credentials_and_no_other_folder_does() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("Cnd_PRC");
        let other = root.path().join("Other");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let creds = vec![
            ("CND_PRC_PROJECT_SQL_CONDOMINIO_USER".to_owned(), "app".to_owned()),
            ("CND_PRC_PROJECT_SQL_CONDOMINIO_PASSWORD".to_owned(), "s3cret".to_owned()),
        ];
        let recorded = || Some(ProjectSql { manifest: project.join("Cnd_PRC.project.toml"), app: "Cnd_PRC.project".into(), credentials: creds.clone(), models: Vec::new(), services: Vec::new() });
        assert_eq!(sql_credentials_for(recorded(), &project), creds, "the open project's folder");
        assert_eq!(sql_credentials_for(recorded(), &project.join(".").join("..").join("Cnd_PRC")), creds, "spelt another way");
        assert!(sql_credentials_for(recorded(), &other).is_empty(), "another folder");
        assert!(sql_credentials_for(None, &project).is_empty(), "no project open");
        println!("Backend SQL credentials: 2 variables for the open project's folder (2 spellings), none for another folder or with no project");
    }
}
