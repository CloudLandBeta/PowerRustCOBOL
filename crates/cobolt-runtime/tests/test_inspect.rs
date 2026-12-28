// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! INSPECT: combined TALLYING … REPLACING, and BEFORE/AFTER INITIAL regions.

use std::sync::mpsc;

use cobolt_lexer::{tokenize, SourceFormat};
use cobolt_parser::{parse, Severity};
use cobolt_runtime::Interpreter;

fn run_capture(src: &str) -> Vec<String> {
    let result = parse(tokenize(src, SourceFormat::Free));
    assert!(
        result
            .diagnostics
            .iter()
            .all(|d| d.severity != Severity::Error),
        "parse errors: {:?}",
        result.diagnostics
    );
    let program = result.program.expect("no program");
    let (_event_tx, event_rx) = mpsc::channel();
    let (state_tx, _state_rx) = mpsc::channel();
    let (display_tx, display_rx) = mpsc::channel();
    let mut interp = Interpreter::new_with_channels(program, event_rx, state_tx, display_tx);
    interp.run().expect("run failed");
    display_rx.try_iter().map(|s| s.trim().to_owned()).collect()
}

#[test]
fn tallying_and_replacing_combined() {
    let src = r#"
       IDENTIFICATION DIVISION.
       PROGRAM-ID. INSP.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 W PIC X(11) VALUE "MISSISSIPPI".
       01 C PIC 9(2) VALUE 0.
       PROCEDURE DIVISION.
       MAIN.
           INSPECT W TALLYING C FOR ALL "S"
                     REPLACING ALL "S" BY "X"
           DISPLAY C
           DISPLAY W
           STOP RUN.
    "#;
    assert_eq!(run_capture(src), vec!["04", "MIXXIXXIPPI"]);
}

#[test]
fn tally_after_initial() {
    let src = r#"
       IDENTIFICATION DIVISION.
       PROGRAM-ID. INSP2.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 W PIC X(11) VALUE "MISSISSIPPI".
       01 C PIC 9(2) VALUE 0.
       PROCEDURE DIVISION.
       MAIN.
           INSPECT W TALLYING C FOR ALL "I" AFTER INITIAL "P"
           DISPLAY C
           STOP RUN.
    "#;
    // After the first P (…PPI), only one "I" remains.
    assert_eq!(run_capture(src), vec!["01"]);
}

#[test]
fn replace_before_initial() {
    let src = r#"
       IDENTIFICATION DIVISION.
       PROGRAM-ID. INSP3.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 W PIC X(11) VALUE "MISSISSIPPI".
       PROCEDURE DIVISION.
       MAIN.
           INSPECT W REPLACING ALL "I" BY "Y" BEFORE INITIAL "P"
           DISPLAY W
           STOP RUN.
    "#;
    assert_eq!(run_capture(src), vec!["MYSSYSSYPPI"]);
}

// ── A series of TALLYING operands shares one scan ────────────────────────────
//
// From NIST CCVS85 NC216A. COBOL-85 6.17.3 inspects the item **once**, left to
// right; at each character position the operands are tried in the order they
// were written and the first that matches takes the position, the scan
// resuming past the characters it consumed. Each operand used to sweep the
// whole item on its own, so the same characters were tallied by several
// operands at once.

/// NC216A `INS-TEST-F1-27`, the smallest case: `ALL "AA"` takes positions 1-2
/// of `"AABA"`, so `ALL "A"` can only find the final one. Counting them
/// independently gives three.
#[test]
fn a_tallying_series_shares_one_left_to_right_scan() {
    let out = run_capture(
        r#"
       IDENTIFICATION DIVISION.
       PROGRAM-ID. INSPSER.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 AABA-XN-4 PICTURE X(4) VALUE "AABA".
       01 T1 PICTURE 999 VALUE ZERO.
       01 T2 PICTURE 999 VALUE ZERO.
       PROCEDURE DIVISION.
       MAIN.
           INSPECT AABA-XN-4 TALLYING T1 FOR ALL "AA"
                                      T2 FOR ALL "A".
           DISPLAY "T1=" T1 " T2=" T2.
           STOP RUN.
"#,
    );
    assert_eq!(out, ["T1=001 T2=001"], "{out:#?}");
}

/// The order the operands are written in decides who takes a position: with
/// `ALL "A"` first, it takes position 1 and `ALL "AA"` never matches.
#[test]
fn the_order_of_the_operands_decides_who_takes_a_position() {
    let out = run_capture(
        r#"
       IDENTIFICATION DIVISION.
       PROGRAM-ID. INSPORD.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 AABA-XN-4 PICTURE X(4) VALUE "AABA".
       01 T1 PICTURE 999 VALUE ZERO.
       01 T2 PICTURE 999 VALUE ZERO.
       PROCEDURE DIVISION.
       MAIN.
           INSPECT AABA-XN-4 TALLYING T1 FOR ALL "A"
                                      T2 FOR ALL "AA".
           DISPLAY "T1=" T1 " T2=" T2.
           STOP RUN.
"#,
    );
    assert_eq!(out, ["T1=003 T2=000"], "{out:#?}");
}

/// NC216A `INS-TEST-F3-19`: `LEADING` must match from its window's left edge
/// with no gap, so an earlier operand taking that very position ends the run
/// before it starts — and `CHARACTERS` counts only the positions no earlier
/// operand claimed. Independently, these were 1, 15 and 6.
#[test]
fn leading_and_characters_yield_to_an_earlier_operand() {
    let out = run_capture(
        r#"
       IDENTIFICATION DIVISION.
       PROGRAM-ID. INSPF319.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 WRK-XN-83-1 PICTURE X(83).
       01 T1 PICTURE 999 VALUE ZERO.
       01 T2 PICTURE 999 VALUE ZERO.
       01 T3 PICTURE 999 VALUE ZERO.
       01 T4 PICTURE 999 VALUE ZERO.
       PROCEDURE DIVISION.
       MAIN.
           MOVE "AH YES AH YES W.C. FRITOES HERE. ANYONE WHO HATES DOGS AND KIDS CAN NOT BE ALL BAD." TO WRK-XN-83-1.
           INSPECT WRK-XN-83-1 TALLYING T1 FOR ALL "A"
                   T2 FOR LEADING "AH"
                   T3 FOR CHARACTERS BEFORE "."
                   T4 FOR CHARACTERS AFTER "AL".
           DISPLAY "T1=" T1 " T2=" T2 " T3=" T3 " T4=" T4.
           STOP RUN.
"#,
    );
    assert_eq!(out, ["T1=008 T2=000 T3=013 T4=005"], "{out:#?}");
}

/// A `LEADING` operand written first still counts its whole run — the shared
/// scan must not cost it anything when nothing competes for those positions.
#[test]
fn a_leading_operand_written_first_counts_its_whole_run() {
    let out = run_capture(
        r#"
       IDENTIFICATION DIVISION.
       PROGRAM-ID. INSPLEAD.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 SUBJ PICTURE X(10) VALUE "ABABABXXYZ".
       01 T1 PICTURE 999 VALUE ZERO.
       01 T2 PICTURE 999 VALUE ZERO.
       PROCEDURE DIVISION.
       MAIN.
           INSPECT SUBJ TALLYING T1 FOR LEADING "AB"
                                 T2 FOR ALL "X".
           DISPLAY "T1=" T1 " T2=" T2.
           STOP RUN.
"#,
    );
    assert_eq!(out, ["T1=003 T2=002"], "{out:#?}");
}

/// A single operand is unchanged by the rewrite — `TRAILING` still counts the
/// run at the end of the item, and one counter may carry several operands.
#[test]
fn a_single_operand_and_a_shared_counter_are_unchanged() {
    let out = run_capture(
        r#"
       IDENTIFICATION DIVISION.
       PROGRAM-ID. INSPONE.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 SUBJ PICTURE X(10) VALUE "XYABABABAB".
       01 T1 PICTURE 999 VALUE ZERO.
       01 T2 PICTURE 999 VALUE ZERO.
       PROCEDURE DIVISION.
       MAIN.
           INSPECT SUBJ TALLYING T1 FOR TRAILING "AB".
           INSPECT SUBJ TALLYING T2 FOR ALL "X" ALL "Y".
           DISPLAY "T1=" T1 " T2=" T2.
           STOP RUN.
"#,
    );
    assert_eq!(out, ["T1=004 T2=002"], "{out:#?}");
}

/// Reference modification narrows INSPECT to the selected positions — for
/// TALLYING, REPLACING and CONVERTING alike — and a subscripted base keeps its
/// subscript. Found 2026-09-25: the region was ignored (the whole item was
/// converted) and `T(2)(1:3)` addressed an item named plain `T`.
#[test]
fn inspect_honours_reference_modification_and_subscripts() {
    let src = r##"
       IDENTIFICATION DIVISION.
       PROGRAM-ID. INSREF.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 X PIC X(6) VALUE "------".
       01 N PIC 99 VALUE 0.
       01 T.
          05 T-E PIC X(4) OCCURS 3.
       01 I PIC 9 VALUE 2.
       PROCEDURE DIVISION.
       MAIN.
           INSPECT X(1:3) CONVERTING "-" TO "."
           INSPECT X(2:4) TALLYING N FOR ALL "-"
           INSPECT X(5:) REPLACING ALL "-" BY "#"
           DISPLAY X " " N
           MOVE ALL "a" TO T
           INSPECT T-E(I)(2:2) CONVERTING "a" TO "b"
           DISPLAY T
           STOP RUN.
"##;
    assert_eq!(run_capture(src), vec!["...-## 02", "aaaaabbaaaaa"]);
}

/// A reference-modified INSPECT counts BYTE positions, exactly as the same
/// `X(P:N)` read as a sender does. It used to count characters, so every
/// accented letter before `P` moved the region one byte right: the tally
/// came back short, and the slice taken with it lost its last bytes —
/// PowerChat cut a page at `</htm` and showed "l>" after it (2026-09-28).
#[test]
fn a_refmod_inspect_counts_bytes_after_multibyte_characters() {
    let src = r#"
       IDENTIFICATION DIVISION.
       PROGRAM-ID. INSPMB.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 W PIC X(40).
       01 C PIC 9(5) VALUE 0.
       01 P PIC 9(5) VALUE 6.
       PROCEDURE DIVISION.
       MAIN.
           MOVE "éé<b>xé</b>é" TO W
           INSPECT W(P:) TALLYING C FOR CHARACTERS BEFORE INITIAL "</b>"
           DISPLAY C
           DISPLAY "[" W(P:C) "]"
           MOVE 0 TO C
           INSPECT W(5:6) TALLYING C FOR ALL "é"
           DISPLAY C
           INSPECT W(5:) REPLACING ALL "x" BY "y"
           DISPLAY FUNCTION TRIM(W)
           STOP RUN.
    "#;
    let out = run_capture(src);
    println!("  byte-positioned INSPECT: {out:?}");
    // From byte 6 ("b"): "b>xé" is 5 bytes before "</b>".
    assert_eq!(out, vec!["00005", "[b>xé]", "00001", "éé<b>yé</b>é"]);
}

/// BUG-034: the scan goes from one position an operand may match to the next, instead of trying every operand at every
/// position. What each operand counts in a long item stays what it was: the first that matches takes the position, a
/// `LEADING` run ends at its first gap, a `TRAILING` one is the tail, and each keeps to its window.
#[test]
fn a_long_items_series_counts_what_it_did() {
    let src = r#"
       IDENTIFICATION DIVISION.
       PROGRAM-ID. INSP34.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 W PIC X(1024) VALUE "  AAB  AABA|xAB|A".
       01 LEAD PIC 9(4) VALUE 0.
       01 PAIRS PIC 9(4) VALUE 0.
       01 ONES PIC 9(4) VALUE 0.
       01 TAIL PIC 9(4) VALUE 0.
       01 REST PIC 9(4) VALUE 0.
       PROCEDURE DIVISION.
       MAIN.
           INSPECT W TALLYING LEAD FOR LEADING SPACES
                              PAIRS FOR ALL "AA"
                              ONES FOR ALL "A" BEFORE INITIAL "|" "x" "Z"
                              TAIL FOR TRAILING SPACES
           DISPLAY LEAD " " PAIRS " " ONES " " TAIL
           INSPECT W TALLYING REST FOR ALL "B" AFTER INITIAL "|"
                              REST FOR CHARACTERS BEFORE INITIAL "|"
           DISPLAY REST
           MOVE 0 TO REST
           INSPECT W TALLYING REST FOR ALL "~" LEADING "A"
           DISPLAY REST
           STOP RUN.
    "#;
    assert_eq!(run_capture(src), vec!["0002 0002 0002 1007", "0012", "0000"]);
}

/// BUG-035: a series that names one counter twice adds both operands' counts to it, where the last one's alone was kept.
#[test]
fn a_counter_named_twice_gets_both_counts() {
    let src = r#"
       IDENTIFICATION DIVISION.
       PROGRAM-ID. INSP35.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 W PIC X(6) VALUE "AABBBC".
       01 N PIC 9(4) VALUE 10.
       PROCEDURE DIVISION.
       MAIN.
           INSPECT W TALLYING N FOR ALL "A" N FOR ALL "B"
           DISPLAY N
           STOP RUN.
    "#;
    assert_eq!(run_capture(src), vec!["0015"]);
}
