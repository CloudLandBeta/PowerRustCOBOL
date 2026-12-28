// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! `STRING … WITH POINTER` and `MOVE … TO X(a:b)` write the positions they name and no other, whatever the receiving
//! item is. A plain item is written in place (BUG-034: a 64 KB row was copied whole for every value put in it); the
//! others keep the longer way, so both are checked against the same expected text.

use std::sync::mpsc;

use cobolt_lexer::{tokenize, SourceFormat};
use cobolt_parser::{parse, Severity};
use cobolt_runtime::Interpreter;

fn run(data: &str, code: &str) -> Vec<String> {
    let src = format!("IDENTIFICATION DIVISION.\nPROGRAM-ID. P.\nDATA DIVISION.\nWORKING-STORAGE SECTION.\n01 PT PIC S9(4) VALUE 1.\n{data}\nPROCEDURE DIVISION.\nMAIN.\n{code}\nSTOP RUN.\n");
    let result = parse(tokenize(&src, SourceFormat::Free));
    let errors: Vec<&String> = result.diagnostics.iter().filter(|d| d.severity == Severity::Error).map(|d| &d.message).collect();
    assert!(errors.is_empty(), "parse errors: {errors:#?}");
    let (_event_tx, event_rx) = mpsc::channel();
    let (state_tx, _state_rx) = mpsc::channel();
    let (display_tx, display_rx) = mpsc::channel();
    let mut interp = Interpreter::new_with_channels(result.program.expect("no program"), event_rx, state_tx, display_tx);
    interp.run().expect("run failed");
    drop(interp);
    display_rx.try_iter().collect()
}

/// Every kind of ten-position receiver, holding `abcdefghij`: its declaration, and what names it.
const RECEIVERS: [(&str, &str); 6] = [
    ("01 X PIC X(10) VALUE \"abcdefghij\".", "X"),
    ("01 G.\n05 X PIC X(4) VALUE \"abcd\".\n05 Y PIC X(6) VALUE \"efghij\".", "G"),
    ("01 G.\n05 X PIC X(10) VALUE \"abcdefghij\".\n05 Y PIC X VALUE \"!\".", "X"),
    ("01 X PIC X(10) VALUE \"abcdefghij\".\n01 Y REDEFINES X PIC 9(10).", "X"),
    ("01 Y PIC X(10) VALUE \"abcdefghij\".\n01 X REDEFINES Y PIC X(10).", "X"),
    ("01 T.\n05 FILLER PIC X(10).\n05 FILLER PIC X(10) VALUE \"abcdefghij\".\n01 R REDEFINES T.\n05 X PIC X(10) OCCURS 2.", "X(2)"),
];

#[test]
fn string_with_pointer_writes_only_what_it_fills() {
    for (data, x) in RECEIVERS {
        for (pointer, sent, want, after, end) in [
            (3, "\"12\" \"3\"", "ab123fghij", 6, "fits"),
            (9, "\"12\" \"3\"", "abcdefgh12", 11, "over"),
            (10, "\"1\"", "abcdefghi1", 11, "fits"),
            (11, "\"1\"", "abcdefghij", 11, "over"),
            (0, "\"1\"", "abcdefghij", 0, "over"),
        ] {
            let got = run(data, &format!("MOVE {pointer} TO PT\nSTRING {sent} DELIMITED BY SIZE INTO {x} WITH POINTER PT\nON OVERFLOW DISPLAY \"over\"\nNOT ON OVERFLOW DISPLAY \"fits\"\nEND-STRING\nDISPLAY {x}\nIF PT = {after} DISPLAY \"yes\" ELSE DISPLAY PT END-IF"));
            assert_eq!(got, [end, want, "yes"], "{x} from {pointer}: {data}");
        }
    }
}

#[test]
fn a_part_of_an_item_is_padded_and_cut_to_its_length() {
    for (data, x) in RECEIVERS {
        for (sent, part, want) in [("\"1\"", "3:4", "ab1   ghij"), ("\"12345\"", "9:2", "abcdefgh12"), ("\"12\"", "7:", "abcdef12  "), ("SPACES", "1:3", "   defghij"), ("ZEROS", "2:2", "a00defghij"), ("ALL \"xy\"", "2:5", "axyxyxghij"), ("QUOTES", "9:2", "abcdefgh\"\"")] {
            let got = run(data, &format!("MOVE {sent} TO {x} ({part})\nDISPLAY {x}"));
            assert_eq!(got, [want], "{sent} to {x}({part}): {data}");
        }
    }
}

#[test]
fn high_and_low_values_fill_the_whole_part() {
    for (data, x) in RECEIVERS {
        for value in ["HIGH-VALUES", "LOW-VALUES"] {
            let got = run(data, &format!("MOVE {value} TO {x} (4:3)\nIF {x} (4:3) = {value} DISPLAY \"all\" ELSE DISPLAY \"part\" END-IF\nDISPLAY {x} (1:3) {x} (7:4)"));
            assert_eq!(got, ["all", "abcghij"], "{value} to {x}: {data}");
        }
    }
}

#[test]
fn what_shares_the_storage_sees_the_part_written() {
    let data = "01 X PIC X(6) VALUE \"000000\".\n01 N REDEFINES X PIC 9(6).\n01 J PIC X(6) JUSTIFIED RIGHT VALUE \"ab\".";
    let got = run(data, "MOVE \"42\" TO X(5:2)\nADD 1 TO N\nDISPLAY N\nMOVE 2 TO PT\nSTRING \"7\" DELIMITED BY SIZE INTO X WITH POINTER PT END-STRING\nDISPLAY N\nMOVE \"z\" TO J(6:1)\nDISPLAY J");
    // The VALUE of a JUSTIFIED item is not justified.
    assert_eq!(got, ["000043", "070043", "ab   z"]);
}
