// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A computational item takes the bytes its `USAGE` says, wherever bytes show:
//! in a record, a group, a `REDEFINES`, a `CALL` argument and `FUNCTION LENGTH`.
//!
//! The record in [`the_record_is_the_one_gnucobol_writes`] is the file GnuCOBOL
//! 3.2 writes for the same program (`cobc -x -fbinary-size=2-4-8`).

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use cobolt_lexer::{tokenize, SourceFormat};
use cobolt_parser::{parse, Severity};
use cobolt_runtime::Interpreter;

/// Run `src` and return what it displayed, one entry per `DISPLAY`.
fn run(src: &str) -> Vec<String> {
    let result = parse(tokenize(src, SourceFormat::Free));
    let errors: Vec<_> = result.diagnostics.iter().filter(|d| d.severity == Severity::Error).collect();
    assert!(errors.is_empty(), "parse errors: {errors:?}");
    let (_event_tx, event_rx) = mpsc::channel();
    let (state_tx, _state_rx) = mpsc::channel();
    let (display_tx, display_rx) = mpsc::channel();
    let mut interp = Interpreter::new_with_channels(result.program.expect("a program"), event_rx, state_tx, display_tx);
    interp.run().expect("the program runs");
    display_rx.try_iter().map(|line: String| line.trim_end().to_string()).collect()
}

/// A program with `storage` as its WORKING-STORAGE and `body` as its procedure.
fn program(storage: &str, body: &str) -> String {
    format!(
        "IDENTIFICATION DIVISION.\nPROGRAM-ID. T.\nDATA DIVISION.\nWORKING-STORAGE SECTION.\n{storage}\nPROCEDURE DIVISION.\n{body}\n    STOP RUN.\n"
    )
}

/// A program with one file `F` of `select` clauses and records `fd`.
fn file_program(path: &Path, select: &str, fd: &str, body: &str) -> String {
    format!(
        "IDENTIFICATION DIVISION.\nPROGRAM-ID. T.\nENVIRONMENT DIVISION.\nINPUT-OUTPUT SECTION.\nFILE-CONTROL.\n    \
         SELECT F ASSIGN TO \"{}\" {select} FILE STATUS IS ST.\nDATA DIVISION.\nFILE SECTION.\nFD F.\n{fd}\n\
         WORKING-STORAGE SECTION.\n01 ST PIC XX.\n01 RELNO PIC 9(4).\nPROCEDURE DIVISION.\n{body}\n    STOP RUN.\n",
        path.display()
    )
}

fn temp(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("prc-usage-{tag}-{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("data.dat")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

const RECORD: &str = "01 OUT-REC.
   05 R-HEAD        PIC X(4).
   05 R-PACKED      PIC 9(7)V99 COMP-3.
   05 R-PACKED-SIGN PIC S9(4)V9 PACKED-DECIMAL.
   05 R-BINARY      PIC S9(4) BINARY.
   05 R-COMP        PIC 9(9) COMP.
   05 R-COMP-4      PIC S9(18) COMP-4.
   05 R-NATIVE      PIC S9(4) COMP-5.
   05 R-SMALL       PIC 99 COMP.
   05 R-FLOAT       COMP-1.
   05 R-DOUBLE      COMP-2.
   05 R-GROUP       COMP-3.
      10 R-INNER    PIC S9(3).
      10 R-INNER-2  PIC 9(4).
   05 R-TAIL        PIC X(4).";

const FILL: &str = "    MOVE \"HEAD\" TO R-HEAD
    MOVE 1234567.89 TO R-PACKED
    MOVE -1234.5 TO R-PACKED-SIGN
    MOVE -2 TO R-BINARY
    MOVE 123456789 TO R-COMP
    MOVE -123456789012345678 TO R-COMP-4
    MOVE -2 TO R-NATIVE
    MOVE 42 TO R-SMALL
    MOVE 7.5 TO R-FLOAT
    MOVE -0.5 TO R-DOUBLE
    MOVE -7 TO R-INNER
    MOVE 9876 TO R-INNER-2
    MOVE \"TAIL\" TO R-TAIL";

const SHOW: &str = "    DISPLAY R-HEAD \" \" R-PACKED \" \" R-PACKED-SIGN \" \" R-BINARY \" \" R-COMP
    DISPLAY R-COMP-4 \" \" R-NATIVE \" \" R-SMALL \" \" R-FLOAT \" \" R-DOUBLE
    DISPLAY R-INNER \" \" R-INNER-2 \" \" R-TAIL";

const GNUCOBOL: &str = "48454144123456789f12345dfffe075bcd15fe4964b459cf0cb2feff002a0000f040000000000000e0bf007d09876f5441494c";

fn shown() -> Vec<String> {
    let direct = run(&program(RECORD, &format!("{FILL}\n{SHOW}")));
    assert_eq!(direct.len(), 3);
    assert!(direct[0].starts_with("HEAD ") && direct[2].ends_with("TAIL"), "{direct:?}");
    direct
}

#[test]
fn the_record_is_the_one_gnucobol_writes() {
    let path = temp("gnu");
    run(&file_program(
        &path,
        "ORGANIZATION IS SEQUENTIAL",
        RECORD,
        &format!("{FILL}\n    OPEN OUTPUT F\n    WRITE OUT-REC\n    CLOSE F"),
    ));
    assert_eq!(hex(&std::fs::read(&path).unwrap()), GNUCOBOL);
}

#[test]
fn a_record_gnucobol_wrote_reads_back_in_every_organization() {
    let path = temp("gnu-read");
    let bytes: Vec<u8> = (0..GNUCOBOL.len() / 2).map(|i| u8::from_str_radix(&GNUCOBOL[i * 2..i * 2 + 2], 16).unwrap()).collect();
    std::fs::write(&path, &bytes).unwrap();
    let read = format!("    OPEN INPUT F\n    READ F\n    DISPLAY ST\n{SHOW}\n    CLOSE F");
    let mut want = vec!["00".to_string()];
    want.extend(shown());
    assert_eq!(run(&file_program(&path, "ORGANIZATION IS SEQUENTIAL", RECORD, &read)), want);

    for (tag, select) in [
        ("rel", "ORGANIZATION IS RELATIVE ACCESS MODE IS SEQUENTIAL"),
        ("idx", "ORGANIZATION IS INDEXED ACCESS MODE IS SEQUENTIAL RECORD KEY IS R-HEAD"),
        ("idx-comp", "ORGANIZATION IS INDEXED ACCESS MODE IS SEQUENTIAL RECORD KEY IS R-COMP"),
    ] {
        let path = temp(tag);
        let write = format!("{FILL}\n    OPEN OUTPUT F\n    WRITE OUT-REC\n    CLOSE F\n    INITIALIZE OUT-REC\n    OPEN INPUT F\n    READ F\n    DISPLAY ST\n{SHOW}\n    CLOSE F");
        assert_eq!(run(&file_program(&path, select, RECORD, &write)), want, "{tag}");
    }
}

/// BUG-004: the item had no bytes, so its value landed on the next field.
#[test]
fn a_floating_point_item_leaves_its_neighbour_alone() {
    let fd = "01 R.\n   05 K PIC X(2).\n   05 F1 COMP-1.\n   05 F2 COMP-2.\n   05 NXT PIC X(6).";
    for (tag, select) in [("seq", "ORGANIZATION IS SEQUENTIAL"), ("idx", "ORGANIZATION IS INDEXED RECORD KEY IS K")] {
        let path = temp(tag);
        let out = run(&file_program(
            &path,
            select,
            fd,
            "    MOVE \"K1\" TO K MOVE 0.1 TO F1 MOVE 1234.5 TO F2 MOVE \"NEXT!!\" TO NXT
    OPEN OUTPUT F WRITE R CLOSE F
    MOVE SPACES TO NXT MOVE 0 TO F1 F2
    OPEN INPUT F READ F
    DISPLAY K \"/\" F1 \"/\" F2 \"/\" NXT
    DISPLAY FUNCTION LENGTH(R) CLOSE F",
        ));
        assert_eq!(out, ["K1/0.1/1234.5/NEXT!!", "20"], "{tag}");
    }
}

#[test]
fn length_is_the_bytes_of_the_usage() {
    let out = run(&program(
        &format!("{RECORD}\n01 T.\n   05 E PIC S9(5) COMP-3 OCCURS 3."),
        "    DISPLAY FUNCTION LENGTH(OUT-REC) \" \" FUNCTION LENGTH(R-PACKED) \" \" FUNCTION LENGTH(R-BINARY) \" \" FUNCTION LENGTH(R-DOUBLE)
    DISPLAY FUNCTION LENGTH(E(2)) \" \" FUNCTION LENGTH(T) \" \" FUNCTION BYTE-LENGTH(R-PACKED)",
    ));
    assert_eq!(out, ["51 5 2 8", "3 9 5"]);
}

#[test]
fn a_redefinition_sees_the_bytes_and_writes_them() {
    let out = run(&program(
        "01 A PIC S9(5) COMP-3.\n01 AX REDEFINES A PIC X(3).\n01 B PIC 9(4) COMP.\n01 BX REDEFINES B.\n   05 BX1 PIC X.\n   05 BX2 PIC X.\n01 N PIC 9(4) COMP-5.\n01 NX REDEFINES N PIC X(2).",
        "    MOVE -12345 TO A
    IF AX = X\"12345D\" DISPLAY \"A OK\" ELSE DISPLAY \"A BAD\" END-IF
    MOVE X\"00042C\" TO AX DISPLAY A
    MOVE 258 TO B
    IF BX1 = X\"01\" AND BX2 = X\"02\" DISPLAY \"B OK\" ELSE DISPLAY \"B BAD\" END-IF
    MOVE X\"03\" TO BX1 DISPLAY B
    MOVE 258 TO N
    IF NX = X\"0201\" DISPLAY \"N OK\" ELSE DISPLAY \"N BAD\" END-IF",
    ));
    assert_eq!(out, ["A OK", "00042", "B OK", "0770", "N OK"]);
}

#[test]
fn a_group_move_carries_the_bytes() {
    let out = run(&program(
        "01 G1.\n   05 P1 PIC S9(5)V99 COMP-3.\n   05 B1 PIC S9(9) COMP.\n   05 X1 PIC X(2).\n01 G2.\n   05 P2 PIC S9(5)V99 COMP-3.\n   05 B2 PIC S9(9) COMP.\n   05 X2 PIC X(2).\n01 RAW PIC X(10).\n01 T.\n   05 E OCCURS 2.\n      10 EP PIC S9(5)V99 COMP-3.\n      10 EB PIC S9(9) COMP.\n      10 EX PIC X(2).",
        "    MOVE -123.45 TO P1 MOVE -7 TO B1 MOVE \"ok\" TO X1
    MOVE G1 TO G2 DISPLAY P2 \" \" B2 \" \" X2
    MOVE G1 TO RAW
    IF RAW(1:4) = X\"0012345D\" AND RAW(5:3) = HIGH-VALUES AND RAW(9:2) = \"ok\" DISPLAY \"RAW OK\" ELSE DISPLAY \"RAW BAD\" END-IF
    INITIALIZE G2 MOVE RAW TO G2 DISPLAY P2 \" \" B2 \" \" X2
    MOVE G1 TO E(2) DISPLAY EP(2) \" \" EB(2) \" \" EX(2)
    IF G1 = G2 DISPLAY \"EQUAL\" END-IF
    INSPECT G2 REPLACING ALL \"ok\" BY \"no\" DISPLAY P2 \" \" B2 \" \" X2
    MOVE \"ye\" TO G2(9:2) DISPLAY P2 \" \" B2 \" \" X2
    MOVE 0 TO B2 MOVE G1(5:4) TO G2(5:4) DISPLAY B2",
    ));
    let line = |x: &str| format!("-0012345 -000000007 {x}");
    assert_eq!(out, [line("ok"), "RAW OK".into(), line("ok"), line("ok"), "EQUAL".into(), line("no"), line("ye"), "-000000007".into()]);
}

/// `MOVE SPACES` and `LOW-VALUES` to a group fill its bytes, and the bytes stay
/// until the item is given a value; `INITIALIZE` gives it zero.
#[test]
fn filled_bytes_stay_and_are_not_numeric() {
    let out = run(&program(
        "01 G.\n   05 P PIC S9(5) COMP-3.\n   05 B PIC S9(4) COMP.\n01 S PIC X(5).",
        "    MOVE SPACES TO G MOVE G TO S
    IF S = SPACES DISPLAY \"SPACES\" END-IF
    IF P IS NUMERIC DISPLAY \"NUM\" ELSE DISPLAY \"NOT NUM\" END-IF
    MOVE LOW-VALUES TO G
    IF G = LOW-VALUES DISPLAY \"LOW\" END-IF
    IF P IS NUMERIC DISPLAY \"NUM\" ELSE DISPLAY \"NOT NUM\" END-IF
    DISPLAY B
    INITIALIZE G DISPLAY P \" \" B
    IF P IS NUMERIC DISPLAY \"NUM\" ELSE DISPLAY \"NOT NUM\" END-IF
    ADD 5 TO P DISPLAY P",
    ));
    assert_eq!(out, ["SPACES", "NOT NUM", "LOW", "NOT NUM", "0000", "00000 0000", "NUM", "00005"]);
}

#[test]
fn a_numeric_sender_gives_text_its_digits() {
    let out = run(&program(
        "01 P PIC 9(3)V99 COMP-3 VALUE 12.34.\n01 B PIC 9(4) COMP VALUE 42.\n01 X PIC X(6).\n01 G.\n   05 GX PIC X(6).",
        "    MOVE P TO X DISPLAY X\n    MOVE B TO X DISPLAY X\n    MOVE B TO G DISPLAY GX\n    DISPLAY P \" \" B",
    ));
    assert_eq!(out, ["01234", "0042", "0042", "01234 0042"]);
}

#[test]
fn an_elementary_record_and_read_into_keep_the_value() {
    let path = temp("elem");
    let out = run(&file_program(
        &path,
        "ORGANIZATION IS SEQUENTIAL",
        "01 R PIC S9(5) COMP-3.",
        "    OPEN OUTPUT F MOVE -321 TO R WRITE R MOVE 7 TO R WRITE R CLOSE F
    MOVE 0 TO R OPEN INPUT F
    READ F DISPLAY R READ F DISPLAY R CLOSE F",
    ));
    assert_eq!(out, ["-00321", "00007"]);
    assert_eq!(hex(&std::fs::read(&path).unwrap()), "00321d00007c");
}

#[test]
fn a_called_program_sees_the_callers_bytes() {
    let src = "IDENTIFICATION DIVISION.
PROGRAM-ID. OUTER.
DATA DIVISION.
WORKING-STORAGE SECTION.
01 REC.
   05 A PIC S9(5) COMP-3.
   05 B PIC S9(4) COMP.
01 RAW.
   05 FILLER PIC X(5) VALUE SPACES.
PROCEDURE DIVISION.
    MOVE -12 TO A MOVE 34 TO B
    CALL \"INNER\" USING REC
    DISPLAY A \" \" B
    MOVE REC TO RAW
    CALL \"INNER\" USING RAW
    MOVE RAW TO REC
    DISPLAY A \" \" B
    STOP RUN.
IDENTIFICATION DIVISION.
PROGRAM-ID. INNER.
DATA DIVISION.
LINKAGE SECTION.
01 L-REC.
   05 L-A PIC S9(5) COMP-3.
   05 L-B PIC S9(4) COMP.
PROCEDURE DIVISION USING L-REC.
    DISPLAY L-A \" \" L-B
    ADD 1 TO L-A L-B
    GOBACK.
END PROGRAM INNER.
END PROGRAM OUTER.
";
    assert_eq!(run(src), ["-00012 0034", "-00011 0035", "-00011 0035", "-00010 0036"]);
}

/// A file a release before 2.1.244 wrote holds digits. It is refused, never
/// read as other numbers.
#[test]
fn a_file_of_digits_is_refused() {
    let open = "    OPEN INPUT F DISPLAY ST";
    // Another record length: 2 + 9 bytes, which are now 2 + 5.
    let packed = "01 R.\n   05 K PIC XX.\n   05 AMT PIC 9(7)V99 COMP-3.";
    let path = temp("old-seq");
    std::fs::write(&path, b"K1000012345K2000054321").unwrap();
    assert_eq!(run(&file_program(&path, "ORGANIZATION IS SEQUENTIAL", packed, open)), ["39"]);
    // The same record length: only the bytes tell.
    let same = "01 R.\n   05 K PIC XX.\n   05 CNT PIC 99 COMP.";
    let path = temp("old-same");
    std::fs::write(&path, b"K142K207").unwrap();
    assert_eq!(run(&file_program(&path, "ORGANIZATION IS SEQUENTIAL", same, open)), ["39"]);
    std::fs::write(&path, b"K1\x00\x2aK2\x00\x07").unwrap();
    assert_eq!(run(&file_program(&path, "ORGANIZATION IS SEQUENTIAL", same, open)), ["00"]);

    // The same records declared as digits write such a file; the FD of today refuses it.
    for (tag, select) in [
        ("old-rel", "ORGANIZATION IS RELATIVE ACCESS MODE IS SEQUENTIAL"),
        ("old-idx", "ORGANIZATION IS INDEXED ACCESS MODE IS SEQUENTIAL RECORD KEY IS K"),
    ] {
        for (fd, value) in [(packed, "AMT"), (same, "CNT")] {
            let path = temp(tag);
            let digits = fd.replace(" COMP-3", "").replace(" COMP", "");
            let write = format!("    MOVE \"K1\" TO K MOVE 42 TO {value} OPEN OUTPUT F WRITE R CLOSE F DISPLAY ST");
            assert_eq!(run(&file_program(&path, select, &digits, &write)), ["00"]);
            assert_eq!(run(&file_program(&path, select, fd, open)), ["39"], "{tag} {value}");
            // And the file it writes itself opens.
            assert_eq!(run(&file_program(&path, select, fd, &format!("{write}\n{open}"))), ["00", "00"], "{tag} {value}");
        }
    }
}
