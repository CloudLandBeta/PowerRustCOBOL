// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! `rcrun` — RustCOBOL command-line runtime, packager, and binary compiler.
//!
//! # Usage
//!
//! ```text
//! rcrun run     <file.cbl>            # run a COBOL source file
//! rcrun check   <file.cbl>            # parse + semantic analysis only
//! rcrun build   <file.cbl>            # compile a single console program → bin/<name>
//! rcrun build   [cobolt.toml]         # compile a project → single native binary in bin/
//! rcrun package [cobolt.toml]         # package project into a zip archive (a Web project: the install
//!                                     # package of every system, in <project>/dist/backend; so does a
//!                                     # Desktop or Mobile project's Backend, with --backend)
//! rcrun mcp     [--project <path>]    # serve the coding-agent tools over stdio (spec 080)
//! rcrun version                       # print version and exit
//! ```
//!
//! ## `rcrun build` flags
//!
//! ```text
//! --quiet          Suppress progress output
//! --debug          Build the unoptimised binary the debugger attaches to
//!                  (bin/<name>-debug); without it the binary is optimised
//! --cargo          Take the Cargo path, which needs the Rust toolchain, even
//!                  when the WebAssembly path could build the program
//! --no-machine-code
//!                  On the WebAssembly path, leave the machine code out: the
//!                  runner makes it on the program's first start
//! ```
//!
//! ## `rcrun package` flags
//!
//! ```text
//! --output <path>       Where to write the archive (default: <project-name>.zip); for a Web project,
//!                       or a Mobile one with a Backend, whose package is that Backend's (spec 127),
//!                       the folder the package goes into (default: <project>/dist/backend):
//!                       a new folder, an empty one, or an earlier package's, which it replaces (spec 122)
//! --backend             A Desktop project: the install package of its Backend, for the
//!                       server the application calls, instead of the zip of the sources; the
//!                       other flags are then as for a Web project
//! --lang <code>         A Web project: the language the installers and README.txt speak
//!                       (en es pt ja zh fr; default en)
//! --runner-dir <folder> A Web project: a folder that holds the Backend runner of other systems
//!                       (`<folder>/<system>/prc-backend-runner` and its bill of materials); the
//!                       variable PRC_BACKEND_RUNNER_DIR names one when the flag is absent. A runner
//!                       that is in neither is downloaded from the release and verified (spec 118)
//! ```
//!
//! ## Environment variables
//!
//! | Variable          | Effect                                                |
//! |-------------------|-------------------------------------------------------|
//! | `COBOLT_LOG`      | Tracing filter (e.g. `cobolt=debug`, `warn`)          |
//! | `COBOLT_FIXED`    | Force fixed-form source parsing (overrides auto-detect)|

mod form_gui;

use std::path::{Path, PathBuf};
use std::process;

use serde::Deserialize;

use cobolt_lexer::{tokenize, SourceFormat};
use cobolt_parser::parse;
use cobolt_runtime::{
    channels::FormIpcMessage, FormEvent, IndexedEngine, Interpreter, StateUpdate,
};
use cobolt_semantic::Severity;
use std::io::{self, Read, Write};

// ── Main ──────────────────────────────────────────────────────────────────────

fn main() {
    let args: Vec<String> = std::env::args().collect();

    let tracing = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_env("COBOLT_LOG")
                .add_directive(tracing::Level::WARN.into()),
        )
        .with_target(false);
    if args.get(1).map(String::as_str) == Some("mcp") {
        // `rcrun mcp`'s stdout IS the protocol stream: one stray log line
        // there is an invalid JSON-RPC message (spec 080).
        tracing.with_writer(std::io::stderr).init();
    } else {
        tracing.init();
    }

    // WASM-014: a program that calls its backend finds the client here, from the
    // environment (COBOLT_BACKEND_URL …); `run`, `run-form` and `run-form-ipc` all
    // share it, and so do the child forms a running form opens.
    cobolt_server::client::install_default_from_env();

    // Spec 117 T71: a data source's file on S3 is signed for with the connection's AWS profile here, where the SDK is.
    cobolt_project_tools::insight_source::sign_in_to_aws();

    // WASM-010 T19: the web build of a Web or Mobile project (the `build` tool
    // of `rcrun mcp`) is the WebAssembly generator and the bundler.
    cobolt_project_tools::web::link(std::sync::Arc::new(cobolt_project_tools::web::generator::GeneratorBackend));

    match args.get(1).map(|s| s.as_str()) {
        Some("run") => cmd_run(&args[2..]),
        Some("run-form") => form_gui::cmd_run_form(&args[2..]),
        Some("run-form-ipc") => cmd_run_form_ipc(),
        Some("check") => cmd_check(&args[2..]),
        Some("build") => cmd_build(&args[2..]),
        Some("package") => cmd_package(&args[2..]),
        Some("mcp") => cmd_mcp(&args[2..]),
        Some("backend") => cmd_backend(&args[2..]),
        // Spec 117 T64: the operator's commands on an installation folder; the installed Backend answers the same ones
        // (`<exe> insight …`) on the installation it is in.
        Some("insight") if matches!(args.get(2).map(String::as_str), Some("refresh" | "print" | "subscriptions" | "deliver")) => process::exit(cmd_insight_run(&args[2], &args[3..])),
        Some("insight") => {
            let code = cobolt_insight::operate::cli("rcrun", None, &args[2..], &cobolt_insight::operate::actor_from_env(), &mut std::io::stdout().lock(), &mut std::io::stderr().lock());
            process::exit(code);
        }
        Some("version") => cmd_version(),
        Some("help") | Some("--help") | Some("-h") => cmd_help(),
        Some(other) => {
            eprintln!("cobolt: unknown command '{other}'");
            eprintln!("Run `rcrun help` for usage.");
            process::exit(2);
        }
        None => {
            cmd_help();
            process::exit(0);
        }
    }
    // Spec 078 R9: no child process this run started outlives it. A command
    // that leaves through `process::exit` skips this; its servers still end,
    // at stdin EOF and by the operating-system backstop.
    cobolt_runtime::shutdown_child_processes();
}

// ── Commands ──────────────────────────────────────────────────────────────────

/// Expand COPY / REPLACE directives, resolving copybooks next to the source
/// file, then from its project's folder (`cobolt_lexer::copybook_bases`).
/// Returns the program's tokens, each on the line the developer wrote
/// (`tokenize_expansion`); copybook errors are printed.
/// Expand COPY/REPLACE/`EXEC SQL INCLUDE` and tokenize. Copybook errors are
/// printed, on their line when they have one; the count is returned so Check
/// can fail on them.
fn expand_copy(path: &PathBuf, source: &str, fmt: SourceFormat) -> (Vec<cobolt_lexer::SpannedToken>, usize) {
    let expansion = cobolt_lexer::expand_copybooks_for(source, path, fmt);
    if std::env::var_os("COBOLT_DUMP_EXPANSION").is_some() {
        eprintln!("=== EXPANSION BEGIN ===\n{}\n=== EXPANSION END ===", expansion.text);
    }
    for (i, e) in expansion.errors.iter().enumerate() {
        match expansion.error_lines.get(i).copied().unwrap_or(0) {
            0 => eprintln!("{}: copybook error: {e}", path.display()),
            line => eprintln!("{}:{line}:0: error: copybook error: {e}", path.display()),
        }
    }
    (cobolt_lexer::tokenize_expansion(&expansion), expansion.errors.len())
}

fn cmd_run(args: &[String]) {
    let path = require_path(args, "run");
    let source = read_source(&path);
    let fmt = resolve_source_format(args, &source, &path);
    // COPY expansion flattens to free form.
    let (tokens, _) = expand_copy(&path, &source, fmt);
    let parse_result = parse(tokens);

    // Print parser diagnostics.
    let mut parser_has_errors = false;
    for d in &parse_result.diagnostics {
        let sev = match d.severity {
            cobolt_parser::Severity::Error => {
                parser_has_errors = true;
                "error"
            }
            cobolt_parser::Severity::Warning => "warning",
        };
        eprintln!(
            "{}:{}:{}: {sev}: {}",
            path.display(),
            d.span.line,
            d.span.col,
            d.message
        );
    }

    let program = match parse_result.program {
        Some(p) => p,
        None => {
            eprintln!("cobolt: parse failed — aborting.");
            process::exit(1);
        }
    };

    // A parser that still produced a program but reported hard errors (for
    // example a redeclared PROGRAM-ID or division) must block execution until
    // the source is corrected.
    if parser_has_errors {
        eprintln!("cobolt: aborting due to parse errors.");
        process::exit(1);
    }

    // Semantic analysis.
    let sem = cobolt_semantic::analyze_with(&program, &analyze_opts());
    let has_errors = print_diagnostics(&sem.diagnostics, &path.display().to_string());
    if has_errors {
        eprintln!("cobolt: aborting due to semantic errors.");
        process::exit(1);
    }

    // The project's SQL connections (spec 087 R33), when the program is part
    // of one; a program outside any project has none.
    if let Some(manifest) = cobolt_compiler::find_project_manifest(&path) {
        install_project_sql_catalog(&manifest);
    }

    // Execute, on a thread with the program stack: the main thread's is smaller
    // than the deepest PERFORM nesting needs, and a nested PERFORM or CALL that
    // finds the stack nearly used up stops with a runtime error.
    let (engine, log_level, log_format) =
        (resolve_indexed_engine(args), resolve_indexed_log_level(args), resolve_indexed_log_format(args));
    let (program_args, switches) = (extract_program_args(args), resolve_external_switches(args));
    let run = cobolt_runtime::stack_guard::spawn_program_thread("rcrun-run", move || {
        let mut interp = Interpreter::new(program);
        interp.set_indexed_engine(engine);
        interp.set_indexed_log_level(log_level);
        interp.set_indexed_log_format(log_format);
        interp.set_program_args(program_args);
        interp.set_external_switches(&switches);
        match interp.run() {
            Ok(()) => {}
            Err(e) if e.is_exit_signal() => {}
            Err(e) => {
                eprintln!("cobolt: runtime error: {e}");
                process::exit(1);
            }
        }
        // The program ends with the exit code `RETURN-CODE` holds, as the
        // built program does. The run is over: what it holds is closed when
        // `interp` drops here, as returning from `main` would.
        interp.return_code()
    })
    .expect("cannot start the program's thread");
    // A panic was reported where it happened; end as a panicking `main` does.
    let code = run.join().unwrap_or_else(|_| process::exit(101));
    if code != 0 {
        cobolt_runtime::shutdown_child_processes();
        process::exit(code);
    }
}

/// `rcrun insight refresh <flow>|--all [--reason TEXT] [--folder DIR]` (spec 118 T19): a project's materialized flows
/// refreshed now by its own Backend, as `rcrun backend run` runs it: the insight programs regenerated, INSIGHT-SERVICE's
/// `.` anchored at the project, its SQL connections installed, and the drafts served. The folder is the current one
/// unless `--folder` names another. An installation is refreshed by its own Backend: `<backend> insight refresh`.
/// `rcrun insight print <id> …` (spec 117 T82) runs the same way: a paper page's rows, read and written as PDF files. So
/// do `rcrun insight subscriptions` and `rcrun insight deliver <subscription>` (§13).
fn cmd_insight_run(verb: &str, args: &[String]) -> i32 {
    let open = |folder: &std::path::Path| -> Result<cobolt_server::refresh::Opened, String> {
        let project_dir = folder.canonicalize().map_err(|e| format!("{}: {e}", folder.display()))?;
        let manifest = cobolt_compiler::find_project_manifest(&project_dir)
            .filter(|m| m.parent() == Some(project_dir.as_path()))
            .ok_or_else(|| format!("{} is not a project folder: an installation's own Backend does this (`<backend> insight {verb}`).", project_dir.display()))?;
        cobolt_compiler::backend_build::regenerate_insights(&project_dir).map_err(|e| e.to_string())?;
        cobolt_forms::assets::set_base(project_dir.clone());
        install_project_sql_catalog(&manifest);
        let backend = cobolt_server::backend::Backend::load(&project_dir.join("backend")).map_err(|e| e.join("\n"))?;
        Ok(cobolt_server::refresh::Opened { backend, engine: std::sync::Arc::new(cobolt_server::exec::InterpreterEngine), drafts: true })
    };
    let here = std::env::current_dir().ok();
    if verb != "refresh" {
        let language = |folder: &std::path::Path| {
            let named = cobolt_compiler::find_project_manifest(folder).map(|m| cobolt_compiler::project_locale(&m)).unwrap_or_default();
            if named.is_empty() { "en-US".to_string() } else { named }
        };
        let (actor, mut out, mut err) = (cobolt_insight::operate::actor_from_env(), std::io::stdout().lock(), std::io::stderr().lock());
        if verb != "print" {
            return cobolt_server::subscribe::command("rcrun", here.as_deref(), verb, args, &actor, &language, &open, &mut out, &mut err);
        }
        return cobolt_server::print::command("rcrun", here.as_deref(), args, &actor, &language, &open, &mut out, &mut err);
    }
    cobolt_server::refresh::command("rcrun", here.as_deref(), args, &cobolt_insight::operate::actor_from_env(), &open, &mut std::io::stdout().lock(), &mut std::io::stderr().lock())
}

/// Publish the project's SQL connections (spec 087 R33) to every interpreter
/// this process builds — `rcrun run`'s program, and every form `rcrun
/// run-form` opens. A project file whose SQL connections cannot be read is
/// reported; the program still runs, and a `CONNECT` names what is missing.
pub(crate) fn install_project_sql_catalog(manifest: &std::path::Path) {
    let app = cobolt_compiler::project_manifest_view(manifest).map(|v| v.name).unwrap_or_default();
    match cobolt_runtime::esql::catalog::SqlCatalog::from_project(manifest, &app) {
        Ok(catalog) => cobolt_runtime::esql::catalog::install(catalog),
        Err(e) => eprintln!("rcrun: the project's SQL connections cannot be read: {e}"),
    }
}

/// Run a form interpreter in IPC mode (for IDE Run Form isolation).
///
/// Wire protocol (framed bincode on stdin/stdout):
/// - Parent sends one init message: bincode of (Program, seed)
/// - Then bidirectional FormIpcMessage
fn cmd_run_form_ipc() {
    fn read_framed<R: Read>(r: &mut R) -> io::Result<Vec<u8>> {
        let mut len_buf = [0u8; 4];
        r.read_exact(&mut len_buf)?;
        let len = u32::from_le_bytes(len_buf) as usize;
        let mut buf = vec![0u8; len];
        r.read_exact(&mut buf)?;
        Ok(buf)
    }

    fn write_framed<W: Write>(w: &mut W, data: &[u8]) -> io::Result<()> {
        let len = (data.len() as u32).to_le_bytes();
        w.write_all(&len)?;
        w.write_all(data)?;
        w.flush()?;
        Ok(())
    }

    let mut stdin = io::stdin();

    // Read init: (cobol_source, seed)
    let init_bytes = read_framed(&mut stdin).expect("failed to read init from stdin");
    let (cobol_source, seed): (String, Vec<(String, String, Vec<(String, String)>)>) =
        bincode::deserialize(&init_bytes).expect("failed to deserialize init payload");

    let tokens = tokenize(&cobol_source, SourceFormat::Free);
    let parse_result = parse(tokens);
    let program = match parse_result.program {
        Some(p) => p,
        None => {
            eprintln!("run-form-ipc: parse failed in child");
            process::exit(1);
        }
    };

    // Local channels for the real Interpreter
    let (event_tx, event_rx) = std::sync::mpsc::channel::<FormEvent>();
    let (input_tx, input_rx) = std::sync::mpsc::channel::<StateUpdate>();
    let (state_tx, state_rx) = std::sync::mpsc::channel::<StateUpdate>();
    let (display_tx, display_rx) = std::sync::mpsc::channel::<String>();

    let mut interp = Interpreter::new_with_channels(program, event_rx, state_tx, display_tx);
    interp.set_input_channel(input_rx);
    interp.seed_objects(seed);

    // Pump thread: stdin → local channels
    let pump_event = event_tx.clone();
    let pump_input = input_tx.clone();
    std::thread::spawn(move || {
        let mut r = io::stdin();
        loop {
            match read_framed(&mut r) {
                Ok(bytes) => {
                    if let Ok(msg) = bincode::deserialize::<FormIpcMessage>(&bytes) {
                        match msg {
                            FormIpcMessage::Event(ev) => {
                                let _ = pump_event.send(ev);
                            }
                            FormIpcMessage::Input(inp) => {
                                let _ = pump_input.send(inp);
                            }
                            FormIpcMessage::Quit => {
                                let _ = pump_event.send(FormEvent::quit());
                                break;
                            }
                            _ => {}
                        }
                    }
                }
                Err(_) => break,
            }
        }
    });

    // Output pump: local channels → stdout (use fresh stdout each time to avoid move issues)
    std::thread::spawn(move || loop {
        let msg = match state_rx.try_recv() {
            Ok(s) => Some(FormIpcMessage::State(s)),
            Err(_) => match display_rx.try_recv() {
                Ok(d) => Some(FormIpcMessage::Display(d)),
                Err(_) => {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    None
                }
            },
        };
        if let Some(m) = msg {
            if let Ok(bytes) = bincode::serialize(&m) {
                let _ = write_framed(&mut io::stdout(), &bytes);
            }
        }
    });

    // Run interpreter (blocks on event channel)
    match interp.run() {
        Ok(()) => {
            if let Ok(b) = bincode::serialize(&FormIpcMessage::Done) {
                let _ = write_framed(&mut io::stdout(), &b);
            }
        }
        Err(e) if e.is_exit_signal() => {
            if let Ok(b) = bincode::serialize(&FormIpcMessage::Done) {
                let _ = write_framed(&mut io::stdout(), &b);
            }
        }
        Err(e) => {
            let err = FormIpcMessage::Error(format!("runtime: {e}"));
            if let Ok(b) = bincode::serialize(&err) {
                let _ = write_framed(&mut io::stdout(), &b);
            }
        }
    }

    // Give pumps a moment
    std::thread::sleep(std::time::Duration::from_millis(50));
}

fn cmd_check(args: &[String]) {
    let path = require_path(args, "check");
    let source = read_source(&path);
    let fmt = resolve_source_format(args, &source, &path);
    let (tokens, copy_errors) = expand_copy(&path, &source, fmt);
    let parse_result = parse(tokens);

    let mut has_errors = copy_errors > 0;
    for d in &parse_result.diagnostics {
        if d.severity == cobolt_parser::Severity::Error {
            has_errors = true;
        }
        let sev = match d.severity {
            cobolt_parser::Severity::Error => "error",
            cobolt_parser::Severity::Warning => "warning",
        };
        eprintln!(
            "{}:{}:{}: {sev}: {}",
            path.display(),
            d.span.line,
            d.span.col,
            d.message
        );
    }

    match parse_result.program {
        None => {
            eprintln!("{}: check FAILED (parse error)", path.display());
            process::exit(1);
        }
        Some(prog) => {
            // `check` reads the project the way a build does: a literal CALL
            // must name a program, a paragraph or a Common Code procedure of
            // it (2026-10-08). `run` does not link Common Code, so it does
            // not get the names.
            let sem = cobolt_semantic::analyze_with(
                &prog,
                &cobolt_semantic::AnalyzeOptions {
                    known_programs: cobolt_compiler::common_code_names(&path),
                    ..analyze_opts()
                },
            );
            has_errors |= print_diagnostics(&sem.diagnostics, &path.display().to_string());

            if has_errors {
                eprintln!("{}: check FAILED", path.display());
                process::exit(1);
            } else {
                println!(
                    "{}: check OK ({} warning(s))",
                    path.display(),
                    sem.warnings().count()
                );
            }
        }
    }
}

/// `rcrun mcp [--project <manifest|folder>]` — serve the coding-agent tools
/// (spec 080) over stdio, one JSON-RPC message per line, for the project named
/// or the one in the working directory. Opens no network port. A project that
/// cannot be read is not an error here: every tool then answers "no project
/// open", which is what the agent should see.
fn cmd_mcp(args: &[String]) {
    let mut project: Option<PathBuf> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--project" => match it.next() {
                Some(p) => project = Some(PathBuf::from(p)),
                None => {
                    eprintln!("rcrun mcp: --project needs a project file or folder");
                    process::exit(2);
                }
            },
            other => {
                eprintln!("rcrun mcp: unknown argument '{other}'");
                process::exit(2);
            }
        }
    }
    let start = project.unwrap_or_else(|| mcp_start_folder(std::env::var_os("CLAUDE_PROJECT_DIR")));
    // The PRODUCT version (spec 084 R11), read from the IDE's `version.rs` —
    // still its single source — rather than this crate's workspace version.
    let host = cobolt_project_tools::HeadlessHost::new(start, product_version::VERSION)
        .on_switch(|manifest| {
            let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()));
            cobolt_project_tools::ide_launch::open_in_ide(
                manifest,
                &cobolt_project_tools::ide_launch::IdeEnv::from_machine(beside.as_deref()),
            )
        })
        // Spec 084 R66 — the IDE's own tools go to the running IDE, at the
        // address and token the plugin's settings give.
        .forward_to(cobolt_project_tools::forward::IdeAddress::from_env());
    // `render_form` pictures forms with the render engine rcrun already links
    // for run-form (spec 084 R30).
    let renderer: cobolt_project_tools::tools::render::Renderer =
        std::sync::Arc::new(|cfrm: &std::path::Path, project: &std::path::Path, picture: &cobolt_project_tools::tools::render::Picture| {
            let themes_dir = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("assets/themes")))
                .filter(|d| d.is_dir())
                .unwrap_or_else(|| PathBuf::from("assets/themes"));
            let opts = cobolt_forms::snapshot::SnapshotOptions {
                theme_default: picture.theme_default.clone(),
                themes_dir: Some(themes_dir),
                scale: picture.scale,
                window: picture.window.map(|[w, h]| (w, h)),
                ..Default::default()
            };
            cobolt_forms::snapshot::render_form_png(cfrm, project, &opts)
        });
    // `run_form` runs a form in a separate `rcrun run-form --headless` — this
    // very binary (spec 084 R31).
    let runner = cobolt_project_tools::tools::run::rcrun_runner(
        std::env::current_exe().unwrap_or_else(|_| PathBuf::from("rcrun")),
    );
    let shared = std::sync::Arc::new(cobolt_project_tools::tools::Shared::new().with_renderer(renderer).with_runner(runner));
    let mut tools = cobolt_project_tools::ProjectTools::with_shared(host, shared);
    let stdin = io::stdin();
    let stdout = io::stdout();
    if let Err(e) = cobolt_mcp::serve(&mut stdin.lock(), &mut stdout.lock(), &mut tools) {
        eprintln!("rcrun mcp: {e}");
        process::exit(1);
    }
}

/// Spec 084 R21 — the project `rcrun mcp` serves when not told: the one
/// Claude Code was started in (`CLAUDE_PROJECT_DIR`, else the working folder),
/// found by searching upward, so a session started in a sub-folder still has
/// it. With none found it serves the folder, where only `create_project`,
/// `open_project` and the knowledge tools work.
fn mcp_start_folder(claude_project_dir: Option<std::ffi::OsString>) -> PathBuf {
    let here = claude_project_dir
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    cobolt_compiler::find_project_manifest(&here).unwrap_or(here)
}

/// `rcrun backend <run|describe|check|release|build> [dir]` (WASM-003 R19, R20).
///
/// `dir` is the project folder (it holds `backend/`) or the backend folder
/// itself (it holds `exports.toml`); the default is the working directory.
fn cmd_backend(args: &[String]) {
    let mut verb = args.first().map(String::as_str).unwrap_or("");
    let mut i = 1;
    // `auth test` (WASM-009 D13): the one verb of two words.
    if verb == "auth" {
        if args.get(1).map(String::as_str) != Some("test") {
            eprintln!("usage: rcrun backend auth test [dir]");
            process::exit(2);
        }
        verb = "auth-test";
        i = 2;
    }
    let mut dir: Option<PathBuf> = None;
    let mut listen: Option<String> = None;
    let mut page_origin: Option<String> = None;
    let mut relay = false;
    let mut debug = false;
    let mut quiet = false;
    let mut accept_breaking = false;
    // `--cargo` / `--wasm` (spec 114 R13): which path the Backend Build takes; neither follows `[backend] build_path`.
    let mut path: Option<cobolt_compiler::backend_module::BackendPath> = None;
    // `--engine interpreter|wasm` (spec 114 R18): what `run` runs the programs on; the interpreter when it is not given.
    let mut engine_wasm = false;
    while i < args.len() {
        match args[i].as_str() {
            "--engine" => {
                i += 1;
                match args.get(i).map(String::as_str) {
                    Some("interpreter") => engine_wasm = false,
                    Some("wasm") => engine_wasm = true,
                    _ => {
                        eprintln!("rcrun backend: --engine needs `interpreter` or `wasm`");
                        process::exit(2);
                    }
                }
            }
            "--listen" => {
                i += 1;
                match args.get(i) {
                    Some(v) => listen = Some(v.clone()),
                    None => {
                        eprintln!("rcrun backend: --listen needs host:port");
                        process::exit(2);
                    }
                }
            }
            "--page-origin" => {
                i += 1;
                match args.get(i) {
                    Some(v) => page_origin = Some(v.clone()),
                    None => {
                        eprintln!("rcrun backend: --page-origin needs an origin such as http://127.0.0.1:5173");
                        process::exit(2);
                    }
                }
            }
            // Spec 117 T35: the IDE that started this run sends its Visual Insight Studio's calls on standard input.
            "--relay" => relay = true,
            "--debug" => debug = true,
            "--quiet" | "-q" => quiet = true,
            "--accept-breaking" => accept_breaking = true,
            "--cargo" | "--wasm" => {
                let asked = if args[i] == "--cargo" { cobolt_compiler::backend_module::BackendPath::Cargo } else { cobolt_compiler::backend_module::BackendPath::Wasm };
                if path.is_some_and(|p| p != asked) {
                    eprintln!("rcrun backend: --cargo and --wasm cannot be given together");
                    process::exit(2);
                }
                path = Some(asked);
            }
            a if !a.starts_with('-') => dir = Some(PathBuf::from(a)),
            other => {
                eprintln!("rcrun backend: unknown flag '{other}'");
                process::exit(2);
            }
        }
        i += 1;
    }
    if !matches!(verb, "run" | "describe" | "check" | "release" | "build" | "auth-test") {
        eprintln!("usage: rcrun backend <run|describe|check|release|build|auth test> [dir]");
        process::exit(2);
    }
    if engine_wasm && verb != "run" {
        eprintln!("rcrun backend: --engine belongs to `run`; `build` chooses its path with --cargo or --wasm");
        process::exit(2);
    }

    // The project folder and its backend folder.
    let given = dir.unwrap_or_else(|| PathBuf::from("."));
    let (project_dir, backend_dir) = if given.join("exports.toml").exists() {
        let project = given.parent().map(|p| p.to_path_buf()).filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| PathBuf::from("."));
        // `backend/` beside the project's other folders, or a backend folder given directly.
        if given.file_name().map(|n| n == "backend").unwrap_or(false) {
            (project, given)
        } else {
            (given.clone(), given)
        }
    } else {
        (given.clone(), given.join("backend"))
    };
    if !backend_dir.join("exports.toml").exists() {
        eprintln!(
            "rcrun backend: {} has no exports.toml — a backend declares the programs it exports there",
            backend_dir.display()
        );
        process::exit(1);
    }
    let fail = |errs: Vec<String>| -> ! {
        for e in errs {
            eprintln!("rcrun backend: {e}");
        }
        process::exit(1);
    };
    // `[backend] state` (WASM-003 Q2): checked by every verb, used by `run`.
    let state = cobolt_compiler::backend_build::backend_state(&project_dir).unwrap_or_else(|e| fail(vec![e.to_string()]));
    // WASM-009 D4: the identity programs follow `[identity]` before anything reads the folder (the
    // backend build does the same on its own).
    if matches!(verb, "run" | "describe" | "check" | "release") {
        cobolt_compiler::backend_build::regenerate_identity(&backend_dir).unwrap_or_else(|e| fail(vec![e.to_string()]));
        cobolt_compiler::backend_build::regenerate_insights(&project_dir).unwrap_or_else(|e| fail(vec![e.to_string()]));
    }

    match verb {
        "auth-test" => {
            // One line per check, never a configured value; a failed check fails the command.
            let http: std::sync::Arc<dyn cobolt_server::identity::client::Http> = std::sync::Arc::new(cobolt_server::identity::client::UreqHttp);
            let lines = cobolt_server::identity::check::test_backend(&backend_dir, http).unwrap_or_else(|e| fail(e));
            for l in &lines {
                println!("{l}");
            }
            if lines.iter().any(|l| l.status == cobolt_server::identity::check::Status::Fail) {
                process::exit(1);
            }
        }
        "describe" => {
            let path = cobolt_server::dev::write_interface(&backend_dir).unwrap_or_else(|e| fail(e));
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            println!("{text}");
            eprintln!("written to {}", path.display());
        }
        "check" => {
            let backend = cobolt_server::backend::Backend::load(&backend_dir).unwrap_or_else(|e| fail(e));
            let report = cobolt_wire::evolution::check_against_released(&backend.interface, &backend.history);
            println!(
                "contract {}: {} exported program(s); compared with {}",
                backend.interface.contract,
                backend.interface.programs.len(),
                if report.against.is_empty() || report.against == "(none)" { "no released contract".to_string() } else { format!("released {}", report.against) }
            );
            for n in &report.notes {
                println!("  note: {n}");
            }
            if report.breaking.is_empty() {
                println!("ok");
            } else {
                for b in &report.breaking {
                    eprintln!("  breaking: {b}");
                }
                process::exit(1);
            }
        }
        "release" => {
            let path = cobolt_server::dev::release_interface(&backend_dir).unwrap_or_else(|e| fail(e));
            println!("released: {}", path.display());
        }
        "run" => {
            // Spec 117 P5: a relative path a Backend program opens (an indexed file, a CSV data source, the insights the
            // Visual Insights service reads under `.`) is the project's, however the Backend was started — as the IDE's
            // working directory already made it. Both engines resolve through this anchor.
            cobolt_forms::assets::set_base(project_dir.canonicalize().unwrap_or_else(|_| project_dir.clone()));
            // The project's SQL connections, as `rcrun run` publishes them: an
            // `EXEC SQL CONNECT TO 'NAME'` in a backend program — the Build's
            // generated grid programs among them (WASM-005 T9) — resolves here.
            if let Some(manifest) = cobolt_compiler::find_project_manifest(&project_dir) {
                install_project_sql_catalog(&manifest);
            }
            // The log goes to standard error as it is written, so a terminal and
            // the IDE's Output panel (which runs this as a child) both see it live.
            let opts = cobolt_server::dev::DevOptions { backend_dir: backend_dir.clone(), listen, state, echo: true, page_origin };
            // `--engine wasm`: the Backend's module, made in memory as the Build makes it (no runner, nothing written, no
            // toolchain), run on the Backend engine the built file has. A Backend the module does not serve is refused,
            // naming why: the Build would take the Cargo path for it.
            let engine: Option<std::sync::Arc<dyn cobolt_server::engine::Engine>> = if engine_wasm {
                let made = cobolt_compiler::backend_build::dev_module(&project_dir).unwrap_or_else(|reasons| {
                    let mut lines = vec!["the Backend cannot run on the WebAssembly module engine:".to_string()];
                    lines.extend(reasons.into_iter().map(|r| format!("  - {r}")));
                    fail(lines)
                });
                let engine = cobolt_backend_runner::engine::WasmEngine::start(&made.compiled.wasm, None, &cobolt_backend_runner::provided()).unwrap_or_else(|e| fail(vec![e]));
                eprintln!("engine: WebAssembly module, sha256 {}, {} exported program(s)", engine.module_sha256, made.backend.interface.programs.len());
                Some(std::sync::Arc::new(engine))
            } else {
                None
            };
            let server = cobolt_server::dev::DevServer::start_on(&opts, engine).unwrap_or_else(|e| fail(e));
            let token = server.dev_token("developer", &["user", "admin"]);
            println!("backend listening on {}", server.url);
            println!("development token (valid for this run only; HS256, roles user and admin):");
            println!("{token}");
            // What ends the run: Ctrl-C, and with `--relay` the end of standard input too.
            let (stop, stopped) = std::sync::mpsc::channel::<()>();
            if relay {
                // One request per line from the parent (the IDE), answered on standard output as `relay-reply {…}` lines,
                // each on its own thread so a slow visual does not hold the others. The calls go through this run's own
                // endpoint, as a browser's do; the secret they are signed with stays in this process.
                let relay = std::sync::Arc::new(server.relay());
                let stop = stop.clone();
                std::thread::spawn(move || {
                    use std::io::BufRead;
                    for line in std::io::stdin().lock().lines() {
                        let Ok(line) = line else { break };
                        if line.trim().is_empty() {
                            continue;
                        }
                        let relay = relay.clone();
                        std::thread::spawn(move || {
                            use std::io::Write;
                            let _ = writeln!(std::io::stdout().lock(), "{}{}", cobolt_server::dev::RELAY_REPLY, relay.answer_line(&line));
                        });
                    }
                    // The parent holds the other end of standard input for as long as it lives: its end is the parent
                    // gone, however it ended (quit, crash, killed), and the run must not outlive it holding the port.
                    // Stop first: the parent read standard error too, so the notice may have no one to go to.
                    let _ = stop.send(());
                    use std::io::Write;
                    let _ = writeln!(std::io::stderr().lock(), "rcrun backend: standard input ended (the process that started this run is gone): stopping");
                });
            }
            println!("Press Ctrl-C to stop.");
            std::thread::spawn(move || {
                cobolt_server::standalone::wait_for_interrupt();
                let _ = stop.send(());
            });
            let _ = stopped.recv();
            server.stop();
        }
        _ => {
            let opts = cobolt_compiler::backend_build::BackendBuildOptions { debug, verbose: !quiet, accept_breaking, path, ..Default::default() };
            match cobolt_compiler::backend_build::build_backend(&project_dir, &opts) {
                Ok(r) => {
                    println!(
                        "Backend built.\n   Binary   : {}\n   Interface: {}\n   Contract : {}\n   Programs : {} exported",
                        r.binary.display(),
                        r.interface.display(),
                        r.contract,
                        r.programs
                    );
                    println!("   Engine   : {}", r.engine.name());
                    for reason in &r.reasons {
                        println!("   Cargo because: {reason}");
                    }
                    println!("   Phases   : {}", r.phases.iter().map(|p| format!("{} {} ms", p.name, p.millis)).collect::<Vec<_>>().join(", "));
                    for n in &r.notes {
                        println!("   note: {n}");
                    }
                }
                Err(e) => {
                    eprintln!("rcrun backend: {e}");
                    process::exit(1);
                }
            }
        }
    }
}

fn cmd_version() {
    println!("rcrun {} (RustCOBOL runtime)", env!("CARGO_PKG_VERSION"));
}

fn cmd_help() {
    println!(concat!(
        "rcrun — RustCOBOL runtime  (part of PowerRustCOBOL)\n",
        "\n",
        "USAGE:\n",
        "  rcrun run     <file.cbl>              Run a COBOL program\n",
        "         [--source-format <fmt>]         free (default) | fixed | fixed-relaxed | auto\n",
        "                                         fixed = classic COBOL-85 reference format:\n",
        "                                         cols 1-6 sequence, 7 indicator, 8-72 source,\n",
        "                                         73-80 discarded, continuation lines joined\n",
        "         [--indexed-engine <name>]       ISAM engine: rust (default) | redb | rm-cobol85 | fujitsu\n",
        "         [--indexed-log <basic|full>]    Per-file INDEXED txn log → <assign-path>.log (redb)\n",
        "         [--indexed-log-format <text|json>]  Log line format (json = NDJSON for Grafana/Loki)\n",
        "  rcrun run-form <form.cfrm> <file.cbl> Run the project's MAIN form in its own GUI window\n",
        "         [--debug]                       Debugger control over stdin/stdout (@DBG lines)\n",
        "         [--designer]                    Run any form, not only the main one (PowerRustCOBOL's\n",
        "                                         Run Form; exit 3 = corrupted application, 4 = not main)\n",
        "  rcrun check   <file.cbl>              Parse and analyse without running\n",
        "         [--source-format <fmt>]         as for `run`\n",
        "  rcrun build   <file.cbl>             Compile a console program → bin/<name> (native binary)\n",
        "  rcrun build   [cobolt.toml]           Compile a project → bin/<name> (single executable)\n",
        "         [--quiet]                       Suppress build progress output\n",
        "         [--debug]                       Unoptimised build for the debugger (bin/<name>-debug)\n",
        "         [--cargo]                       Take the Cargo path (needs the Rust toolchain)\n",
        "         [--no-machine-code]             WebAssembly path: leave the machine code out\n",
        "  rcrun package [cobolt.toml]           Package project into a zip archive\n",
        "         [--output <path>]               Override the output archive path\n",
        "                                         (a Web project: the package folder, default\n",
        "                                         <project>/dist/backend, every system this computer can make)\n",
        "         [--backend]                     A Desktop or Mobile project: the install package of its\n",
        "                                         Backend, for the server the application calls\n",
        "         [--lang <code>]                 An install package: language of the installers and README\n",
        "         [--runner-dir <folder>]         An install package: a folder holding Backend runners of other systems\n",
        "  rcrun mcp     [--project <path>]      Serve the coding-agent tools (MCP) over stdio\n",
        "                                         for the project file or folder (default: the\n",
        "                                         working directory); opens no network port\n",
        "  rcrun backend run     [dir]           Serve the project's backend for development (a\n",
        "                                         loopback address, a development token printed)\n",
        "         [--listen host:port]            Default 127.0.0.1:0 (a free port)\n",
        "         [--page-origin origin]          The page's origin; only it may connect (default: any, warned)\n",
        "         [--relay]                       Answer the IDE's Visual Insight Studio calls, one JSON\n",
        "                                         request per line on standard input; the run stops\n",
        "                                         when standard input ends\n",
        "         [--engine interpreter|wasm]     What runs the programs: the interpreter (default) or the\n",
        "                                         Backend's WebAssembly module, as a built file runs it\n",
        "  rcrun backend describe [dir]          Write and print the interface description\n",
        "  rcrun backend check   [dir]           Check the backend and compare its contract with\n",
        "                                         the released ones\n",
        "  rcrun backend release [dir]           Record the current contract as released\n",
        "  rcrun backend build   [dir]           Build the headless backend binary → bin/<name>-backend\n",
        "                                        (--wasm: a WebAssembly module in the prebuilt runner, no Rust; --cargo: the Cargo path)\n",
        "         [--debug] [--accept-breaking] [--quiet]\n",
        "  rcrun backend auth test [dir]         Test the [identity] provider and reCAPTCHA settings\n",
        "                                         (one line per check; no value is printed)\n",
        "  rcrun insight list --folder DIR       The insights an installed application deploys (spec 117 §11.4);\n",
        "  rcrun insight versions|activate|archive|reactivate|prune <id> … --folder DIR\n",
        "                                         see `rcrun insight --help`. On the server, the installed\n",
        "                                         Backend answers the same: bin/<exe> insight …\n",
        "  rcrun insight refresh <query>|--all [--folder DIR]\n",
        "                                         Refresh a project's materialized queries now (spec 118 T19)\n",
        "  rcrun insight print <id> --page NAME --as USER --out PATH [--split-by FIELD]\n",
        "                                         Print a page as PDF files, with the rows that\n",
        "                                         identity may see (spec 117 §11.4)\n",
        "  rcrun insight clear-cache <connector>|--all --folder DIR\n",
        "                                         Forget what an outside service answered (spec 118 T20)\n",
        "  rcrun insight notes <id> [--delete N] --folder DIR\n",
        "  rcrun insight share <id> [--with PERSON|--with-group GROUP|…] --folder DIR\n",
        "                                         Who may open an insight (spec 117 §13)\n",
        "  rcrun version                         Print version\n",
        "  rcrun help                            Print this message\n",
        "\n",
        "ENVIRONMENT:\n",
        "  COBOLT_LOG            Logging filter (e.g. warn, debug, cobolt-runtime=trace)\n",
        "  COBOLT_FIXED          Set to '1' to force fixed-form source parsing\n",
        "  COBOLT_SOURCE_FORMAT  Default for --source-format (free | fixed | fixed-relaxed | auto)\n",
        "  COBOL_INDEXED_ENGINE  Indexed (ISAM) engine: rust | rm-cobol85 | fujitsu | redb\n",
        "  COBOL_INDEXED_LOG     INDEXED transaction log level: off (default) | basic | full\n",
        "  COBOL_TOLERATE_UNDECLARED  Set to '1' to report an undeclared data item as a warning\n",
        "                        instead of an error (conformance-suite harness only)\n",
        "  COBOL_SWITCHES        SPECIAL-NAMES external switches: NAME=ON|OFF, comma separated\n",
        "                        (also --switch NAME=ON|OFF, repeatable)\n",
    ));
}

// ── Build command (Phase 11) ──────────────────────────────────────────────────

/// Compile a Cobolt project (or a single COBOL source file) into a native binary.
///
/// Usage:
///   `rcrun build [cobolt.toml] [--quiet]`   — project build
///   `rcrun build prog.cbl [--quiet]`        — standalone console program
///
/// The binary is optimised unless `--debug` asks for the unoptimised one the
/// debugger attaches to (installed as `bin/<name>-debug`).
///
/// The Build takes the WebAssembly path when it can and the Cargo path otherwise,
/// and says which (DESKTOP-WASM-001). `--cargo` takes the Cargo path anyway, and
/// `--no-machine-code` leaves the machine code out of a WebAssembly-path file. A
/// Build that needs Cargo on a machine with no Rust toolchain prints how to
/// install the release PowerRustCOBOL is built with; `rcrun` installs nothing.
fn cmd_build(args: &[String]) {
    let mut target: Option<std::path::PathBuf> = None;
    let mut quiet = false;
    let mut full = false;
    let mut debug = false;
    let mut force_cargo = false;
    let mut no_machine_code = false;

    for arg in args {
        match arg.as_str() {
            "--quiet" | "-q" => quiet = true,
            "--debug" => debug = true,
            "--cargo" => force_cargo = true,
            "--no-machine-code" => no_machine_code = true,
            // Discard every cached artefact first. The answer to "it behaves
            // oddly since I updated PowerRustCOBOL": the generated sources are
            // rewritten every build, but cargo's own artefacts survive, so an
            // incremental build can link objects produced by an older version.
            "--full" | "--clean" => full = true,
            a if !a.starts_with('-') => target = Some(std::path::PathBuf::from(a)),
            other => {
                eprintln!("rcrun build: unknown flag '{other}'");
                eprintln!("  --full (or --clean)  recompile the program from source; platform parts only where their sources changed");
                eprintln!("  --debug              build the unoptimised binary the debugger attaches to");
                eprintln!("  --cargo              take the Cargo path, which needs the Rust toolchain");
                eprintln!("  --no-machine-code    WebAssembly path: leave the machine code out of the file");
                eprintln!("  --quiet (or -q)      only report the outcome");
                process::exit(2);
            }
        }
    }

    let opts = cobolt_compiler::BuildOptions {
        verbose: !quiet,
        workspace_root: None,
        progress: None,
        // Host only — there is no cross-compilation (spec 041 R17).
        target: None,
        full,
        // The compiler resolves the folder: POWERRUSTCOBOL_BUILD_DIR, else the default (spec 100).
        build_dir: None,
        // Every form's generated COBOL is rebuilt from its `.cfrm` first.
        regenerate_forms: true,
        debug,
        // The path the project chooses (DESKTOP-WASM-001): the WebAssembly one by default, with
        // the runner found beside `rcrun`; Cargo when the project, its contents or `--cargo` ask.
        runner: None,
        force_cargo,
        no_machine_code,
        wasm_only: false,
        ask_before_platform_compile: false,
    };

    let target = target.unwrap_or_else(|| std::path::PathBuf::from("cobolt.toml"));

    // A bare COBOL source file → standalone single-file build (no manifest).
    let is_source = matches!(
        target
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("cbl" | "cob" | "cbk" | "cpy")
    );

    let result = if is_source {
        if !target.exists() {
            eprintln!("rcrun build: source file not found: '{}'", target.display());
            process::exit(1);
        }
        cobolt_compiler::build_single_file(&target, &opts)
    } else {
        if !target.exists() {
            eprintln!(
                "rcrun build: manifest not found: '{}'\n  \
                 Pass a COBOL source file (`rcrun build prog.cbl`) for a console-only\n  \
                 program, or run inside a project directory containing a cobolt.toml.",
                target.display()
            );
            process::exit(1);
        }
        cobolt_compiler::build_project(&target, &opts)
    };

    match result {
        Ok(result) => {
            println!(
                "✅ Build complete!\n   Binary : {}\n   Sources: {}\n   Forms  : {}\n   AST    : {} bytes (compressed)",
                result.binary_path.display(),
                result.source_count,
                result.form_count,
                result.ast_bytes,
            );
            match &result.cargo {
                Some(cargo) => println!("   Path   : {}, because {}", result.path.name(), cargo.reason),
                None => println!("   Path   : {}", result.path.name()),
            }
        }
        Err(e) => {
            eprintln!("rcrun build: {e}");
            if matches!(
                e,
                cobolt_compiler::CompilerError::CargoNeedsToolchain { .. } | cobolt_compiler::CompilerError::Toolchain { .. }
            ) {
                eprintln!("{}", rust_install_hint());
            }
            process::exit(1);
        }
    }
}

/// How to install the Rust release PowerRustCOBOL is built with, for a Build that needs Cargo on
/// a machine without it (DESKTOP-WASM-001 R25, A4): the command the IDE's installer runs, printed
/// for the developer to run. `rcrun` installs nothing by itself.
fn rust_install_hint() -> String {
    let shell = if cfg!(windows) { "in PowerShell" } else { "in a terminal" };
    format!(
        "\nTo install Rust {}, the release PowerRustCOBOL is built with, run {shell}:\n\n    {}\n\n\
         then open a new terminal and run `rcrun build` again.",
        cobolt_compiler::warmup::release_rust(),
        cobolt_compiler::rust_install_command()
    )
}

// ── Package command ───────────────────────────────────────────────────────────

/// Package a project to install on a server: a Web project's page and Backend (spec 113, 118), or the Backend of a
/// Desktop or Mobile one (spec 117 M15), for every system this computer can make. Exits 1 when it is not made.
fn package_web_command(manifest: &Path, options: cobolt_project_tools::web::package::PackageOptions) {
    use cobolt_project_tools::web::package::{package_destination, package_web_all, PackageError};
    use cobolt_project_tools::web::package::Missing;

    let manifest = manifest.canonicalize().unwrap_or_else(|_| manifest.to_path_buf());
    let dir = package_destination(manifest.parent().unwrap_or(Path::new(".")), options.to.as_deref());
    println!("rcrun package: the install package of every system this computer can make → {}", dir.display());
    let started = std::time::Instant::now();
    let result = package_web_all(&manifest, &options, &mut |folder, step| match folder {
        Some(f) => println!("  [{:>5.1} s] {f}: {}", started.elapsed().as_secs_f64(), step.label()),
        None => println!("  [{:>5.1} s] {}", started.elapsed().as_secs_f64(), step.label()),
    });
    match result {
        Ok(all) => {
            println!("Package ready in {} ({:.1} s)", all.dir.display(), all.seconds);
            println!("  {}", all.readme.display());
            for s in &all.systems {
                let p = &s.packaged;
                println!("  {}/", s.folder);
                println!("    {}  {} bytes, sha256 {}", file_name_of(&p.zip), p.zip_bytes, p.sha256);
                println!("    {}", file_name_of(&p.script));
                if let Some(l) = &s.launcher {
                    println!("    {}  (double-click to install)", file_name_of(l));
                }
                for n in &p.notes {
                    println!("    note: {n}");
                }
            }
            for m in &all.missing {
                match m {
                    Missing::OnlyOn { system, os } => println!("  not made: {system}: only a {} computer makes it", os_word(*os)),
                    Missing::Failed { system, why } => println!("  not made: {system}: {why}"),
                }
            }
            println!("Copy the folder of the server's system to the server and double-click the launcher, or run the script there:");
            println!("it asks what it needs. README.txt says the rest.");
            if all.wss {
                let caller = if all.serves.is_app() { "application" } else { "page" };
                println!("The installer asks for the server's name or IP address and, since the {caller} reaches its Backend only over wss://, the certificate and the private key (PEM) for that name.");
            }
            if !all.required_secrets.is_empty() {
                println!("The Backend reads these secrets: {}. The installer asks for each.", all.required_secrets.join(", "));
            }
        }
        Err(PackageError::Refused(why)) => {
            eprintln!("rcrun package: this project cannot be installed as it is: {why}");
            process::exit(1);
        }
        Err(PackageError::Failed(why)) => {
            eprintln!("rcrun package: the package was not made, and {} is as it was: {why}", dir.display());
            process::exit(1);
        }
    }
}

fn file_name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn os_word(os: cobolt_project_tools::web::package::TargetOs) -> &'static str {
    match os {
        cobolt_project_tools::web::package::TargetOs::Linux => "Linux",
        cobolt_project_tools::web::package::TargetOs::MacOs => "Mac",
        cobolt_project_tools::web::package::TargetOs::Windows => "Windows",
    }
}

/// Package a Cobolt project into a self-contained zip archive.
///
/// Usage:
///   `rcrun package [cobolt.toml] [--output path.zip]`
///
/// If no manifest path is given, the function looks for `cobolt.toml` in the
/// current directory.  The output zip defaults to `<project-name>.zip` in the
/// current directory.
fn cmd_package(args: &[String]) {
    use std::io::{Read, Write};

    // ── Argument parsing ──────────────────────────────────────────────────────

    let mut manifest_path: Option<PathBuf> = None;
    let mut output_path: Option<PathBuf> = None;
    let mut lang = String::from("en");
    let mut target: Option<String> = None;
    let mut runner_dir: Option<PathBuf> = None;
    let mut fetch_runner = false;
    let mut backend = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--target" => {
                i += 1;
                match args.get(i) {
                    Some(word) => target = Some(word.clone()),
                    None => {
                        eprintln!("rcrun package: --target requires a system (for example linux-x86_64)");
                        process::exit(2);
                    }
                }
            }
            "--runner-dir" => {
                i += 1;
                match args.get(i) {
                    Some(dir) => runner_dir = Some(PathBuf::from(dir)),
                    None => {
                        eprintln!("rcrun package: --runner-dir requires a folder");
                        process::exit(2);
                    }
                }
            }
            "--fetch-runner" => fetch_runner = true,
            "--backend" => backend = true,
            "--lang" => {
                i += 1;
                match args.get(i) {
                    Some(code) => lang = code.clone(),
                    None => {
                        eprintln!("rcrun package: --lang requires a language code (en es pt ja zh fr)");
                        process::exit(2);
                    }
                }
            }
            "--output" | "-o" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("rcrun package: --output requires a path argument");
                    process::exit(2);
                }
                output_path = Some(PathBuf::from(&args[i]));
            }
            arg if !arg.starts_with('-') => {
                manifest_path = Some(PathBuf::from(arg));
            }
            other => {
                eprintln!("rcrun package: unknown flag '{other}'");
                process::exit(2);
            }
        }
        i += 1;
    }

    // Default: cobolt.toml in the current directory.
    let manifest_path = manifest_path.unwrap_or_else(|| PathBuf::from("cobolt.toml"));

    if !manifest_path.exists() {
        eprintln!(
            "rcrun package: manifest not found: '{}'",
            manifest_path.display()
        );
        eprintln!("  Run `rcrun package <path/to/cobolt.toml>` or cd into the project root.");
        process::exit(1);
    }

    // Spec 118: a Web project is packaged for every system this computer can make; the system is no longer chosen, and a
    // runner that is not here is downloaded and verified without being asked.
    if let Some(flag) = target.as_ref().map(|_| "--target").or(fetch_runner.then_some("--fetch-runner")) {
        eprintln!("rcrun package: {flag} is no longer a flag (spec 118): a Web project is packaged for every system this computer can make, into <project>/dist/backend, and a runner that is not here is downloaded and verified");
        process::exit(2);
    }

    if let Ok(view) = cobolt_compiler::project_manifest_view(&manifest_path) {
        // The package of a Web project, and of a Mobile one with a Backend, is for a server: `--backend` changes nothing there.
        let project_dir = manifest_path.parent().unwrap_or(std::path::Path::new("."));
        if backend || cobolt_project_tools::web::package::packs_for_a_server(view.kind, project_dir) {
            // Spec 122: --output names the folder the package goes into; a relative one is the current folder's.
            let to = output_path.as_ref().map(|p| if p.is_absolute() { p.clone() } else { std::env::current_dir().unwrap_or_default().join(p) });
            let options = cobolt_project_tools::web::package::PackageOptions {
                lang: lang.clone(),
                system: None,
                runner_dir,
                fetch_runner: true,
                version: product_version::VERSION.to_string(),
                cache_root: None,
                to,
            };
            package_web_command(&manifest_path, options);
            return;
        }
    }
    if backend {
        // The manifest could not be read as a project's: say why instead of writing a zip nobody asked for.
        let why = cobolt_compiler::project_manifest_view(&manifest_path).err().unwrap_or_default();
        eprintln!("rcrun package: --backend: {why}");
        process::exit(1);
    }
    if runner_dir.is_some() {
        eprintln!("rcrun package: --runner-dir is for a Web project or, with --backend, a Desktop or Mobile one: its Backend is joined to the runner of each system");
        process::exit(2);
    }

    // ── Load the manifest ─────────────────────────────────────────────────────

    #[derive(Deserialize)]
    struct ProjectMeta {
        name: String,
        version: String,
        main: String,
    }
    #[derive(Deserialize, Default)]
    struct ProjectFiles {
        #[serde(default)]
        sources: Vec<String>,
        #[serde(default)]
        forms: Vec<String>,
        #[serde(default)]
        assets: Vec<String>,
        /// The Backend of a Web or Mobile project (WASM-001): packaged with the rest.
        #[serde(default)]
        backend: Vec<String>,
        /// Visual Insights (spec 117 §3.2): the drafts, data sources and models, packaged with the
        /// rest as the IDE's project ZIP packages them.
        #[serde(default)]
        insights: Vec<String>,
        #[serde(default)]
        datasources: Vec<String>,
        #[serde(default)]
        models: Vec<String>,
        /// The prep flows (spec 118 R1).
        #[serde(default)]
        flows: Vec<String>,
        /// The reference tables, each a `.cref` and its CSV (spec 118 T11).
        #[serde(default)]
        references: Vec<String>,
    }
    #[derive(Deserialize)]
    struct CoboltProject {
        project: ProjectMeta,
        #[serde(default)]
        files: ProjectFiles,
    }

    let manifest_text = match std::fs::read_to_string(&manifest_path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!(
                "rcrun package: cannot read '{}': {e}",
                manifest_path.display()
            );
            process::exit(1);
        }
    };

    let proj: CoboltProject = match toml::from_str(&manifest_text) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("rcrun package: malformed cobolt.toml: {e}");
            process::exit(1);
        }
    };

    let project_dir = manifest_path
        .canonicalize()
        .unwrap_or_else(|_| manifest_path.clone())
        .parent()
        .map(|p| p.to_owned())
        .unwrap_or_else(|| PathBuf::from("."));

    // ── Resolve output path ───────────────────────────────────────────────────

    let zip_name = format!(
        "{}.zip",
        proj.project.name.to_ascii_lowercase().replace(' ', "_")
    );
    let out_zip = output_path.unwrap_or_else(|| PathBuf::from(&zip_name));

    println!(
        "rcrun package: packaging '{}' v{} → {}",
        proj.project.name,
        proj.project.version,
        out_zip.display()
    );

    // ── Build zip ─────────────────────────────────────────────────────────────

    let file = match std::fs::File::create(&out_zip) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("rcrun package: cannot create '{}': {e}", out_zip.display());
            process::exit(1);
        }
    };

    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o644);
    let exec_opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o755);

    let mut count = 0usize;
    let mut missing: Vec<String> = Vec::new();

    // ── cobolt.toml ───────────────────────────────────────────────────────────
    if let Err(e) = zip.start_file("cobolt.toml", opts) {
        eprintln!("rcrun package: zip error: {e}");
        process::exit(1);
    }
    zip.write_all(manifest_text.as_bytes()).unwrap();
    count += 1;

    // ── Required Apache-2.0 notices ───────────────────────────────────────────
    for (name, text) in [
        ("LICENSE", cobolt_compiler::LICENSE_TEXT),
        ("NOTICE", cobolt_compiler::NOTICE_TEXT),
        (
            "POWERRUSTCOBOL-NOTICE.txt",
            cobolt_compiler::RUNTIME_NOTICE_TEXT,
        ),
    ] {
        if zip.start_file(name, opts).is_ok() {
            zip.write_all(text.as_bytes()).unwrap();
            count += 1;
        }
    }

    // ── Project files ─────────────────────────────────────────────────────────
    let all_files: Vec<&str> = proj
        .files
        .sources
        .iter()
        .chain(proj.files.forms.iter())
        .chain(proj.files.assets.iter())
        .chain(proj.files.backend.iter())
        .chain(proj.files.insights.iter())
        .chain(proj.files.datasources.iter())
        .chain(proj.files.models.iter())
        .chain(proj.files.flows.iter())
        .chain(proj.files.references.iter())
        .map(|s| s.as_str())
        .collect();

    for rel in &all_files {
        let abs = project_dir.join(rel);
        if !abs.exists() {
            missing.push(rel.to_string());
            continue;
        }
        let mut f = match std::fs::File::open(&abs) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("  warning: cannot read '{}': {e}", abs.display());
                continue;
            }
        };
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).unwrap();

        if let Err(e) = zip.start_file(*rel, opts) {
            eprintln!("rcrun package: zip error: {e}");
            process::exit(1);
        }
        zip.write_all(&buf).unwrap();
        count += 1;
        println!("  + {rel}");
    }

    // ── cobolt binary (optional) ──────────────────────────────────────────────
    if let Some(bin) = find_cobolt_binary() {
        let mut f = std::fs::File::open(&bin).unwrap();
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).unwrap();
        let name = bin.file_name().and_then(|n| n.to_str()).unwrap_or("cobolt");
        zip.start_file(name, exec_opts).unwrap();
        zip.write_all(&buf).unwrap();
        count += 1;
        println!("  + {name}  (runtime binary)");
    }

    // ── run.sh ────────────────────────────────────────────────────────────────
    let main = &proj.project.main;
    let sh = format!(
        "#!/bin/sh\n\
         DIR=\"$(cd \"$(dirname \"$0\")\" && pwd)\"\n\
         COBOLT=\"$DIR/cobolt\"\n\
         if [ ! -x \"$COBOLT\" ]; then COBOLT=cobolt; fi\n\
         exec \"$COBOLT\" run \"$DIR/{main}\" \"$@\"\n"
    );
    zip.start_file("run.sh", exec_opts).unwrap();
    zip.write_all(sh.as_bytes()).unwrap();

    // ── run.bat ───────────────────────────────────────────────────────────────
    let bat = format!(
        "@echo off\r\n\
         set DIR=%~dp0\r\n\
         if exist \"%DIR%cobolt.exe\" (\r\n\
             \"%DIR%cobolt.exe\" run \"%DIR%{main}\" %*\r\n\
         ) else (\r\n\
             rcrun run \"%DIR%{main}\" %*\r\n\
         )\r\n"
    );
    zip.start_file("run.bat", opts).unwrap();
    zip.write_all(bat.as_bytes()).unwrap();

    // ── README.txt ────────────────────────────────────────────────────────────
    let readme = format!(
        "# {} {}\n\
         \n\
         To run this project:\n\
         \n\
           On Linux / macOS:  chmod +x run.sh cobolt 2>/dev/null && ./run.sh\n\
           On Windows:        run.bat\n\
         \n\
         If the 'cobolt' binary is not included, install it first:\n\
           cargo install cobolt-cli  # installs as 'rcrun'\n\
         \n\
         Main entry point: {main}\n",
        proj.project.name, proj.project.version,
    );
    zip.start_file("README.txt", opts).unwrap();
    zip.write_all(readme.as_bytes()).unwrap();

    if let Err(e) = zip.finish() {
        eprintln!("rcrun package: zip finalisation failed: {e}");
        process::exit(1);
    }

    // ── Summary ───────────────────────────────────────────────────────────────
    println!(
        "\nrcrun package: done — {count} file(s) → {}",
        out_zip.display()
    );
    for m in &missing {
        eprintln!("  warning: missing file skipped: {m}");
    }
}

/// Look for a `cobolt` / `cobolt.exe` binary next to the currently running
/// executable, so it can be bundled into the archive automatically.
fn find_cobolt_binary() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for name in &["rcrun", "rcrun.exe"] {
                let c = dir.join(name);
                if c.exists() && c != exe {
                    return Some(c);
                }
            }
        }
    }
    None
}

// ── Helpers ───────────────────────────────────────────────────────────────────

/// The COBOL program's own command-line arguments: everything after the source
/// path (rcrun's own flags before the path are skipped). These feed
/// `ACCEPT … FROM COMMAND-LINE / ARGUMENT-NUMBER / ARGUMENT-VALUE`.
fn extract_program_args(args: &[String]) -> Vec<String> {
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--indexed-engine"
            || a == "-I"
            || a == "--indexed-log"
            || a == "--indexed-log-format"
            || a == "--source-format"
        {
            i += 2;
            continue;
        }
        if a.starts_with('-') {
            i += 1;
            continue;
        }
        // `a` is the source path — the rest are program arguments.
        return args.get(i + 1..).map(|s| s.to_vec()).unwrap_or_default();
    }
    Vec::new()
}

fn require_path(args: &[String], cmd: &str) -> PathBuf {
    // The first non-flag argument is the source path. Skip recognised options
    // (and their values) so e.g. `--indexed-engine rust file.cbl` works.
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--indexed-engine"
            || a == "-I"
            || a == "--indexed-log"
            || a == "--indexed-log-format"
            || a == "--source-format"
        {
            i += 2; // skip the flag and its separate value
            continue;
        }
        if a.starts_with('-') {
            i += 1; // skip `--flag=value` or any other lone flag
            continue;
        }
        return PathBuf::from(a);
    }
    eprintln!("cobolt {cmd}: missing <file> argument");
    process::exit(2);
}

/// Resolve the run's **external switches**: `--switch NAME=ON|OFF` (repeatable)
/// then the `COBOL_SWITCHES` environment variable, a comma-separated list of
/// the same `NAME=ON|OFF` pairs.
///
/// `NAME` is the implementor name a `SPECIAL-NAMES` switch clause gives the
/// switch (`SWITCH-1 IS SW-1` → `SWITCH-1`); the mnemonic works too. A switch
/// nobody sets stays off, which is the state a program sees today. Each pair is
/// read by `cobolt_runtime::external_switch`, as a built program reads
/// `COBOL_SWITCHES` (WASM-PARITY #55).
fn resolve_external_switches(args: &[String]) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut push = |spec: &str| match cobolt_runtime::external_switch(spec) {
        Some(Ok(pair)) => out.push(pair),
        Some(Err(other)) => eprintln!("cobolt: unknown switch state '{other}' (expected ON or OFF); ignoring"),
        None => {}
    };
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if let Some(v) = a.strip_prefix("--switch=") {
            push(v);
        } else if a == "--switch" {
            if let Some(v) = args.get(i + 1) {
                push(v);
            }
            i += 1;
        }
        i += 1;
    }
    if let Ok(env) = std::env::var("COBOL_SWITCHES") {
        for spec in env.split(',').filter(|s| !s.trim().is_empty()) {
            push(spec);
        }
    }
    out
}

/// Resolve the indexed (ISAM) engine: `--indexed-engine <name>` /
/// `--indexed-engine=<name>` (or `-I`) takes priority, then the
/// `COBOL_INDEXED_ENGINE` environment variable, then the default (Rust).
fn resolve_indexed_engine(args: &[String]) -> IndexedEngine {
    let mut chosen: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if let Some(v) = a.strip_prefix("--indexed-engine=") {
            chosen = Some(v.to_string());
        } else if a == "--indexed-engine" || a == "-I" {
            chosen = args.get(i + 1).cloned();
            i += 1;
        }
        i += 1;
    }
    let chosen = chosen.or_else(|| std::env::var("COBOL_INDEXED_ENGINE").ok());
    match chosen {
        Some(name) => match IndexedEngine::parse(&name) {
            Some(e) => e,
            None => {
                // One source of truth for the default: `IndexedEngine::default()`.
                // Naming an engine here instead is how the CLI went on creating
                // redb containers after the default moved to PRCIDXD1 at
                // 1.70.24 — the enum said one thing and this said another.
                eprintln!(
                    "cobolt: unknown indexed engine '{name}' (expected: \
                     rust | rm-cobol85 | fujitsu | redb); using the default"
                );
                IndexedEngine::default()
            }
        },
        None => IndexedEngine::default(),
    }
}

/// Resolve the INDEXED observability log level: `--indexed-log <basic|full>` /
/// `--indexed-log=<...>` takes priority, then `COBOL_INDEXED_LOG`, then Off.
/// `--indexed-log true` is an alias for `basic`. The log (redb engine only) is
/// written to `<assign-path>.log`.
fn resolve_indexed_log_level(args: &[String]) -> cobolt_runtime::indexed_log::LogLevel {
    let mut chosen: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if let Some(v) = a.strip_prefix("--indexed-log=") {
            chosen = Some(v.to_string());
        } else if a == "--indexed-log" {
            chosen = args.get(i + 1).cloned();
            i += 1;
        }
        i += 1;
    }
    let chosen = chosen.or_else(|| std::env::var("COBOL_INDEXED_LOG").ok());
    chosen
        .map(|s| cobolt_runtime::indexed_log::LogLevel::parse(&s))
        .unwrap_or(cobolt_runtime::indexed_log::LogLevel::Off)
}

/// Resolve the INDEXED log line format: `--indexed-log-format <text|json>` /
/// `--indexed-log-format=<...>`, then `COBOL_INDEXED_LOG_FORMAT`, then text
/// (logfmt). `json` emits NDJSON for Grafana/Loki (`| json`).
fn resolve_indexed_log_format(args: &[String]) -> cobolt_runtime::indexed_log::LogFormat {
    let mut chosen: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if let Some(v) = a.strip_prefix("--indexed-log-format=") {
            chosen = Some(v.to_string());
        } else if a == "--indexed-log-format" {
            chosen = args.get(i + 1).cloned();
            i += 1;
        }
        i += 1;
    }
    let chosen = chosen.or_else(|| std::env::var("COBOL_INDEXED_LOG_FORMAT").ok());
    chosen
        .map(|s| cobolt_runtime::indexed_log::LogFormat::parse(&s))
        .unwrap_or(cobolt_runtime::indexed_log::LogFormat::Text)
}

/// A COBOL source as text — UTF-8, or Windows-1252 as a program written on
/// Windows (PowerCOBOL) is saved.
fn read_source(path: &PathBuf) -> String {
    match cobolt_lexer::read_source_file(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("cobolt: cannot read '{}': {e}", path.display());
            process::exit(1);
        }
    }
}

fn detect_format(_source: &str, _path: &PathBuf) -> SourceFormat {
    // PowerRustCOBOL source is treated as free form. (Set COBOLT_FIXED=1 to opt
    // into fixed-form parsing for legacy fixed-column sources.)
    if std::env::var("COBOLT_FIXED").as_deref() == Ok("1") {
        return SourceFormat::Fixed;
    }
    SourceFormat::Free
}

/// Resolve the source format: `--source-format <free|fixed|auto>` /
/// `--source-format=<…>`, then `COBOLT_SOURCE_FORMAT`, then `auto`.
///
/// `fixed` selects the **classic COBOL-85 reference format** — sequence area,
/// indicator column, source in columns 8-72, identification area discarded, and
/// continuation lines joined. That is what card-image source such as the NIST
/// CCVS85 validation suite needs, and it is never chosen by detection: applying
/// the column rules to source that was not written for them deletes code.
///
/// `auto` keeps the historical behaviour — free form, unless `COBOLT_FIXED=1`
/// asks for the relaxed fixed reading that generated form sources use.
fn resolve_source_format(args: &[String], source: &str, path: &PathBuf) -> SourceFormat {
    let mut chosen: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if let Some(v) = a.strip_prefix("--source-format=") {
            chosen = Some(v.to_string());
        } else if a == "--source-format" {
            chosen = args.get(i + 1).cloned();
            i += 1;
        }
        i += 1;
    }
    let chosen = chosen.or_else(|| std::env::var("COBOLT_SOURCE_FORMAT").ok());
    match chosen.as_deref().map(str::trim) {
        Some(s) if s.eq_ignore_ascii_case("fixed") || s.eq_ignore_ascii_case("fixed-strict") => {
            SourceFormat::FixedStrict
        }
        Some(s) if s.eq_ignore_ascii_case("fixed-relaxed") => SourceFormat::Fixed,
        Some(s) if s.eq_ignore_ascii_case("free") => SourceFormat::Free,
        Some(s) if s.eq_ignore_ascii_case("auto") => detect_format(source, path),
        Some(other) => {
            eprintln!(
                "cobolt: unknown --source-format '{other}' \
                 (expected free, fixed, fixed-relaxed or auto)"
            );
            process::exit(2);
        }
        None => detect_format(source, path),
    }
}

/// The analyser options `rcrun run` / `rcrun check` use. An undeclared
/// data-item reference is an ERROR (1.70.77) — `rcrun` is a product gate.
/// `COBOL_TOLERATE_UNDECLARED=1` demotes it to a warning; it exists for the
/// CCVS85 conformance harness alone, whose members are run untouched: their
/// X-cards (`XXXXX081`) are implementor names the installer substitutes, and
/// their column-7 selector lines reference items declared on other selector
/// lines — undeclared by the suite's construction, not by mistake.
fn analyze_opts() -> cobolt_semantic::AnalyzeOptions {
    let tolerate = std::env::var("COBOL_TOLERATE_UNDECLARED")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes"))
        .unwrap_or(false);
    cobolt_semantic::AnalyzeOptions {
        tolerate_undeclared: tolerate,
        ..Default::default()
    }
}

fn print_diagnostics(diagnostics: &[cobolt_semantic::SemanticDiagnostic], file: &str) -> bool {
    let mut has_errors = false;
    for d in diagnostics {
        let sev = match d.severity {
            Severity::Error => {
                has_errors = true;
                "error"
            }
            Severity::Warning => "warning",
            Severity::Info => "note",
        };
        eprintln!(
            "{file}:{}:{}: {sev}: {}",
            d.span.line, d.span.col, d.message
        );
    }
    has_errors
}

/// The product version, from the IDE's `crates/cobolt-ide/src/version.rs`
/// (which holds only this constant), so `rcrun mcp` reports what the IDE does.
mod product_version {
    include!("../../cobolt-ide/src/version.rs");
}

#[cfg(test)]
mod mcp_start_tests {
    use super::*;

    /// Spec 084 R21: the start folder is Claude Code's project folder when
    /// given, searched upward to its manifest.
    #[test]
    fn the_start_folder_is_found_upward_from_claude_project_dir() {
        let dir = std::env::temp_dir().join(format!("prc-084-start-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("forms/deep")).unwrap();
        std::fs::write(dir.join("Demo.project.toml"), "[project]\nname = \"Demo\"\n").unwrap();
        let found = mcp_start_folder(Some(dir.join("forms/deep").into_os_string()));
        assert_eq!(found, dir.join("Demo.project.toml"));
        let _ = std::fs::remove_dir_all(&dir);
        println!("start folder: CLAUDE_PROJECT_DIR = <project>/forms/deep -> <project>/Demo.project.toml");
    }
}
