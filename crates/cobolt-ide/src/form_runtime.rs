// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Form Runtime Engine — Phase 6.
//!
//! `FormRuntime` owns the background interpreter thread that executes a form's
//! generated COBOL, plus the three channels that connect it to the UI thread:
//!
//! ```text
//! UI thread (egui)                    Interpreter thread
//! ─────────────────────────────       ──────────────────────────────────────
//! FormRuntime.send_event()  ────────► COBOL-WAIT-EVENT (blocks on recv)
//! FormRuntime.drain_state() ◄───────  COBOL-SET-PROPERTY (sends StateUpdate)
//! FormRuntime.drain_display()◄──────  DISPLAY statement (sends String)
//! ```
//!
//! The interpreter thread terminates when:
//!  - COBOL executes `STOP RUN`
//!  - The UI sends `FormEvent::quit()` (closing the form window)
//!  - The channel is dropped (UI drops `FormRuntime`)

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{
    mpsc::{self, Receiver},
    Arc, Mutex,
};
use std::thread;
use std::time::{Duration, Instant};

use cobolt_forms::Form;

// Host C — the in-process `FormRuntime` (its own `CtrlState`/`CtrlMeta`, the
// `run-form-ipc` child pump, and the viewport host in app.rs) — was retired by
// spec 042 R4. Run Form executes in the external `rcrun run-form` process
// hosting the shared `cobolt-form-host` window; the control-state type it uses
// is the ONE shared `cobolt_form_host::state::CtrlState` (042 R2).

// ── Helpers ───────────────────────────────────────────────────────────────────
// (The `_Binding*` seed builders that lived here moved to
// `cobolt_form_host::seeding` with the rest of object seeding — 042 R20.)

/// Flatten nested control tree into a flat Vec (pre-order).
fn collect_controls(controls: &[cobolt_forms::Control]) -> Vec<&cobolt_forms::Control> {
    let mut out = Vec::new();
    for c in controls {
        collect_rec(c, &mut out);
    }
    out
}

fn collect_rec<'a>(ctrl: &'a cobolt_forms::Control, out: &mut Vec<&'a cobolt_forms::Control>) {
    out.push(ctrl);
    for child in &ctrl.children {
        collect_rec(child, out);
    }
}

// ── The last words of a program ───────────────────────────────────────────────

/// How long an ended program's output is waited for. The threads that read it end with it, unless
/// something the program started still holds the pipe.
const LAST_WORDS: Duration = Duration::from_secs(2);

/// The threads that read a program's output. The program's end can be seen before they have read what it said last,
/// so a run counts as over only when they are done too (BUG-051).
#[derive(Default)]
struct OutputReaders {
    threads: Vec<thread::JoinHandle<()>>,
    ended: Option<Instant>,
}

impl OutputReaders {
    /// The program has ended: whether all it said has been read, or waited for long enough.
    fn done(&mut self) -> bool {
        let ended = *self.ended.get_or_insert_with(Instant::now);
        self.threads.iter().all(|t| t.is_finished()) || ended.elapsed() >= LAST_WORDS
    }
}

// ── ExternalFormRun ───────────────────────────────────────────────────────────

/// A form running as a fully external `rcrun run-form` process: its own window,
/// its own event loop, its own interpreter. The IDE only spawns it, pipes its
/// stdout into the Output pane, and can kill it — the IDE render loop stays
/// idle while the form runs (and what runs is exactly what `rcrun build`
/// ships: same renderer, same interpreter, separate process).
pub struct ExternalFormRun {
    /// Path to the `.cfrm` file (identifies which form is running).
    pub form_path: PathBuf,
    /// The form's id/name — for Output pane labels.
    pub form_name: String,
    /// True when spawned with `--debug`: the IDE debugger controls the
    /// process over stdin (`@DBG` JSON commands) / stdout (`@DBG` events).
    pub debug: bool,
    child: Child,
    /// Kept only in debug mode, for sending `@DBG` command lines.
    child_stdin: Option<Mutex<ChildStdin>>,
    stdout_rx: Receiver<String>,
    stderr_buf: Arc<Mutex<Vec<String>>>,
    readers: OutputReaders,
    exit_status: Option<std::process::ExitStatus>,
}

/// Diagnostics forwarded to a `rcrun run-form` child, derived from the IDE's
/// debug settings at launch. `env` comes from
/// [`DebugSettings::child_env`](crate::debug_settings::DebugSettings::child_env)
/// — one pair per switch the child understands; `dump_project` is `Some(name)`
/// whenever ANY switch is on, which triggers the per-control diagnostics dump at
/// `/tmp/<name>_diagnostics_dump.log`.
#[derive(Clone, Default)]
pub struct RunDiagnostics {
    pub env: Vec<(&'static str, String)>,
    pub dump_project: Option<String>,
}

/// The folder a Run Form (or Debug Form) process starts in: the project's — the folder of
/// the manifest the form belongs to, the same anchor `rcrun` resolves the form's assets
/// against — or, for a `.cfrm` outside any project, the form's own folder.
///
/// It inherited the IDE's, which is wherever the IDE was started: the repository root for
/// `./target/release/cobolt-ide`, `/` for an IDE opened from the Finder. A program's
/// relative paths followed it — PowerCloud's `data/cache/…` photo landed in the repository
/// instead of the project (operator, 2026-10-18), and from `/` it cannot be written at all.
/// A built application already starts beside its own binary.
pub(crate) fn run_form_dir(form_path: &std::path::Path) -> Option<PathBuf> {
    cobolt_compiler::find_project_manifest(form_path)
        .and_then(|m| m.parent().map(|p| p.to_path_buf()))
        .or_else(|| form_path.parent().map(|p| p.to_path_buf()))
        .filter(|d| d.is_dir())
}

/// The bundled `rcrun` sitting next to the running executable.
///
/// `EXE_SUFFIX` is empty on Unix and `".exe"` on Windows, where the sibling is
/// `rcrun.exe`: spelling the name without it missed the bundled binary entirely,
/// so Run Form fell back to a bare PATH lookup and only worked if the developer
/// happened to have rcrun on PATH. The rest of the tree already handles both
/// names (see `project_model::…` and the compiler's `rcrun_name`).
fn sibling_rcrun(exe: &std::path::Path) -> PathBuf {
    exe.with_file_name(format!("rcrun{}", std::env::consts::EXE_SUFFIX))
}

/// Window-effect spawn args (spec 038, plan D2): the IDE resolves project
/// settings × the form's opt-out × the kill-switch BEFORE spawning, so the
/// child stays project-file-agnostic. `entrance`/`exit` are
/// `FxSpec::format()` triples (`id:ms:easing`).
pub struct FormFxArgs {
    pub entrance: String,
    pub exit: String,
    pub restore: bool,
}

/// Resolve the effect spawn args from project settings × the form's opt-out
/// × the machine kill-switch (038 R3/R14, plan D2). `None` when nothing
/// would play — the child then receives no `--fx-*` args at all.
pub fn resolve_fx_args(
    project: Option<&crate::project_model::CoboltProject>,
    form_effects_on: bool,
    kill_switch: bool,
) -> Option<FormFxArgs> {
    let p = project?;
    if !form_effects_on || kill_switch {
        return None;
    }
    let entrance = p.entrance_fx();
    let exit = p.exit_fx();
    if !entrance.is_active() && !exit.is_active() {
        return None;
    }
    Some(FormFxArgs {
        entrance: entrance.format(),
        exit: exit.format(),
        restore: p.forms.entrance_on_restore,
    })
}

/// `rcrun run-form`'s env var name for a resolved Google Maps API key (spec
/// 039 T12/R23) — kept in sync with `cobolt-cli/src/form_gui.rs`'s constant
/// of the same name, since the two crates don't share this module.
pub const GOOGLE_MAPS_API_KEY_ENV: &str = "COBOLT_GOOGLE_MAPS_API_KEY";

/// `Some((env var, key))` when `form` has at least one Maps control and the
/// project has a Google Maps API key configured — the secret the IDE passes
/// to the `rcrun run-form` child's environment, never to disk.
pub fn resolve_maps_api_key_secret(
    form: &Form,
    llm: &crate::llm::LlmConfig,
) -> Option<(&'static str, String)> {
    let key = llm.api_keys.get(crate::llm::GOOGLE_MAPS_API_KEY_SLOT)?;
    if key.trim().is_empty() {
        return None;
    }
    let has_maps = collect_controls(&form.controls)
        .iter()
        .any(|c| c.control_type == cobolt_forms::ControlType::Maps);
    has_maps.then(|| (GOOGLE_MAPS_API_KEY_ENV, key.clone()))
}

/// `rcrun run-form`'s env var name for a resolved Google Custom Search API
/// key (spec 039 T15/R30) — kept in sync with `cobolt-cli/src/form_gui.rs`'s
/// constant of the same name.
pub const GOOGLE_SEARCH_API_KEY_ENV: &str = "COBOLT_GOOGLE_SEARCH_API_KEY";

/// `Some((env var, key))` when `form` has at least one WebSearch control and
/// the project has a Google Custom Search API key configured. Mirrors
/// `resolve_maps_api_key_secret` above.
pub fn resolve_search_api_key_secret(
    form: &Form,
    llm: &crate::llm::LlmConfig,
) -> Option<(&'static str, String)> {
    let key = llm
        .api_keys
        .get(crate::llm::GOOGLE_CUSTOM_SEARCH_API_KEY_SLOT)?;
    if key.trim().is_empty() {
        return None;
    }
    let has_web_search = collect_controls(&form.controls)
        .iter()
        .any(|c| c.control_type == cobolt_forms::ControlType::WebSearch);
    has_web_search.then(|| (GOOGLE_SEARCH_API_KEY_ENV, key.clone()))
}

/// One `(env var, key)` per named REST connection this form actually uses and
/// for which a key is stored.
///
/// Same discipline as the two resolvers above: a key is only handed to the
/// child when a control on this form needs it. A form that uses no connection
/// receives none, so a running form's environment never carries credentials it
/// has no use for.
pub fn resolve_connection_key_secrets(
    form: &Form,
    llm: &crate::llm::LlmConfig,
    catalogue: &cobolt_forms::connections::Catalogue,
) -> Vec<(String, String)> {
    let used: std::collections::BTreeSet<String> = collect_controls(&form.controls)
        .iter()
        .filter_map(|c| cobolt_forms::connections::configuration_id(c))
        .collect();
    used.into_iter()
        // A dangling reference names no connection, so there is no key to send;
        // the host reports it when the form starts. Either kind counts — a
        // `Configuration` id is unique across the catalogue.
        .filter(|id| {
            catalogue.rest.iter().any(|c| &c.id == id)
                || catalogue.search.iter().any(|c| &c.id == id)
        })
        .filter_map(|id| {
            let slot = cobolt_forms::connections::connection_key_slot(&id);
            let key = llm.api_keys.get(&slot)?;
            (!key.trim().is_empty()).then(|| {
                (
                    cobolt_forms::connections::connection_key_env(&id),
                    key.clone(),
                )
            })
        })
        .collect()
}

/// Every LOCAL control credential this form needs, as `(env name, value)`.
///
/// The sibling of [`resolve_connection_key_secrets`] for a control that is NOT
/// bound to a named connection. Its key lives in the machine-local store under
/// the control's own slot — never in the `.cfrm`, which refuses to carry one —
/// so this is the only way it reaches the running form.
///
/// A control whose credential property is absent asks for nothing: the slot is
/// consulted only for the three properties that hold one.
pub fn resolve_control_key_secrets(
    form: &Form,
    llm: &crate::llm::LlmConfig,
) -> Vec<(String, String)> {
    collect_controls(&form.controls)
        .iter()
        .filter(|c| {
            cobolt_forms::connections::CREDENTIAL_PROPS
                .iter()
                .any(|p| c.get_prop(p).is_some())
        })
        // A bound control takes the CONNECTION's key; its local slot, if one
        // was ever filled, is not what the developer chose.
        .filter(|c| cobolt_forms::connections::configuration_id(c).is_none())
        .filter_map(|c| {
            let slot = cobolt_forms::connections::control_key_slot(&form.name, &c.id);
            let key = llm.api_keys.get(&slot)?;
            (!key.trim().is_empty()).then(|| {
                (
                    cobolt_forms::connections::control_key_env(&form.name, &c.id),
                    key.clone(),
                )
            })
        })
        .collect()
}

/// The machine's configured model providers, as an `AgentObject` sees them.
///
/// Built from the Model Providers Manager's own records, so there is exactly
/// one place a provider is configured and one place its key is entered.
pub fn agent_connections(
    llm: &crate::llm::LlmConfig,
) -> Vec<cobolt_forms::connections::AgentConnection> {
    // `configured_providers()`, NOT the `provider_configs` field. A provider
    // becomes usable by having a key on file (or, for local Ollama, an
    // endpoint) — `provider_is_configured`'s own definition, and exactly what
    // the Model Providers Manager produces: it writes the key to
    // `providerkey::<id>` and never calls `ensure_provider_config`. Reading the
    // raw field listed nothing, so the AgentObject dropdown was empty and a
    // bound control resolved to nothing even with a valid key (operator,
    // 2026-09-08: "agentobject is not using the defined model provider even
    // with a valid api key").
    llm.configured_providers()
        .into_iter()
        .map(|id| {
            let label = crate::llm::PROVIDERS
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.label.to_owned())
                .unwrap_or_else(|| id.clone());
            let endpoint = llm.provider_endpoint(&id);
            cobolt_forms::connections::AgentConnection::new(id, label, endpoint)
        })
        .collect()
}

/// The providers themselves, plus a key for each one this form actually binds
/// to.
///
/// Two different journeys ending in the same child environment: the providers
/// as one JSON variable, each key as its own. Only the providers this form
/// uses contribute a key, so a running form never carries credentials it has
/// no use for — the rule the Maps and Search keys already follow.
pub fn resolve_agent_secrets(
    form: &Form,
    llm: &crate::llm::LlmConfig,
) -> Vec<(String, String)> {
    let providers = agent_connections(llm);
    let bound: std::collections::BTreeSet<String> = collect_controls(&form.controls)
        .iter()
        .filter(|c| c.control_type == cobolt_forms::ControlType::AgentObject)
        .filter_map(|c| cobolt_forms::connections::configuration_id(c))
        .collect();
    if bound.is_empty() {
        return Vec::new();
    }
    let mut out = vec![(
        cobolt_forms::connections::AGENT_PROVIDERS_ENV.to_owned(),
        cobolt_forms::connections::agent_to_json(&providers),
    )];
    for id in bound {
        // The key lives where the Model Providers Manager put it — this is the
        // reuse the whole change is for: no second copy, no key on the form.
        // Through the accessor, so this cannot drift from where the Manager
        // writes it. Local Ollama legitimately has none.
        let key = llm.provider_api_key(&id);
        if key.trim().is_empty() {
            continue;
        }
        out.push((cobolt_forms::connections::connection_key_env(&id), key));
    }
    out
}

/// Every credential a set of forms needs, de-duplicated by variable name.
///
/// Takes **forms**, plural, deliberately. A process does not run one form: a
/// shell loads others into its ContentPane and a form can open another in its
/// own window, and those are read from disk long after launch by code that
/// cannot go back and ask for a key. Resolving from the launched form alone
/// left an embedded AgentObject or WebSearch with nothing (operator,
/// 2026-09-08: "works when standalone, but fails when embedded in a form").
pub fn credential_env_for(
    forms: &[Form],
    llm: &crate::llm::LlmConfig,
    catalogue: &cobolt_forms::connections::Catalogue,
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for form in forms {
        let from_form = resolve_maps_api_key_secret(form, llm)
            .into_iter()
            .chain(resolve_search_api_key_secret(form, llm))
            .map(|(name, value)| (name.to_owned(), value))
            .chain(resolve_connection_key_secrets(form, llm, catalogue))
            .chain(resolve_control_key_secrets(form, llm))
            .chain(resolve_agent_secrets(form, llm));
        for (name, value) in from_form {
            if !out.iter().any(|(n, _)| n == &name) {
                out.push((name, value));
            }
        }
    }
    out
}

/// Spec 087 R33 — the user names and passwords of the project's SQL
/// connections, from the IDE's credential vault, as the `<APP>_SQL_<NAME>_USER`
/// / `_PASSWORD` variables a run reads them through. Run Form passes them to
/// its process; the in-process runner hands them to the catalog.
pub fn sql_credential_env(
    app: &str,
    connections: &[cobolt_forms::connections::SqlConnection],
    llm: &crate::llm::LlmConfig,
) -> Vec<(String, String)> {
    use cobolt_forms::connections::{sql_credential_slot, sql_env_var};
    let mut out = Vec::new();
    for c in connections {
        for part in ["user", "password"] {
            if let Some(v) = llm.api_keys.get(&sql_credential_slot(app, &c.name, part)).filter(|v| !v.is_empty()) {
                out.push((sql_env_var(app, &c.name, part), v.clone()));
            }
        }
    }
    out
}

/// Spec 087 R33 — a renamed SQL connection keeps its credentials: both vault
/// slots move to the new name. A connection removed takes them with it
/// (`to` = `None`).
pub fn move_sql_credentials(llm: &mut crate::llm::LlmConfig, app: &str, from: &str, to: Option<&str>) {
    use cobolt_forms::connections::sql_credential_slot;
    for part in ["user", "password"] {
        let old = sql_credential_slot(app, from, part);
        match to {
            Some(to) => {
                let new = sql_credential_slot(app, to, part);
                if old != new {
                    llm.rekey_credential(&old, &new);
                }
            }
            None => llm.withdraw_api_key(&old),
        }
    }
}

impl ExternalFormRun {
    /// Spawn `rcrun run-form <cfrm> <cbl>`. Looks for `rcrun` next to the
    /// current executable first (bundle + target/debug layouts), then in PATH.
    pub fn spawn(
        form_path: PathBuf,
        form_name: String,
        cbl_path: &std::path::Path,
        theme_default: Option<&str>,
        project_icon: Option<&std::path::Path>,
        debug: bool,
        diagnostics: &RunDiagnostics,
        fx: Option<&FormFxArgs>,
        secrets: &[(String, String)],
        // The project's default indexed engine ("" = the runtime's own). Only
        // governs files the form CREATES; an existing container names its own.
        indexed_engine: Option<&str>,
        // The project's focus ring: on/off, colour ("" = the renderer's
        // default) and whether it pulses. `None` passes nothing, which is the
        // renderer's default ring.
        focus_ring: Option<(bool, &str, bool)>,
    ) -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|e| format!("failed to get current exe: {e}"))?;
        let rcrun_path = sibling_rcrun(&exe);

        let work_dir = run_form_dir(&form_path);
        let spawn_with = |program: &std::path::Path| {
            let mut cmd = Command::new(program);
            cmd.arg("run-form").arg(&form_path).arg(cbl_path);
            if let Some(dir) = &work_dir {
                cmd.current_dir(dir);
            }
            // Only the main form starts an application — except under the
            // designer, which is the one place where running any form on
            // demand is the point. `rcrun` refuses a non-main form without
            // this, so Run Form on a secondary form is IDE-only by
            // construction.
            cmd.arg("--designer");
            if let Some(id) = theme_default {
                cmd.arg("--theme-default").arg(id);
            }
            if let Some(icon) = project_icon {
                cmd.arg("--icon").arg(icon);
            }
            // The project's default indexed engine. Only governs files the form
            // CREATES — an existing container names its own engine — so passing
            // it can never make a form fail to open data it opened yesterday.
            if let Some(engine) = indexed_engine {
                if !engine.trim().is_empty() {
                    cmd.arg("--indexed-engine").arg(engine);
                }
            }
            if let Some((enabled, color, pulse)) = focus_ring {
                if !enabled {
                    cmd.arg("--no-focus-ring");
                }
                if !color.trim().is_empty() {
                    cmd.arg("--focus-ring").arg(color.trim());
                }
                if pulse {
                    cmd.arg("--focus-pulse");
                }
            }
            // 038 — window effects, already resolved by the IDE.
            if let Some(fx) = fx {
                cmd.arg("--fx-entrance").arg(&fx.entrance);
                cmd.arg("--fx-exit").arg(&fx.exit);
                if fx.restore {
                    cmd.arg("--fx-restore");
                }
            }
            if debug {
                cmd.arg("--debug");
            }
            // Drive the child's diagnostics from the IDE's debug settings. The
            // booleans are set explicitly (including "0") so the setting is
            // authoritative over any value inherited from the IDE's own env.
            for (name, value) in &diagnostics.env {
                cmd.env(name, value);
            }
            // Credentials resolved IDE-side (e.g. the Maps API key, spec 039
            // T12/R23) — never written to the `.cfrm`/`.cbl`/project file, so
            // they only ever exist in this child's environment.
            for (name, value) in secrets {
                cmd.env(name, value);
            }
            // When ANY diagnostic is on, ask the child to write the per-control
            // diagnostics dump; pass the project name so it lands at
            // /tmp/<project>_diagnostics_dump.log.
            if let Some(project) = diagnostics.dump_project.as_deref() {
                cmd.arg("--diagnostics-dump").arg(project);
            }
            // stdin carries `@DBG` command lines in debug mode only.
            cmd.stdin(if debug { Stdio::piped() } else { Stdio::null() })
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
        };
        let mut child = spawn_with(&rcrun_path)
            .or_else(|_| spawn_with(std::path::Path::new("rcrun")))
            .map_err(|e| {
                format!(
                    "failed to spawn rcrun run-form: {e}. Make sure rcrun is next to the \
                     IDE executable or in PATH."
                )
            })?;
        Ok(Self::from_child(child, form_path, form_name, debug))
    }

    /// Spawn a BUILT application as the debuggee instead of `rcrun run-form`.
    ///
    /// A program containing `EXEC RUST` can only be debugged this way. Its
    /// blocks are compiled into the binary and the plain interpreter's registry
    /// is empty, so the process that CAN execute a block is the built one — and
    /// it speaks the same `@DBG` stdio protocol (the link lives in
    /// `cobolt-form-host`, shared by both). Everything downstream — the event
    /// routing, `send_debug`, exit handling — is therefore unchanged: this is
    /// the same `ExternalFormRun` the debugger has always driven, running a
    /// different program.
    ///
    /// `debug` is what turns the link on in the child (`COBOLT_DEBUG_SESSION`);
    /// without it a compiled application must not touch stdin, or `ACCEPT`
    /// would find the debugger's reader thread holding it.
    pub fn spawn_built(
        binary: &std::path::Path,
        form_path: PathBuf,
        form_name: String,
        debug: bool,
        envs: Vec<(String, String)>,
    ) -> std::io::Result<Self> {
        let mut cmd = Command::new(binary);
        cmd.current_dir(binary.parent().unwrap_or(Path::new(".")))
            .envs(envs);
        if debug {
            cmd.env(cobolt_runtime::DEBUG_SESSION_ENV, "1");
        }
        let child = cmd
            .stdin(if debug { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        Ok(Self::from_child(child, form_path, form_name, debug))
    }

    /// Attach the reader threads and build the run record. Shared by both
    /// spawns so the two debuggees cannot drift in how their output is handled.
    fn from_child(
        mut child: Child,
        form_path: PathBuf,
        form_name: String,
        debug: bool,
    ) -> Self {
        let child_stdin = child.stdin.take().map(Mutex::new);

        let mut readers = OutputReaders::default();
        // stdout → line channel (drained into the Output pane each frame).
        let (out_tx, stdout_rx) = mpsc::channel::<String>();
        if let Some(stdout) = child.stdout.take() {
            readers.threads.push(thread::spawn(move || {
                use std::io::BufRead;
                let reader = std::io::BufReader::new(stdout);
                for line in reader.lines().map_while(Result::ok) {
                    if out_tx.send(line).is_err() {
                        break;
                    }
                }
            }));
        }

        // stderr → buffered (surfaced in a modal if the process exits non-zero).
        let stderr_buf: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        if let Some(stderr) = child.stderr.take() {
            let buf = Arc::clone(&stderr_buf);
            readers.threads.push(thread::spawn(move || {
                use std::io::BufRead;
                let reader = std::io::BufReader::new(stderr);
                for line in reader.lines().map_while(Result::ok) {
                    if let Ok(mut b) = buf.lock() {
                        b.push(line);
                    }
                }
            }));
        }

        Self {
            form_path,
            form_name,
            debug,
            child,
            child_stdin,
            stdout_rx,
            stderr_buf,
            readers,
            exit_status: None,
        }
    }

    /// Send a debug command to the process as an `@DBG <json>` stdin line
    /// (debug mode only; silently ignored otherwise).
    pub fn send_debug(&self, cmd: &cobolt_runtime::RemoteDebugCmd) {
        self.send_debug_to(None, cmd)
    }

    /// Send a command to **one** of the forms in the debuggee process
    /// (spec 061). `target` is a supervisor handle; `None` means the root
    /// form, which is what every caller predating multi-form debugging meant.
    pub fn send_debug_to(&self, target: Option<&str>, cmd: &cobolt_runtime::RemoteDebugCmd) {
        let Some(stdin) = &self.child_stdin else {
            return;
        };
        let msg = cobolt_runtime::RemoteDebugMsg {
            target: target.map(str::to_owned),
            cmd: cmd.clone(),
        };
        let Ok(json) = serde_json::to_string(&msg) else {
            return;
        };
        if let Ok(mut guard) = stdin.lock() {
            let _ = writeln!(guard, "@DBG {json}");
            let _ = guard.flush();
        }
    }

    /// Drain DISPLAY / stdout lines produced since the last call.
    pub fn drain_output(&self) -> Vec<String> {
        self.stdout_rx.try_iter().collect()
    }

    /// OS process id of the `rcrun run-form` child — for the Run-Form
    /// Inspector's per-form CPU chart.
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Poll the child: `true` while the process is alive, or its last output is being read. Caches the exit
    /// status once the process ends.
    pub fn is_running(&mut self) -> bool {
        if self.exit_status.is_some() {
            return !self.readers.done();
        }
        match self.child.try_wait() {
            Ok(Some(status)) => {
                self.exit_status = Some(status);
                !self.readers.done()
            }
            Ok(None) => true,
            Err(_) => false,
        }
    }

    /// If the process exited with a failure, return its stderr as one message.
    pub fn take_exit_error(&mut self) -> Option<String> {
        let failed = self.exit_status.map(|s| !s.success()).unwrap_or(false);
        if !failed {
            return None;
        }
        let lines = self
            .stderr_buf
            .lock()
            .map(|b| b.clone())
            .unwrap_or_default();
        // Warnings alone don't constitute the error message; but on a failed
        // exit everything stderr said is the best diagnostic we have.
        Some(if lines.is_empty() {
            format!("Form '{}' exited with an error.", self.form_name)
        } else {
            lines.join("\n")
        })
    }

    /// Kill the external process (Stop button / window replaced by a re-run).
    pub fn stop(&mut self) {
        if self.exit_status.is_none() {
            let _ = self.child.kill();
            if let Ok(status) = self.child.wait() {
                self.exit_status = Some(status);
            }
            // Stopped on purpose: its last words are not waited for.
            self.readers.threads.clear();
        }
    }
}

impl Drop for ExternalFormRun {
    fn drop(&mut self) {
        // Never leave an orphaned form window running after the IDE exits.
        if self.exit_status.is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

// ── A launched BUILT binary (spec 041 T13 run path) ──────────────────────────

/// A compiled application started by Run, tracked for its whole life.
///
/// This exists because `launch_built_binary` used to `spawn()` and drop the
/// `Child` on the floor: no stderr, no exit detection, stdio inherited into the
/// IDE where nobody can see it. A built program that died at startup left the
/// IDE saying "starting the built program" with a green semaphore — the exact
/// "nothing anywhere" the operator reported, undiagnosable because the evidence
/// was discarded at the moment it was produced. Same shape as
/// [`ExternalFormRun`], minus the debug stdin.
pub struct BuiltAppRun {
    /// The form whose Run started this (tree semaphore + replace-on-re-Run).
    pub form_path: PathBuf,
    /// Display name for Output-panel lines.
    pub name: String,
    child: Child,
    /// Live stdout+stderr lines, merged (stderr prefixed) — drained per frame.
    output_rx: mpsc::Receiver<String>,
    /// stderr kept separately too, for the exit report.
    stderr_buf: Arc<Mutex<Vec<String>>>,
    readers: OutputReaders,
    exit_status: Option<std::process::ExitStatus>,
}

impl BuiltAppRun {
    /// Spawn `binary` with both pipes captured and reader threads attached.
    pub fn spawn(
        binary: &Path,
        form_path: PathBuf,
        envs: Vec<(String, String)>,
    ) -> std::io::Result<Self> {
        let mut child = Command::new(binary)
            .current_dir(binary.parent().unwrap_or(Path::new(".")))
            .envs(envs)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;

        let mut readers = OutputReaders::default();
        let (tx, output_rx) = mpsc::channel::<String>();
        if let Some(stdout) = child.stdout.take() {
            let tx = tx.clone();
            readers.threads.push(thread::spawn(move || {
                use std::io::BufRead;
                for line in std::io::BufReader::new(stdout).lines().map_while(Result::ok) {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            }));
        }
        let stderr_buf: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        if let Some(stderr) = child.stderr.take() {
            let buf = Arc::clone(&stderr_buf);
            readers.threads.push(thread::spawn(move || {
                use std::io::BufRead;
                for line in std::io::BufReader::new(stderr).lines().map_while(Result::ok) {
                    if let Ok(mut b) = buf.lock() {
                        b.push(line.clone());
                    }
                    if tx.send(format!("⚠ {line}")).is_err() {
                        break;
                    }
                }
            }));
        }

        let name = binary
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "built program".to_owned());
        Ok(Self {
            form_path,
            name,
            child,
            output_rx,
            stderr_buf,
            readers,
            exit_status: None,
        })
    }

    /// OS process id, reported so the operator can SEE something started.
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Everything the program printed since the last call.
    pub fn drain_output(&self) -> Vec<String> {
        self.output_rx.try_iter().collect()
    }

    /// `true` while the process is alive, or its last output is being read; caches the exit status once it ends.
    pub fn is_running(&mut self) -> bool {
        if self.exit_status.is_some() {
            return !self.readers.done();
        }
        match self.child.try_wait() {
            Ok(Some(status)) => {
                self.exit_status = Some(status);
                !self.readers.done()
            }
            Ok(None) => true,
            Err(_) => false,
        }
    }

    /// After exit: `None` for success, `Some(report)` for a failure — the exit
    /// code plus whatever stderr said, which is the best diagnostic there is.
    pub fn exit_error(&self) -> Option<String> {
        let status = self.exit_status?;
        if status.success() {
            return None;
        }
        let code = match status.code() {
            Some(c) => c.to_string(),
            None => {
                // Name the signal — "killed by signal" alone cost a diagnostic
                // round-trip when the answer (SIGKILL: macOS code-signing kill
                // after an in-place binary overwrite) was in the number.
                #[cfg(unix)]
                {
                    use std::os::unix::process::ExitStatusExt;
                    match status.signal() {
                        Some(9) => "killed by SIGKILL (9) — if this happened right \
                                    after a build, the binary was overwritten in \
                                    place (fixed in 1.60.19: rebuild)"
                            .to_owned(),
                        Some(n) => format!("killed by signal {n}"),
                        None => "killed by signal".to_owned(),
                    }
                }
                #[cfg(not(unix))]
                {
                    "killed by signal".to_owned()
                }
            }
        };
        let lines = self.stderr_buf.lock().map(|b| b.clone()).unwrap_or_default();
        Some(if lines.is_empty() {
            format!("exit {code} — the program printed nothing on stderr")
        } else {
            format!("exit {code}\n{}", lines.join("\n"))
        })
    }

    /// Kill the process (a re-Run replaces the previous instance).
    pub fn stop(&mut self) {
        if self.exit_status.is_none() {
            let _ = self.child.kill();
            if let Ok(status) = self.child.wait() {
                self.exit_status = Some(status);
            }
            // Stopped on purpose: its last words are not waited for.
            self.readers.threads.clear();
        }
    }
}

impl Drop for BuiltAppRun {
    fn drop(&mut self) {
        // Never leave an orphaned built application running after the IDE exits.
        if self.exit_status.is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[cfg(test)]
mod run_form_dir_tests {
    use super::*;

    /// A form of a project runs in the project's folder, wherever the IDE was started; a
    /// loose form runs in its own folder.
    #[test]
    fn a_form_runs_in_its_projects_folder() {
        let root = std::env::temp_dir().join(format!("prc-run-dir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("Shop");
        std::fs::create_dir_all(project.join("forms")).unwrap();
        std::fs::write(project.join("Shop.project.toml"), "[project]\nname = \"Shop\"\n").unwrap();
        let form = project.join("forms").join("main-form.cfrm");
        std::fs::write(&form, "<Form/>").unwrap();
        assert_eq!(run_form_dir(&form).as_deref(), Some(project.as_path()), "the manifest's folder, not forms/");

        let loose = root.join("elsewhere");
        std::fs::create_dir_all(&loose).unwrap();
        let alone = loose.join("scratch.cfrm");
        std::fs::write(&alone, "<Form/>").unwrap();
        assert_eq!(run_form_dir(&alone).as_deref(), Some(loose.as_path()), "a loose form: its own folder");
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod sql_credential_tests {
    use super::*;
    use cobolt_forms::connections::{sql_credential_slot, SqlConnection};

    /// R33 — a rename moves both credentials to the new name; the run then
    /// receives them under the new name's variables, and nothing remains
    /// under the old one.
    #[test]
    fn rename_moves_credentials() {
        let mut llm = crate::llm::LlmConfig::defaults();
        llm.store_api_key(sql_credential_slot("Shop", "SALES", "user"), "clerk");
        llm.store_api_key(sql_credential_slot("Shop", "SALES", "password"), "s3cret");
        move_sql_credentials(&mut llm, "Shop", "SALES", Some("Sales-2026"));
        let env = sql_credential_env("Shop", &[SqlConnection::new("Sales-2026")], &llm);
        assert_eq!(
            env,
            [
                ("SHOP_SQL_SALES_2026_USER".to_string(), "clerk".to_string()),
                ("SHOP_SQL_SALES_2026_PASSWORD".to_string(), "s3cret".to_string())
            ]
        );
        assert!(sql_credential_env("Shop", &[SqlConnection::new("SALES")], &llm).is_empty(), "nothing left under the old name");
        move_sql_credentials(&mut llm, "Shop", "Sales-2026", None);
        assert!(sql_credential_env("Shop", &[SqlConnection::new("Sales-2026")], &llm).is_empty(), "removal takes them");
    }
}

#[cfg(test)]
mod agent_provider_tests {
    use super::*;
    use crate::llm::{provider_key_slot, LlmConfig};

    /// **A form that is not the launched one still gets its credentials.**
    ///
    /// This is the embedded-form defect, pinned. The process opens the shell,
    /// then loads a child form into its ContentPane — and that child's
    /// WebSearch is bound to a connection the shell never mentions. Resolving
    /// from the launched form alone put nothing in the environment for it, so
    /// the control worked standalone and did nothing embedded.
    #[test]
    fn a_child_forms_connection_key_is_provisioned_too() {
        use cobolt_forms::{connections::SearchConnection, Control, ControlType, Form, PropValue};

        let conn = SearchConnection::new("aaaa-bbbb", "Brave");
        let mut llm = LlmConfig::defaults();
        llm.store_api_key(
            cobolt_forms::connections::connection_key_slot(&conn.id),
            "brave-secret",
        );
        let catalogue = cobolt_forms::connections::Catalogue {
            rest: Vec::new(),
            search: vec![conn.clone()],
            agent: Vec::new(),
            aws: Vec::new(),
        };

        // The shell: no service controls at all.
        let shell = Form::new("SHELL", "Shell", 800, 600);

        // The child, loaded later, carrying the bound control.
        let mut child = Form::new("CHILD", "Child", 400, 300);
        let mut ws = Control::new("Web-Find", ControlType::WebSearch, 0, 0);
        ws.set_prop("Configuration", PropValue::String(conn.id.clone()));
        child.controls.push(ws);

        let want = cobolt_forms::connections::connection_key_env(&conn.id);

        // The launched form alone — what the code used to do.
        let launched_only = credential_env_for(std::slice::from_ref(&shell), &llm, &catalogue);
        assert!(
            !launched_only.iter().any(|(n, _)| n == &want),
            "the shell needs no key of its own — this is why the bug was invisible"
        );

        // Every form the project contains — what it does now.
        let all = credential_env_for(&[shell, child], &llm, &catalogue);
        assert_eq!(
            all.iter().find(|(n, _)| n == &want).map(|(_, v)| v.as_str()),
            Some("brave-secret"),
            "a child form's connection key must reach the process that will open it"
        );
    }

    /// **A control on its OWN settings still gets its key — from the store,
    /// never from the form file.**
    ///
    /// The whole journey in one place, because its two ends live in different
    /// crates and neither is any use alone: the IDE writes the typed key to the
    /// machine-local store under the control's slot, resolves it to an
    /// environment variable here, and the form host reads that variable back
    /// onto the property the control actually uses.
    ///
    /// Before this, a local key had exactly one home — the `.cfrm` — which is
    /// how an Ollama key reached a public `origin/main` (`f2541c9`).
    #[test]
    fn a_local_controls_key_travels_by_the_store_not_the_form_file() {
        use cobolt_forms::{Control, ControlType, Form, PropValue};

        let mut form = Form::new("AGENT-FORM", "Agent", 800, 600);
        let mut agent = Control::new("Agent-Helper", ControlType::AgentObject, 0, 0);
        // Local settings: no `Configuration`, and the property empty — which is
        // all a saved form can ever carry.
        agent.set_prop("AgentAPIKey", PropValue::String(String::new()));
        form.controls.push(agent);

        let mut llm = LlmConfig::defaults();
        let slot = cobolt_forms::connections::control_key_slot(&form.name, "Agent-Helper");
        llm.store_api_key(slot.clone(), "ollama-secret");
        let empty = cobolt_forms::connections::Catalogue {
            rest: Vec::new(),
            search: Vec::new(),
            agent: Vec::new(),
            aws: Vec::new(),
        };

        let want = cobolt_forms::connections::control_key_env(&form.name, "Agent-Helper");
        let env = credential_env_for(std::slice::from_ref(&form), &llm, &empty);
        assert_eq!(
            env.iter().find(|(n, _)| n == &want).map(|(_, v)| v.as_str()),
            Some("ollama-secret"),
            "the local key must be published to the child process: {env:?}"
        );

        // Withdrawing it is a real withdrawal: the box was cleared, so nothing
        // is published and the form authenticates with nothing.
        llm.withdraw_api_key(&slot);
        let env = credential_env_for(std::slice::from_ref(&form), &llm, &empty);
        assert!(
            !env.iter().any(|(n, _)| n == &want),
            "a withdrawn key must stop being published: {env:?}"
        );
    }

    /// A control BOUND to a connection takes the connection's key, never a
    /// local one left over from before it was bound. Two keys for one control
    /// is exactly the proliferation the connections exist to end.
    #[test]
    fn a_bound_control_ignores_a_stale_local_key() {
        use cobolt_forms::{connections::SearchConnection, Control, ControlType, Form, PropValue};

        let conn = SearchConnection::new("cccc-dddd", "Brave");
        let mut form = Form::new("SEARCH-FORM", "Search", 800, 600);
        let mut ws = Control::new("Web-Find", ControlType::WebSearch, 0, 0);
        ws.set_prop("ApiKey", PropValue::String(String::new()));
        ws.set_prop("Configuration", PropValue::String(conn.id.clone()));
        form.controls.push(ws);

        let mut llm = LlmConfig::defaults();
        llm.store_api_key(
            cobolt_forms::connections::connection_key_slot(&conn.id),
            "the-connections-key",
        );
        llm.store_api_key(
            cobolt_forms::connections::control_key_slot(&form.name, "Web-Find"),
            "a-stale-local-key",
        );
        let catalogue = cobolt_forms::connections::Catalogue {
            rest: Vec::new(),
            search: vec![conn.clone()],
            agent: Vec::new(),
            aws: Vec::new(),
        };

        let env = credential_env_for(std::slice::from_ref(&form), &llm, &catalogue);
        assert!(
            !env.iter()
                .any(|(_, v)| v == "a-stale-local-key"),
            "a bound control must not carry its old local key: {env:?}"
        );
        assert!(
            env.iter().any(|(_, v)| v == "the-connections-key"),
            "…and must carry the connection's: {env:?}"
        );
    }

    /// **A provider configured the way the Model Providers Manager configures
    /// one shows up for an AgentObject to bind to.**
    ///
    /// This is the contract that was got wrong. `agent_connections` iterated
    /// the raw `provider_configs` field, which is only ever populated by
    /// `ensure_provider_config` — and the Manager never calls it. It stores the
    /// key at `providerkey::<id>` and nothing else. So a developer who added
    /// Anthropic and pasted a valid key saw an EMPTY dropdown, and a control
    /// already bound resolved to nothing (operator, 2026-09-08).
    ///
    /// The question to ask is `provider_is_configured`, which is what
    /// `configured_providers()` asks. This test configures a provider exactly
    /// as the Manager does — a key, no `ProviderConfig` record — and would
    /// have failed before the fix.
    #[test]
    fn a_provider_with_only_a_key_is_offered_to_an_agent() {
        let mut llm = LlmConfig::defaults();
        // Not "empty": local Ollama needs no key and is always usable, which
        // is the next test. Anthropic specifically is not yet configured.
        assert!(
            !agent_connections(&llm).iter().any(|c| c.id == "anthropic"),
            "a provider with no key on file is not offered"
        );

        // Exactly what the Manager writes: the key, and nothing else.
        llm.store_api_key(provider_key_slot("anthropic"), "sk-ant-valid");
        assert!(
            llm.provider_configs.is_empty(),
            "the Manager does not create a ProviderConfig — that is the trap"
        );

        let offered = agent_connections(&llm);
        let anthropic = offered
            .iter()
            .find(|c| c.id == "anthropic")
            .expect("a provider with a key on file must be offered");
        assert_eq!(anthropic.name, "Anthropic", "shown by its label");
        assert!(
            !anthropic.endpoint.is_empty(),
            "and carries an endpoint — the shipped default when none was typed"
        );
    }

    /// **Local Ollama needs no key**, and must still be offered: it is the one
    /// provider `provider_requires_key` exempts, and the one a developer is
    /// most likely to try first.
    #[test]
    fn local_ollama_is_offered_without_a_key() {
        let llm = LlmConfig::defaults();
        assert!(
            agent_connections(&llm).iter().any(|c| c.id == "ollama"),
            "ollama is usable on its endpoint alone"
        );
    }
}


#[cfg(test)]
mod built_app_run_tests {
    use super::*;

    #[cfg(unix)]
    fn wait_until(mut over: impl FnMut() -> bool) {
        for _ in 0..2000 {
            if over() {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("never over");
    }

    fn wait_exit(run: &mut BuiltAppRun) {
        for _ in 0..200 {
            if !run.is_running() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the child never exited");
    }

    /// The whole reason the struct exists: a child that fails at startup must
    /// hand back its exit code AND its stderr, not vanish.
    #[test]
    fn a_failing_child_reports_exit_code_and_stderr() {
        let mut run = BuiltAppRun::spawn(
            std::path::Path::new("/bin/sh"),
            PathBuf::from("form.cfrm"),
            vec![],
        )
        .expect("spawn sh");
        // No args — sh on stdin=null exits 0 immediately; so use a scripted one.
        run.stop();

        let dir = std::env::temp_dir().join(format!("prc-builtrun-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("fails.sh");
        std::fs::write(&script, "#!/bin/sh\necho out-line\necho err-line 1>&2\nexit 3\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        let mut run =
            BuiltAppRun::spawn(&script, PathBuf::from("form.cfrm"), vec![]).expect("spawn script");
        assert!(run.pid() > 0);
        wait_exit(&mut run);

        let err = run.exit_error().expect("exit 3 must be reported");
        assert!(err.contains("exit 3"), "code missing: {err}");
        assert!(err.contains("err-line"), "stderr missing: {err}");

        // Output lines were streamed too — both streams, stderr marked.
        let all: Vec<String> = run.drain_output();
        assert!(all.iter().any(|l| l == "out-line"), "{all:?}");
        assert!(all.iter().any(|l| l.contains("err-line")), "{all:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A clean exit reports nothing — silence is only correct when true.
    #[test]
    fn a_clean_exit_reports_no_error() {
        let mut run = BuiltAppRun::spawn(
            std::path::Path::new("/usr/bin/true"),
            PathBuf::from("form.cfrm"),
            vec![],
        )
        .expect("spawn true");
        wait_exit(&mut run);
        assert!(run.exit_error().is_none());
    }

    /// BUG-051: the program's end is seen before what it said last has been read. Here the words come 0.3 s after the
    /// end, from something the script started: both kinds of run still report them.
    #[cfg(unix)]
    #[test]
    fn a_failing_program_is_reported_with_its_last_words() {
        let sh = |script: &str| {
            let mut c = Command::new("/bin/sh");
            c.args(["-c", script]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
            c.spawn().expect("spawn sh")
        };
        let late = "(sleep 0.3; echo late-out; echo late-err 1>&2) & exit 3";
        let mut form = ExternalFormRun::from_child(sh(late), PathBuf::from("form.cfrm"), "FORM".into(), false);
        wait_until(|| !form.is_running());
        assert_eq!(form.take_exit_error().as_deref(), Some("late-err"));
        assert_eq!(form.drain_output(), ["late-out"]);

        let dir = std::env::temp_dir().join(format!("prc-late-words-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = |name: &str, script: &str| {
            use std::os::unix::fs::PermissionsExt;
            let path = dir.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            BuiltAppRun::spawn(&path, PathBuf::from("form.cfrm"), vec![]).expect("spawn the script")
        };
        let mut built = program("late.sh", late);
        wait_until(|| !built.is_running());
        assert_eq!(built.exit_error().as_deref(), Some("exit 3\nlate-err"));

        // What a program started may keep the pipe for as long as it likes: the end is reported all the same.
        let mut left = program("left.sh", "echo said 1>&2\nsleep 20 &\nexit 4");
        let from = Instant::now();
        wait_until(|| !left.is_running());
        assert!(from.elapsed() < Duration::from_secs(15), "the end waited for what the program left running");
        assert_eq!(left.exit_error().as_deref(), Some("exit 4\nsaid"));

        // Stop does not wait.
        let mut stopped = program("stopped.sh", "sleep 20 &\nsleep 20");
        stopped.stop();
        assert!(!stopped.is_running());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod form_codegen_roundtrip_tests {
    // The ONE shared control-state type (spec 042 R2) — this test pins the
    // designed-vs-runtime caption merge on the type every host actually uses.
    use cobolt_form_host::state::CtrlState;
    use cobolt_forms::render::merge_props;
    use cobolt_forms::PropValue;
    use cobolt_forms::{Control, ControlType, EventBinding, Form};
    use cobolt_lexer::{tokenize, SourceFormat};
    use cobolt_parser::{parse, Severity as PSev};
    use cobolt_runtime::{FormEvent, Interpreter};
    // Spec 044 R20 — the service wrapper allows registered External Crates.
    use crate::external_crates_service::analyze_project as analyze;
    use std::sync::mpsc;
    use std::thread;

    /// 038 T5 — fx spawn args resolve from project × form opt-out ×
    /// kill-switch, and are omitted entirely when nothing would play.
    #[test]
    fn fx_spawn_args_resolution_matrix() {
        let project = crate::project_model::CoboltProject::new("Fx", "src/main.cbl");
        // New project ⇒ matrix-rain entrance ⇒ args present.
        let args = super::resolve_fx_args(Some(&project), true, false)
            .expect("effects on, kill-switch off ⇒ Some");
        assert!(args.entrance.starts_with("matrix-rain:2000:"), "{}", args.entrance);
        assert!(args.exit.starts_with("none:"), "{}", args.exit);
        assert!(!args.restore);
        println!("fx args: entrance={} exit={} restore={}", args.entrance, args.exit, args.restore);

        // Form opted out ⇒ None; kill-switch on ⇒ None; no project ⇒ None.
        assert!(super::resolve_fx_args(Some(&project), false, false).is_none());
        assert!(super::resolve_fx_args(Some(&project), true, true).is_none());
        assert!(super::resolve_fx_args(None, true, false).is_none());

        // Both effects inactive ⇒ None even with everything enabled.
        let mut quiet = crate::project_model::CoboltProject::new("Q", "src/main.cbl");
        quiet.forms.entrance_effect.clear();
        quiet.forms.exit_effect.clear();
        assert!(super::resolve_fx_args(Some(&quiet), true, false).is_none());
        println!("fx args suppressed: opt-out, kill-switch, no-project, all-none");
    }

    #[test]
    fn generated_form_with_handler_parses_and_dispatches() {
        let mut form = Form::new("MAIN-FORM", "Demo", 640, 480);
        let mut btn = Control::new("Button-1", ControlType::Button, 10, 10);
        let mut ev = EventBinding::for_control("Button-1", "onClick");
        ev.code = "\
       ENVIRONMENT DIVISION.\n\
       DATA DIVISION.\n\
       WORKING-STORAGE SECTION.\n\
       LINKAGE SECTION.\n\n\
       PROCEDURE DIVISION.\n\
           MOVE 1 TO COBOL-QUIT."
            .into();
        btn.events.push(ev);
        form.controls.push(btn);

        let src = cobolt_codegen::generate(&form);

        assert!(
            src.contains("CALL \"BUTTON-1--ONCLICK\""),
            "missing dispatch:\n{src}"
        );
        // Spec 009 R4: handlers are generated `IS COMMON PROGRAM`.
        assert!(
            src.contains("PROGRAM-ID. BUTTON-1--ONCLICK IS COMMON PROGRAM."),
            "missing handler program"
        );
        assert!(src.contains("MOVE 1 TO COBOL-QUIT"), "missing handler body");

        let pr = parse(tokenize(&src, SourceFormat::Free));
        let perrs: Vec<_> = pr
            .diagnostics
            .iter()
            .filter(|d| d.severity == PSev::Error)
            .collect();
        assert!(
            perrs.is_empty(),
            "parse errors in generated form:\n{perrs:#?}\n--- src ---\n{src}"
        );

        let program = pr.program.expect("no program recovered");
        let sem = analyze(&program);
        let serrs: Vec<_> = sem.errors().collect();
        assert!(
            serrs.is_empty(),
            "semantic errors in generated form:\n{serrs:#?}"
        );
    }

    /// The generated IndexedFile helpers live at OUTER-program scope, so a
    /// handler — a nested program — cannot `PERFORM` them. This is the shape
    /// the Knowledge Base used to document, and it stopped compiling in 1.55.6
    /// when the analyzer began recursing into contained programs. Locked in as
    /// a test so the constraint is visible: whoever makes IndexedFile reachable
    /// from a handler (nested COMMON programs, or `::` methods) will see this
    /// fail and can retire it deliberately.
    #[test]
    fn indexedfile_paragraphs_are_not_reachable_from_a_handler() {
        let mut form = Form::new("MAIN-FORM", "Demo", 640, 480);
        let mut ixf = Control::new("IXF-1", ControlType::IndexedFile, 0, 0);
        ixf.set_prop("IndexedFile", PropValue::String("CUSTOMERS".into()));
        form.controls.push(ixf);

        let mut btn = Control::new("Button-1", ControlType::Button, 10, 10);
        let mut ev = EventBinding::for_control("Button-1", "onClick");
        ev.code = "\
       ENVIRONMENT DIVISION.\n\
       DATA DIVISION.\n\
       WORKING-STORAGE SECTION.\n\n\
       PROCEDURE DIVISION.\n\
           PERFORM IXF-1-OPEN."
            .into();
        btn.events.push(ev);
        form.controls.push(btn);

        let src = cobolt_codegen::generate(&form);
        let pr = parse(tokenize(&src, SourceFormat::Free));
        let program = pr.program.expect("no program");
        let sem = analyze(&program);
        let serrs: Vec<String> = sem.errors().map(|d| d.message.clone()).collect();
        assert!(
            serrs.iter().any(|m| m.contains("IXF-1-OPEN")
                && m.contains("not a paragraph or section of this program")),
            "expected the cross-program PERFORM to be rejected, got {serrs:#?}"
        );
    }

    /// Spec 108 (T14, R43): what the test above says about the facade *paragraphs* is
    /// still true; the control's *members* are reachable. A handler that calls
    /// `IXF-1::Execute( … )` and `Fetch()` generates, parses and passes semantic analysis,
    /// on a form that declares no `SELECT` / `FD`.
    #[test]
    fn indexedfile_members_are_reachable_from_a_handler() {
        let mut form = Form::new("MAIN-FORM", "Demo", 640, 480);
        let mut ixf = Control::new("IXF-1", ControlType::IndexedFile, 0, 0);
        ixf.set_prop("IndexedFile", PropValue::String("indexed/customers.cidx".into()));
        form.controls.push(ixf);

        let mut btn = Control::new("Button-1", ControlType::Button, 10, 10);
        let mut ev = EventBinding::for_control("Button-1", "onClick");
        ev.code = "\
       ENVIRONMENT DIVISION.\n\
       DATA DIVISION.\n\
       WORKING-STORAGE SECTION.\n\
       01 WS-N   PIC 9(4).\n\
       01 WS-ROW PIC X(80).\n\n\
       PROCEDURE DIVISION.\n\
           SET     WS-N                          TO    IXF-1::Execute( \"SELECT CUST-ID FROM CUSTOMERS WHERE CUST-ID = ?\" WS-N )\n\
           SET     WS-ROW                        TO    IXF-1::Fetch()\n\
           IF IXF-1::CUST-ID > 0 CONTINUE END-IF."
            .into();
        btn.events.push(ev);
        form.controls.push(btn);

        let src = cobolt_codegen::generate(&form);
        let pr = parse(tokenize(&src, SourceFormat::Free));
        assert!(pr.diagnostics.iter().all(|d| !d.is_error()), "{:?}", pr.diagnostics);
        let program = pr.program.expect("no program");
        let sem = analyze(&program);
        let serrs: Vec<String> = sem.errors().map(|d| d.message.clone()).collect();
        assert!(serrs.is_empty(), "the members of the control must check clean: {serrs:#?}");
    }

    #[test]
    fn runtime_uppercase_property_update_overwrites_designed_caption() {
        let mut label = Control::new("label-5", ControlType::Label, 10, 10);
        label.set_prop("Caption", PropValue::String("old".into()));

        let mut state = CtrlState::from_control(&label);
        state.set("CAPTION", "42".into());

        let merged = merge_props(&label, state.props.iter());
        assert_eq!(merged.get_prop("Caption").unwrap().as_str(), "42");
    }

    #[test]
    fn generated_form_click_event_runs_handler_in_live_runtime() {
        let mut form = Form::new("MAIN-FORM", "Demo", 640, 480);
        let mut btn = Control::new("Button-1", ControlType::Button, 10, 10);
        let mut ev = EventBinding::for_control("Button-1", "onClick");
        ev.code = "\
       ENVIRONMENT DIVISION.\n\
       DATA DIVISION.\n\
       WORKING-STORAGE SECTION.\n\
       LINKAGE SECTION.\n\n\
       PROCEDURE DIVISION.\n\
           DISPLAY \"CLICKED\"."
            .into();
        btn.events.push(ev);
        form.controls.push(btn);

        let src = cobolt_codegen::generate(&form);
        let pr = parse(tokenize(&src, SourceFormat::Free));
        let perrs: Vec<_> = pr
            .diagnostics
            .iter()
            .filter(|d| d.severity == PSev::Error)
            .collect();
        assert!(
            perrs.is_empty(),
            "parse errors in generated form:\n{perrs:#?}\n--- src ---\n{src}"
        );

        let (event_tx, event_rx) = mpsc::channel::<FormEvent>();
        let (state_tx, _state_rx) = mpsc::channel();
        let (display_tx, display_rx) = mpsc::channel();
        let program = pr.program.expect("no program recovered");
        let handle = thread::spawn(move || {
            let mut interp =
                Interpreter::new_with_channels(program, event_rx, state_tx, display_tx);
            let _ = interp.run();
        });

        event_tx.send(FormEvent::click("Button-1")).unwrap();
        event_tx.send(FormEvent::quit()).unwrap();
        handle.join().expect("interpreter thread panicked");

        let display: Vec<String> = display_rx.try_iter().collect();
        assert!(
            display.iter().any(|line| line.trim() == "CLICKED"),
            "onClick handler did not run; DISPLAY output was {display:?}"
        );
    }

    /// The handler pattern the Knowledge Base recommends, end to end: declare a
    /// paragraph, `PERFORM` it, and end the main flow with `GOBACK.` before it.
    ///
    /// Both halves of this were broken until 1.55.7. `PERFORM` resolved against
    /// the OUTER program, so a handler could not reach a paragraph it declared
    /// itself; and `GOBACK` was not a keyword, so the terminator parsed as yet
    /// another paragraph and control fell through and ran STEP again.
    #[test]
    fn handler_performs_its_own_paragraph_and_goback_stops_the_fall_through() {
        let mut form = Form::new("MAIN-FORM", "Demo", 640, 480);
        let mut btn = Control::new("Button-1", ControlType::Button, 10, 10);
        let mut ev = EventBinding::for_control("Button-1", "onClick");
        ev.code = "\
       ENVIRONMENT DIVISION.\n\
       DATA DIVISION.\n\
       WORKING-STORAGE SECTION.\n\n\
       PROCEDURE DIVISION.\n\
           PERFORM SHOW-STEP.\n\
           GOBACK.\n\
       SHOW-STEP.\n\
           DISPLAY \"STEP\"."
            .into();
        btn.events.push(ev);
        form.controls.push(btn);

        let src = cobolt_codegen::generate(&form);
        let pr = parse(tokenize(&src, SourceFormat::Free));
        let perrs: Vec<_> = pr
            .diagnostics
            .iter()
            .filter(|d| d.severity == PSev::Error)
            .collect();
        assert!(perrs.is_empty(), "parse errors:\n{perrs:#?}\n--- src ---\n{src}");

        let program = pr.program.expect("no program recovered");
        let sem = analyze(&program);
        let serrs: Vec<_> = sem.errors().collect();
        assert!(
            serrs.is_empty(),
            "a handler PERFORMing its own paragraph must analyze cleanly:\n{serrs:#?}"
        );

        let (event_tx, event_rx) = mpsc::channel::<FormEvent>();
        let (state_tx, _state_rx) = mpsc::channel();
        let (display_tx, display_rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            let mut interp =
                Interpreter::new_with_channels(program, event_rx, state_tx, display_tx);
            let _ = interp.run();
        });

        event_tx.send(FormEvent::click("Button-1")).unwrap();
        event_tx.send(FormEvent::quit()).unwrap();
        handle.join().expect("interpreter thread panicked");

        let steps = display_rx
            .try_iter()
            .filter(|line| line.trim() == "STEP")
            .count();
        assert_eq!(
            steps, 1,
            "SHOW-STEP must run exactly once — 0 means PERFORM could not reach \
             the handler's own paragraph, 2 means GOBACK failed to stop the \
             fall-through into it"
        );
    }
}
