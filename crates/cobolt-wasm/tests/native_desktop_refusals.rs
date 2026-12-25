// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! DESKTOP-WASM-001 T16 and T32: what a desktop module refuses, and why. The Desktop Build turns each
//! refusal into the reason it takes the Cargo path, so each one must name its construct, carry
//! the reason of its Desktop class (T10), stand at the line of its statement and say which
//! program unit it is in. What the runner can serve is compiled; a browser module is unchanged.

mod common;

use cobolt_wasm::lower_remote::{APP_VERBS, MOBILE_VERBS};
use cobolt_wasm::{compile_program, compile_project, FormSpec, GenError, Options};
use std::time::Instant;

fn native() -> Options {
    Options { native: true, ..Options::default() }
}

const HEAD: &str = "IDENTIFICATION DIVISION.\nPROGRAM-ID. T16G.\n";

fn line_of(src: &str, needle: &str) -> u32 {
    src.lines().position(|l| l.contains(needle)).map(|i| i as u32 + 1).expect("the line is in the source")
}

/// The first refusal of `src` as a desktop module.
fn refusal(src: &str) -> GenError {
    match compile_program(&common::parse(src), &native()) {
        Ok(_) => panic!("the desktop module should be refused:\n{src}"),
        Err(e) => e,
    }
}

#[test]
fn a_desktop_module_refuses_what_the_runner_cannot_serve_with_its_reason() {
    let t = Instant::now();
    let mut checks: Vec<(String, bool)> = Vec::new();
    let mut check = |what: String, ok: bool| checks.push((what, ok));

    // A file on disk: the runner keeps it (T38). The module asks for its organisation's capability
    // and carries its declaration in `prfiles`.
    let disk = format!(
        "{HEAD}ENVIRONMENT DIVISION.\nINPUT-OUTPUT SECTION.\nFILE-CONTROL.\n    SELECT LOG-F ASSIGN TO \"t16.log\"\n        ORGANIZATION IS LINE SEQUENTIAL.\n\
         DATA DIVISION.\nFILE SECTION.\nFD LOG-F.\n01 LOG-REC PIC X(20).\nPROCEDURE DIVISION.\n    OPEN OUTPUT LOG-F\n    CLOSE LOG-F\n    STOP RUN.\n"
    );
    let module = compile_program(&common::parse(&disk), &native()).map(|m| m.wasm);
    let scan = module.as_ref().ok().and_then(|m| cobolt_wasm_abi::scan::scan_module(m).ok());
    let caps = scan.as_ref().and_then(|s| s.embedded_manifest().ok()).map(|m| m.capabilities).unwrap_or_default();
    let files = scan
        .as_ref()
        .and_then(|s| s.custom(cobolt_wasm_abi::files::FILES_SECTION))
        .and_then(|b| cobolt_wasm_abi::files::FilesSection::decode(b).ok())
        .map(|f| f.files)
        .unwrap_or_default();
    check(
        "a LINE SEQUENTIAL file on disk compiles: capability files.line-sequential, LOG-F in prfiles (20-byte record)".into(),
        caps == ["files.line-sequential"] && files.len() == 1 && files[0].name == "LOG-F" && files[0].record_len == 20,
    );
    let browser = compile_program(&common::parse(&disk), &Options::default()).err().map(|e| e.message).unwrap_or_default();
    check("the same file in a browser module keeps the browser's refusal".into(), !browser.is_empty() && !browser.contains("WebAssembly path"));

    // A LINAGE file and SAME RECORD AREA compile (T39b); ADVANCING a mnemonic-name on a LINAGE
    // file, which the interpreter reads as a data item, is refused at its WRITE.
    let linage = format!(
        "{HEAD}ENVIRONMENT DIVISION.\nINPUT-OUTPUT SECTION.\nFILE-CONTROL.\n    SELECT RPT ASSIGN TO \"t38.rpt\".\n    SELECT OTHER-RPT ASSIGN TO \"t38.oth\".\n\
         I-O-CONTROL.\n    SAME RECORD AREA FOR RPT OTHER-RPT.\n\
         DATA DIVISION.\nFILE SECTION.\nFD RPT\n    LINAGE IS 10 LINES.\n01 RPT-REC PIC X(20).\nFD OTHER-RPT.\n01 OTHER-REC PIC X(30).\n\
         PROCEDURE DIVISION.\n    OPEN OUTPUT RPT\n    WRITE RPT-REC\n    DISPLAY LINAGE-COUNTER\n    CLOSE RPT\n    OPEN INPUT OTHER-RPT\n    READ OTHER-RPT\n    CLOSE OTHER-RPT\n    STOP RUN.\n"
    );
    let linage_caps = compile_program(&common::parse(&linage), &native())
        .ok()
        .and_then(|m| cobolt_wasm_abi::scan::scan_module(&m.wasm).ok()?.embedded_manifest().ok())
        .map(|m| m.capabilities);
    check(
        "a LINAGE file with LINAGE-COUNTER and a SAME RECORD AREA peer compiles: capability files.sequential".into(),
        linage_caps.is_some_and(|c| c == ["files.sequential"]),
    );
    let mnemonic = format!(
        "{HEAD}ENVIRONMENT DIVISION.\nCONFIGURATION SECTION.\nSPECIAL-NAMES.\n    C01 IS NEXT-PAGE.\nINPUT-OUTPUT SECTION.\nFILE-CONTROL.\n    SELECT RPT ASSIGN TO \"t38.rpt\".\n\
         DATA DIVISION.\nFILE SECTION.\nFD RPT\n    LINAGE IS 10 LINES.\n01 RPT-REC PIC X(20).\nPROCEDURE DIVISION.\n    OPEN OUTPUT RPT\n    WRITE RPT-REC AFTER ADVANCING NEXT-PAGE\n    CLOSE RPT\n    STOP RUN.\n"
    );
    let e = refusal(&mnemonic);
    check(
        format!("ADVANCING a mnemonic-name on a LINAGE file: \"WRITE ADVANCING\" at line {}, the Cargo path, unit T16G", line_of(&mnemonic, "WRITE RPT-REC")),
        e.subject == "WRITE ADVANCING" && e.line == line_of(&mnemonic, "WRITE RPT-REC") && e.message.contains("Cargo path") && e.program == "T16G",
    );
    let written = format!(
        "{HEAD}ENVIRONMENT DIVISION.\nINPUT-OUTPUT SECTION.\nFILE-CONTROL.\n    SELECT RPT ASSIGN TO \"t38.rpt\".\n\
         DATA DIVISION.\nFILE SECTION.\nFD RPT\n    LINAGE IS 10 LINES.\n01 RPT-REC PIC X(20).\nPROCEDURE DIVISION.\n    OPEN OUTPUT RPT\n    MOVE 3 TO LINAGE-COUNTER\n    CLOSE RPT\n    STOP RUN.\n"
    );
    let e = refusal(&written);
    check(
        format!("LINAGE-COUNTER as a receiving item: \"LINAGE-COUNTER\" at line {}, the Cargo path, unit T16G", line_of(&written, "MOVE 3")),
        e.subject == "LINAGE-COUNTER" && e.line == line_of(&written, "MOVE 3") && e.message.contains("Cargo path") && e.program == "T16G",
    );

    // SORT and MERGE with USING and GIVING: compiled (T39); the files reach the runner. A relative
    // or indexed USING or GIVING file compiles too (T39c), and COLLATING SEQUENCE compiles.
    let using = format!(
        "{HEAD}ENVIRONMENT DIVISION.\nINPUT-OUTPUT SECTION.\nFILE-CONTROL.\n    SELECT W ASSIGN TO \"w\".\n    SELECT IN-F ASSIGN TO \"in\".\n    SELECT OUT-F ASSIGN TO \"out\".\n\
         DATA DIVISION.\nFILE SECTION.\nSD W.\n01 W-REC PIC X(5).\nFD IN-F.\n01 IN-REC PIC X(5).\nFD OUT-F.\n01 OUT-REC PIC X(5).\nPROCEDURE DIVISION.\n    SORT W ON ASCENDING KEY W-REC USING IN-F GIVING OUT-F\n    MERGE W ON ASCENDING KEY W-REC USING IN-F OUT-F GIVING OUT-F\n    STOP RUN.\n"
    );
    let caps_of = |src: &str| -> Option<Vec<String>> {
        let m = compile_program(&common::parse(src), &native()).ok()?;
        Some(cobolt_wasm_abi::scan::scan_module(&m.wasm).ok()?.embedded_manifest().ok()?.capabilities)
    };
    check(
        "SORT … USING/GIVING and MERGE compile: capability files.sequential".into(),
        caps_of(&using).is_some_and(|c| c == ["files.sequential"]),
    );
    let indexed_using = format!(
        "{HEAD}ENVIRONMENT DIVISION.\nINPUT-OUTPUT SECTION.\nFILE-CONTROL.\n    SELECT W ASSIGN TO \"w\".\n    SELECT IX ASSIGN TO \"ix\"\n        ORGANIZATION IS INDEXED\n        RECORD KEY IS IX-KEY.\n    SELECT OUT-F ASSIGN TO \"out\".\n\
         DATA DIVISION.\nFILE SECTION.\nSD W.\n01 W-REC PIC X(5).\nFD IX.\n01 IX-REC.\n    05 IX-KEY PIC X(5).\nFD OUT-F.\n01 OUT-REC PIC X(5).\nPROCEDURE DIVISION.\n    SORT W ON ASCENDING KEY W-REC USING IX GIVING OUT-F.\n    STOP RUN.\n"
    );
    check(
        "SORT … USING an indexed file compiles: capabilities files.indexed and files.sequential".into(),
        caps_of(&indexed_using).is_some_and(|c| c.len() == 2 && c.iter().any(|x| x == "files.indexed") && c.iter().any(|x| x == "files.sequential")),
    );
    let relative_giving = format!(
        "{HEAD}ENVIRONMENT DIVISION.\nINPUT-OUTPUT SECTION.\nFILE-CONTROL.\n    SELECT W ASSIGN TO \"w\".\n    SELECT IN-F ASSIGN TO \"in\".\n    SELECT RL ASSIGN TO \"rl\"\n        ORGANIZATION IS RELATIVE\n        RELATIVE KEY IS WS-RK.\n\
         DATA DIVISION.\nFILE SECTION.\nSD W.\n01 W-REC PIC X(5).\nFD IN-F.\n01 IN-REC PIC X(5).\nFD RL.\n01 RL-REC PIC X(5).\nWORKING-STORAGE SECTION.\n01 WS-RK PIC 9(3).\nPROCEDURE DIVISION.\n    SORT W ON ASCENDING KEY W-REC USING IN-F GIVING RL.\n    STOP RUN.\n"
    );
    check(
        "SORT … GIVING a relative file compiles: capabilities files.relative and files.sequential".into(),
        caps_of(&relative_giving).is_some_and(|c| c.len() == 2 && c.iter().any(|x| x == "files.relative") && c.iter().any(|x| x == "files.sequential")),
    );
    let collating = format!(
        "{HEAD}ENVIRONMENT DIVISION.\nCONFIGURATION SECTION.\nSPECIAL-NAMES.\n    ALPHABET REV IS \"Z\" THRU \"A\".\nINPUT-OUTPUT SECTION.\nFILE-CONTROL.\n    SELECT W ASSIGN TO \"w\".\n    SELECT IN-F ASSIGN TO \"in\".\n\
         DATA DIVISION.\nFILE SECTION.\nSD W.\n01 W-REC PIC X(5).\nFD IN-F.\n01 IN-REC PIC X(5).\nPROCEDURE DIVISION.\n    SORT W ON ASCENDING KEY W-REC COLLATING SEQUENCE IS REV USING IN-F GIVING IN-F.\n    STOP RUN.\n"
    );
    check(
        "SORT … COLLATING SEQUENCE IS alphabet compiles: capability files.sequential".into(),
        caps_of(&collating).is_some_and(|c| c == ["files.sequential"]),
    );
    // OPEN … WITH REGISTERED USER compiles as the plain OPEN (T39c): the user goes only into an
    // INDEXED file's log, which a built program does not keep.
    let registered = format!(
        "{HEAD}ENVIRONMENT DIVISION.\nINPUT-OUTPUT SECTION.\nFILE-CONTROL.\n    SELECT IX ASSIGN TO \"ix\"\n        ORGANIZATION IS INDEXED\n        RECORD KEY IS IX-KEY.\n\
         DATA DIVISION.\nFILE SECTION.\nFD IX.\n01 IX-REC.\n    05 IX-KEY PIC X(5).\nWORKING-STORAGE SECTION.\n01 WS-USER PIC X(8) VALUE \"ADA\".\n\
         PROCEDURE DIVISION.\n    OPEN I-O IX WITH REGISTERED USER WS-USER\n    CLOSE IX\n    OPEN INPUT IX WITH REGISTERED USER \"BRUNO\"\n    CLOSE IX\n    STOP RUN.\n"
    );
    check(
        "OPEN … WITH REGISTERED USER compiles: capability files.indexed".into(),
        caps_of(&registered).is_some_and(|c| c == ["files.indexed"]),
    );
    // COMMIT, ROLLBACK and UNLOCK reach an INDEXED file's engine through the runner (A35).
    let tx = format!(
        "{HEAD}ENVIRONMENT DIVISION.\nINPUT-OUTPUT SECTION.\nFILE-CONTROL.\n    SELECT IX ASSIGN TO \"ix\"\n        ORGANIZATION IS INDEXED\n        RECORD KEY IS IX-KEY.\n\
         DATA DIVISION.\nFILE SECTION.\nFD IX.\n01 IX-REC.\n    05 IX-KEY PIC X(5).\nPROCEDURE DIVISION.\n    OPEN I-O IX\n    COMMIT\n    ROLLBACK\n    CLOSE IX.\n    UNLOCK IX\n    STOP RUN.\n"
    );
    let tx_ok = compile_program(&common::parse(&tx), &native())
        .ok()
        .and_then(|m| cobolt_wasm_abi::scan::scan_module(&m.wasm).ok())
        .is_some_and(|s| s.imports.iter().any(|i| i.name == "f_tx") && s.embedded_manifest().is_ok_and(|m| m.capabilities == ["files.indexed"]));
    check("COMMIT, ROLLBACK and UNLOCK compile: import f_tx, capability files.indexed".into(), tx_ok);
    // COBOL::"FILE-STATUS" reads in the module what the file verbs left there (T39c): it needs no
    // capability of its own. The file is named by a literal, as the IndexedFile control's paragraphs
    // name it, or by an alphanumeric item read at run time (T45c); a name in a numeric item and a
    // missing receiver are refused at the call.
    let status_none = format!(
        "{HEAD}DATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-ST PIC XX.\nPROCEDURE DIVISION.\n    COBOL::\"FILE-STATUS\" ( \"NONE\" WS-ST )\n    DISPLAY WS-ST\n    STOP RUN.\n"
    );
    check(
        "COBOL::\"FILE-STATUS\" on a name that is no file compiles, with no capability".into(),
        caps_of(&status_none).is_some_and(|c| c.is_empty()),
    );
    let status_item = format!(
        "{HEAD}ENVIRONMENT DIVISION.\nINPUT-OUTPUT SECTION.\nFILE-CONTROL.\n    SELECT IX ASSIGN TO \"ix\"\n        ORGANIZATION IS INDEXED\n        RECORD KEY IS IX-KEY.\n\
         DATA DIVISION.\nFILE SECTION.\nFD IX.\n01 IX-REC.\n    05 IX-KEY PIC X(5).\nWORKING-STORAGE SECTION.\n01 WS-NAME PIC X(8) VALUE \"IX\".\n01 WS-ST PIC XX.\n\
         PROCEDURE DIVISION.\n    OPEN INPUT IX\n    COBOL::\"FILE-STATUS\" ( WS-NAME WS-ST )\n    STOP RUN.\n"
    );
    check(
        "COBOL::\"FILE-STATUS\" with the file's name in an alphanumeric item compiles: capability files.indexed".into(),
        caps_of(&status_item).is_some_and(|c| c == ["files.indexed"]),
    );
    let status_number = status_item.replace("01 WS-NAME PIC X(8) VALUE \"IX\".", "01 WS-NAME PIC 9(8) VALUE 1.");
    let e = refusal(&status_number);
    check(
        "COBOL::\"FILE-STATUS\" with the file's name in a numeric item: refused at its line, naming it".into(),
        e.subject == "COBOL::\"FILE-STATUS\"" && e.line == line_of(&status_number, "FILE-STATUS") && e.message.contains("alphanumeric"),
    );
    let status_one = format!("{HEAD}PROCEDURE DIVISION.\n    COBOL::\"FILE-STATUS\" ( \"IX\" )\n    STOP RUN.\n");
    let e = refusal(&status_one);
    check(
        "COBOL::\"FILE-STATUS\" with no receiver: refused at its line".into(),
        e.subject == "COBOL::\"FILE-STATUS\"" && e.line == line_of(&status_one, "FILE-STATUS") && e.message.contains("data item that receives"),
    );
    let status_sort = format!(
        "{HEAD}ENVIRONMENT DIVISION.\nINPUT-OUTPUT SECTION.\nFILE-CONTROL.\n    SELECT W ASSIGN TO \"w\".\n    SELECT IN-F ASSIGN TO \"in\".\n\
         DATA DIVISION.\nFILE SECTION.\nSD W.\n01 W-REC PIC X(5).\nFD IN-F.\n01 IN-REC PIC X(5).\nWORKING-STORAGE SECTION.\n01 WS-ST PIC XX.\n\
         PROCEDURE DIVISION.\n    SORT W ON ASCENDING KEY W-REC USING IN-F GIVING IN-F\n    COBOL::\"FILE-STATUS\" ( \"W\" WS-ST )\n    STOP RUN.\n"
    );
    // A SORT work file answers 00, as under the interpreter (SORT, RELEASE and RETURN set no status
    // under its name); a file only a nested program declares is read where its verbs left it.
    check(
        "COBOL::\"FILE-STATUS\" on a SORT work file compiles: capability files.sequential".into(),
        caps_of(&status_sort).is_some_and(|c| c == ["files.sequential"]),
    );
    let nested_file = |name: &str, n: usize| {
        let inner: String = (1..=n)
            .map(|i| {
                format!(
                    "IDENTIFICATION DIVISION.\nPROGRAM-ID. INNER{i}.\nENVIRONMENT DIVISION.\nINPUT-OUTPUT SECTION.\nFILE-CONTROL.\n    SELECT {name} ASSIGN TO \"n{i}\".\n\
                     DATA DIVISION.\nFILE SECTION.\nFD {name}.\n01 N{i}-REC PIC X(4).\nPROCEDURE DIVISION.\n    OPEN INPUT {name}\n    GOBACK.\nEND PROGRAM INNER{i}.\n"
                )
            })
            .collect();
        format!(
            "{HEAD}DATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-ST PIC XX.\nPROCEDURE DIVISION.\n    CALL \"INNER1\"\n    COBOL::\"FILE-STATUS\" ( \"{name}\" WS-ST )\n    STOP RUN.\n{inner}END PROGRAM T16G.\n"
        )
    };
    check(
        "COBOL::\"FILE-STATUS\" on a file only a nested program declares compiles".into(),
        caps_of(&nested_file("INNERF", 1)).is_some_and(|c| c == ["files.sequential"]),
    );
    // Two programs that declare one name share one file, as under the interpreter: the status read is
    // the last verb's on either (the runner twin `file status` runs it).
    check(
        "COBOL::\"FILE-STATUS\" on a name two other programs declare compiles".into(),
        caps_of(&nested_file("SHARED", 2)).is_some_and(|c| c == ["files.sequential"]),
    );

    // SORT with an INPUT and an OUTPUT PROCEDURE: compiled into the module.
    let procs = format!(
        "{HEAD}ENVIRONMENT DIVISION.\nINPUT-OUTPUT SECTION.\nFILE-CONTROL.\n    SELECT W ASSIGN TO \"w\".\n\
         DATA DIVISION.\nFILE SECTION.\nSD W.\n01 W-REC PIC X(5).\nWORKING-STORAGE SECTION.\n01 EOF PIC 9 VALUE 0.\n\
         PROCEDURE DIVISION.\nMAIN-PARA.\n    SORT W ON ASCENDING KEY W-REC INPUT PROCEDURE IS GIVE OUTPUT PROCEDURE IS TAKE\n    STOP RUN.\n\
         GIVE.\n    MOVE \"B\" TO W-REC\n    RELEASE W-REC\n    MOVE \"A\" TO W-REC\n    RELEASE W-REC.\n\
         TAKE.\n    PERFORM UNTIL EOF = 1\n        RETURN W AT END MOVE 1 TO EOF NOT AT END DISPLAY W-REC END-RETURN\n    END-PERFORM.\n"
    );
    let sorted = compile_program(&common::parse(&procs), &native());
    check("SORT with INPUT and OUTPUT PROCEDUREs compiles into a desktop module".into(), sorted.is_ok());

    // A built-in the runner does not serve yet: refused at its line, with the reason of its Desktop class.
    let binding = format!(
        "{HEAD}DATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-OUT PIC X(200).\n\
         PROCEDURE DIVISION.\n    COBOL::\"BINDING-LOAD\" ( \"B1\" WS-OUT )\n    STOP RUN.\n"
    );
    let e = refusal(&binding);
    check(
        format!("COBOL::\"BINDING-LOAD\": refused at its line, Data Binding (M6) ({} at line {}: {})", e.subject, e.line, e.message),
        e.subject == "COBOL::\"BINDING-LOAD\""
            && e.line == line_of(&binding, "BINDING-LOAD")
            && e.message.contains("the Data Binding built-ins are not on the WebAssembly path yet")
            && e.message.contains("M6"),
    );

    // An animation sequence and a layout script are a form's (T49, A57): in a program with no form
    // each is refused at its line, saying so; the Cargo path reports them as the interpreter does.
    let sequence = format!("{HEAD}PROCEDURE DIVISION.\n    COBOL::\"ANIMATIONSEQUENCE\" ( \"Start\" \"INTRO\" )\n    STOP RUN.\n");
    let e = refusal(&sequence);
    check(
        format!("COBOL::\"ANIMATIONSEQUENCE\" with no form: refused at its line ({} at line {}: {})", e.subject, e.line, e.message),
        e.subject == "COBOL::\"ANIMATIONSEQUENCE\""
            && e.line == line_of(&sequence, "ANIMATIONSEQUENCE")
            && e.message.contains("in a form's handler only, so a program with no form takes the Cargo path"),
    );
    let layout = format!("{HEAD}PROCEDURE DIVISION.\n    COBOL::\"LAYOUT\" ( \"Clear\" \"PNL-1\" )\n    STOP RUN.\n");
    let e = refusal(&layout);
    check(
        format!("COBOL::\"LAYOUT\" with no form: refused at its line ({} at line {}: {})", e.subject, e.line, e.message),
        e.subject == "COBOL::\"LAYOUT\""
            && e.line == line_of(&layout, "LAYOUT")
            && e.message.contains("in a form's handler only, so a program with no form takes the Cargo path"),
    );

    // `COBOL::"PARTIQL"` and its two siblings are the runner's (T48, A56): the module asks for
    // `partiql.files` and imports `pq_file`. One given fewer arguments than it takes is refused at its
    // line, naming what it takes.
    let partiql = format!(
        "{HEAD}ENVIRONMENT DIVISION.\nINPUT-OUTPUT SECTION.\nFILE-CONTROL.\n    SELECT ORDERS ASSIGN TO \"orders.dat\"\n\
         \x20       ORGANIZATION IS INDEXED ACCESS MODE IS DYNAMIC RECORD KEY IS ORD-ID.\n\
         DATA DIVISION.\nFILE SECTION.\nFD ORDERS.\n01 ORD-REC.\n    05 ORD-ID PIC 9(4).\n    05 ORD-NAME PIC X(20).\n\
         WORKING-STORAGE SECTION.\n01 WS-OUT PIC X(200).\n01 WS-ST PIC XX.\n01 WS-N PIC 9(4).\n01 WS-ID PIC 9(4) VALUE 7.\n\
         PROCEDURE DIVISION.\n    OPEN I-O ORDERS\n\
         \x20   COBOL::\"PARTIQL\" ( \"ORDERS\" \"SELECT * FROM ORDERS WHERE ORD-ID = ?\" WS-N WS-ST WS-ID )\n\
         \x20   COBOL::\"PARTIQL-FETCH\" ( \"ORDERS\" WS-OUT WS-ST )\n\
         \x20   COBOL::\"PARTIQL-ERROR\" ( \"ORDERS\" WS-OUT )\n    CLOSE ORDERS\n    STOP RUN.\n"
    );
    let pq_scan = compile_program(&common::parse(&partiql), &native()).ok().and_then(|m| cobolt_wasm_abi::scan::scan_module(&m.wasm).ok());
    check(
        "COBOL::\"PARTIQL\", \"PARTIQL-FETCH\" and \"PARTIQL-ERROR\" compile: capabilities files.indexed and partiql.files, import pq_file".into(),
        pq_scan.is_some_and(|s| {
            s.imports.iter().any(|i| i.name == "pq_file") && s.embedded_manifest().is_ok_and(|m| m.capabilities == ["files.indexed", "partiql.files"])
        }),
    );
    let short_pq = format!(
        "{HEAD}DATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-OUT PIC X(200).\n\
         PROCEDURE DIVISION.\n    COBOL::\"PARTIQL-FETCH\" ( \"ORDERS\" WS-OUT )\n    STOP RUN.\n"
    );
    let e = refusal(&short_pq);
    check(
        format!("COBOL::\"PARTIQL-FETCH\" with 2 arguments: refused at its line, naming what it takes ({} at line {}: {})", e.subject, e.line, e.message),
        e.subject == "COBOL::\"PARTIQL-FETCH\""
            && e.line == line_of(&short_pq, "PARTIQL-FETCH")
            && e.message.contains("takes the file and the data items that receive the row and the status"),
    );

    // The HTTP built-ins are the runner's (T42, A45): the module asks for `http` and imports `http_call`.
    // One given fewer arguments than it takes is refused at its line, naming what it takes.
    let http = format!(
        "{HEAD}DATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-URL PIC X(40) VALUE \"https://example.invalid/\".\n01 WS-BODY PIC X(80).\n01 WS-ST PIC 9(3).\n\
         PROCEDURE DIVISION.\n    COBOL::\"HTTP-GET\" ( WS-URL WS-BODY WS-ST )\n    STOP RUN.\n"
    );
    let http_scan = compile_program(&common::parse(&http), &native()).ok().and_then(|m| cobolt_wasm_abi::scan::scan_module(&m.wasm).ok());
    check(
        "COBOL::\"HTTP-GET\" compiles: capability http, import http_call".into(),
        http_scan.is_some_and(|s| {
            s.imports.iter().any(|i| i.name == "http_call") && s.embedded_manifest().is_ok_and(|m| m.capabilities == ["http"])
        }),
    );
    let short = format!(
        "{HEAD}DATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-BODY PIC X(80).\n\
         PROCEDURE DIVISION.\n    COBOL::\"HTTP-GET\" ( \"https://example.invalid/\" WS-BODY )\n    STOP RUN.\n"
    );
    let e = refusal(&short);
    check(
        "COBOL::\"HTTP-GET\" with two arguments: refused at its line, naming what it takes".into(),
        e.subject == "COBOL::\"HTTP-GET\""
            && e.line == line_of(&short, "HTTP-GET")
            && e.message.contains("takes the URL and the data items that receive the response and the status code"),
    );

    // The form and the application object in a program with no form: refused at the member, with
    // the reason that a form's program is served them (T33).
    let me = format!("{HEAD}DATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-T PIC X(20).\nPROCEDURE DIVISION.\n    MOVE ME::Title TO WS-T\n    STOP RUN.\n");
    let e = refusal(&me);
    check(
        "ME::Title read with no form: refused as ME::TITLE at its line, no form (M2)".into(),
        e.subject == "ME::TITLE" && e.line == line_of(&me, "ME::Title") && e.message.contains("a program with no form has no controls or application object") && e.message.contains("M2"),
    );
    let set = format!("{HEAD}PROCEDURE DIVISION.\n    MOVE \"x\" TO ME::Title\n    STOP RUN.\n");
    let e = refusal(&set);
    check("ME::Title written with no form: refused as ME::TITLE at its line, no form (M2)".into(), e.subject == "ME::TITLE" && e.line == line_of(&set, "ME::Title") && e.message.contains("M2"));
    let invoke = format!("{HEAD}PROCEDURE DIVISION.\n    INVOKE ME \"Close\"\n    STOP RUN.\n");
    let e = refusal(&invoke);
    check("INVOKE with no form: refused at its line, no form (M2)".into(), e.subject == "INVOKE" && e.line == line_of(&invoke, "INVOKE") && e.message.contains("M2"));

    // A nested program's refusal names that program.
    let nested = format!(
        "{HEAD}PROCEDURE DIVISION.\n    CALL \"INNER\"\n    STOP RUN.\n\
         IDENTIFICATION DIVISION.\nPROGRAM-ID. INNER.\nDATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-T PIC X(20).\nPROCEDURE DIVISION.\n    MOVE ME::Title TO WS-T\n    GOBACK.\nEND PROGRAM INNER.\nEND PROGRAM T16G.\n"
    );
    let e = refusal(&nested);
    check("a refusal in the nested program INNER names INNER".into(), e.program == "INNER" && e.line == line_of(&nested, "ME::Title"));

    // A file dialog waits while the operator chooses, which a desktop module does in a form's
    // handler only (T32): outside one it is refused at its line, naming the built-in.
    let dialog = format!(
        "{HEAD}DATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-PATH PIC X(80).\nPROCEDURE DIVISION.\n    COBOL::\"OPEN-FILE-DIALOG\" ( \"Open\" WS-PATH )\n    STOP RUN.\n"
    );
    let e = refusal(&dialog);
    check(
        "COBOL::\"OPEN-FILE-DIALOG\" outside a form's handler: refused at its line, naming it".into(),
        e.subject == "COBOL::\"OPEN-FILE-DIALOG\"" && e.line == line_of(&dialog, "OPEN-FILE-DIALOG") && e.message.contains("form's handler"),
    );
    let browser = compile_program(&common::parse(&dialog), &Options::default()).err().map(|e| e.message).unwrap_or_default();
    check("the same dialog in a browser module keeps the browser's refusal".into(), browser.contains("not available in a browser module"));

    // In a form's handler the dialog compiles; the page's own verbs do not, since a desktop form has no
    // message box (T6) and its windows are `ME`'s: each is refused at its line, naming it (T32).
    let handler = |body: &str| {
        format!(
            "IDENTIFICATION DIVISION.\nPROGRAM-ID. MAIN-FORM.\nDATA DIVISION.\nWORKING-STORAGE SECTION.\n\
             01 COBOL-QUIT PIC 9 VALUE 0.\n01 COBOL-EVENT-ID PIC X(64) VALUE SPACES.\n\
             01 COBOL-CONTROL-ID PIC X(64) VALUE SPACES.\n01 FORM-NAME PIC X(64) VALUE 'MAIN-FORM'.\n\
             PROCEDURE DIVISION.\nCOBOL-MAIN.\n    COBOL::\"INIT-FORM\" ( FORM-NAME )\n    PERFORM COBOL-EVENT-LOOP\n    STOP RUN.\n\
             COBOL-EVENT-LOOP.\n    PERFORM UNTIL COBOL-QUIT = 1\n        COBOL::\"WAIT-EVENT\" ( COBOL-EVENT-ID COBOL-CONTROL-ID )\n\
             \x20       EVALUATE COBOL-CONTROL-ID\n            WHEN \"BTN-1\"\n                CALL \"BTN-1--ONCLICK\"\n        END-EVALUATE\n    END-PERFORM.\n\
             IDENTIFICATION DIVISION.\nPROGRAM-ID. BTN-1--ONCLICK IS COMMON PROGRAM.\nDATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-PATH PIC X(80).\n\
             PROCEDURE DIVISION.\n{body}    GOBACK.\nEND PROGRAM BTN-1--ONCLICK.\nEND PROGRAM MAIN-FORM.\n"
        )
    };
    let in_form = |src: &str| {
        let program = common::parse(src);
        let spec = FormSpec {
            file: None,
            name: "MAIN-FORM".into(),
            main: true,
            instances: 1,
            program: &program,
            // The IndexedFile control is served (T39c); only its PartiQL members are refused.
            controls: vec![("BTN-1".into(), "Button".into()), ("IXF-1".into(), "IndexedFile".into()), ("AGT-1".into(), "AgentObject".into())],
            bindings: vec![("BTN-1".into(), "onClick".into())],
            layers: vec![],
            lines: vec![],
        };
        compile_project(&[spec], &native())
    };
    let opened = handler("    COBOL::\"OPEN-FILE-DIALOG\" ( \"Open\" WS-PATH )\n");
    check("COBOL::\"OPEN-FILE-DIALOG\" in a form's handler compiles into a desktop module".into(), in_form(&opened).is_ok());
    let page_verbs: Vec<&str> = APP_VERBS.iter().copied().filter(|v| !MOBILE_VERBS.contains(v)).collect();
    let mut refused = 0;
    for verb in &page_verbs {
        let src = handler(&format!("    COBOL::\"{verb}\" ( \"x\" )\n"));
        let e = in_form(&src).err().unwrap_or_else(|| GenError::new(0, "compiled"));
        // The verb in quotes: `WAIT` alone is also in the loop's `"WAIT-EVENT"`.
        if e.subject == format!("COBOL::\"{verb}\"") && e.line == line_of(&src, &format!("\"{verb}\"")) && e.message.contains("web page's application object") {
            refused += 1;
        }
    }
    check(format!("the page's {} own verbs (COBOL::\"MESSAGEBOX\" …) in a form's handler: {refused} refused at their line, naming each", page_verbs.len()), refused == page_verbs.len());

    // The IndexedFile control (T39c, T48): a form holding one compiles, and so do the members every
    // control has and its PartiQL members, which the runner runs (A55); the module requires `partiql`,
    // since the control hears `_START` as the form starts (its AutoOpen), and a form with no IndexedFile
    // does not. Its binding members, the ones naming a data item, and a statement on a control whose
    // design names one are refused at their line, naming the member.
    let form_of = |src: &str, controls: &[(&str, &str)], opts: &Options| {
        let program = common::parse(src);
        let spec = FormSpec {
            file: None,
            name: "MAIN-FORM".into(),
            main: true,
            instances: 1,
            program: &program,
            controls: controls.iter().map(|(n, k)| (n.to_string(), k.to_string())).collect(),
            bindings: vec![("BTN-1".into(), "onClick".into())],
            layers: vec![],
            lines: vec![],
        };
        compile_project(&[spec], opts)
    };
    let pcaps = |r: &Result<cobolt_wasm::Compiled, GenError>| -> Vec<String> {
        r.as_ref()
            .ok()
            .and_then(|c| cobolt_wasm_abi::scan::scan_module(&c.wasm).ok())
            .and_then(|scan| scan.embedded_manifest().ok())
            .map(|m| m.capabilities)
            .unwrap_or_default()
    };
    let plain_members = handler("    MOVE IXF-1::OpenMode TO WS-PATH\n    MOVE IXF-1::IsBusy() TO WS-PATH\n    MOVE \"I-O\" TO IXF-1::OpenMode\n");
    let plain = in_form(&plain_members);
    check(
        format!("a form with an IndexedFile control compiles, reading and writing its OpenMode and asking IsBusy(), requiring {:?}", pcaps(&plain)),
        plain.is_ok() && pcaps(&plain).iter().any(|c| c == "partiql"),
    );
    let bare = form_of(&handler("    MOVE \"x\" TO WS-PATH\n"), &[("BTN-1", "Button")], &native());
    check(format!("a form with no IndexedFile requires {:?}, not partiql", pcaps(&bare)), bare.is_ok() && !pcaps(&bare).iter().any(|c| c == "partiql"));

    // An animation sequence and a layout script in a form's handler (T49, A57): each compiles and the
    // module requires its capability; one given a single argument is refused at its line.
    let button = [("BTN-1", "Button")];
    let seq = form_of(&handler("    COBOL::\"ANIMATIONSEQUENCE\" ( \"Create\" \"INTRO\" \"HIDE BTN-1 AFTER 100\" )\n    COBOL::\"ANIMATIONSEQUENCE\" ( \"Status\" \"INTRO\" WS-PATH )\n"), &button, &native());
    check(format!("COBOL::\"ANIMATIONSEQUENCE\" in a form's handler compiles, requiring {:?}", pcaps(&seq)), seq.is_ok() && pcaps(&seq).iter().any(|c| c == "sequences"));
    let lay = form_of(&handler("    COBOL::\"LAYOUT\" ( \"Apply\" \"BTN-1\" \"GAP 6\" )\n"), &button, &native());
    check(format!("COBOL::\"LAYOUT\" in a form's handler compiles, requiring {:?}", pcaps(&lay)), lay.is_ok() && pcaps(&lay).iter().any(|c| c == "layouts"));
    // A Viewer (T50, A58): its documents, conversation and verbs are the runner's, so a desktop module
    // with one requires `viewer`; the same form for a browser requires nothing.
    let viewer = [("BTN-1", "Button"), ("VWR-1", "Viewer")];
    let wrote = handler("    MOVE \"notes.txt\" TO VWR-1::Source\n");
    let desk = form_of(&wrote, &viewer, &native());
    check(format!("a desktop form with a Viewer compiles, requiring {:?}", pcaps(&desk)), desk.is_ok() && pcaps(&desk).iter().any(|c| c == "viewer"));
    let page = form_of(&wrote, &viewer, &Options::default());
    check(format!("the same form for a browser requires {:?}", pcaps(&page)), page.is_ok() && pcaps(&page).is_empty());
    // A call to a backend (T51): the runner has no connection to one, so a desktop module that made
    // the call would be refused when it starts. The generator refuses it at its line, naming it, and
    // the Build takes the Cargo path; the same handler for a browser compiles and imports `pr.remote`.
    let remote = handler("    CALL \"GET-X\" WITH WEBSOCKET LINKAGE USING WS-PATH\n");
    let e = form_of(&remote, &button, &native()).err().unwrap_or_else(|| GenError::new(0, "compiled"));
    check(
        format!("CALL … WITH WEBSOCKET LINKAGE in a desktop form's handler: refused at line {} as {:?}, with the remote family's reason", e.line, e.subject),
        e.subject == "CALL … WITH WEBSOCKET LINKAGE" && e.line == line_of(&remote, "WEBSOCKET LINKAGE") && e.message.contains("remote calls") && e.message.contains("WebAssembly path"),
    );
    let page_call = form_of(&remote, &button, &Options::default());
    let imports_remote = page_call
        .as_ref()
        .ok()
        .and_then(|c| cobolt_wasm_abi::scan::scan_module(&c.wasm).ok())
        .is_some_and(|scan| scan.imports.iter().any(|i| i.module == "pr" && i.name == "remote"));
    check("the same call in a browser module compiles and imports pr.remote".into(), page_call.is_ok() && imports_remote);
    let mut short_calls = 0;
    for name in ["ANIMATIONSEQUENCE", "LAYOUT"] {
        let src = handler(&format!("    COBOL::\"{name}\" ( \"Clear\" )\n"));
        let e = form_of(&src, &button, &native()).err().unwrap_or_else(|| GenError::new(0, "compiled"));
        if e.subject == format!("COBOL::\"{name}\"") && e.line == line_of(&src, &format!("\"{name}\"")) && e.message.contains("takes at least 2 arguments") {
            short_calls += 1;
        } else {
            println!("    {name} with one argument: {} at line {}: {}", e.subject, e.line, e.message);
        }
    }
    check(format!("COBOL::\"ANIMATIONSEQUENCE\" and \"LAYOUT\" with one argument: {short_calls} of 2 refused at their line, naming what they take"), short_calls == 2);
    let members = in_form(&handler(
        "    MOVE IXF-1::Execute( \"SELECT A FROM T WHERE A = ? AND B = ?\" WS-PATH 7 ) TO WS-PATH\n\
         \x20   MOVE IXF-1::ExecuteTransaction( \"DELETE FROM T WHERE A = ?\" BTN-1::Caption ) TO WS-PATH\n\
         \x20   MOVE IXF-1::Fetch() TO WS-PATH\n    MOVE IXF-1::Get( \"A\" ) TO WS-PATH\n    MOVE IXF-1::Get( 2 ) TO WS-PATH\n\
         \x20   MOVE IXF-1::ColumnNames() TO WS-PATH\n    MOVE IXF-1::ColumnCount() TO WS-PATH\n\
         \x20   MOVE IXF-1::StatusCode TO WS-PATH\n    MOVE IXF-1::ResultCount TO WS-PATH\n    MOVE IXF-1::LastError TO WS-PATH\n",
    ));
    if let Err(e) = &members {
        println!("    IndexedFile members: {} at line {}: {}", e.subject, e.line, e.message);
    }
    check(
        format!(
            "the IndexedFile's PartiQL members (Execute, ExecuteTransaction, Fetch, Get by name and place, ColumnNames, ColumnCount, StatusCode, ResultCount, LastError) compile, requiring {:?}",
            pcaps(&members)
        ),
        members.is_ok() && pcaps(&members).iter().any(|c| c == "partiql"),
    );
    let mut partiql = 0;
    let partiql_cases = [
        ("    MOVE \"SELECT A FROM T\" TO IXF-1::BindingQuery\n", "IXF-1::BINDINGQUERY", "binding"),
        ("    MOVE IXF-1::RefreshBinding() TO WS-PATH\n", "IXF-1::REFRESHBINDING", "binding"),
        ("    MOVE \"WS-PATH\" TO IXF-1::StatusDataItem\n", "IXF-1::STATUSDATAITEM", "StatusDataItem"),
        ("    MOVE IXF-1::CurrentRecordDataItem TO WS-PATH\n", "IXF-1::CURRENTRECORDDATAITEM", "CurrentRecordDataItem"),
        ("    MOVE IXF-1::SetProperty( \"StatusDataItem\" \"WS-PATH\" ) TO WS-PATH\n", "IXF-1::SETPROPERTY", "StatusDataItem"),
    ];
    for (body, subject, why) in partiql_cases {
        let src = handler(body);
        let e = in_form(&src).err().unwrap_or_else(|| GenError::new(0, "compiled"));
        if e.subject.eq_ignore_ascii_case(subject) && e.line == line_of(&src, "IXF-1::") && e.message.contains(why) && e.message.contains("M6") {
            partiql += 1;
        } else {
            println!("    IndexedFile case {body:?}: {} at line {}: {}", e.subject, e.line, e.message);
        }
    }
    check(
        format!("the IndexedFile's binding members and the ones naming a data item (BindingQuery, RefreshBinding, StatusDataItem, CurrentRecordDataItem, SetProperty): {partiql} of {} refused at their line, naming each", partiql_cases.len()),
        partiql == partiql_cases.len(),
    );
    // A control whose design names a data item (the Build says which, `Options::partiql_items`): a
    // statement on it is refused, reading its properties is not.
    let items = Options { native: true, partiql_items: vec!["main-form/ixf-1".into()], ..Options::default() };
    let three = [("BTN-1", "Button"), ("IXF-1", "IndexedFile"), ("AGT-1", "AgentObject")];
    let (mut writers, mut readers) = (0, 0);
    for call in ["Execute( \"SELECT A FROM T\" )", "ExecuteTransaction( \"SELECT A FROM T\" )", "Fetch()"] {
        let src = handler(&format!("    MOVE IXF-1::{call} TO WS-PATH\n"));
        let e = form_of(&src, &three, &items).err().unwrap_or_else(|| GenError::new(0, "compiled"));
        if e.subject.to_ascii_uppercase().starts_with("IXF-1::") && e.line == line_of(&src, "IXF-1::") && e.message.contains("StatusDataItem") {
            writers += 1;
        } else {
            println!("    a statement on a control naming a data item {call:?}: {} at line {}: {}", e.subject, e.line, e.message);
        }
    }
    for call in ["StatusCode", "Get( 1 )", "ColumnCount()"] {
        if form_of(&handler(&format!("    MOVE IXF-1::{call} TO WS-PATH\n")), &three, &items).is_ok() {
            readers += 1;
        }
    }
    check(
        format!("an IndexedFile whose design names a data item: Execute, ExecuteTransaction, Fetch {writers} of 3 refused at their line; StatusCode, Get, ColumnCount {readers} of 3 compile"),
        writers == 3 && readers == 3,
    );

    // The AgentObject (T47c): its Ask and declared tools compile; a member that names one of the program's
    // data items is refused at its line, naming it.
    let asked = handler(
        "    MOVE AGT-1::AddTool( \"get_rate\" \"A rate\" \"currency:string\" ) TO WS-PATH\n    MOVE AGT-1::Ask( \"What is the rate?\" ) TO WS-PATH\n    MOVE AGT-1::SetToolResult( \"call_1\" \"1.08\" ) TO WS-PATH\n    MOVE AGT-1::LastReply TO WS-PATH\n",
    );
    check("a form with an AgentObject compiles, with AddTool, Ask, SetToolResult and LastReply".into(), in_form(&asked).is_ok());
    let mut agent = 0;
    let agent_cases = [
        ("    MOVE \"WS-PATH\" TO AGT-1::ResponseDataItem\n", "ResponseDataItem"),
        ("    MOVE AGT-1::SetProperty( \"LastReply\" \"x\" ) TO WS-PATH\n", "ResponseDataItem"),
        ("    MOVE AGT-1::AllowFile( WS-PATH \"orders.cidx\" ) TO WS-PATH\n", "names its file in a data item"),
    ];
    for (body, why) in agent_cases {
        let src = handler(body);
        let e = in_form(&src).err().unwrap_or_else(|| GenError::new(0, "compiled"));
        if e.subject.to_ascii_uppercase().starts_with("AGT-1::") && e.line == line_of(&src, "AGT-1::") && e.message.contains(why) && e.message.contains("M6") {
            agent += 1;
        } else {
            println!("    AgentObject case {body:?}: {} at line {}: {}", e.subject, e.line, e.message);
        }
    }
    check(
        format!("the AgentObject's members naming a data item (ResponseDataItem, SetProperty, AllowFile's file name): {agent} of {} refused at their line, naming each", agent_cases.len()),
        agent == agent_cases.len(),
    );

    // Its file tools (T47c, A51): an AllowFile naming an INDEXED file of the form by a literal, with or
    // without its definition, DenyFile, RegisterFile and UnregisterFile compile, and the module requires
    // `agent.files`, which a module without them does not; an AllowFile naming a file that is not
    // INDEXED is refused at its line, naming it.
    let caps = |r: &Result<cobolt_wasm::Compiled, GenError>| -> Vec<String> {
        r.as_ref()
            .ok()
            .and_then(|c| cobolt_wasm_abi::scan::scan_module(&c.wasm).ok())
            .and_then(|scan| scan.embedded_manifest().ok())
            .map(|m| m.capabilities)
            .unwrap_or_default()
    };
    let with_files = |body: &str| {
        handler(body).replacen(
            "PROGRAM-ID. MAIN-FORM.\nDATA DIVISION.\n",
            "PROGRAM-ID. MAIN-FORM.\nENVIRONMENT DIVISION.\nINPUT-OUTPUT SECTION.\nFILE-CONTROL.\n\
             \x20   SELECT ORDERS ASSIGN TO \"orders.dat\" ORGANIZATION IS INDEXED ACCESS IS DYNAMIC RECORD KEY IS ORD-ID.\n\
             \x20   SELECT NOTES ASSIGN TO \"notes.txt\" ORGANIZATION IS LINE SEQUENTIAL.\n\
             DATA DIVISION.\nFILE SECTION.\nFD ORDERS.\n01 ORD-REC.\n   05 ORD-ID PIC 9(6).\n   05 ORD-CUSTOMER PIC X(30).\n\
             FD NOTES.\n01 NOTE-LINE PIC X(80).\n",
            1,
        )
    };
    let tools = with_files(
        "    MOVE AGT-1::AllowFile( \"ORDERS\" \"orders.cidx\" ) TO WS-PATH\n    MOVE AGT-1::AllowFile( \"ORDERS\" ) TO WS-PATH\n\
         \x20   MOVE AGT-1::RegisterFile( \"data/x.dat\" \"x.cidx\" \"X\" ) TO WS-PATH\n    MOVE AGT-1::UnregisterFile( \"X\" ) TO WS-PATH\n\
         \x20   AGT-1::DenyFile( \"ORDERS\" )\n",
    );
    let compiled = in_form(&tools);
    if let Err(e) = &compiled {
        println!("    file tools: {} at line {}: {}", e.subject, e.line, e.message);
    }
    let needs = caps(&compiled);
    check(
        format!("a form whose AgentObject uses AllowFile (an INDEXED file, with and without its definition), RegisterFile, UnregisterFile and DenyFile compiles, requiring {needs:?}"),
        compiled.is_ok() && needs.iter().any(|c| c == "agent") && needs.iter().any(|c| c == "agent.files"),
    );
    let plain_agent = caps(&in_form(&asked));
    check(
        format!("a form whose AgentObject uses none of them requires {plain_agent:?}, not agent.files or agent.kb"),
        plain_agent.iter().any(|c| c == "agent") && !plain_agent.iter().any(|c| c == "agent.files" || c == "agent.kb"),
    );
    // Its Knowledge Base tools (T47c, A52): AllowKnowledgeBase, with and without a collection and with the
    // KnowledgeBase named in a data item, and DenyKnowledgeBase compile, and the module requires `agent.kb`.
    let kb = in_form(&handler(
        "    MOVE AGT-1::AllowKnowledgeBase( \"KB-1\" \"docs\" ) TO WS-PATH\n    MOVE AGT-1::AllowKnowledgeBase( \"KB-1\" ) TO WS-PATH\n\
         \x20   MOVE AGT-1::AllowKnowledgeBase( WS-PATH ) TO WS-PATH\n    AGT-1::DenyKnowledgeBase( \"KB-1\" )\n",
    ));
    if let Err(e) = &kb {
        println!("    Knowledge Base tools: {} at line {}: {}", e.subject, e.line, e.message);
    }
    let kb_needs = caps(&kb);
    check(
        format!("a form whose AgentObject uses AllowKnowledgeBase (a literal, no collection, a data item) and DenyKnowledgeBase compiles, requiring {kb_needs:?}"),
        kb.is_ok() && kb_needs.iter().any(|c| c == "agent") && kb_needs.iter().any(|c| c == "agent.kb") && !kb_needs.iter().any(|c| c == "agent.files"),
    );
    // The model list, its keys and the providers (T48, A53): the twelve built-ins compile in a form's
    // handler and the module requires `models`, which a module without them does not; a call with fewer
    // arguments than the interpreter runs it with, and one in a program with no form, are refused at
    // their line.
    let models = in_form(&handler(
        "    COBOL::\"MODEL-SET\" ( \"e\" \"Ollama\" \"http://127.0.0.1:1/v1\" \"m\" WS-PATH )\n    COBOL::\"MODEL-COUNT\" ( WS-PATH )\n\
         \x20   COBOL::\"MODEL-GET\" ( 1 WS-PATH WS-PATH WS-PATH WS-PATH )\n    COBOL::\"MODEL-REMOVE\" ( \"e\" WS-PATH )\n\
         \x20   COBOL::\"KEY-SET\" ( \"e\" WS-PATH WS-PATH )\n    COBOL::\"KEY-IS-SET\" ( \"e\" WS-PATH )\n    COBOL::\"KEY-REMOVE\" ( \"e\" )\n\
         \x20   COBOL::\"PROVIDER-COUNT\" ( WS-PATH )\n    COBOL::\"PROVIDER-GET\" ( 2 WS-PATH WS-PATH WS-PATH WS-PATH )\n\
         \x20   COBOL::\"MODEL-LIST\" ( \"Ollama\" \"http://127.0.0.1:1\" \" \" WS-PATH WS-PATH WS-PATH )\n    COBOL::\"MODEL-LIST-GET\" ( 1 WS-PATH )\n\
         \x20   COBOL::\"MODEL-TEST\" ( \"Ollama\" \"http://127.0.0.1:1\" \"m\" \" \" WS-PATH )\n",
    ));
    if let Err(e) = &models {
        println!("    model list: {} at line {}: {}", e.subject, e.line, e.message);
    }
    let model_needs = caps(&models);
    check(
        format!("a form's handler calling the 12 built-ins of the model list, its keys and the providers compiles, requiring {model_needs:?}"),
        models.is_ok() && model_needs.iter().any(|c| c == "models"),
    );
    check(format!("a form calling none of them requires {plain_agent:?}, not models"), !plain_agent.iter().any(|c| c == "models"));
    let short = handler("    COBOL::\"MODEL-SET\" ( \"e\" \"Ollama\" \"u\" )\n");
    let e = in_form(&short).err().unwrap_or_else(|| GenError::new(0, "compiled"));
    check(
        format!("COBOL::\"MODEL-SET\" with 3 arguments: refused at its line ({} at line {})", e.subject, e.line),
        e.subject == "COBOL::\"MODEL-SET\"" && e.line == line_of(&short, "MODEL-SET") && e.message.contains("at least 4 arguments"),
    );
    let console = format!("{HEAD}DATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-N PIC 9(2).\nPROCEDURE DIVISION.\n    COBOL::\"MODEL-COUNT\" ( WS-N )\n    STOP RUN.\n");
    let e = refusal(&console);
    check(
        format!("COBOL::\"MODEL-COUNT\" in a program with no form: refused at its line ({} at line {})", e.subject, e.line),
        e.subject == "COBOL::\"MODEL-COUNT\"" && e.line == line_of(&console, "MODEL-COUNT") && e.message.contains("form's handler only"),
    );
    // The MCP search (T48, A54): in a form's handler it compiles and the module requires `mcp.search`,
    // which a module without it does not; with fewer than three arguments, and in a program with no form,
    // it is refused at its line.
    let search = in_form(&handler("    COBOL::\"MCP-SEARCH\" ( \"search_orders\" \"{}\" WS-PATH )\n"));
    if let Err(e) = &search {
        println!("    MCP search: {} at line {}: {}", e.subject, e.line, e.message);
    }
    let search_needs = caps(&search);
    check(
        format!("a form's handler calling COBOL::\"MCP-SEARCH\" compiles, requiring {search_needs:?}"),
        search.is_ok() && search_needs.iter().any(|c| c == "mcp.search") && !search_needs.iter().any(|c| c == "models"),
    );
    check(
        format!("a form not calling it requires {plain_agent:?} and {model_needs:?}, not mcp.search"),
        !plain_agent.iter().chain(model_needs.iter()).any(|c| c == "mcp.search"),
    );
    let short = handler("    COBOL::\"MCP-SEARCH\" ( \"search_orders\" \"{}\" )\n");
    let e = in_form(&short).err().unwrap_or_else(|| GenError::new(0, "compiled"));
    check(
        format!("COBOL::\"MCP-SEARCH\" with 2 arguments: refused at its line ({} at line {})", e.subject, e.line),
        e.subject == "COBOL::\"MCP-SEARCH\"" && e.line == line_of(&short, "MCP-SEARCH") && e.message.contains("at least 3 arguments"),
    );
    let mcp = format!(
        "{HEAD}DATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-OUT PIC X(200).\n\
         PROCEDURE DIVISION.\n    COBOL::\"MCP-SEARCH\" ( \"search_orders\" \"{{}}\" WS-OUT )\n    STOP RUN.\n"
    );
    let e = refusal(&mcp);
    check(
        format!("COBOL::\"MCP-SEARCH\" in a program with no form: refused at its line ({} at line {}: {})", e.subject, e.line, e.message),
        e.subject == "COBOL::\"MCP-SEARCH\"" && e.line == line_of(&mcp, "MCP-SEARCH") && e.message.contains("form's handler only"),
    );
    let notes = with_files("    MOVE AGT-1::AllowFile( \"NOTES\" ) TO WS-PATH\n");
    let e = in_form(&notes).err().unwrap_or_else(|| GenError::new(0, "compiled"));
    check(
        format!("AllowFile naming a LINE SEQUENTIAL file: refused at its line, naming it ({} at line {})", e.subject, e.line),
        e.subject.to_ascii_uppercase() == "AGT-1::ALLOWFILE" && e.line == line_of(&notes, "AGT-1::") && e.message.contains("not INDEXED") && e.message.contains("M6"),
    );

    // What the runner serves still compiles.
    let plain = format!("{HEAD}DATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-N PIC 9(4) VALUE 1.\nPROCEDURE DIVISION.\n    ADD 41 TO WS-N\n    DISPLAY \"N=\" WS-N\n    STOP RUN.\n");
    check("a console program compiles into a desktop module".into(), compile_program(&common::parse(&plain), &native()).is_ok());

    let took = t.elapsed().as_secs_f64() * 1000.0;
    println!("== native_desktop_refusals (DESKTOP-WASM-001 T16, T32, R13) ==");
    println!("programs compiled: {} (23 as desktop modules refused or accepted, {} desktop form modules, 2 browser modules, 1 plain console program) in {took:.1} ms", 26 + 14 + page_verbs.len(), 14 + page_verbs.len());
    let passed = checks.iter().filter(|(_, ok)| *ok).count();
    for (what, ok) in &checks {
        println!("  {} {what}", if *ok { "pass" } else { "FAIL" });
    }
    println!("result: {passed} of {} checks passed", checks.len());
    let failed: Vec<&String> = checks.iter().filter(|(_, ok)| !*ok).map(|(w, _)| w).collect();
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// A national or UTF-8 item is bytes in a module (WASM-PARITY 17), so a desktop module would display,
/// move and compare it otherwise than the interpreter: it is refused at its declaration, naming it
/// and its program, and the Build takes the Cargo path until T44. A browser module is unchanged.
#[test]
fn national_and_utf8_data_compute_in_the_module_or_take_the_cargo_path() {
    let t = Instant::now();
    let mut checks: Vec<(String, bool)> = Vec::new();
    let mut check = |what: String, ok: bool| checks.push((what, ok));
    // Moved, shown, compared, initialised and measured: computed in the module (T44).
    let program = |ws: &str, n: &str| {
        format!(
            "{HEAD}DATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-X PIC X(8).\n01 WS-L PIC 9(4).\n{ws}PROCEDURE DIVISION.\n    MOVE \"Ação\" TO WS-X {n}\n    DISPLAY {n} WS-X\n    IF {n} = \"Ação\" OR {n} = SPACE DISPLAY \"same\" END-IF\n    INITIALIZE {n}\n    MOVE FUNCTION LENGTH({n}) TO WS-L\n    MOVE {n} TO WS-X\n    STOP RUN.\n"
        )
    };
    let kept = [
        ("01 WS-N PIC N(6).\n", "WS-N", "PIC N"),
        ("01 WS-U PIC U(3).\n", "WS-U", "PIC U"),
        ("01 WS-B PIC U BYTE-LENGTH 5.\n", "WS-B", "PIC U BYTE-LENGTH"),
        ("01 WS-G.\n   05 WS-GX PIC X(2).\n   05 WS-GN PIC N(2) USAGE NATIONAL.\n", "WS-GN", "a national field in a group"),
    ];
    for (ws, n, what) in kept {
        let src = program(ws, n);
        let r = compile_program(&common::parse(&src), &native());
        check(format!("{what}: MOVE, DISPLAY, IF, INITIALIZE and LENGTH of {n} compile into a desktop module"), r.is_ok());
    }
    // Any other use takes the Cargo path, naming the item and the statement's line.
    let ws = "01 WS-N PIC N(6).\n01 WS-9 PIC 9(4).\n01 WS-C PIC 9(4).\n01 WS-D PIC 9(3)V9.\n01 WS-K PIC N(2).\n   88 K-OK VALUE N\"ok\".\n01 WS-G.\n   05 WS-GN PIC N(2).\n";
    let uses = [
        ("    DISPLAY WS-N(1:2)\n", "WS-N(1:2)", "a reference modification", "WS-N"),
        ("    STRING WS-N(1:2) DELIMITED BY SIZE INTO WS-X\n", "STRING", "a reference-modified STRING sender", "WS-N"),
        ("    UNSTRING WS-N(2:3) DELIMITED BY \"a\" INTO WS-X\n", "UNSTRING", "a reference-modified UNSTRING source", "WS-N"),
        ("    INSPECT WS-G TALLYING WS-C FOR ALL \"a\"\n", "INSPECT", "INSPECT over a group that holds a national item", "WS-G"),
        ("    MOVE FUNCTION ABS(WS-N) TO WS-9\n", "ABS", "a function that reads a number", "WS-N"),
        ("    MOVE FUNCTION UPPER-CASE(WS-N(1:2)) TO WS-X\n", "UPPER-CASE", "a reference-modified function argument", "WS-N"),
        ("    IF WS-N = WS-D DISPLAY \"d\" END-IF\n", "= WS-D", "a comparison with a decimal item", "WS-N"),
        ("    IF WS-N = 1.5 DISPLAY \"d\" END-IF\n", "1.5", "a comparison with a decimal literal", "WS-N"),
        ("    IF WS-N = -5 DISPLAY \"d\" END-IF\n", "-5", "a comparison with a negative literal", "WS-N"),
        ("    ACCEPT WS-N FROM DATE\n", "DATE", "ACCEPT FROM DATE", "WS-N"),
    ];
    for (stmt, needle, what, item) in uses {
        let src = format!("{HEAD}DATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-X PIC X(8).\n{ws}PROCEDURE DIVISION.\n{stmt}    STOP RUN.\n");
        let line = line_of(&src, needle);
        let e = refusal(&src);
        check(
            format!("{what}: \"{item}\" refused at line {line}, unit T16G, the Cargo path, M6"),
            e.subject == item && e.line == line && e.program == "T16G" && e.message.contains("Cargo path") && e.message.contains("M6"),
        );
    }
    // A function that reads its argument's text takes national and UTF-8 data (T50a1); a browser
    // module refuses the national functions, as it always has.
    let served = [
        ("    MOVE 5 TO WS-N\n    MOVE 0012 TO WS-N\n    MOVE 2.50 TO WS-N\n    MOVE WS-9 TO WS-N\n    MOVE WS-D TO WS-N\n", "a number moved into it (T50a3a)"),
        ("    MOVE WS-N TO WS-9\n    MOVE WS-N TO WS-D\n", "it moved into a number (T50a3a)"),
        ("    IF WS-N = ZERO DISPLAY \"z\" END-IF\n    IF WS-N > 42 DISPLAY \"g\" END-IF\n    IF WS-N = WS-9 DISPLAY \"n\" END-IF\n", "a comparison with ZERO, an integer literal and an integer item (T50a3a)"),
        ("    IF WS-N IS NUMERIC DISPLAY \"n\" END-IF\n    IF WS-N IS NOT ALPHABETIC-LOWER DISPLAY \"l\" END-IF\n", "class tests (T50a3a)"),
        ("    IF K-OK DISPLAY \"ok\" END-IF\n    SET K-OK TO TRUE\n", "a condition-name over it, SET TO TRUE (T50a3a)"),
        ("    ACCEPT WS-N\n    ACCEPT WS-N FROM ENVIRONMENT \"PRC_X\"\n    ACCEPT WS-9 FROM ARGUMENT-NUMBER\n    ACCEPT WS-N FROM COMMAND-LINE\n", "ACCEPT from the console, the environment and the arguments (T50a3a)"),
        ("    MOVE FUNCTION UPPER-CASE(WS-N) TO WS-X\n", "UPPER-CASE"),
        ("    MOVE FUNCTION ULENGTH(WS-N) TO WS-9\n", "ULENGTH"),
        ("    MOVE FUNCTION UPOS(WS-N, 2) TO WS-9\n", "UPOS"),
        ("    MOVE FUNCTION USUBSTR(WS-N, 1, 2) TO WS-X\n", "USUBSTR"),
        ("    MOVE FUNCTION DISPLAY-OF(WS-N, 1252) TO WS-X\n", "DISPLAY-OF"),
        ("    MOVE FUNCTION NATIONAL-OF(WS-X, \"ISO-8859-1\") TO WS-N\n", "NATIONAL-OF"),
        ("    MOVE FUNCTION TRIM(WS-N) TO WS-X\n    MOVE FUNCTION REVERSE(WS-N) TO WS-X\n    MOVE FUNCTION NUMVAL(WS-N) TO WS-9\n", "TRIM, REVERSE and NUMVAL"),
        ("    STRING WS-X DELIMITED BY SIZE WS-N DELIMITED BY SPACE INTO WS-N WITH POINTER WS-9\n", "STRING by character"),
        ("    UNSTRING WS-N DELIMITED BY ALL SPACE INTO WS-X WS-N COUNT IN WS-9 TALLYING IN WS-C\n", "UNSTRING by character"),
        ("    INSPECT WS-N(2:3) TALLYING WS-C FOR ALL \"a\" REPLACING FIRST \"b\" BY \"c\"\n    INSPECT WS-N CONVERTING \"ab\" TO \"AB\"\n", "INSPECT by character"),
    ];
    for (stmt, what) in served {
        let src = format!("{HEAD}DATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-X PIC X(8).\n{ws}PROCEDURE DIVISION.\n{stmt}    STOP RUN.\n");
        check(format!("{what} of WS-N compiles into a desktop module (T50a1, T50a2)"), compile_program(&common::parse(&src), &native()).is_ok());
    }
    // T50a3b: national and UTF-8 items as CALL parameters, SQL host variables; what stays refused.
    let call = |ws: &str, lk: &str, stmt: &str| {
        format!(
            "{HEAD}DATA DIVISION.\nWORKING-STORAGE SECTION.\n{ws}PROCEDURE DIVISION.\n{stmt}    STOP RUN.\n\
IDENTIFICATION DIVISION.\nPROGRAM-ID. INNER.\nDATA DIVISION.\nLINKAGE SECTION.\n{lk}PROCEDURE DIVISION USING LK-A.\n    EXIT PROGRAM.\nEND PROGRAM INNER.\nEND PROGRAM T16G.\n"
        )
    };
    let call_served = [
        ("01 WS-N PIC N(6).\n", "01 LK-A PIC N(6).\n", "    CALL \"INNER\" USING WS-N\n", "a national item BY REFERENCE to a parameter declared alike"),
        ("01 WS-N PIC N(6).\n", "01 LK-A PIC N(6).\n", "    CALL \"INNER\" USING BY CONTENT WS-N\n", "a national item BY CONTENT"),
        ("01 WS-U PIC U(6).\n", "01 LK-A PIC U(6).\n", "    CALL \"INNER\" USING BY VALUE WS-U\n", "a UTF-8 item BY VALUE"),
        ("01 WS-U PIC U(6).\n", "01 LK-A PIC U(6).\n", "    CALL \"INNER\" USING BY CONTENT U\"abc\"\n", "an ASCII UTF-8 literal BY CONTENT"),
    ];
    for (ws, lk, stmt, what) in call_served {
        check(format!("{what}: compiles into a desktop module (T50a3b)"), compile_program(&common::parse(&call(ws, lk, stmt)), &native()).is_ok());
    }
    let call_refused = [
        ("01 WS-N PIC N(4).\n", "01 LK-A PIC N(6).\n", "    CALL \"INNER\" USING WS-N\n", "WS-N", "a national item BY REFERENCE to a parameter of another size"),
        ("01 WS-X PIC X(4).\n", "01 LK-A PIC N(6).\n", "    CALL \"INNER\" USING BY CONTENT WS-X\n", "WS-X", "an alphanumeric item BY CONTENT to a national parameter (the interpreter aliases it with its own class)"),
        ("01 WS-N PIC N(6).\n", "01 LK-A PIC U(6).\n", "    CALL \"INNER\" USING BY CONTENT U\"é\"\n", "", "a non-ASCII UTF-8 literal BY CONTENT (the interpreter pads it by bytes)"),
        ("01 WS-G.\n   05 WS-GN PIC N(2).\n", "01 LK-A.\n   05 LK-AN PIC N(2).\n", "    CALL \"INNER\" USING WS-G\n", "LK-A", "a group holding a national item"),
    ];
    for (ws, lk, stmt, item, what) in call_refused {
        let src = call(ws, lk, stmt);
        let line = line_of(&src, "CALL \"INNER\"");
        let r = compile_program(&common::parse(&src), &native());
        check(
            format!("{what}: refused at line {line}, the Cargo path"),
            r.as_ref().is_err_and(|e| e.line == line && (item.is_empty() || e.subject == item) && e.message.contains("Cargo path")),
        );
    }
    let sql = format!("{HEAD}DATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-N PIC N(6).\n01 WS-U PIC U(6).\n01 SQLSTATE PIC X(5).\n01 SQLCODE PIC S9(9) COMP-5.\nPROCEDURE DIVISION.\n    EXEC SQL CONNECT TO ':memory:' AS A END-EXEC\n    EXEC SQL INSERT INTO T VALUES (:WS-N, :WS-U) END-EXEC\n    EXEC SQL SELECT N, U INTO :WS-N, :WS-U FROM T END-EXEC\n    STOP RUN.\n");
    let module = compile_program(&common::parse(&sql), &native());
    check(
        "a national and a UTF-8 SQL host variable, read and written: compiles, requiring [\"sql\"] (T50a3b)".into(),
        module.as_ref().is_ok_and(|m| {
            cobolt_wasm_abi::scan::scan_module(&m.wasm).ok().and_then(|s| s.embedded_manifest().ok()).is_some_and(|mf| mf.capabilities.iter().any(|c| c == "sql"))
        }),
    );
    let browser_fn = format!("{HEAD}DATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-X PIC X(8).\n01 WS-9 PIC 9(4).\nPROCEDURE DIVISION.\n    MOVE FUNCTION ULENGTH(WS-X) TO WS-9\n    STOP RUN.\n");
    check(
        "a browser module refuses ULENGTH, as it always has".into(),
        compile_program(&common::parse(&browser_fn), &Options::default()).is_err_and(|e| e.message.contains("ULENGTH")),
    );
    let desktop_fn = compile_program(&common::parse(&browser_fn), &native());
    check("the same program compiles into a desktop module".into(), desktop_fn.is_ok());
    // A PROGRAM COLLATING SEQUENCE orders alphanumeric comparison only; national and UTF-8 data
    // beside one compile (T50a4) and compare by code point.
    for alphabet in ["STANDARD-1", "NATIVE", "\"Z\""] {
        let collating = format!(
            "{HEAD}ENVIRONMENT DIVISION.\nCONFIGURATION SECTION.\nOBJECT-COMPUTER. X PROGRAM COLLATING SEQUENCE IS ALPHA.\nSPECIAL-NAMES. ALPHABET ALPHA IS {alphabet}.\nDATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-N PIC N(6).\n01 WS-U PIC U(3).\nPROCEDURE DIVISION.\n    DISPLAY WS-N\n    IF WS-N < WS-U DISPLAY \"lt\" END-IF\n    STOP RUN.\n"
        );
        check(
            format!("a PROGRAM COLLATING SEQUENCE of {alphabet} beside national and UTF-8 items compiles into a desktop module (T50a4)"),
            compile_program(&common::parse(&collating), &native()).is_ok(),
        );
    }
    // A LINE SEQUENTIAL record with national and UTF-8 fields (T50a4): the runner makes each line as
    // the interpreter does, so the module tells it where those fields lie (`prfiles` format 2). A
    // file without any stays at format 1; one with several record descriptions, any of which holds
    // such a field, is refused at its first verb.
    let line_file = |records: &str| {
        format!(
            "{HEAD}ENVIRONMENT DIVISION.\nINPUT-OUTPUT SECTION.\nFILE-CONTROL.\n    SELECT LT-F ASSIGN TO \"t50.txt\"\n        ORGANIZATION IS LINE SEQUENTIAL.\n\
             DATA DIVISION.\nFILE SECTION.\nFD LT-F.\n{records}PROCEDURE DIVISION.\n    OPEN OUTPUT LT-F\n    WRITE LT-REC\n    CLOSE LT-F\n    STOP RUN.\n"
        )
    };
    let section_of = |src: &str| {
        let m = compile_program(&common::parse(src), &native()).ok()?;
        let sc = cobolt_wasm_abi::scan::scan_module(&m.wasm).ok()?;
        cobolt_wasm_abi::files::FilesSection::decode(sc.custom(cobolt_wasm_abi::files::FILES_SECTION)?).ok()
    };
    use cobolt_wasm_abi::files::{TextClass, TextField};
    let with_text = section_of(&line_file(
        "01 LT-REC.\n   05 LT-ID PIC 9(3).\n   05 LT-N PIC N(4).\n   05 LT-T PIC N(2) OCCURS 2.\n   05 LT-U PIC U(3).\n   05 LT-B PIC U BYTE-LENGTH 5.\n",
    ));
    check(
        "a LINE SEQUENTIAL record with PIC N, a table of them, PIC U and PIC U BYTE-LENGTH: prfiles format 2 lists each at its offset".into(),
        with_text.as_ref().is_some_and(|f| {
            f.format == 2
                && f.files[0].text_fields
                    == [
                        TextField { offset: 3, len: 8, class: TextClass::National { chars: 4 } },
                        TextField { offset: 11, len: 4, class: TextClass::National { chars: 2 } },
                        TextField { offset: 15, len: 4, class: TextClass::National { chars: 2 } },
                        TextField { offset: 19, len: 12, class: TextClass::Utf8 { chars: 3 } },
                        TextField { offset: 31, len: 5, class: TextClass::Utf8Bytes { bytes: 5 } },
                    ]
        }),
    );
    let plain = section_of(&line_file("01 LT-REC.\n   05 LT-ID PIC 9(3).\n   05 LT-X PIC X(10).\n"));
    check(
        "a LINE SEQUENTIAL record with no national or UTF-8 field stays at prfiles format 1 with no text fields".into(),
        plain.as_ref().is_some_and(|f| f.format == 1 && f.files[0].text_fields.is_empty()),
    );
    let two = line_file("01 LT-REC.\n   05 LT-N PIC N(4).\n01 LT-OTHER PIC X(10).\n");
    let two_err = compile_program(&common::parse(&two), &native()).err();
    check(
        "a LINE SEQUENTIAL file with two record descriptions, one holding PIC N: refused at its OPEN, naming LT-F".into(),
        two_err.as_ref().is_some_and(|e| e.message.contains("more than one record description") && e.subject == "file LT-F" && e.line == line_of(&two, "OPEN OUTPUT LT-F")),
    );
    // An SQL descriptor area (T50a5): its statements cross the entries as far as the statement uses
    // them, and its data pointers cross as the position of the item they point at, so the module's
    // `prsql` section moves to format 2 only when a program has one; a program that takes the address
    // of a group beside a descriptor statement is refused at that statement.
    let sqlda = |items: &str, body: &str| {
        format!(
            "{HEAD}DATA DIVISION.\nWORKING-STORAGE SECTION.\n{}01 SQLSTATE PIC X(5).\n01 SQLCODE PIC S9(9) COMP-5.\n01 WS-STMT PIC X(60).\n{items}PROCEDURE DIVISION.\n{body}    STOP RUN.\n",
            cobolt_lexer::sql::SQLDA_TEXT
        )
    };
    let sql_of = |src: &str| {
        let m = compile_program(&common::parse(src), &native()).ok()?;
        let sc = cobolt_wasm_abi::scan::scan_module(&m.wasm).ok()?;
        serde_json::from_slice::<cobolt_wasm_abi::sql::SqlSection>(sc.custom(cobolt_wasm_abi::sql::SQL_SECTION)?).ok()
    };
    let describe = sqlda(
        "01 WS-CODE PIC 9(4).\n",
        "    EXEC SQL CONNECT TO ':memory:' AS A END-EXEC\n    MOVE \"SELECT 1\" TO WS-STMT\n    EXEC SQL PREPARE S1 FROM :WS-STMT END-EXEC\n\
         \x20   EXEC SQL DESCRIBE S1 INTO SQLDA END-EXEC\n    EXEC SQL DECLARE C1 CURSOR FOR S1 END-EXEC\n    EXEC SQL OPEN C1 END-EXEC\n\
         \x20   SET SQLDA-DATA (1) TO ADDRESS OF WS-CODE\n    EXEC SQL FETCH C1 USING DESCRIPTOR SQLDA END-EXEC\n",
    );
    let d = sql_of(&describe);
    check(
        "DESCRIBE INTO, FETCH USING DESCRIPTOR and a pointer in the table of entries compile: prsql format 2, the pointed-at item numbered, a statement per descriptor verb (T50a5)".into(),
        d.as_ref().is_some_and(|s| {
            s.format == 2
                && s.programs.iter().any(|p| !p.ptr_items.is_empty())
                && s.statements.iter().filter(|x| x.entries.is_some()).count() == 2
                && s.statements.iter().filter(|x| x.entries.as_ref().is_some_and(|e| e.data.is_some() && e.skip.is_some())).count() == 1
        }),
    );
    let plain_sql = sqlda("01 WS-N PIC 9(4).\n", "    EXEC SQL CONNECT TO ':memory:' AS A END-EXEC\n    EXEC SQL SELECT 1 INTO :WS-N FROM T END-EXEC\n");
    check(
        "a program with EXEC SQL and no descriptor statement stays at prsql format 1 with no entries and no numbered items".into(),
        sql_of(&plain_sql).is_some_and(|s| s.format == 1 && s.statements.iter().all(|x| x.entries.is_none()) && s.programs.iter().all(|p| p.ptr_items.is_empty())),
    );
    let group = sqlda(
        "01 WS-G.\n   05 WS-G1 PIC X(2).\n   05 WS-G2 PIC X(3).\n01 WS-P USAGE POINTER.\n",
        "    SET WS-P TO ADDRESS OF WS-G\n    EXEC SQL DESCRIBE S1 INTO SQLDA END-EXEC\n    EXEC SQL FETCH C1 USING DESCRIPTOR SQLDA END-EXEC\n",
    );
    let group_err = compile_program(&common::parse(&group), &native()).err();
    check(
        "the address of a group beside FETCH USING DESCRIPTOR: refused at that statement, naming EXEC SQL and the Cargo path".into(),
        group_err.as_ref().is_some_and(|e| e.subject == "EXEC SQL" && e.message.contains("Cargo path") && e.line == line_of(&group, "FETCH C1 USING DESCRIPTOR")),
    );
    let describe_only = sqlda(
        "01 WS-G.\n   05 WS-G1 PIC X(2).\n   05 WS-G2 PIC X(3).\n01 WS-P USAGE POINTER.\n",
        "    SET WS-P TO ADDRESS OF WS-G\n    EXEC SQL DESCRIBE S1 INTO SQLDA END-EXEC\n",
    );
    check(
        "the address of a group beside DESCRIBE INTO alone compiles (a DESCRIBE reads no data pointer): prsql format 2, no numbered items".into(),
        sql_of(&describe_only).is_some_and(|s| s.format == 2 && s.programs.iter().all(|p| p.ptr_items.is_empty())),
    );
    let pointer_and_plain_sql = sqlda(
        "01 WS-N PIC 9(4).\n01 WS-P USAGE POINTER.\n",
        "    SET WS-P TO ADDRESS OF WS-N\n    EXEC SQL SELECT 1 INTO :WS-N FROM T END-EXEC\n",
    );
    check(
        "a program with a pointer and a plain EXEC SQL (no descriptor statement) stays at prsql format 1 with no numbered items".into(),
        sql_of(&pointer_and_plain_sql).is_some_and(|s| s.format == 1 && s.programs.iter().all(|p| p.ptr_items.is_empty())),
    );
    let page = program("01 WS-N PIC N(6).\n", "WS-X");
    check(
        "a browser module with a PIC N item still compiles (unchanged)".into(),
        compile_program(&common::parse(&page), &Options::default()).is_ok(),
    );
    let took = t.elapsed().as_secs_f64() * 1000.0;
    println!("== native_desktop_refusals: national and UTF-8 data (DESKTOP-WASM-001 T44, T50a1, T50a2, T50a3a, T50a3b, T50a4, T50a5) ==");
    println!(
        "programs compiled: {} ({} desktop modules accepted, {} refused, 2 browser modules) in {took:.1} ms",
        kept.len() + served.len() + uses.len() + call_served.len() + call_refused.len() + 15,
        kept.len() + served.len() + call_served.len() + 11,
        uses.len() + call_refused.len() + 2
    );
    let passed = checks.iter().filter(|(_, ok)| *ok).count();
    for (what, ok) in &checks {
        println!("  {} {what}", if *ok { "pass" } else { "FAIL" });
    }
    println!("result: {passed} of {} checks passed", checks.len());
    let failed: Vec<&String> = checks.iter().filter(|(_, ok)| !*ok).map(|(w, _)| w).collect();
    assert!(failed.is_empty(), "failed: {failed:?}");
}
