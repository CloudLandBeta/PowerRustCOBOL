// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! `rcrun run-form` — standalone GUI form runner.
//!
//! Runs a form program (a `.cfrm` layout + its generated `.cbl`) in **its own
//! process and event loop**. The IDE spawns this for Run Form, so the IDE
//! stays idle while the form does the work — and what you test is exactly
//! what `rcrun build` ships, because since spec 042 the window is the SAME
//! shared form host (`cobolt-form-host`) a compiled application runs. This
//! file is only the run-form glue: argument parsing, parse/check diagnostics,
//! the debug-wired interpreter thread, and on-disk theme-pack discovery — the
//! per-host seam (042 R30).
//!
//! ```text
//! rcrun run-form <form.cfrm> <program.cbl>
//! ```
//!
//! DISPLAY output goes to stdout (the IDE pipes it into its Output pane);
//! parse/semantic/runtime errors go to stderr and yield a non-zero exit code.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};

use cobolt_lexer::{tokenize, SourceFormat};
use cobolt_parser::parse;
use cobolt_runtime::{FormEvent, Interpreter, StateUpdate};


// ── Shared host pieces (spec 042) ─────────────────────────────────────────────
// Control state, seeding, diagnostics and the host itself all live in
// `cobolt-form-host`; every host consumes the same code.
use cobolt_form_host::diagnostics::{env_flag, write_diagnostics_dump};
use cobolt_form_host::flatten_controls;

/// 051 — recursive `<STEM>.cfrm` lookup (case-insensitive, depth-capped): the
/// run-form sibling of the designer's `forms_under` scan, so an `open-form:`
/// or OpenStandAloneForm* target resolves against the same tree the picker
/// showed.
/// Spec 085 — register the MenuBar and SideMenu sidecars of `form` (saved at
/// `cfrm`, opened as `id`) under that form's own name.
fn register_form_menus(cfrm: &std::path::Path, id: &str, form: &cobolt_forms::Form) {
    let dir = cfrm.parent().map(|d| d.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
    let mut flat: Vec<cobolt_forms::Control> = Vec::new();
    flatten_controls(&form.controls, &mut flat);
    let menus: Vec<(String, cobolt_forms::menu::MenuDefinition)> = flat
        .iter()
        .filter(|c| {
            matches!(c.control_type, cobolt_forms::ControlType::MenuBar | cobolt_forms::ControlType::SideMenu)
        })
        .filter_map(|c| {
            let def = cobolt_forms::menu::load_menu(&cobolt_forms::menu::menu_yaml_path(&dir, &c.id)).ok()?;
            Some((cobolt_forms::paint::menu_key(id, &c.id), def))
        })
        .collect();
    cobolt_forms::paint::register_more_menus(menus);
}

fn find_cfrm_by_stem(dir: &std::path::Path, want: &str, depth: usize) -> Option<PathBuf> {
    if depth > 8 {
        return None;
    }
    let entries = std::fs::read_dir(dir).ok()?;
    let mut subdirs = Vec::new();
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            subdirs.push(p);
            continue;
        }
        // A form of any kind: `.cfrm`, `.wcfrm` or `.mcfrm` (WASM-001 Q2).
        let is_cfrm = cobolt_compiler::project_kind::is_form_path(&p);
        if is_cfrm
            && p.file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case(want.trim()))
                .unwrap_or(false)
        {
            return Some(p);
        }
    }
    for d in subdirs {
        if let Some(hit) = find_cfrm_by_stem(&d, want, depth + 1) {
            return Some(hit);
        }
    }
    None
}

/// The form file `want` names under `dir`: by its file's name, else by the form's own name when no
/// file is called that (BUG-021), as a built application finds it.
fn find_cfrm(dir: &std::path::Path, want: &str) -> Option<PathBuf> {
    find_cfrm_by_stem(dir, want, 0).or_else(|| find_cfrm_by_name(dir, want.trim(), 0))
}

fn find_cfrm_by_name(dir: &std::path::Path, want: &str, depth: usize) -> Option<PathBuf> {
    if depth > 8 || want.is_empty() {
        return None;
    }
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).collect();
    entries.sort();
    let (dirs, files): (Vec<_>, Vec<_>) = entries.into_iter().partition(|p| p.is_dir());
    let named = |p: &PathBuf| {
        cobolt_compiler::project_kind::is_form_path(p)
            && std::fs::read_to_string(p)
                .ok()
                .and_then(|xml| cobolt_forms::load_form_from_str(&xml).ok())
                .is_some_and(|f| f.name.trim().eq_ignore_ascii_case(want))
    };
    files.into_iter().find(named).or_else(|| dirs.iter().find_map(|d| find_cfrm_by_name(d, want, depth + 1)))
}

/// A form file's name without its extension: what the host knows the form by.
fn stem_of(cfrm: &std::path::Path) -> Option<String> {
    cfrm.file_stem().and_then(|s| s.to_str()).map(str::to_owned)
}

/// Run Form's part of the form host: a form opens by its file's name or by its own (BUG-021).
struct RunHooks {
    root: Option<String>,
    search_root: PathBuf,
}

impl cobolt_form_host::HostHooks for RunHooks {
    fn form_key(&self, asked: &str) -> Option<String> {
        find_cfrm(&self.search_root, asked).and_then(|p| stem_of(&p))
    }
    fn main_form_key(&self) -> Option<String> {
        self.root.clone()
    }
}

use cobolt_form_host::seeding::{build_object_seed, resolve_api_keys};
use cobolt_form_host::state::{state_entry_mut, CtrlState};

/// 038 — resolve the `--fx-entrance/--fx-exit/--fx-restore` args. `killed`
/// (the `PRC_NO_WINDOW_FX=1` kill-switch) zeroes everything regardless of
/// what the args say, so any caller can force instant windows.
fn parse_fx_args(
    args: &[String],
    killed: bool,
) -> (
    cobolt_forms::window_fx::FxSpec,
    cobolt_forms::window_fx::FxSpec,
    bool,
) {
    if killed {
        return (
            cobolt_forms::window_fx::FxSpec::default(),
            cobolt_forms::window_fx::FxSpec::default(),
            false,
        );
    }
    let fx_arg = |name: &str| -> cobolt_forms::window_fx::FxSpec {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .map(|v| cobolt_forms::window_fx::FxSpec::parse(v))
            .unwrap_or_default()
    };
    (
        fx_arg("--fx-entrance"),
        fx_arg("--fx-exit"),
        args.iter().any(|a| a == "--fx-restore"),
    )
}

/// `--focus-ring <#RRGGBB>`, `--focus-pulse` and `--no-focus-ring`: how
/// keyboard focus is marked, or that it is not.
fn parse_focus_ring_args(args: &[String]) -> cobolt_forms::render::FocusRing {
    let color = args
        .iter()
        .position(|a| a == "--focus-ring")
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
        .unwrap_or("");
    let pulse = args.iter().any(|a| a == "--focus-pulse");
    let enabled = !args.iter().any(|a| a == "--no-focus-ring");
    cobolt_forms::render::FocusRing::from_settings(enabled, color, pulse)
}

/// Exit code for an application whose own records disagree about which form
/// is the main one. Distinct from a plain failure so a launcher can tell
/// "this copy has been tampered with" from "this program has a bug".
const EXIT_CORRUPT: i32 = 3;
/// Exit code for a start request aimed at a form that is not the main one.
const EXIT_NOT_MAIN: i32 = 4;

/// **Only the main form starts an application.**
///
/// A runtime opens the door the application put there; it does not let a
/// caller pick a different one. Where the main form is a sign-on form, that
/// is the whole of the application's authentication — starting form three
/// directly would step over it.
///
/// `designer` is the IDE's exemption, and only the IDE's: running any form
/// on demand is what a form designer *is*. It announces itself on stderr so
/// a designer run can never be mistaken for how the application starts.
///
/// This function either returns or ends the process. See
/// [`cobolt_compiler::main_form_guard`] for exactly what is verified — and
/// for the honest limits of a seal whose key ships with the tool.
fn enforce_main_form(cfrm: &std::path::Path, cbl: &std::path::Path, designer: bool) {
    use cobolt_compiler::main_form_guard::{authorize_form_start, StartVerdict};

    if designer {
        eprintln!(
            "run-form: DESIGNER MODE — running {} on request. This is not how the \
             application starts: a built application and `rcrun run-form` open the \
             project's main form.",
            cfrm.display()
        );
        return;
    }

    match authorize_form_start(cfrm, Some(cbl)) {
        StartVerdict::Allowed => {}
        StartVerdict::AllowedUnsealed => {
            eprintln!(
                "run-form: warning — this project carries no main-form seal, so its \
                 designation cannot be verified. Open and save it in PowerRustCOBOL to \
                 seal it."
            );
        }
        StartVerdict::Refused { requested, main } => {
            let main = if main.is_empty() {
                "this project designates no form".to_owned()
            } else {
                format!("its main form is {main}")
            };
            eprintln!(
                "run-form: {requested} is not this application's main form ({main}).\n\
                 An application always starts at its main form. Open {requested} from \
                 the running application, or run it from PowerRustCOBOL."
            );
            process::exit(EXIT_NOT_MAIN);
        }
        StartVerdict::Corrupt(why) => {
            eprintln!(
                "run-form: CORRUPTED APPLICATION — {why}.\n\
                 This application will not start. Restore it from its original \
                 distribution, or rebuild it in PowerRustCOBOL."
            );
            process::exit(EXIT_CORRUPT);
        }
    }
}

pub fn cmd_run_form(args: &[String]) {
    let (cfrm_path, cbl_path) = match (args.first(), args.get(1)) {
        (Some(a), Some(b)) => (PathBuf::from(a), PathBuf::from(b)),
        _ => {
            eprintln!(
                "usage: rcrun run-form <form.cfrm> <program.cbl> [--theme-default <id>] [--icon <image>] [--debug]"
            );
            process::exit(2);
        }
    };
    // Anchor project-relative asset paths before anything is loaded or drawn.
    // The project directory is the one the form belongs to, found from the
    // form's own location; a form outside any project anchors on its own
    // folder, which is where its images sit in that case.
    {
        let manifest = cobolt_compiler::find_project_manifest(&cfrm_path);
        // The project's named connections, published for this whole process
        // before any form is seeded — including the embedded child forms
        // `host.rs` opens later, which cannot read `cobolt.toml` themselves.
        // A loose `.cfrm` outside any project simply has none.
        // The machine's model providers arrive by environment, not manifest.
        cobolt_form_host::seeding::publish_agent_connections_from_env();
        // WASM-005 R13: a Web or Mobile form's bound grids read and save through
        // the backend — this form's and the child forms it opens, which are the
        // same project's. The form file's extension says which kind it is.
        let kind = cfrm_path
            .extension()
            .and_then(|e| e.to_str())
            .and_then(cobolt_compiler::project_kind::ProjectKind::of_form_extension);
        cobolt_form_host::seeding::publish_remote_bindings(kind.is_some_and(|k| !k.is_desktop()));
        if let Some(m) = manifest.as_deref() {
            let catalogue = cobolt_compiler::project_connections(m);
            cobolt_form_host::seeding::publish_connections(catalogue.rest);
            cobolt_form_host::seeding::publish_search_connections(catalogue.search);
            cobolt_form_host::seeding::publish_aws_connections(catalogue.aws);
            // `[agents] file_memory_limit_mb` (spec 075), for every
            // interpreter this process builds, child forms' included.
            cobolt_runtime::mcp_tool::publish_file_memory_limit(
                cobolt_compiler::project_file_memory_limit(m),
            );
            // `[links] schemes` (WASM-006 R7), for every Hyperlink of this process.
            cobolt_form_host::seeding::publish_link_schemes(cobolt_compiler::project_link_schemes(m));
            // WASM-018 T27: the fonts the project's forms and programs name that this machine has, registered with
            // every graphics registry, the same files a Web build ships (the project's own `Assets/` fonts follow the
            // anchor set below).
            cobolt_runtime::interpreter::graphics::publish_project_fonts(cobolt_project_tools::fonts::project_font_files(m));
            crate::install_project_sql_catalog(m);
            cobolt_runtime::publish_format_locale(&cobolt_compiler::project_locale(m));
            cobolt_runtime::publish_format_currency(&cobolt_compiler::project_currency(m));
        }
        let anchor = manifest
            .and_then(|m| m.parent().map(|p| p.to_path_buf()))
            .or_else(|| cfrm_path.parent().map(|p| p.to_path_buf()));
        if let Some(dir) = anchor {
            cobolt_forms::assets::set_base(dir);
        }
        // A KnowledgeBase with `Embedder = Builtin` looks for its model beside
        // the application first — but Run Form is the IDE running a project,
        // and the IDE already holds the very same model for Grace
        // (`~/PowerRustCOBOL/data/models`, `cobolt-agents`' `ide_data_dir`).
        // Point the runtime at it rather than download 470 MB a second time
        // into the project (operator, 2026-09-27). Never over a host's choice.
        if std::env::var_os(cobolt_runtime::kb_models_env()).is_none() {
            if let Some(home) = std::env::var_os("HOME") {
                let ide_models = PathBuf::from(home).join("PowerRustCOBOL/data/models");
                if cobolt_runtime::kb_model_is_cached(&ide_models) {
                    std::env::set_var(cobolt_runtime::kb_models_env(), &ide_models);
                }
            }
        }
    }
    // Before anything is loaded, parsed or drawn: may this form start at all?
    // `--designer` is passed by the IDE, and by nothing that ships.
    enforce_main_form(
        &cfrm_path,
        &cbl_path,
        args.iter().any(|a| a == "--designer"),
    );
    // Project-level default theme id, forwarded by the IDE (per-form overrides
    // in the .cfrm still win — same resolution the designer canvas uses).
    let theme_default: Option<String> = args
        .iter()
        .position(|a| a == "--theme-default")
        .and_then(|i| args.get(i + 1))
        .cloned();
    let icon_path: Option<PathBuf> = args
        .iter()
        .position(|a| a == "--icon")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from);
    // Debug mode: the IDE (or any future remote host — Android/iOS) controls
    // the interpreter over stdin/stdout. Commands arrive as `@DBG <json>` lines
    // on stdin; DebugEvents leave as `@DBG <json>` lines on stdout. Plain
    // stdout lines remain DISPLAY output. The program starts paused at line 1.
    let debug_mode = args.iter().any(|a| a == "--debug");
    // The indexed-file engine, resolved exactly as `rcrun run` resolves it
    // (`--indexed-engine`/`-I`, then `COBOL_INDEXED_ENGINE`, then the default).
    // The IDE passes the project's choice here. The root interpreter gets it
    // below and the host hands it to every child form it opens.
    let indexed_engine = crate::resolve_indexed_engine(args);
    // When ANY diagnostic is enabled, the IDE forwards `--diagnostics-dump
    // <project>`; write the detailed per-control dump once, at launch.
    let diagnostics_dump_project: Option<String> = args
        .iter()
        .position(|a| a == "--diagnostics-dump")
        .and_then(|i| args.get(i + 1))
        .cloned();
    // 038 — window effects, resolved by the IDE (project × form opt-out ×
    // kill-switch). `PRC_NO_WINDOW_FX` overrides even explicit args so any
    // caller (automation, CI) can force instant windows — read with the one
    // shared truthiness rule (spec 042 R28).
    let fx_killed = env_flag("PRC_NO_WINDOW_FX");
    let (fx_entrance, fx_exit, fx_restore) = parse_fx_args(args, fx_killed);
    // The project's focus ring (`[forms] focus-ring-color` / `-pulse`), passed
    // by the IDE; absent means the renderer's default.
    cobolt_forms::render::set_focus_ring(parse_focus_ring_args(args));

    // ── Load the form layout ──────────────────────────────────────────────────
    let mut form = match cobolt_forms::load_form(&cfrm_path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("run-form: cannot load {}: {e}", cfrm_path.display());
            process::exit(1);
        }
    };
    // A ComboBox / ListBox with an ItemsFile reads its items now, as it opens.
    cobolt_forms::items_file::apply(&mut form.controls);

    if let Some(project) = diagnostics_dump_project.as_deref() {
        write_diagnostics_dump(project, &form);
    }

    // ── Parse + analyse the COBOL program ─────────────────────────────────────
    let source = match std::fs::read_to_string(&cbl_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("run-form: cannot read {}: {e}", cbl_path.display());
            process::exit(1);
        }
    };
    let fmt = SourceFormat::detect(&source);
    // COPY / REPLACE, as `rcrun run` expands them: a form's program was
    // tokenized raw, so a copybook's items never arrived and the handlers
    // using them failed as undeclared (operator, 2026-09-27).
    let tokens = match cobolt_lexer::preprocess_program(&source, &cbl_path, fmt) {
        Some(exp) => {
            for e in &exp.errors {
                eprintln!("run-form: {}: copybook error: {e}", cbl_path.display());
            }
            cobolt_lexer::tokenize_expansion(&exp)
        }
        None => tokenize(&source, fmt),
    };
    let parse_result = parse(tokens);
    let mut hard_errors = false;
    for d in &parse_result.diagnostics {
        let sev = match d.severity {
            cobolt_parser::Severity::Error => {
                hard_errors = true;
                "error"
            }
            cobolt_parser::Severity::Warning => "warning",
        };
        eprintln!(
            "{}:{}:{}: {sev}: {}",
            cbl_path.display(),
            d.span.line,
            d.span.col,
            d.message
        );
    }
    let program = match parse_result.program {
        Some(p) if !hard_errors => p,
        _ => {
            eprintln!("run-form: aborting — parse errors found.");
            process::exit(1);
        }
    };
    // The receiver check (2026-10-02): a `X::…` naming no control of this
    // form is an error, not a call that silently reaches nothing. So is a
    // literal `CALL` naming no program, paragraph or Common Code procedure
    // (2026-10-08) — the Common Code is linked below, after this analysis.
    let sem = cobolt_semantic::analyze_with(
        &program,
        &cobolt_semantic::AnalyzeOptions {
            known_objects: Some(cobolt_forms::toolbar::object_names(&form)),
            // A layer's properties are checked too (spec 091 R37).
            known_layers: Some(cobolt_forms::toolbar::layer_names(&form)),
            known_programs: cobolt_compiler::common_code_names(&cbl_path),
            ..Default::default()
        },
    );
    for d in &sem.diagnostics {
        use cobolt_semantic::Severity;
        let sev = match d.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        };
        eprintln!(
            "{}:{}:{}: {sev}: {}",
            cbl_path.display(),
            d.span.line,
            d.span.col,
            d.message
        );
    }
    if !sem.is_ok() {
        eprintln!("run-form: aborting — semantic errors found.");
        process::exit(1);
    }
    // The project's Common Code, which the form's handlers CALL — linked as the
    // build links it into the application.
    let mut program = program;
    for w in cobolt_compiler::link_common_code(&cbl_path, &mut program) {
        eprintln!("run-form: {w}");
    }

    // ── Flatten controls + initial state + object-registry seed ──────────────
    let mut flat: Vec<cobolt_forms::Control> = Vec::new();
    flatten_controls(&form.controls, &mut flat);
    flat.sort_by_key(|c| c.z_order);

    // One entry per control, and one per layer — hidden (spec 091 R35).
    let mut state: HashMap<String, CtrlState> =
        cobolt_form_host::state::initial_state(&flat, &form.layers);

    // Seed the interpreter's visual-object registry with every control's
    // designed properties, so property references and method getters return
    // the configured values before any setter runs — via the shared builder
    // (spec 042 R20), so run-form and compiled applications seed identically.
    let (maps_api_key, search_api_key) = resolve_api_keys();
    // Loaded before the interpreter starts: it needs the SideMenus' designed
    // rows before the program's first statement (spec 066).
    let designed_side_menus: Vec<(String, cobolt_forms::menu::MenuDefinition)>;
    // Every MenuBar / SideMenu's structure, read from the sidecars beside the
    // `.cfrm` — the same files, and the same rule, the designer canvas loads.
    //
    // Only the SideMenu branch below used to read a menu at all, because a
    // SideMenu is what puts an application into shell mode. A MenuBar
    // deliberately does not, so nothing ever loaded its sidecar here and the
    // bar painted "MenuBar (empty)" while the RAD showed it full (operator,
    // 2026-09-06). Registering them all fixes the bar without touching the
    // shell decision, which still turns on the SideMenu alone.
    {
        let dir = cfrm_path
            .parent()
            .map(|d| d.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        let mut flat_all: Vec<cobolt_forms::Control> = Vec::new();
        flatten_controls(&form.controls, &mut flat_all);
        let menus: Vec<(String, cobolt_forms::menu::MenuDefinition)> = flat_all
            .iter()
            .filter(|c| {
                matches!(
                    c.control_type,
                    cobolt_forms::ControlType::MenuBar | cobolt_forms::ControlType::SideMenu
                )
            })
            .filter_map(|c| {
                let yaml = cobolt_forms::menu::menu_yaml_path(&dir, &c.id);
                let def = cobolt_forms::menu::load_menu(&yaml).ok()?;
                Some((c.id.clone(), def))
            })
            .collect();
        // Spec 066 — the interpreter refuses a program's edit to a designed
        // row, so it is handed each SideMenu's designed rows before it runs.
        designed_side_menus = menus
            .iter()
            .filter(|(id, _)| {
                flat_all.iter().any(|c| {
                    c.id == *id && c.control_type == cobolt_forms::ControlType::SideMenu
                })
            })
            .cloned()
            .collect();
        // Spec 085 — registered under this form's own name as well as the
        // bare control id, so another form's `SideMenu-1` keeps its own menu.
        let root_stem = cfrm_path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_owned();
        cobolt_forms::paint::register_menus(
            menus.into_iter().map(|(id, def)| (cobolt_forms::paint::menu_key(&root_stem, &id), def)),
        );
    }

    let seed = build_object_seed(
        &form,
        &flat,
        maps_api_key.as_deref(),
        search_api_key.as_deref(),
    );

    // ── Interpreter thread ────────────────────────────────────────────────────
    let (ev_tx, ev_rx) = mpsc::channel::<FormEvent>();
    let (input_tx, input_rx) = mpsc::channel::<StateUpdate>();
    let (state_tx, state_rx) = mpsc::channel::<StateUpdate>();
    let (display_tx, display_rx) = mpsc::channel::<String>();

    let pending = Arc::new(AtomicUsize::new(0));
    let finished = Arc::new(AtomicBool::new(false));
    let error_slot: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

    // ── Remote debug wiring (`--debug`) ──────────────────────────────────────
    // stdin `@DBG <json RemoteDebugCmd>` lines → interpreter debug channels;
    // interpreter DebugEvents → stdout `@DBG <json DebugEvent>` lines. The
    // same line protocol can later ride adb/ssh for Android/iOS debuggees.
    //
    // The link itself lives in `cobolt-form-host` (spec 042: one form host,
    // shared by this and by every compiled application). It moved there so a
    // BUILT binary could be the debuggee too — which is the only way to debug
    // a program containing `EXEC RUST`, whose blocks are native code this
    // interpreter has no registry for.
    let debug_wiring = debug_mode.then(cobolt_form_host::debug_link::stdio_debug_wiring);

    // ── 037/051 window supervisor ─────────────────────────────────────────────
    // The interpreter's OpenForm*/handle/window methods talk to a real
    // FormSupervisor owned by the GUI loop; a SpawnWindow builds a real child
    // window over the disk-backed form source below (051 R6/R13).
    let (form_req_tx, form_req_rx) =
        mpsc::channel::<cobolt_runtime::form_host::FormRequest>();
    let (closed_tx, closed_rx) = mpsc::channel::<String>();
    let form_object = form.name.trim().to_ascii_uppercase();
    // WASM-014 T9: the backend's version notices and warnings reach this main form as events, from every form of the run.
    cobolt_runtime::interpreter::remote::set_main_form_events(ev_tx.clone(), &form_object);

    // 051 Q1 — the ROOT interpreter's object bridge becomes the ONE shared,
    // process-wide bridge every spawned child adopts; the thread exports its
    // Arc right after construction.
    let (bridge_tx, bridge_rx) = mpsc::channel();
    // Spec 087 R37 — ONE SQL run unit for the application: the main form
    // owns it (and ends it, R38); every form the host opens joins it.
    let sql_unit = Arc::new(std::sync::Mutex::new(cobolt_runtime::esql::SqlRunUnit::default()));
    {
        let sql_unit = Arc::clone(&sql_unit);
        let finished = Arc::clone(&finished);
        let error_slot = Arc::clone(&error_slot);
        let pending = Arc::clone(&pending);
        let form_req_tx = form_req_tx.clone();
        let control_ids: Vec<String> = form.controls.iter().map(|c| c.id.clone()).collect();
        let form_object = form_object.clone();
        // On the program stack, as every host runs a program (`stack_guard`).
        cobolt_runtime::stack_guard::spawn_program_thread("form", move || {
            let mut interp = Interpreter::new_with_channels(program, ev_rx, state_tx, display_tx);
            interp.set_sql_run_unit(sql_unit, true);
            // How the FORM spells its control ids. A COBOL word reaches the
            // interpreter upper-cased, so an event it queues itself would be
            // dispatched as `AGENT-HELPER` while the generated loop compares
            // against `"Agent-Helper"` and matches nothing.
            interp.set_control_ids(control_ids);
            interp.set_indexed_engine(indexed_engine);
            let _ = bridge_tx.send(interp.shared_rust_bridge());
            interp.set_input_channel(input_rx);
            interp.set_event_counter(pending);
            interp.set_form_host(
                form_req_tx,
                cobolt_runtime::form_host::ROOT_HANDLE,
                &form_object,
                closed_rx,
            );
            interp.seed_objects(seed);
            for (id, def) in &designed_side_menus {
                interp.set_designed_menu(id, def);
            }
            if let Some((cmd_rx, ev_tx, bps, scope)) = debug_wiring {
                interp.attach_debug_channels(cmd_rx, ev_tx, bps);
                interp.set_debug_user_scope(scope);
            }
            match interp.run() {
                Ok(()) => {}
                Err(e) if e.is_exit_signal() => {}
                Err(e) => {
                    if let Ok(mut slot) = error_slot.lock() {
                        *slot = Some(e.to_string());
                    }
                }
            }
            finished.store(true, Ordering::Relaxed);
        })
        .expect("cannot start the form's program thread");
    }
    let shared_rust_bridge = bridge_rx.recv().ok();

    // ── Theme + glass parity with the designer canvas (spec 017/007) ──────────
    // Resolve the form's theme (per-form override ?? project default ?? Liquid
    // Glass) against packs discovered next to the executable — the same lookup
    // the IDE performs — so the standalone window paints identically. The pack
    // SOURCE (disk here, embedded art in a compiled application) is the
    // per-host part; the resolution rule is not.
    let theme_id =
        cobolt_forms::theme::resolve_theme_id(form.theme.as_deref(), theme_default.as_deref());
    // A procedural theme has no pack on disk — do not go looking for one.
    let theme_pack: Option<Arc<cobolt_forms::theme_pack::ThemePack>> =
        if cobolt_forms::theme::ThemeCatalog::procedural_ids().contains(&theme_id.as_str()) {
            None
        } else {
            let themes_dir = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("assets/themes")))
                .filter(|d| d.is_dir())
                .unwrap_or_else(|| PathBuf::from("assets/themes"));
            cobolt_forms::theme_pack::discover_packs(&themes_dir)
                .into_iter()
                .find(|p| p.id == theme_id)
                .map(Arc::new)
        };
    // 050 R3 — an asset pack may declare that it owns the whole look; that
    // declaration lives in its manifest, so it is read from the resolved pack
    // rather than guessed from the id.
    let surface_theme = match theme_pack.as_ref() {
        Some(p) => cobolt_forms::surface_theme::for_pack(p.manifest.self_contained),
        None => cobolt_forms::surface_theme::for_theme_id(&theme_id),
    };

    // ── GUI event loop (own process — the IDE stays idle) ─────────────────────
    // The window itself is the SHARED form host (spec 042 R1): everything from
    // here — viewport assembly, 038 effects, 037 lifecycle, state routing —
    // is the same code a compiled application runs. This glue's own pieces
    // ended above: args, parse/check, the debug-wired interpreter thread and
    // disk theme discovery (the R30 seam).
    //
    // 049 R2/R3 — a form carrying a SideMenu control starts in SHELL mode
    // (MenuPane + breadcrumb + ContentPane, one window); any other form —
    // including one with a MenuBar — keeps the classic one-window mode
    // exactly as before.
    let shell_mode = form.has_side_menu();
    let root_menu = if shell_mode {
        form.side_menu_control_id().and_then(|ctrl_id| {
            let dir = cfrm_path.parent()?;
            let yaml = cobolt_forms::menu::menu_yaml_path(dir, &ctrl_id);
            let def = cobolt_forms::menu::load_menu(&yaml).ok()?;
            Some((ctrl_id, def))
        })
    } else {
        None
    };
    // 051 R6/R13 — the disk-backed form source: a child form's design is the
    // `<STEM>.cfrm` found under the run form's own tree, its program the
    // regenerated `<STEM>.cbl` beside it — the same layout the IDE writes.
    let search_root = {
        let dir = cfrm_path
            .parent()
            .map(|d| d.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        // Prefer the project's `forms/` tree when the form lives inside one,
        // so siblings in subfolders resolve too (the designer's own rule).
        let mut root = dir.clone();
        for anc in dir.ancestors() {
            if anc.file_name().map(|n| n == "forms").unwrap_or(false) {
                root = anc.to_path_buf();
                break;
            }
        }
        root
    };
    let run_hooks = RunHooks { root: stem_of(&cfrm_path), search_root: search_root.clone() };
    let form_source: cobolt_form_host::FormSource = Box::new(move |id: &str| {
        let cfrm = find_cfrm(&search_root, id).ok_or_else(|| {
            format!(
                "no form named '{}' under {}",
                id.trim(),
                search_root.display()
            )
        })?;
        let xml = std::fs::read_to_string(&cfrm).map_err(|e| format!("{}: {e}", cfrm.display()))?;
        let mut child_form = cobolt_forms::load_form_from_str(&xml)
            .map_err(|e| format!("{}: {e}", cfrm.display()))?;
        cobolt_forms::items_file::apply(&mut child_form.controls);
        // Spec 085 — the form's own menus (its sidecars, beside it), under
        // its own name: a child window that runs as a shell mounts its rail
        // from them, and its interpreter learns its designed rows.
        register_form_menus(&cfrm, id, &child_form);
        // Where the form's program actually is — the project's `generated/`
        // folder, a relocated entry, or beside the `.cfrm` for a loose form.
        // Resolved by the SAME function the compiled application uses, so Run
        // Form and the built binary cannot disagree about where a form's code
        // lives. This used to assume "beside the .cfrm" and nothing else,
        // which is not where the IDE writes it: every door opened fine in a
        // compiled build and failed under Run Form.
        let stem = stem_of(&cfrm).unwrap_or_else(|| id.trim().to_owned());
        let cbl = cobolt_compiler::form_program_path(&cfrm, &stem).ok_or_else(|| {
            format!(
                "form '{}' has no generated program yet — open it in the IDE and \
                 run or build it once so its code is generated (looked in the \
                 project's generated folder and beside {})",
                id.trim(),
                cfrm.display()
            )
        })?;
        let src = std::fs::read_to_string(&cbl)
            .map_err(|e| format!("{}: {e}", cbl.display()))?;
        let fmt = SourceFormat::detect(&src);
        let pr = parse(match cobolt_lexer::preprocess_program(&src, &cbl, fmt) {
            Some(exp) => {
                if let Some(e) = exp.errors.first() {
                    return Err(format!("{}: copybook error: {e}", cbl.display()));
                }
                cobolt_lexer::tokenize_expansion(&exp)
            }
            None => tokenize(&src, fmt),
        });
        if pr
            .diagnostics
            .iter()
            .any(|d| d.severity == cobolt_parser::Severity::Error)
        {
            return Err(format!("the generated program {} does not parse", cbl.display()));
        }
        let mut program = pr
            .program
            .ok_or_else(|| format!("{}: parse produced no program", cbl.display()))?;
        // Its handlers CALL the same Common Code as the root's.
        cobolt_compiler::link_common_code(&cbl, &mut program);
        Ok((child_form, program))
    });
    // A child form resolves its theme by the same rule as the root: per-form
    // override ?? project default ?? procedural, packs discovered on disk.
    let child_theme: cobolt_form_host::ChildThemeSource = {
        let theme_default = theme_default.clone();
        Box::new(move |child: &cobolt_forms::Form| {
            let id = cobolt_forms::theme::resolve_theme_id(
                child.theme.as_deref(),
                theme_default.as_deref(),
            );
            let pack: Option<Arc<cobolt_forms::theme_pack::ThemePack>> =
                if cobolt_forms::theme::ThemeCatalog::procedural_ids().contains(&id.as_str()) {
                    None
                } else {
                    let themes_dir = std::env::current_exe()
                        .ok()
                        .and_then(|p| p.parent().map(|d| d.join("assets/themes")))
                        .filter(|d| d.is_dir())
                        .unwrap_or_else(|| PathBuf::from("assets/themes"));
                    cobolt_forms::theme_pack::discover_packs(&themes_dir)
                        .into_iter()
                        .find(|p| p.id == id)
                        .map(Arc::new)
                };
            let st = match pack.as_ref() {
                Some(p) => cobolt_forms::surface_theme::for_pack(p.manifest.self_contained),
                None => cobolt_forms::surface_theme::for_theme_id(&id),
            };
            (pack, st)
        })
    };
    let config = cobolt_form_host::FormHostConfig {
        form,
        flat,
        state,
        ev_tx,
        input_tx,
        state_rx,
        display_rx,
        pending,
        finished: Arc::clone(&finished),
        form_req_rx,
        closed_tx,
        form_req_tx,
        form_source: Some(form_source),
        child_theme: Some(child_theme),
        child_interpreter_setup: Some(Arc::new(move |interp: &mut Interpreter| {
            interp.set_sql_run_unit(Arc::clone(&sql_unit), false);
        })),
        indexed_engine,
        shared_rust_bridge,
        fx_entrance,
        fx_exit,
        fx_restore,
        theme_pack,
        surface_theme,
        icon_path,
        // R17 — a blank designed title stays blank under run-form, exactly as
        // it always has (the branded fallback belongs to built applications).
        title_fallback: String::new(),
        // run-form is the classic one-window mode (049 R3); run_shell forces
        // Pane itself.
        surface: cobolt_form_host::Surface::Window,
        hooks: Box::new(run_hooks),
    };
    // Spec 084 R31 — `run_form`: the same form and program, driven off screen
    // by a script instead of shown; the result is one marked stdout line
    // after the program's own DISPLAY lines.
    let arg_after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    if let Some(script_path) = arg_after("--headless") {
        let script: Vec<serde_json::Value> = std::fs::read_to_string(&script_path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        let limit = arg_after("--headless-limit").and_then(|v| v.parse::<u64>().ok()).unwrap_or(20).clamp(1, 120);
        let png = arg_after("--headless-png").map(PathBuf::from);
        // DESKTOP-WASM-001 R28: the folder the script's `shot` steps write their pictures to, as a
        // built program reads it, so the two can be held to the same pictures (T30).
        let shots = std::env::var_os("PRC_HEADLESS_SHOTS").map(PathBuf::from);
        let mut report = cobolt_form_host::headless::run_headless_with(
            config,
            shell_mode.then_some(root_menu),
            &script,
            std::time::Duration::from_secs(limit),
            png.as_deref(),
            shots.as_deref(),
        );
        if let Some(e) = error_slot.lock().ok().and_then(|mut s| s.take()) {
            report["runtime_error"] = serde_json::Value::String(e);
        }
        println!("{}{}", cobolt_form_host::headless::RESULT_MARKER, report);
        use std::io::Write as _;
        let _ = std::io::stdout().flush();
        // Spec 078 — an AWS control's server is stopped in order rather than
        // left to notice its input closing.
        cobolt_runtime::shutdown_child_processes();
        // The interpreter thread may still be waiting for an event: this
        // process is done.
        process::exit(0);
    }
    if shell_mode {
        cobolt_form_host::shell::run_shell(config, root_menu);
    } else {
        cobolt_form_host::run(config);
    }

    // Surface a runtime error (if any) after the window closes.
    let runtime_error = error_slot.lock().ok().and_then(|mut s| s.take());
    if let Some(e) = runtime_error {
        eprintln!("run-form: runtime error: {e}");
        process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cobolt_forms::{Control, ControlType};

    /// WASM-001 Q2: an `open-form:` target in a Web or Mobile project resolves
    /// to its `.wcfrm` / `.mcfrm`, as a Desktop one resolves to its `.cfrm`.
    #[test]
    fn a_form_is_found_by_its_name_whatever_its_kind_calls_the_file() {
        let dir = std::env::temp_dir().join(format!("rcrun-ext-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for rel in ["forms/a.cfrm", "webforms/sub/orders.wcfrm", "mobileforms/login.MCFRM", "webforms/notes.txt"] {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "<Form/>").unwrap();
        }
        for (want, found) in [("A", "forms/a.cfrm"), ("ORDERS", "webforms/sub/orders.wcfrm"), ("login", "mobileforms/login.MCFRM")] {
            assert_eq!(find_cfrm_by_stem(&dir, want, 0), Some(dir.join(found)), "{want}");
        }
        assert_eq!(find_cfrm(&dir, "notes"), None, "not a form");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// BUG-021: a form whose own name is not its file's is found by either; a file's name comes first.
    #[test]
    fn a_form_is_found_by_its_files_name_or_by_its_own() {
        let dir = std::env::temp_dir().join(format!("rcrun-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for (file, name) in [("SalesDashboard.cfrm", "SALES-DASHBOARD"), ("sub/OrderList.cfrm", "ORDERS"), ("z.cfrm", "OrderList")] {
            cobolt_forms::save_form(&cobolt_forms::Form::new(name, "x", 320, 200), &dir.join(file)).unwrap();
        }
        for (want, found) in [("sales-dashboard", "SalesDashboard.cfrm"), ("SALESDASHBOARD", "SalesDashboard.cfrm"), ("orders", "sub/OrderList.cfrm"), ("OrderList", "sub/OrderList.cfrm")] {
            assert_eq!(find_cfrm(&dir, want), Some(dir.join(found)), "{want}");
        }
        assert_eq!(find_cfrm(&dir, "customers"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `rcrun run-form` reads the engine from the argument list the IDE builds
    /// (`<form> <program> --designer … --indexed-engine <project setting>`),
    /// with the same resolver `rcrun run` uses. The project setting names the
    /// default engine `prcidxd1`, so that spelling must resolve too. No
    /// environment variable is set here: the flag is given in every case.
    #[test]
    fn run_form_takes_the_indexed_engine_from_the_ides_arguments() {
        use cobolt_runtime::IndexedEngine;
        let argv = |engine: &str| -> Vec<String> {
            ["main.cfrm", "main.cbl", "--designer", "--theme-default", "liquid-glass", "--indexed-engine", engine]
                .iter()
                .map(|s| s.to_string())
                .collect()
        };
        assert_eq!(crate::resolve_indexed_engine(&argv("redb")), IndexedEngine::Redb);
        assert_eq!(crate::resolve_indexed_engine(&argv("prcidxd1")), IndexedEngine::Rust);
        let short: Vec<String> =
            ["main.cfrm", "main.cbl", "-I", "redb"].iter().map(|s| s.to_string()).collect();
        assert_eq!(crate::resolve_indexed_engine(&short), IndexedEngine::Redb);
    }

    /// 038 T6 — the `--fx-*` args round-trip through the parser, and the
    /// kill-switch zeroes them regardless of what the args say.
    #[test]
    fn fx_args_parse_and_kill_switch() {
        use cobolt_forms::window_fx::{Easing, WindowEffect};
        let args: Vec<String> = [
            "form.cfrm",
            "gen.cbl",
            "--fx-entrance",
            "matrix-rain:2000:ease-out",
            "--fx-exit",
            "fade:400:ease-in",
            "--fx-restore",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();

        let (ent, exit, restore) = parse_fx_args(&args, false);
        assert_eq!(ent.effect, WindowEffect::MatrixRain);
        assert_eq!(ent.duration_ms, 2000);
        assert_eq!(ent.easing, Easing::EaseOut);
        assert_eq!(exit.effect, WindowEffect::Fade);
        assert_eq!(exit.easing, Easing::EaseIn);
        assert!(restore);
        println!(
            "fx args: entrance={} exit={} restore={restore}",
            ent.format(),
            exit.format()
        );

        // Kill-switch: everything zeroed, args ignored.
        let (kent, kexit, krestore) = parse_fx_args(&args, true);
        assert!(!kent.is_active() && !kexit.is_active() && !krestore);
        // No args at all ⇒ inactive defaults.
        let (nent, nexit, nrestore) = parse_fx_args(&["a".to_string()], false);
        assert!(!nent.is_active() && !nexit.is_active() && !nrestore);
        println!("fx args killed/absent ⇒ inactive");
    }

    /// A repeating-group card member the interpreter writes to before the id
    /// exists in `state` must stay VISIBLE. With a derived `Default` the entry
    /// was born `visible: false`, so the renderer skipped exactly the controls a
    /// data binding had just populated — databound cards blank in the run form
    /// while the DataGrid (pre-seeded key) painted fine.
    #[test]
    fn new_instance_entry_is_visible_and_keeps_designed_props() {
        let mut label = Control::new("Label-1", ControlType::Label, 0, 0);
        label.set_prop("Caption", cobolt_forms::PropValue::from("designed"));
        label.parent = Some("GroupBox-2".into());
        let controls = vec![label];

        let mut state: HashMap<String, CtrlState> = HashMap::new();
        let key = cobolt_forms::render::member_instance_id("GroupBox-2", "Label-1", 1);
        state_entry_mut(&mut state, &controls, &key).set("Caption", "Leonardo DiCaprio".into());

        let entry = &state[&key];
        assert!(entry.visible, "card-instance state entry must start visible");
        assert!(entry.enabled, "card-instance state entry must start enabled");
        assert_eq!(entry.props.get("Caption").map(String::as_str), Some("Leonardo DiCaprio"));
    }

    /// An id with no matching designed control (an unknown write) still lands in
    /// a visible entry rather than a silently hidden one.
    #[test]
    fn unknown_id_entry_defaults_to_visible() {
        let mut state: HashMap<String, CtrlState> = HashMap::new();
        state_entry_mut(&mut state, &[], "Nope-1").set("Caption", "x".into());
        assert!(state["Nope-1"].visible);
        assert!(state["Nope-1"].enabled);
    }

    /// A member designed hidden stays hidden when its instance entry is created.
    #[test]
    fn instance_entry_inherits_designed_visibility() {
        let mut label = Control::new("Label-9", ControlType::Label, 0, 0);
        label.visible = false;
        let controls = vec![label];
        let mut state: HashMap<String, CtrlState> = HashMap::new();
        let key = cobolt_forms::render::member_instance_id("GroupBox-2", "Label-9", 3);
        state_entry_mut(&mut state, &controls, &key).set("Caption", "v".into());
        assert!(!state[&key].visible);
    }
}
