// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The project module (WASM-010 R1, R2, R10, R11, R12; ABI v1 §4, A1–A5): forms
//! compiled with `compile_project`, driven on the test host the way the player
//! drives them — open, events, close — in both memory variants.

mod common;

use cobolt_wasm::host::{FormHost, HostOptions};
use cobolt_wasm::module::{compile_project, FormSpec};
use cobolt_wasm::{Compiled, Options};
use cobolt_wasm_abi::codes::{PRODUCTION_IMPORTS, REQUIRED_EXPORTS};
use cobolt_wasm_abi::manifest::Manifest;
use cobolt_wasm_abi::scan::{bundle_problems, scan_module};

/// A form program in the shape `cobolt-codegen` writes (spec 049): the form's
/// data, `INIT-FORM`, the `WAIT-EVENT` loop dispatching to handlers, and the
/// handlers as nested `COMMON` programs. `handlers` is `(control, event, body)`.
fn form_source(name: &str, data: &str, handlers: &[(&str, &str, &str)]) -> String {
    let mut s = format!(
        "IDENTIFICATION DIVISION.\nPROGRAM-ID. {name}.\nDATA DIVISION.\nWORKING-STORAGE SECTION.\n\
         01 COBOL-QUIT PIC 9 VALUE 0.\n01 COBOL-EVENT-ID PIC X(64) VALUE SPACES.\n\
         01 COBOL-CONTROL-ID PIC X(64) VALUE SPACES.\n01 FORM-NAME PIC X(64) VALUE '{name}'.\n{data}\
         PROCEDURE DIVISION.\nCOBOL-MAIN.\n    COBOL::\"INIT-FORM\" ( FORM-NAME )\n    PERFORM COBOL-EVENT-LOOP\n    STOP RUN.\n\
         COBOL-EVENT-LOOP.\n    PERFORM UNTIL COBOL-QUIT = 1\n        COBOL::\"WAIT-EVENT\" ( COBOL-EVENT-ID COBOL-CONTROL-ID )\n\
         \x20       EVALUATE COBOL-CONTROL-ID\n"
    );
    for (c, e, _) in handlers {
        s.push_str(&format!(
            "            WHEN \"{c}\"\n                EVALUATE COBOL-EVENT-ID\n                    WHEN \"{e}\"\n                        CALL \"{c}--{}\"\n                END-EVALUATE\n",
            e.to_ascii_uppercase()
        ));
    }
    s.push_str("        END-EVALUATE\n    END-PERFORM.\n");
    for (c, e, body) in handlers {
        let p = format!("{c}--{}", e.to_ascii_uppercase());
        s.push_str(&format!("IDENTIFICATION DIVISION.\nPROGRAM-ID. {p} IS COMMON PROGRAM.\nPROCEDURE DIVISION.\n{body}    GOBACK.\nEND PROGRAM {p}.\n"));
    }
    s.push_str(&format!("END PROGRAM {name}.\n"));
    s
}

struct Project {
    programs: Vec<cobolt_ast::program::Program>,
    specs: Vec<(String, bool, u32, Vec<(String, String)>, Vec<(String, String)>, Vec<String>)>,
}

impl Project {
    fn new() -> Self {
        Project { programs: vec![], specs: vec![] }
    }
    fn form(mut self, name: &str, main: bool, instances: u32, controls: &[(&str, &str)], src: &str) -> Self {
        self.programs.push(common::parse(src));
        let bindings: Vec<(String, String)> = src
            .lines()
            .filter_map(|l| l.trim().strip_prefix("PROGRAM-ID. ").and_then(|r| r.strip_suffix(" IS COMMON PROGRAM.")))
            .filter_map(|p| p.split_once("--").map(|(c, e)| (c.to_string(), e.to_string())))
            .map(|(c, e)| (c, format!("on{}{}", &e[2..3], e[3..].to_ascii_lowercase())))
            .collect();
        self.specs.push((
            name.into(),
            main,
            instances,
            controls.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect(),
            bindings,
            vec![],
        ));
        self
    }
    /// The last form's layers, in stack order.
    fn layers(mut self, names: &[&str]) -> Self {
        self.specs.last_mut().unwrap().5 = names.iter().map(|s| s.to_string()).collect();
        self
    }
    /// An extra binding on the last form (one with no handler program).
    fn bind(mut self, ctrl: &str, event: &str) -> Self {
        self.specs.last_mut().unwrap().4.push((ctrl.into(), event.into()));
        self
    }
    fn try_compile(&self, multi: bool) -> Result<Compiled, cobolt_wasm::GenError> {
        let specs = self.form_specs();
        compile_project(&specs, &Options { multi_memory: multi, name: "demo".into(), ..Options::default() })
    }
    fn form_specs(&self) -> Vec<FormSpec<'_>> {
        self.specs
            .iter()
            .zip(&self.programs)
            .map(|((name, main, inst, controls, bindings, layers), program)| FormSpec {
                file: None,
                name: name.clone(),
                main: *main,
                instances: *inst,
                program,
                controls: controls.clone(),
                bindings: bindings.clone(),
                layers: layers.clone(),
                lines: vec![],
            })
            .collect()
    }
    fn compile(&self, multi: bool) -> Compiled {
        self.try_compile(multi).unwrap_or_else(|e| panic!("compile_project failed: {e}"))
    }
    /// As [`Self::try_compile`], for a desktop module.
    fn try_compile_native(&self, multi: bool) -> Result<Compiled, cobolt_wasm::GenError> {
        let specs = self.form_specs();
        compile_project(&specs, &Options { multi_memory: multi, name: "demo".into(), native: true, ..Options::default() })
    }
}

fn manifest_of(c: &Compiled) -> Manifest {
    scan_module(&c.wasm).unwrap().embedded_manifest().unwrap()
}

fn name_id(m: &Manifest, name: &str) -> u32 {
    m.names.iter().position(|n| n.eq_ignore_ascii_case(name)).unwrap_or_else(|| panic!("{name} is not in names {:?}", m.names)) as u32
}

fn calculator() -> Project {
    let main = form_source(
        "MAIN-FORM",
        "01 WS-TOTAL PIC 9(4) VALUE 5 GLOBAL.\n01 WS-SHOWN PIC Z(3)9 GLOBAL.\n",
        &[
            (
                "BTN-OK",
                "onClick",
                "    ADD 37 TO WS-TOTAL\n    MOVE WS-TOTAL TO WS-SHOWN\n    DISPLAY \"TOTAL \" WS-SHOWN\n    MOVE WS-TOTAL TO LBL-OUT::Caption\n",
            ),
            ("BTN-OPEN", "onClick", "    DISPLAY \"OPEN PRESSED\"\n"),
        ],
    );
    let other = form_source("SECOND-FORM", "", &[("BTN-BACK", "onClick", "    DISPLAY \"BACK\"\n")]);
    Project::new()
        .form("MAIN-FORM", true, 1, &[("BTN-OK", "Button"), ("LBL-OUT", "Label"), ("BTN-OPEN", "Button")], &main)
        .form("SECOND-FORM", false, 2, &[("BTN-BACK", "Button")], &other)
}

/// T8: the manifest is the ABI crate's, it validates, and both variants are
/// acceptable bundle members.
#[test]
fn a_two_form_manifest_validates_and_both_variants_bundle() {
    let p = calculator();
    let mut checked = 0;
    for multi in [true, false] {
        let c = p.compile(multi);
        let m = manifest_of(&c);
        m.validate().unwrap();
        assert_eq!(m.forms.len(), 2);
        assert_eq!((m.forms[0].name.as_str(), m.forms[0].main, m.forms[1].instances), ("MAIN-FORM", true, 2));
        assert_eq!(m.forms[0].controls[1].name, "LBL-OUT");
        assert_eq!(m.forms[0].controls[1].id, 4);
        assert!(m.forms[0].has_handler(3, m.event_index("onClick").unwrap()), "{:?}", m.forms[0].handlers);
        assert!(m.forms[0].region_size > 0 && m.limits.tasks == 3, "{:?}", m.limits);
        assert_eq!(m.variant.multi_memory, multi);
        let problems = bundle_problems(&c.wasm, !multi);
        assert!(problems.is_empty(), "multi={multi}: {problems:#?}");
        checked += 1;
    }
    eprintln!("manifest: {checked} variants validated, 0 bundle problems");
}

/// AC1: a button handler doing MOVE, ADD and DISPLAY gives the expected
/// property write and output, and the module imports only the host API.
#[test]
fn button_handler_move_add_display() {
    let p = calculator();
    for multi in [true, false] {
        let c = p.compile(multi);
        let scan = scan_module(&c.wasm).unwrap();
        for imp in &scan.imports {
            assert_eq!(imp.module, "pr");
            assert!(PRODUCTION_IMPORTS.contains(&imp.name.as_str()), "multi={multi}: imports pr.{}", imp.name);
        }
        for e in REQUIRED_EXPORTS {
            assert!(scan.has_export(e), "multi={multi}: no export {e}");
        }
        let m = manifest_of(&c);
        let click = m.event_index("onClick").unwrap() as i32;
        let caption = name_id(&m, "Caption");
        let mut host = FormHost::new(&c.wasm).unwrap();
        let (inst, status) = host.open_form(0, -1);
        assert_eq!((inst, status), (0, 0), "multi={multi}: {:?}", host.outcome());
        assert_eq!(host.dbg_live(), 1);
        assert_eq!(host.event(inst, 3, click, &[]), 0, "{:?}", host.outcome());
        assert_eq!(host.event(inst, 3, click, &[]), 0, "{:?}", host.outcome());
        let o = host.outcome();
        assert!(o.trapped.is_none() && o.errors.is_empty(), "{o:?}");
        assert_eq!(common::wasm_lines(&o), vec!["TOTAL   42", "TOTAL   79"], "multi={multi}");
        assert_eq!(o.sets, vec![(0, 4, vec![caption], "42".to_string()), (0, 4, vec![caption], "79".to_string())]);
        assert_eq!(host.property(0, 4, caption).as_deref(), Some("79"));
        assert_eq!(host.tick(), 0, "the last task was instance 0's");
        eprintln!(
            "button handler (multi={multi}): {} commands, {} host calls ({} flushes, {} queries) for 2 clicks",
            o.sets.len() + o.calls.len() + 2,
            o.flushes + o.queries,
            o.flushes,
            o.queries
        );
    }
}

/// R11: a run-time error ends the handler with an ERROR carrying the COBOL
/// line, the form and the event, and the application keeps running.
#[test]
fn runtime_error_has_line() {
    let src = form_source(
        "ERR-FORM",
        "01 WS-A PIC 9(4) VALUE 7 GLOBAL.\n01 WS-Z PIC 9(4) VALUE 0 GLOBAL.\n01 WS-R PIC 9(4) VALUE 0 GLOBAL.\n",
        &[("BTN-BAD", "onClick", "    COMPUTE WS-R = FUNCTION MOD(WS-A, WS-Z)\n    DISPLAY \"NOT REACHED\"\n"), ("BTN-OK", "onClick", "    DISPLAY \"STILL HERE\"\n")],
    );
    let line = src.lines().position(|l| l.contains("FUNCTION MOD")).unwrap() as u32 + 1;
    let p = Project::new().form("ERR-FORM", true, 1, &[("BTN-BAD", "Button"), ("BTN-OK", "Button")], &src);
    for multi in [true, false] {
        let c = p.compile(multi);
        let m = manifest_of(&c);
        let click = m.event_index("onClick").unwrap() as i32;
        let mut host = FormHost::new(&c.wasm).unwrap();
        let (inst, _) = host.open_form(0, -1);
        assert_eq!(host.event(inst, 3, click, &[]), -10, "the module traps after the ERROR");
        let o = host.outcome();
        assert_eq!(o.error_positions.len(), 1, "{o:?}");
        let (code, unit, l, form, event) = o.error_positions[0];
        assert!(code >= 1000, "a COBOL run-time error is numbered from 1000: {code}");
        assert_eq!((unit, l, form, event), (0, line, 0, click as u32), "multi={multi}");
        assert!(!o.output.contains("NOT REACHED"));
        // The application keeps running: the next event is delivered.
        assert_eq!(host.event(inst, 4, click, &[]), 0, "{:?}", host.outcome());
        assert!(host.outcome().output.contains("STILL HERE"), "multi={multi}: {:?}", host.outcome());
        eprintln!("runtime error (multi={multi}): code {code} at line {l} of form {form}, event {event}; the next event ran");
    }
}

/// WASM-017 R2: opening more instances than the form allows is a run-time
/// error naming the form, not a trap; closing one makes room again.
#[test]
fn instances_exhausted_is_an_error() {
    let p = calculator();
    for multi in [true, false] {
        let c = p.compile(multi);
        let mut host = FormHost::new(&c.wasm).unwrap();
        let used0 = host.dbg_region_used();
        let (a, _) = host.open_form(1, -1);
        let (b, _) = host.open_form(1, -1);
        assert_eq!((a, b), (1, 2), "SECOND-FORM's two instances follow MAIN-FORM's one");
        let (c3, st) = host.open_form(1, -1);
        assert_eq!((c3, st), (-3, -3));
        let o = host.outcome();
        assert!(o.trapped.is_none());
        assert_eq!(o.error_positions.last().map(|e| e.0), Some(3), "{o:?}");
        assert_eq!(host.dbg_live(), 2);
        assert_eq!(host.close_form(a), 0, "{:?}", host.outcome());
        assert_eq!(host.dbg_live(), 1);
        let (again, _) = host.open_form(1, -1);
        assert_eq!(again, a, "the released instance is reused");
        assert_eq!(host.close_form(again), 0);
        assert_eq!(host.close_form(b), 0);
        assert_eq!(host.dbg_region_used(), used0, "every region is released");
        // An unknown form is refused.
        assert_eq!(host.open_form(9, -1).0, -4);
        eprintln!("instances (multi={multi}): 2 of 2 opened, the third refused with -3, regions back to {used0} bytes");
    }
}

fn reader() -> Project {
    let src = form_source(
        "READ-FORM",
        "01 WS-X PIC X(10) GLOBAL.\n",
        &[("BTN-GO", "onClick", "    MOVE \"abc\" TO TXT-NAME::Text\n    MOVE TXT-NAME::Text TO WS-X\n    DISPLAY \"READ \" WS-X\n")],
    );
    Project::new().form("READ-FORM", true, 1, &[("BTN-GO", "Button"), ("TXT-NAME", "TextBox")], &src)
}

/// R12 / WASM-017 R11: a read sees the handler's own earlier write (the write
/// travels with the query), and the handler's commands reach the host in one
/// flush when it ends.
#[test]
fn host_calls_per_handler() {
    let p = reader();
    for multi in [true, false] {
        let c = p.compile(multi);
        let m = manifest_of(&c);
        let click = m.event_index("onClick").unwrap() as i32;
        let mut host = FormHost::new(&c.wasm).unwrap();
        let (inst, _) = host.open_form(0, -1);
        let before = host.outcome();
        assert_eq!(host.event(inst, 3, click, &[]), 0, "{:?}", host.outcome());
        let o = host.outcome();
        assert!(o.trapped.is_none() && o.errors.is_empty(), "{o:?}");
        assert_eq!(common::wasm_lines(&o), vec!["READ abc       "], "multi={multi}: WS-X is PIC X(10)");
        let (flushes, queries) = (o.flushes - before.flushes, o.queries - before.queries);
        assert_eq!((flushes, queries), (1, 1), "multi={multi}: one query (carrying the SET), one flush at the end");
        eprintln!("host calls (multi={multi}): {flushes} flush + {queries} query for a handler that writes, reads and displays");
    }
}

/// AC9 part 2: the manifest lists the imports, and a host that lacks one the
/// module needs refuses to start, naming it.
#[test]
fn manifest_and_imports() {
    let c = reader().compile(true);
    let m = manifest_of(&c);
    let scan = scan_module(&c.wasm).unwrap();
    let imported: Vec<&str> = scan.imports.iter().map(|i| i.name.as_str()).collect();
    assert!(imported.contains(&"query"), "{imported:?}");
    assert_eq!(m.imports, imported, "the manifest lists exactly the module's imports, in order");
    let err = FormHost::with(&c.wasm, HostOptions { omit_imports: vec!["query".into()], ..HostOptions::default() }).err().expect("refused");
    assert!(err.contains("query"), "{err}");
    assert!(scan.exports.iter().any(|e| e.name == "pr_line"), "$line is exported for diagnostics");
    eprintln!("imports: {} declared ({}), a host without query refused: {err}", imported.len(), imported.join(", "));
}

/// R14: the line a run-time error reports is the developer's line in the
/// handler, as Check reports it (through codegen's source map).
#[test]
fn error_line_maps_to_handler() {
    use cobolt_forms::model::{Control, ControlType, EventBinding, Form};
    let mut form = Form::new("ERR-FORM", "Errors", 400, 300);
    let mut btn = Control::new("BTN-BAD", ControlType::Button, 10, 10);
    let mut ev = EventBinding::for_control("BTN-BAD", "onClick");
    ev.code = "       ENVIRONMENT DIVISION.\n       DATA DIVISION.\n       WORKING-STORAGE SECTION.\n       01 WS-A PIC 9(4) VALUE 7.\n       01 WS-Z PIC 9(4) VALUE 0.\n       01 WS-R PIC 9(4) VALUE 0.\n       PROCEDURE DIVISION.\n           COMPUTE WS-R = FUNCTION MOD(WS-A, WS-Z).".to_string();
    btn.events.push(ev);
    form.controls.push(btn);
    let (src, map) = cobolt_codegen::generate_with_map(&form);
    let program = common::parse(&src);
    let n_lines = src.lines().count() as u32;
    let lines: Vec<cobolt_wasm::module::SourceLine> = (1..=n_lines)
        .filter_map(|g| map.resolve(g).map(|(site, l)| cobolt_wasm::module::SourceLine { gen_line: g, site: site.display_path(&form.name), line: l, column: 0 }))
        .collect();
    let spec = FormSpec {
        file: None,
        name: form.name.clone(),
        main: true,
        instances: 1,
        program: &program,
        controls: form.controls.iter().map(|c| (c.id.clone(), format!("{:?}", c.control_type))).collect(),
        bindings: vec![("BTN-BAD".into(), "onClick".into())],
        layers: vec![],
        lines,
    };
    for multi in [true, false] {
        let c = compile_project(std::slice::from_ref(&spec), &Options { multi_memory: multi, ..Options::default() }).unwrap_or_else(|e| panic!("{e}"));
        let m = manifest_of(&c);
        let mut host = FormHost::new(&c.wasm).unwrap();
        let (inst, st) = host.open_form(0, -1);
        assert_eq!(st, 0, "{:?}", host.outcome());
        assert_eq!(host.event(inst, 3, m.event_index("onClick").unwrap() as i32, &[]), -10, "{:?}", host.outcome());
        let (code, unit, gen_line, ..) = host.outcome().error_positions[0];
        assert!(code >= 1000);
        let entry = c.lines.iter().find(|e| e.unit == unit && e.gen_line == gen_line).expect("the line is in the table");
        assert_eq!((entry.site.as_str(), entry.line), ("ERR-FORM ▸ BTN-BAD ▸ onClick", 8), "{entry:?}");
        // The same table is in the module, as the custom section `prlines`.
        let scan = scan_module(&c.wasm).unwrap();
        let embedded: Vec<cobolt_wasm::module::LineEntry> = serde_json::from_slice(scan.custom("prlines").expect("prlines")).unwrap();
        assert_eq!(embedded, c.lines);
        eprintln!("line table (multi={multi}): {} rows; the error at generated line {gen_line} is {} line {}", c.lines.len(), entry.site, entry.line);
    }
}

fn layered(body: &str) -> Project {
    let src = form_source("LAYER-FORM", "", &[("BTN-GO", "onClick", body)]);
    Project::new().form("LAYER-FORM", true, 1, &[("BTN-GO", "Button"), ("LBL-A", "Label")], &src).layers(&["LAYER-1"])
}

/// AC11 (R19, spec 091 R37): a property of a layer the form does not have is
/// refused at build time, naming the layer the form has and what a layer answers.
#[test]
fn unknown_layer_refused() {
    let err = layered("    MOVE 1 TO LAYER-9::Visible\n").try_compile(true).err().expect("refused");
    let all = err.all_kinded();
    let e = all.iter().find(|e| e.kind == cobolt_wasm::ErrorKind::UnknownLayer).unwrap_or_else(|| panic!("{all:?}"));
    assert!(e.message.contains("LAYER-9") && e.message.contains("LAYER-1") && e.message.contains("Visible") && e.message.contains("Name (read only)"), "{}", e.message);
    assert_eq!(e.subject, "LAYER-9");
    // A property a layer does not have, and a write to a control's Layer.
    let err = layered("    MOVE 1 TO LAYER-1::Caption\n").try_compile(true).err().expect("refused");
    assert!(err.all_kinded().iter().any(|e| e.kind == cobolt_wasm::ErrorKind::UnknownLayerProperty && e.subject == "CAPTION"), "{err:?}");
    let err = layered("    MOVE \"LAYER-1\" TO LBL-A::Layer\n").try_compile(true).err().expect("refused");
    assert!(err.all_kinded().iter().any(|e| e.kind == cobolt_wasm::ErrorKind::LayerWrite), "{err:?}");
    let err = layered("    MOVE \"X\" TO LAYER-1::Name\n").try_compile(true).err().expect("refused");
    assert!(err.to_string().contains("read but not written"), "{err}");
    eprintln!("layers: unknown layer, unknown property, a write to Layer and to Name refused at build time");
}

/// WASM-015 AC11: the program-level database, `COBOL::SqlDatabase`, belongs to the Backend. In a
/// form's handler — as a statement, as a value, as a property, on a form with layers or without —
/// it is refused as backend-only, and the message names the way out.
#[test]
fn the_program_level_database_is_refused_in_a_form_with_the_way_out() {
    let plain = |body: &str| {
        let src = form_source("PLAIN-FORM", "", &[("BTN-GO", "onClick", body)]);
        Project::new().form("PLAIN-FORM", true, 1, &[("BTN-GO", "Button"), ("LBL-A", "Label")], &src)
    };
    let mut refused = 0;
    for body in [
        "    COBOL::SqlDatabase::Execute(\"DELETE FROM T\")\n",
        "    MOVE COBOL::SqlDatabase::Open(\"x.db\") TO LBL-A::Caption\n",
        "    MOVE COBOL::SqlDatabase::LastError TO LBL-A::Caption\n",
    ] {
        for (what, project) in [("no layers", plain(body)), ("with layers", layered(body))] {
            let err = project.try_compile(true).err().unwrap_or_else(|| panic!("{what}: {body} compiled"));
            let all = err.all_kinded();
            let e = all
                .iter()
                .find(|e| e.kind == cobolt_wasm::ErrorKind::BackendOnly)
                .unwrap_or_else(|| panic!("{what}: {body}: not a backend-only refusal: {all:?}"));
            assert_eq!(e.subject, "COBOL::SqlDatabase");
            assert!(
                e.message.contains("backend") && e.message.contains("CALL … WITH WEBSOCKET LINKAGE") && e.message.contains("COBOL::SqlDatabase"),
                "{what}: the refusal names the Backend and the way out: {}",
                e.message
            );
            refused += 1;
        }
    }
    eprintln!("COBOL::SqlDatabase: {refused} uses in a form refused as backend-only, each naming the Backend and CALL … WITH WEBSOCKET LINKAGE");
}

/// R19, A9: a layer is addressed by the id after the controls; its property is
/// written and read like a control's, and the manifest lists it.
#[test]
fn layer_visible_round_trip() {
    let p = layered("    MOVE 1 TO LAYER-1::Visible\n    DISPLAY \"SHOWN \" LAYER-1::Visible\n");
    for multi in [true, false] {
        let c = p.compile(multi);
        let m = manifest_of(&c);
        assert_eq!(m.forms[0].layers.len(), 1);
        let l = &m.forms[0].layers[0];
        assert_eq!((l.id, l.name.as_str(), l.index), (5, "LAYER-1", 0), "3 + 2 controls");
        let visible = name_id(&m, "Visible");
        let mut host = FormHost::new(&c.wasm).unwrap();
        let (inst, _) = host.open_form(0, -1);
        assert_eq!(host.event(inst, 3, m.event_index("onClick").unwrap() as i32, &[]), 0, "{:?}", host.outcome());
        assert_eq!(host.property(0, 5, visible).as_deref(), Some("1"));
        assert_eq!(common::wasm_lines(&host.outcome()), vec!["SHOWN 1"], "multi={multi}");
    }
}

/// R20: a layer has no handler — none is listed for it, and an event aimed at
/// it is not delivered.
#[test]
fn no_layer_handler() {
    let p = layered("    DISPLAY \"GO\"\n").bind("LAYER-1", "onClick");
    let c = p.compile(true);
    let m = manifest_of(&c);
    assert!(m.forms[0].handlers.iter().all(|h| h.ctrl != 5), "{:?}", m.forms[0].handlers);
    m.validate().unwrap();
    let mut host = FormHost::new(&c.wasm).unwrap();
    let (inst, _) = host.open_form(0, -1);
    assert_eq!(host.event(inst, 5, m.event_index("onClick").unwrap() as i32, &[]), -4);
    assert_eq!(host.outcome().output, "");
}

/// A form whose BTN-GET asks the backend for a customer and whose BTN-COUNT
/// counts clicks (T16).
fn remote_form() -> Project {
    let src = form_source(
        "REMOTE-FORM",
        "01 CUST GLOBAL.\n    05 CUST-ID PIC 9(4) VALUE 7.\n    05 NAME PIC X(10).\n    05 BAL PIC S9(5)V99.\n\
         01 WS-STATE PIC X(4) VALUE SPACES GLOBAL.\n01 WS-COUNT PIC 9(2) VALUE 0 GLOBAL.\n01 WS-BAL-ED PIC -(5)9.99 GLOBAL.\n",
        &[
            (
                "BTN-GET",
                "onClick",
                "    CALL \"get-customer\" WITH WEBSOCKET LINKAGE USING BY REFERENCE CUST\n        ON EXCEPTION MOVE \"ERR\" TO WS-STATE\n        NOT ON EXCEPTION MOVE \"OK\" TO WS-STATE\n    END-CALL\n\
                 \x20   MOVE BAL TO WS-BAL-ED\n    DISPLAY \"STATE \" WS-STATE NAME WS-BAL-ED\n",
            ),
            ("BTN-COUNT", "onClick", "    ADD 1 TO WS-COUNT\n    DISPLAY \"COUNT \" WS-COUNT\n"),
        ],
    );
    Project::new().form("REMOTE-FORM", true, 1, &[("BTN-GET", "Button"), ("BTN-COUNT", "Button")], &src)
}

/// AC5 (R9, R10; ABI A5, A6): a handler that calls the backend stops at the
/// call (SUSPENDED); two events raised meanwhile are queued; the answer frame
/// resumes it and its group takes the answer; the queued events then run, the
/// second one calling again, and an error frame takes it to ON EXCEPTION
/// with the group untouched.
#[test]
fn suspend_resume_with_queued_events() {
    let p = remote_form();
    for multi in [true, false] {
        let c = p.compile(multi);
        let m = manifest_of(&c);
        assert!(m.imports.iter().any(|i| i == "remote"), "{:?}", m.imports);
        let click = m.event_index("onClick").unwrap() as i32;
        let mut host = FormHost::new(&c.wasm).unwrap();
        let (inst, _) = host.open_form(0, -1);
        assert_eq!(host.event(inst, 3, click, &[]), 1, "SUSPENDED at the call: {:?}", host.outcome());
        let task = host.tick();
        assert_eq!(task, inst);
        let frames = host.remote_frames();
        assert_eq!(
            String::from_utf8(frames[0].clone()).unwrap(),
            r#"{"program":"GET-CUSTOMER","args":[{"mode":"ref","json":{"CUST-ID":7,"NAME":"","BAL":0.00}}],"returning":false}"#
        );
        // Two events while the task waits: queued, nothing runs.
        assert_eq!(host.post(inst, 4, click, &[]), None);
        assert_eq!(host.post(inst, 3, click, &[]), None);
        assert_eq!(host.queued(), 2);
        assert!(host.outcome().output.is_empty(), "{:?}", host.outcome());
        // The answer.
        let answer = br#"{"id":0,"result":{"args":[{"CUST-ID":7,"NAME":"Ana","BAL":-12.5}]}}"#;
        assert_eq!(host.resume(task, answer), 0, "{:?}", host.outcome());
        // The queued events: COUNT runs, GET calls again and waits.
        assert_eq!(host.pump(), Some(1));
        assert_eq!(host.queued(), 0);
        assert_eq!(host.remote_frames().len(), 2);
        let refused = br#"{"id":1,"error":{"class":"transport","code":7,"message":"not connected","may_have_been_received":false}}"#;
        let again = host.tick();
        assert_eq!(host.resume(again, refused), 0, "{:?}", host.outcome());
        let o = host.outcome();
        assert!(o.trapped.is_none() && o.errors.is_empty(), "{o:?}");
        assert_eq!(
            common::wasm_lines(&o),
            vec!["STATE OK  Ana          -12.50", "COUNT 01", "STATE ERR Ana          -12.50"],
            "multi={multi}"
        );
        eprintln!(
            "suspend/resume (multi={multi}): SUSPENDED, 2 events queued, result frame then error frame; {} remote frames, {} lines",
            host.remote_frames().len(),
            o.output.lines().count()
        );
    }
}

/// R9/R11: an answer that does not fit its group is a failure of the call
/// (ON EXCEPTION, nothing written); without ON EXCEPTION a failed call is a
/// run-time error and the application keeps running.
#[test]
fn a_bad_answer_or_a_call_without_on_exception() {
    let src = form_source(
        "R2-FORM",
        "01 REC GLOBAL.\n    05 QTY PIC 9(2) VALUE 5.\n01 WS-STATE PIC X(4) VALUE SPACES GLOBAL.\n",
        &[
            (
                "BTN-A",
                "onClick",
                "    CALL \"P\" WITH WEBSOCKET LINKAGE USING BY REFERENCE REC\n        ON EXCEPTION MOVE \"ERR\" TO WS-STATE\n    END-CALL\n    DISPLAY WS-STATE QTY\n",
            ),
            ("BTN-B", "onClick", "    CALL \"P\" WITH WEBSOCKET LINKAGE USING BY REFERENCE REC\n    DISPLAY \"NOT REACHED\"\n"),
        ],
    );
    let p = Project::new().form("R2-FORM", true, 1, &[("BTN-A", "Button"), ("BTN-B", "Button")], &src);
    for multi in [true, false] {
        let c = p.compile(multi);
        let click = manifest_of(&c).event_index("onClick").unwrap() as i32;
        let mut host = FormHost::new(&c.wasm).unwrap();
        let (inst, _) = host.open_form(0, -1);
        assert_eq!(host.event(inst, 3, click, &[]), 1);
        // QTY holds two digits: 123 does not fit, so nothing is written.
        assert_eq!(host.resume(inst, br#"{"id":0,"result":{"args":[{"QTY":123}]}}"#), 0);
        assert_eq!(common::wasm_lines(&host.outcome()), vec!["ERR 05"]);
        assert_eq!(host.event(inst, 4, click, &[]), 1);
        assert_eq!(host.resume(inst, br#"{"id":1,"error":{"class":"transport","code":7,"message":"down"}}"#), -10);
        let o = host.outcome();
        assert_eq!(o.error_positions.last().map(|e| e.0), Some(1110), "{o:?}");
        assert!(!o.output.contains("NOT REACHED"));
        assert_eq!(host.event(inst, 3, click, &[]), 1, "the application keeps running");
        eprintln!("bad answer (multi={multi}): ON EXCEPTION with the group untouched; without it, run-time error 1110");
    }
}

/// ABI A37: an argument longer than the module's 2 KiB path reaches the host whole. It goes ahead of
/// its call as `PART`s over several batches; a byte that is not UTF-8 becomes U+FFFD, as everywhere
/// else. Until 2.0.565 such a call stopped the handler (`SCRATCH_OVERFLOW`); `examples/PowerGraphics`
/// hands a chart a 1.2 MB table this way.
#[test]
fn a_long_argument_reaches_the_host_whole() {
    let src = form_source(
        "BIG-FORM",
        "01 WS-BIG PIC X(150000) GLOBAL.\n01 WS-SER PIC 9 VALUE 1 GLOBAL.\n",
        &[(
            "BTN-GO",
            "onClick",
            "    MOVE ALL \"0123456789\" TO WS-BIG\n    MOVE X\"E9\" TO WS-BIG(70001:1)\n    LST-1::AddItem( WS-BIG )\n    \
             PLT-1::SetSeriesFromTable( WS-SER WS-BIG 15000 10 \"0:zoned(5,0); 5:zoned(5,0)\" )\n    LST-1::AddItem( \"short\" )\n    DISPLAY \"DONE\"\n",
        )],
    );
    let p = Project::new().form("BIG-FORM", true, 1, &[("BTN-GO", "Button"), ("LST-1", "ListBox"), ("PLT-1", "Plot")], &src);
    let mut want = "0123456789".repeat(15_000);
    want.replace_range(70_000..70_001, "\u{FFFD}");
    let mut checks = 0;
    for multi in [true, false] {
        let c = p.compile(multi);
        let click = manifest_of(&c).event_index("onClick").unwrap() as i32;
        let mut host = FormHost::new(&c.wasm).unwrap();
        let (inst, _) = host.open_form(0, -1);
        let flushes_before = host.outcome().flushes;
        let t = std::time::Instant::now();
        assert_eq!(host.event(inst, 3, click, &[]), 0, "{:?} {:?}", host.outcome().error_texts, host.outcome().trapped);
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        let o = host.outcome();
        assert_eq!(common::wasm_lines(&o), vec!["DONE"]);
        let calls: Vec<&(u32, u32, Vec<u32>, Vec<String>)> = o.calls.iter().filter(|c| c.1 == 4 || c.1 == 5).collect();
        assert_eq!(calls.len(), 3, "{:?}", o.calls.iter().map(|c| (c.1, c.3.iter().map(String::len).collect::<Vec<_>>())).collect::<Vec<_>>());
        assert_eq!(calls[0].3, vec![want.clone()], "AddItem gets the whole text");
        assert_eq!(calls[1].3, vec!["1".to_string(), want.clone(), "15000".into(), "10".into(), "0:zoned(5,0); 5:zoned(5,0)".into()], "the second of five arguments");
        assert_eq!(calls[2].3, vec!["short".to_string()], "a call after them carries only its own text");
        assert!(o.parts.is_empty() && o.error_texts.is_empty(), "{:?}", o.error_texts);
        checks += 6;
        eprintln!(
            "long argument (multi={multi}): 2 calls of a {}-byte argument made whole from {} PARTs over {} batches in {ms:.1} ms; a 5-argument call keeps its other 4; the next call is plain",
            want.len(),
            o.part_commands,
            o.flushes - flushes_before
        );
    }
    eprintln!("a_long_argument_reaches_the_host_whole: {checks} of 12 checks passed");
}

/// ABI §12.1: a verb that waits (a message box) suspends the handler, and
/// `pr_resume` continues it after the dialog.
#[test]
fn a_message_box_suspends_the_handler() {
    let src = form_source(
        "MB-FORM",
        "",
        &[("BTN-ASK", "onClick", "    DISPLAY \"BEFORE\"\n    COBOL::MessageBox(\"Saved\", \"Title\", \"OK\")\n    DISPLAY \"AFTER\"\n")],
    );
    let p = Project::new().form("MB-FORM", true, 1, &[("BTN-ASK", "Button")], &src);
    for multi in [true, false] {
        let c = p.compile(multi);
        let click = manifest_of(&c).event_index("onClick").unwrap() as i32;
        let mut host = FormHost::new(&c.wasm).unwrap();
        let (inst, _) = host.open_form(0, -1);
        assert_eq!(host.event(inst, 3, click, &[]), 1, "{:?}", host.outcome());
        let o = host.outcome();
        assert_eq!(common::wasm_lines(&o), vec!["BEFORE"]);
        assert_eq!(o.calls.len(), 1, "the dialog's CALL was flushed before the suspension: {o:?}");
        assert_eq!(host.resume(inst, &[]), 0);
        assert_eq!(common::wasm_lines(&host.outcome()), vec!["BEFORE", "AFTER"]);
        eprintln!("message box (multi={multi}): SUSPENDED after 1 CALL, resumed to the end");
    }
}

/// R9: a handler that runs longer than the budget yields at a loop back-edge
/// and is resumed on the host's next turn; where it yielded is invisible —
/// budgets of 1, 7 and 20 000 blocks give the same data and the same commands.
#[test]
fn yield_is_invisible() {
    let src = form_source(
        "LOOP-FORM",
        "01 WS-I PIC 9(4) VALUE 0 GLOBAL.\n01 WS-TOTAL PIC 9(8) VALUE 0 GLOBAL.\n",
        &[(
            "BTN-RUN",
            "onClick",
            "    PERFORM VARYING WS-I FROM 1 BY 1 UNTIL WS-I > 200\n        ADD WS-I TO WS-TOTAL\n        IF FUNCTION MOD(WS-I, 50) = 0\n            MOVE WS-TOTAL TO LBL-OUT::Caption\n            DISPLAY \"AT \" WS-I \" \" WS-TOTAL\n        END-IF\n    END-PERFORM\n    DISPLAY \"DONE \" WS-TOTAL\n",
        )],
    );
    let p = Project::new().form("LOOP-FORM", true, 1, &[("BTN-RUN", "Button"), ("LBL-OUT", "Label")], &src);
    let specs = p.form_specs();
    let mut runs: Vec<(String, Vec<String>, u32, u32)> = Vec::new();
    for multi in [true, false] {
        for budget in [1, 7, 20_000] {
            let c = compile_project(&specs, &Options { multi_memory: multi, budget, name: "loop".into(), ..Options::default() }).unwrap();
            let click = manifest_of(&c).event_index("onClick").unwrap() as i32;
            let mut host = FormHost::new(&c.wasm).unwrap();
            let (inst, mut opening) = host.open_form(0, -1);
            let mut yields = 0u32;
            // The start-up run yields too under a small budget.
            while opening == 2 {
                yields += 1;
                opening = host.resume(inst, &[]);
            }
            assert_eq!(opening, 0, "the form opened");
            let mut status = host.event(inst, 3, click, &[]);
            while status == 2 {
                yields += 1;
                assert!(host.pump().is_none(), "nothing else is delivered while the task is live");
                status = host.resume(inst, &[]);
            }
            assert_eq!(status, 0, "budget {budget}: {:?}", host.outcome());
            let o = host.outcome();
            assert!(o.trapped.is_none() && o.errors.is_empty(), "{o:?}");
            runs.push((o.output.clone(), o.commands.clone(), yields, o.flushes));
            eprintln!("yield (multi={multi}, budget {budget}): {yields} yields, {} flushes, {} commands", o.flushes, o.commands.len());
        }
    }
    let (out0, cmds0, _, _) = runs[0].clone();
    assert!(out0.ends_with("DONE 00020100\n"), "{out0}");
    assert_eq!(cmds0.len(), 4, "{cmds0:?}");
    for (out, cmds, _, _) in &runs {
        assert_eq!((out, cmds), (&out0, &cmds0));
    }
    assert!(runs[0].2 > 100 && runs[2].2 == 0, "budget 1 yields often, 20 000 never: {:?}", runs.iter().map(|r| r.2).collect::<Vec<_>>());
    eprintln!("yield: 6 runs (2 variants x 3 budgets), identical output and commands");
}

/// `STRING … INTO Ctrl::Property` writes the property, as the interpreter does.
/// It is the Web template's own greeting: the generator used to assemble the
/// text into the temporary holding the property's *old* value and never write
/// it back, so the label showed a stray `\u{1}` instead of "Hello, Ada".
#[test]
fn string_into_a_property_writes_the_property() {
    let greet = "    IF TXT-NAME::Text::Trim()::Len = 0\n        SET LBL-RESULT::Caption TO \"Type your name first.\"\n    ELSE\n        MOVE SPACES TO LBL-RESULT::Caption\n        STRING \"Hello, \" TXT-NAME::Text::Trim() DELIMITED BY SIZE INTO LBL-RESULT::Caption\n    END-IF\n";
    let main = form_source(
        "MAIN-FORM",
        "",
        &[("BTN-GREET", "onClick", greet), ("BTN-SET", "onClick", "    MOVE \"  Ada\" TO TXT-NAME::Text\n")],
    );
    let p = Project::new().form(
        "MAIN-FORM",
        true,
        1,
        &[("TXT-NAME", "TextBox"), ("BTN-GREET", "Button"), ("LBL-RESULT", "Label"), ("BTN-SET", "Button")],
        &main,
    );
    for multi in [true, false] {
        let c = p.compile(multi);
        let m = manifest_of(&c);
        let click = m.event_index("onClick").unwrap() as i32;
        let caption = name_id(&m, "Caption");
        let id = |n: &str| m.forms[0].controls.iter().find(|c| c.name == n).unwrap().id;
        let (greet_id, set_id, result_id) = (id("BTN-GREET"), id("BTN-SET"), id("LBL-RESULT"));
        let mut host = FormHost::new(&c.wasm).unwrap();
        let (inst, _) = host.open_form(0, -1);
        assert_eq!(host.event(inst, greet_id as i32, click, &[]), 0, "{:?}", host.outcome());
        assert_eq!(host.property(0, result_id, caption).as_deref(), Some("Type your name first."), "multi={multi}");
        assert_eq!(host.event(inst, set_id as i32, click, &[]), 0, "{:?}", host.outcome());
        assert_eq!(host.event(inst, greet_id as i32, click, &[]), 0, "{:?}", host.outcome());
        let o = host.outcome();
        assert!(o.trapped.is_none() && o.errors.is_empty(), "{o:?}");
        assert_eq!(host.property(0, result_id, caption).as_deref(), Some("Hello, Ada"), "multi={multi}");
    }
    eprintln!("STRING INTO a property: the Web template's greeting reads \"Hello, Ada\" in both variants");
}

/// A tree form whose `onNodeClick` handler is generated as the desktop's code
/// generator writes it: the payload record in the handler's LINKAGE SECTION and
/// `PROCEDURE DIVISION USING` it, called by the dispatcher with nothing.
fn tree_form(drop_target: bool) -> String {
    let target = if drop_target {
        "    05 CONTROL-TARGET-INDEX PIC S9(4) COMP-5.\n    05 CONTROL-TARGET-NODE PIC X(64).\n"
    } else {
        ""
    };
    format!(
        "IDENTIFICATION DIVISION.\nPROGRAM-ID. TREE-FORM.\nDATA DIVISION.\nWORKING-STORAGE SECTION.\n\
         01 COBOL-QUIT PIC 9 VALUE 0.\n01 COBOL-EVENT-ID PIC X(64) VALUE SPACES.\n\
         01 COBOL-CONTROL-ID PIC X(64) VALUE SPACES.\n01 FORM-NAME PIC X(64) VALUE 'TREE-FORM'.\n\
         PROCEDURE DIVISION.\nCOBOL-MAIN.\n    COBOL::\"INIT-FORM\" ( FORM-NAME )\n    PERFORM COBOL-EVENT-LOOP\n    STOP RUN.\n\
         COBOL-EVENT-LOOP.\n    PERFORM UNTIL COBOL-QUIT = 1\n        COBOL::\"WAIT-EVENT\" ( COBOL-EVENT-ID COBOL-CONTROL-ID )\n\
         \x20       EVALUATE COBOL-CONTROL-ID\n            WHEN \"TRV-1\"\n                EVALUATE COBOL-EVENT-ID\n\
         \x20                   WHEN \"onNodeClick\"\n                        CALL \"TRV-1--ONNODECLICK\"\n\
         \x20               END-EVALUATE\n            WHEN \"BTN-1\"\n                EVALUATE COBOL-EVENT-ID\n\
         \x20                   WHEN \"onClick\"\n                        CALL \"BTN-1--ONCLICK\"\n                END-EVALUATE\n\
         \x20       END-EVALUATE\n    END-PERFORM.\n\
         IDENTIFICATION DIVISION.\nPROGRAM-ID. TRV-1--ONNODECLICK IS COMMON.\nDATA DIVISION.\nLINKAGE SECTION.\n\
         01 CONTROL-NODE-DATA.\n    05 CONTROL-NODE PIC X(32).\n    05 CONTROL-NODE-INDEX PIC S9(4) COMP-5.\n\
         \x20   05 CONTROL-NODE-LEVEL PIC S9(4) COMP-5.\n    05 CONTROL-NODE-CHECKED PIC 9.\n{target}\
         PROCEDURE DIVISION USING CONTROL-NODE-DATA.\n    MOVE CONTROL-NODE TO LBL-OUT::Caption\n\
         \x20   DISPLAY \"NODE[\" CONTROL-NODE \"] INDEX \" CONTROL-NODE-INDEX \" LEVEL \" CONTROL-NODE-LEVEL \" CHECKED \" CONTROL-NODE-CHECKED\n\
         {drop}    GOBACK.\nEND PROGRAM TRV-1--ONNODECLICK.\n\
         IDENTIFICATION DIVISION.\nPROGRAM-ID. BTN-1--ONCLICK IS COMMON.\nPROCEDURE DIVISION.\n    DISPLAY \"PLAIN CLICK\"\n    GOBACK.\n\
         END PROGRAM BTN-1--ONCLICK.\nEND PROGRAM TREE-FORM.\n",
        drop = if drop_target { "    DISPLAY \"TARGET[\" CONTROL-TARGET-NODE \"] INDEX \" CONTROL-TARGET-INDEX\n" } else { "" }
    )
}

/// WASM-017 T11a (1): a handler reads its event's argument. The desktop splits
/// the payload on TAB into `CONTROL-NODE`, `-INDEX`, `-LEVEL`, `-CHECKED` (and a
/// drop's `CONTROL-TARGET-INDEX` / `-NODE`) just before the handler runs; the
/// module does the same at the call of the handler, from argument 0 of
/// `pr_event`, and clears them for an event with no payload.
#[test]
fn a_handler_reads_its_event_argument() {
    for drop_target in [false, true] {
        let src = tree_form(drop_target);
        let p = Project::new()
            .form("TREE-FORM", true, 1, &[("TRV-1", "TreeView"), ("LBL-OUT", "Label"), ("BTN-1", "Button")], &src)
            .bind("TRV-1", "onNodeClick")
            .bind("BTN-1", "onClick");
        for multi in [true, false] {
            let c = p.compile(multi);
            let m = manifest_of(&c);
            let node_click = m.event_index("onNodeClick").unwrap() as i32;
            let click = m.event_index("onClick").unwrap() as i32;
            let id = |n: &str| m.forms[0].controls.iter().find(|c| c.name == n).unwrap().id as i32;
            let (tree, button, label) = (id("TRV-1"), id("BTN-1"), id("LBL-OUT"));
            let caption = name_id(&m, "Caption");
            let mut host = FormHost::new(&c.wasm).unwrap();
            let (inst, status) = host.open_form(0, -1);
            assert_eq!((inst, status), (0, 0), "{:?}", host.outcome());
            let lines = |host: &mut FormHost| common::wasm_lines(&host.outcome());
            // The whole group: text, index, level, checked.
            assert_eq!(host.event(inst, tree, node_click, &["Olá ação\t3\t2\t1"]), 0, "{:?}", host.outcome());
            assert_eq!(host.property(0, label as u32, caption).as_deref(), Some("Olá ação"), "multi={multi}");
            let l = lines(&mut host);
            assert!(l.last().unwrap().contains("INDEX") && l.iter().any(|x| x.contains("Olá ação")), "multi={multi}: {l:?}");
            // Index 0 is "no node": the text is cleared whatever it says.
            host.event(inst, tree, node_click, &["ghost\t0\t0\t0"]);
            assert_eq!(host.property(0, label as u32, caption).as_deref(), Some(""), "index 0 clears the text");
            // A value that is not the whole group clears all four rather than half-filling.
            host.event(inst, tree, node_click, &["lonely"]);
            assert_eq!(host.property(0, label as u32, caption).as_deref(), Some(""), "a partial payload is no payload");
            // An event with no argument clears them.
            host.event(inst, tree, node_click, &["stale\t9\t9\t1"]);
            host.event(inst, tree, node_click, &[]);
            assert_eq!(host.property(0, label as u32, caption).as_deref(), Some(""), "no argument clears");
            // A drop carries a second node, bound only when present.
            host.event(inst, tree, node_click, &["dragged\t4\t1\t0\t7\tdropped on"]);
            let all = host.outcome().output.clone();
            if drop_target {
                assert!(all.contains("TARGET[dropped on ") && all.contains("INDEX 0007"), "multi={multi}: {all}");
            }
            // Another event of the same form is not disturbed.
            assert_eq!(host.event(inst, button, click, &[]), 0);
            assert!(host.outcome().output.contains("PLAIN CLICK"));
            assert!(host.outcome().errors.is_empty() && host.outcome().trapped.is_none(), "{:?}", host.outcome());
            eprintln!("event argument (multi={multi}, drop pair declared={drop_target}): whole group, index 0, partial, none, drop target — all as the desktop binds them");
        }
    }
}

/// WASM-017 T11a (2): a trap raised on purpose. The shared script's `BTN-TRAP`
/// writes a caption and then traps; `BTN-ERR` raises a numbered COBOL error. A
/// generated module has no `unreachable` statement to write, so the construct is
/// the run-time error itself: a paragraph that performs itself, stopped at 512
/// levels as under the interpreter (a subscript past the table no longer stops a
/// module, WASM-PARITY #69). What the page sees is
/// what it sees from the fixture — the caption written before the error reaches
/// it, an `ERROR` carrying the line, the form and the event arrives, the run ends
/// with status -10 (a trap, after the report) and the next event is answered.
#[test]
fn a_deliberate_trap_is_reported_with_its_line_and_the_form_goes_on() {
    let src = form_source(
        "TRAP-FORM",
        "",
        &[
            (
                "BTN-TRAP",
                "onClick",
                "    MOVE \"trapping\" TO LBL-OUT::Caption\n    PERFORM DEEP\n    MOVE \"not reached\" TO LBL-OUT::Caption\n    GOBACK.\nDEEP.\n    PERFORM DEEP\n",
            ),
            ("BTN-GO", "onClick", "    MOVE \"answering\" TO LBL-OUT::Caption\n"),
        ],
    );
    // The error is raised by the PERFORM that would be the 513th level: the one inside DEEP.
    let line = src.lines().position(|l| l == "DEEP.").unwrap() as u32 + 2;
    let p = Project::new().form("TRAP-FORM", true, 1, &[("BTN-TRAP", "Button"), ("BTN-GO", "Button"), ("LBL-OUT", "Label")], &src);
    let mut cases = 0;
    for multi in [true, false] {
        let c = p.compile(multi);
        let m = manifest_of(&c);
        let click = m.event_index("onClick").unwrap() as i32;
        let caption = name_id(&m, "Caption");
        let id = |n: &str| m.forms[0].controls.iter().find(|c| c.name == n).unwrap().id;
        let (trap, go, out) = (id("BTN-TRAP") as i32, id("BTN-GO") as i32, id("LBL-OUT"));
        let mut host = FormHost::new(&c.wasm).unwrap();
        let (inst, _) = host.open_form(0, -1);
        assert_eq!(host.event(inst, trap, click, &[]), -10, "multi={multi}: a trap ends the run with status -10");
        assert_eq!(host.property(0, out, caption).as_deref(), Some("trapping"), "multi={multi}: what was written before the error reached the page");
        let o = host.outcome();
        assert_eq!(o.error_positions.len(), 1, "{o:?}");
        let (code, _unit, l, form, event) = o.error_positions[0];
        assert_eq!((code, l, form, event), (1106, line, 0, click as u32), "multi={multi}: the PERFORM-depth error, its line, the form and the event");
        assert_eq!(host.event(inst, go, click, &[]), 0, "multi={multi}: the form answers after the trap: {:?}", host.outcome());
        assert_eq!(host.property(0, out, caption).as_deref(), Some("answering"));
        cases += 1;
        eprintln!("deliberate trap (multi={multi}): status -10, error {code} at line {l} (the text is the player's, by code), the next click answered");
    }
    assert_eq!(cases, 2);
}

/// WASM-017 T11a (3): an answer that is not JSON is text. A property read leaves
/// whatever the host answered — here a string with quotes, braces, a newline and
/// multi-byte characters, which would not decode as JSON — in the item that
/// receives it, byte for byte, and a read after the handler's own write sees that
/// write (the shared script's `BTN-RAW`).
#[test]
fn a_raw_answer_is_taken_as_text_and_a_read_sees_the_earlier_write() {
    let raw = "{not json \"quoted\" ação 日本 😀";
    let src = form_source(
        "RAW-FORM",
        "01 WS-ANSWER PIC X(64) GLOBAL.\n",
        &[(
            "BTN-RAW",
            "onClick",
            "    MOVE \"written first\" TO TXT-IN::Text\n    MOVE TXT-IN::Text TO LBL-OUT::Caption\n",
        ), (
            "BTN-QUERY",
            "onClick",
            "    MOVE TXT-IN::Text TO WS-ANSWER\n    MOVE WS-ANSWER TO LBL-OUT::Caption\n",
        )],
    );
    let p = Project::new().form("RAW-FORM", true, 1, &[("BTN-RAW", "Button"), ("BTN-QUERY", "Button"), ("TXT-IN", "TextBox"), ("LBL-OUT", "Label")], &src);
    for multi in [true, false] {
        let c = p.compile(multi);
        let m = manifest_of(&c);
        let click = m.event_index("onClick").unwrap() as i32;
        let caption = name_id(&m, "Caption");
        let id = |n: &str| m.forms[0].controls.iter().find(|c| c.name == n).unwrap().id;
        let (rawb, query, out) = (id("BTN-RAW") as i32, id("BTN-QUERY") as i32, id("LBL-OUT"));
        let mut host = FormHost::new(&c.wasm).unwrap();
        let (inst, _) = host.open_form(0, -1);
        // The page holds a text no JSON parser would take; the module reads it as text.
        host.set_property(0, id("TXT-IN"), name_id(&m, "Text"), raw);
        assert_eq!(host.event(inst, query, click, &[]), 0, "{:?}", host.outcome());
        assert_eq!(host.property(0, out, caption).as_deref(), Some(raw), "multi={multi}: the raw answer, byte for byte");
        // Write, then read in one handler: the read reflects the write.
        assert_eq!(host.event(inst, rawb, click, &[]), 0, "{:?}", host.outcome());
        assert_eq!(host.property(0, out, caption).as_deref(), Some("written first"), "multi={multi}");
        let o = host.outcome();
        assert!(o.trapped.is_none() && o.errors.is_empty(), "{o:?}");
        eprintln!("raw answer (multi={multi}): {} bytes of non-JSON text round-tripped; read-after-write saw \"written first\"", raw.len());
    }
}

/// ABI A24 (WASM-011 T17): the `super::` reads of a statement are asked before it, with the waiting
/// opcodes; the host answers "the answer is in another window", the handler suspends once and, after
/// `pr_resume`, the same asks are answered. What ran before the statement does not run twice, two reads
/// of one statement wait together, and a host that answers at once (the replica, an older player) is
/// not waited for.
#[test]
fn a_super_read_that_waits_suspends_the_handler_and_asks_again_after_the_resume() {
    let src = form_source(
        "SUPER-FORM",
        "01 WS-N PIC 9(4) VALUE 0 GLOBAL.\n01 WS-ST PIC X(5) VALUE SPACES GLOBAL.\n01 WS-V PIC X(8) VALUE \"unset\" GLOBAL.\n",
        &[(
            "BTN-ASK",
            "onClick",
            "    DISPLAY \"BEFORE\"\n    ADD 1 TO WS-N\n    MOVE super::Status TO WS-ST\n    DISPLAY \"GOT \" WS-ST \" N=\" WS-N\n    DISPLAY super::Status \"/\" super::Mode \"/\" WS-N\n    DISPLAY super::Mode::Upper()\n    INVOKE super::GetProperty(\"K\") RETURNING WS-V\n    DISPLAY \"V=\" WS-V\n    DISPLAY \"END\"\n",
        )],
    );
    let p = Project::new().form("SUPER-FORM", true, 1, &[("BTN-ASK", "Button")], &src);
    let mut waits = 0u32;
    for multi in [true, false] {
        let c = p.compile(multi);
        let m = manifest_of(&c);
        let click = m.event_index("onClick").unwrap() as i32;
        for answers_at_once in [false, true] {
            let mut host = FormHost::with(&c.wasm, HostOptions { super_waits: !answers_at_once, ..HostOptions::default() }).unwrap();
            let (inst, _) = host.open_form(0, -1);
            host.set_property(inst as u32, 1, name_id(&m, "Status"), "ready");
            host.set_property(inst as u32, 1, name_id(&m, "Mode"), "draft");
            let mut statuses = vec![host.event(inst, 3, click, &[])];
            while *statuses.last().unwrap() == 1 {
                if statuses.len() == 1 {
                    assert_eq!(common::wasm_lines(&host.outcome()), vec!["BEFORE"], "stopped at the first read, after what came before it");
                }
                assert!(statuses.len() < 10, "{:?}", host.outcome());
                statuses.push(host.resume(inst, &[]));
            }
            let o = host.outcome();
            assert!(o.trapped.is_none() && o.errors.is_empty(), "{o:?}");
            assert_eq!(
                common::wasm_lines(&o),
                vec!["BEFORE", "GOT ready N=0001", "ready/draft/0001", "DRAFT", "V=        ", "END"],
                "the statement before a read ran once, and a read kept the one before it in the same statement"
            );
            if answers_at_once {
                assert_eq!((statuses.as_slice(), o.super_pending), (&[0][..], 0), "an answer at once is not waited for");
            } else {
                // Five reads in four statements: Status; Status and Mode together (one wait); Mode with a value method; the method's answer.
                assert_eq!((statuses.as_slice(), o.super_pending), (&[1, 1, 1, 1, 0][..], 5), "{o:?}");
                waits += o.super_pending;
            }
        }
    }
    eprintln!("super read: {waits} waits over 2 variants; each read suspended once and was asked again after pr_resume; the lines before a read ran once; an immediate answer ran straight through");
}

/// ABI A24: the statements whose reads wait are the ones with a plain value to read — `IF`,
/// `COMPUTE`, `PERFORM UNTIL`'s head, each time round — and a `super::` read anywhere else (here an
/// `EVALUATE TRUE WHEN super::… = …`, whose conditions the generator does not hoist) is answered at
/// once, from the replica. The test host plays the replica as `STALE`, so a read that did not wait shows.
#[test]
fn super_reads_wait_in_if_compute_and_the_head_of_a_loop_each_time_round() {
    let src = form_source(
        "SUPER-LOOP",
        "01 WS-N PIC 9(4) VALUE 0 GLOBAL.\n01 WS-T PIC 9(4) VALUE 0 GLOBAL.\n",
        &[(
            "BTN-GO",
            "onClick",
            "    IF super::Status = \"ready\"\n        DISPLAY \"READY\"\n    ELSE\n        DISPLAY \"NOT\"\n    END-IF\n    COMPUTE WS-T = 3 + super::Count\n    DISPLAY \"T=\" WS-T\n    PERFORM UNTIL WS-N = 3 OR super::Status = \"stop\"\n        ADD 1 TO WS-N\n    END-PERFORM\n    DISPLAY \"N=\" WS-N\n    EVALUATE super::Status\n        WHEN \"ready\"\n            DISPLAY \"SUBJECT\"\n    END-EVALUATE\n    EVALUATE TRUE\n        WHEN super::Status = \"ready\"\n            DISPLAY \"WHEN-READY\"\n        WHEN OTHER\n            DISPLAY \"WHEN-REPLICA\"\n    END-EVALUATE\n",
        )],
    );
    let p = Project::new().form("SUPER-LOOP", true, 1, &[("BTN-GO", "Button")], &src);
    for multi in [true, false] {
        let c = p.compile(multi);
        let m = manifest_of(&c);
        let click = m.event_index("onClick").unwrap() as i32;
        let mut host = FormHost::with(&c.wasm, HostOptions { super_waits: true, ..HostOptions::default() }).unwrap();
        let (inst, _) = host.open_form(0, -1);
        host.set_property(inst as u32, 1, name_id(&m, "Status"), "ready");
        host.set_property(inst as u32, 1, name_id(&m, "Count"), "7");
        let mut statuses = vec![host.event(inst, 3, click, &[])];
        while *statuses.last().unwrap() == 1 {
            assert!(statuses.len() < 20, "{:?}", host.outcome());
            statuses.push(host.resume(inst, &[]));
        }
        let o = host.outcome();
        assert!(o.trapped.is_none() && o.errors.is_empty(), "{o:?}");
        // The last line is the `WHEN super::Status = …` that is not waited for: the test host's plain
        // read is the replica's `STALE`, so the branch for `ready` is not taken. Every other read got its answer.
        assert_eq!(common::wasm_lines(&o), vec!["READY", "T=0010", "N=0003", "SUBJECT", "WHEN-REPLICA"]);
        // The IF waits once, the COMPUTE once, the loop's head once for each test of its condition (N = 0, 1, 2, 3)
        // and the EVALUATE's subject once.
        assert_eq!((statuses.as_slice(), o.super_pending), (&[1, 1, 1, 1, 1, 1, 1, 0][..], 7), "{o:?}");
        eprintln!("super reads in IF, COMPUTE, a loop head and an EVALUATE subject (multi={multi}): {} waits, the loop head asked on each of its 4 tests, output READY / T=0010 / N=0003 / SUBJECT; a WHEN condition read the replica (WHEN-REPLICA)", o.super_pending);
    }
}

/// ABI A25 (WASM-011 T17, Q3): `INVOKE super::Method(…) [RETURNING x] ON EXCEPTION … NOT ON EXCEPTION …`.
/// The read is asked soft (`CALLR_WAIT_SOFT`): when the opener answers, `x` has the answer and `NOT ON
/// EXCEPTION` runs; when its window is gone the host refuses the read, no run-time error is raised, `x` is
/// left as it was and `ON EXCEPTION` runs. Without the clause the same refusal is a run-time error.
#[test]
fn invoke_super_with_on_exception_runs_its_branch_when_the_opener_is_gone_and_the_other_when_it_answers() {
    let guarded = "    MOVE \"unset\" TO WS-V\n    DISPLAY \"BEFORE\"\n    INVOKE super::GetProperty(\"K\") RETURNING WS-V\n        ON EXCEPTION DISPLAY \"GONE v=\" WS-V\n        NOT ON EXCEPTION DISPLAY \"OK v=\" WS-V\n    END-INVOKE\n    DISPLAY \"AFTER\"\n";
    let unguarded = "    DISPLAY \"BEFORE\"\n    INVOKE super::GetProperty(\"K\") RETURNING WS-V\n    DISPLAY \"AFTER\"\n";
    let src = form_source(
        "GUARD-FORM",
        "01 WS-V PIC X(8) VALUE SPACES GLOBAL.\n",
        &[("BTN-GUARDED", "onClick", guarded), ("BTN-BARE", "onClick", unguarded)],
    );
    let p = Project::new().form("GUARD-FORM", true, 1, &[("BTN-GUARDED", "Button"), ("BTN-BARE", "Button")], &src);
    let mut runs = 0u32;
    for multi in [true, false] {
        let c = p.compile(multi);
        let m = manifest_of(&c);
        let click = m.event_index("onClick").unwrap() as i32;
        let id = |n: &str| m.forms[0].controls.iter().find(|c| c.name == n).unwrap().id as i32;
        for gone in [false, true] {
            let mut host = FormHost::with(&c.wasm, HostOptions { super_waits: true, super_gone: gone, ..HostOptions::default() }).unwrap();
            let (inst, _) = host.open_form(0, -1);
            let mut statuses = vec![host.event(inst, id("BTN-GUARDED"), click, &[])];
            while *statuses.last().unwrap() == 1 {
                assert!(statuses.len() < 10, "{:?}", host.outcome());
                statuses.push(host.resume(inst, &[]));
            }
            let o = host.outcome();
            assert!(o.trapped.is_none() && o.errors.is_empty(), "multi={multi} gone={gone}: {o:?}");
            let expect = if gone { vec!["BEFORE", "GONE v=unset   ", "AFTER"] } else { vec!["BEFORE", "OK v=        ", "AFTER"] };
            assert_eq!(common::wasm_lines(&o), expect, "multi={multi} gone={gone}: a refusal runs ON EXCEPTION and leaves the item; an answer runs NOT ON EXCEPTION");
            assert_eq!((statuses.as_slice(), o.super_pending, o.super_soft), (&[1, 0][..], 1, 1), "multi={multi} gone={gone}: one wait, asked soft: {o:?}");
            runs += 1;
        }
        // The same refusal with no clause is a run-time error, as before.
        let mut host = FormHost::with(&c.wasm, HostOptions { super_waits: true, super_gone: true, ..HostOptions::default() }).unwrap();
        let (inst, _) = host.open_form(0, -1);
        let mut statuses = vec![host.event(inst, id("BTN-BARE"), click, &[])];
        while *statuses.last().unwrap() == 1 {
            assert!(statuses.len() < 10, "{:?}", host.outcome());
            statuses.push(host.resume(inst, &[]));
        }
        let o = host.outcome();
        assert!(!o.errors.is_empty() || o.trapped.is_some(), "multi={multi}: without the clause a refused read is a run-time error: {o:?}");
        assert_eq!((o.super_soft, common::wasm_lines(&o)), (0, vec!["BEFORE".to_string()]), "multi={multi}: asked hard, and the handler stopped at the error");
        runs += 1;
    }
    eprintln!("INVOKE super:: ON EXCEPTION: {runs} runs over 2 variants — answered: NOT ON EXCEPTION with the value stored; opener gone: ON EXCEPTION, no run-time error, the item as it was; the same refusal without the clause: a run-time error");
}

/// An `ON EXCEPTION` on an INVOKE of anything but `super::` is refused when the module is built, with the reason.
#[test]
fn on_exception_on_an_invoke_of_a_control_is_refused_at_build_time() {
    let src = form_source(
        "BAD-FORM",
        "01 WS-V PIC X(8) VALUE SPACES GLOBAL.\n",
        &[("BTN-X", "onClick", "    INVOKE LBL-OUT::GetProperty(\"K\") RETURNING WS-V ON EXCEPTION DISPLAY \"x\" END-INVOKE\n")],
    );
    let p = Project::new().form("BAD-FORM", true, 1, &[("BTN-X", "Button"), ("LBL-OUT", "Label")], &src);
    let err = p.try_compile(true).err().expect("the module must not build").to_string();
    eprintln!("refused: {err}");
    assert!(err.contains("ON EXCEPTION") && err.contains("super::"), "{err}");
}

/// WASM-012 T7 (ABI A26): in a Mobile module the phone shell's three verbs
/// compile onto the application object, are named in the manifest's
/// `builtins`, and each one suspends the handler until the shell answers.
#[test]
fn the_phone_shells_verbs_compile_in_a_mobile_module_and_each_waits() {
    let src = form_source(
        "SEC-FORM",
        "01 WS-KEY PIC X(20) VALUE \"session\" GLOBAL.\n01 WS-VAL PIC X(40) VALUE \"token\" GLOBAL.\n",
        &[(
            "BTN-SAVE",
            "onClick",
            "    DISPLAY \"BEFORE\"\n    COBOL::SecureStore( WS-KEY WS-VAL )\n    DISPLAY \"STORED\"\n    COBOL::SecureLoad( WS-KEY WS-VAL )\n    DISPLAY \"LOADED\"\n    INVOKE COBOL::SecureDelete( WS-KEY )\n    DISPLAY \"AFTER\"\n",
        )],
    );
    let p = Project::new().form("SEC-FORM", true, 1, &[("BTN-SAVE", "Button")], &src);
    for multi in [true, false] {
        let specs = p.form_specs();
        let c = compile_project(&specs, &Options { multi_memory: multi, name: "demo".into(), mobile: true, ..Options::default() })
            .unwrap_or_else(|e| panic!("{e}"));
        let m = manifest_of(&c);
        for v in ["SECURESTORE", "SECURELOAD", "SECUREDELETE"] {
            assert!(m.builtins.iter().any(|b| b.eq_ignore_ascii_case(v)), "{v} is in builtins {:?}", m.builtins);
            assert!(cobolt_wasm::lower_remote::suspends(2, v), "{v} waits (A26)");
        }
        let click = m.event_index("onClick").unwrap() as i32;
        let mut host = FormHost::new(&c.wasm).unwrap();
        let (inst, _) = host.open_form(0, -1);
        assert_eq!(host.event(inst, 3, click, &[]), 1, "{:?}", host.outcome());
        assert_eq!(common::wasm_lines(&host.outcome()), vec!["BEFORE"]);
        assert_eq!(host.resume(inst, &[]), 1, "SecureLoad waits too");
        assert_eq!(common::wasm_lines(&host.outcome()), vec!["BEFORE", "STORED"]);
        assert_eq!(host.resume(inst, &[]), 1, "SecureDelete waits too");
        assert_eq!(common::wasm_lines(&host.outcome()), vec!["BEFORE", "STORED", "LOADED"]);
        assert_eq!(host.resume(inst, &[]), 0);
        assert_eq!(common::wasm_lines(&host.outcome()), vec!["BEFORE", "STORED", "LOADED", "AFTER"]);
        eprintln!("mobile verbs (multi={multi}): 3 in builtins, 3 suspensions, resumed to the end");
    }
}

/// WASM-012 T7 (D-WebRefuse): a Web module refuses each of the three verbs at
/// its line, and a module that does not use them is the same bytes whether it
/// is built for a Web or a Mobile project (AC10).
#[test]
fn a_web_module_refuses_the_phone_shells_verbs_and_is_otherwise_unchanged() {
    for (verb, call) in [
        ("SecureStore", "    COBOL::SecureStore( WS-KEY WS-KEY )\n"),
        ("SecureLoad", "    COBOL::SecureLoad( WS-KEY )\n"),
        ("SecureDelete", "    INVOKE COBOL::SecureDelete( WS-KEY )\n"),
    ] {
        let src = form_source("WEB-FORM", "01 WS-KEY PIC X(20) VALUE \"k\" GLOBAL.\n", &[("BTN-1", "onClick", call)]);
        let p = Project::new().form("WEB-FORM", true, 1, &[("BTN-1", "Button")], &src);
        let e = p.try_compile(true).err().unwrap_or_else(|| panic!("{verb} compiled in a Web module")).to_string();
        assert!(e.contains(&format!("COBOL::{verb} is available in a Mobile project only")), "{verb}: {e}");
        let line = src.lines().position(|l| l.contains(verb)).unwrap() + 1;
        assert!(e.contains(&line.to_string()), "{verb}: the line {line} is named: {e}");
    }
    let calc = calculator();
    let specs = calc.form_specs();
    for multi in [true, false] {
        let web = compile_project(&specs, &Options { multi_memory: multi, name: "demo".into(), when_compiled: Some("2026110600000000+0000".into()), ..Options::default() }).unwrap();
        let mobile = compile_project(&specs, &Options { multi_memory: multi, name: "demo".into(), when_compiled: Some("2026110600000000+0000".into()), mobile: true, ..Options::default() }).unwrap();
        assert_eq!(web.wasm, mobile.wasm, "multi={multi}: the same module");
    }
    eprintln!("web refusal: 3 verbs refused at their line; the calculator is byte-identical as Web and Mobile (2 variants)");
}

/// DESKTOP-WASM-001 T50a3b: a national or UTF-8 item crosses to a control's property as its
/// characters in UTF-8, trimmed, and a property read lands in such an item fitted to its size.
#[test]
fn national_and_utf8_text_cross_to_a_control_property_as_utf8() {
    let main = form_source(
        "MAIN-FORM",
        "01 WS-N PIC N(8) VALUE N\"Ação\" GLOBAL.\n01 WS-U PIC U(8) VALUE U\"日本\" GLOBAL.\n01 WS-IN PIC N(6) GLOBAL.\n01 WS-X PIC X(8) GLOBAL.\n",
        &[(
            "BTN-OK",
            "onClick",
            "    MOVE WS-N TO LBL-OUT::Caption\n    MOVE WS-U TO LBL-OUT::Text\n    MOVE LBL-OUT::Caption TO WS-IN\n\
             \x20   DISPLAY \"[\" WS-IN \"]\"\n    MOVE N\"é\" TO LBL-OUT::Tip\n    MOVE LBL-OUT::Text TO WS-N\n    DISPLAY \"[\" WS-N \"]\"\n\
             \x20   MOVE \"café\" TO WS-X\n    MOVE LBL-OUT::Caption TO WS-X\n    DISPLAY \"[\" WS-X \"]\"\n",
        )],
    );
    let p = Project::new().form("MAIN-FORM", true, 1, &[("BTN-OK", "Button"), ("LBL-OUT", "Label")], &main);
    let started = std::time::Instant::now();
    let mut checked = 0;
    for multi in [true, false] {
        let c = p.try_compile_native(multi).unwrap_or_else(|e| panic!("multi={multi}: {e}"));
        let m = manifest_of(&c);
        let click = m.event_index("onClick").unwrap() as i32;
        let (caption, text, tip) = (name_id(&m, "Caption"), name_id(&m, "Text"), name_id(&m, "Tip"));
        let mut host = FormHost::new(&c.wasm).unwrap();
        let (inst, status) = host.open_form(0, -1);
        assert_eq!((inst, status), (0, 0), "multi={multi}: {:?}", host.outcome());
        assert_eq!(host.event(inst, 3, click, &[]), 0, "{:?}", host.outcome());
        let o = host.outcome();
        assert!(o.trapped.is_none() && o.errors.is_empty(), "multi={multi}: {o:?}");
        assert_eq!(
            o.sets,
            vec![(0, 4, vec![caption], "Ação".to_string()), (0, 4, vec![text], "日本".to_string()), (0, 4, vec![tip], "é".to_string())],
            "multi={multi}"
        );
        assert_eq!(common::wasm_lines(&o), vec!["[Ação  ]", "[日本      ]", "[Ação  ]"], "multi={multi}");
        checked += 4;
    }
    println!(
        "national text and a control property (T50a3b): {checked} checks in both memory layouts (3 property writes as UTF-8, 3 reads into N and X items), {:.1} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
}
