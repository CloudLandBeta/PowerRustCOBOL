// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The Visual Insights backend (spec 117 §7): the data contract's copybooks (§7.2), written by
//! the Build into `backend/generated/insights/` with the generated-code banner and rewritten
//! whole, like the identity programs' `AUTH-GROUPS.cpy`.
//!
//! - `INSIGHT-QUERY` (contract 2): what the page sends, one SELECT over logical tables.
//! - `INSIGHT-REQUEST` (contract 1): the parsed form INSIGHT-SERVICE hands each data program, so
//!   contract-1 data programs, hand-written ones included, keep working.
//! - `INSIGHT-RESULT`: what a data program answers.
//!
//! The layouts are the spec's, field for field. Where the spec is silent, the copybook says:
//! an `IN` filter carries its values in `IR-F-VALUE` separated by tab characters (`X"09"`), as
//! `COBOL::"PARTIQL-FETCH"` separates a row's values.

/// The folder, under `backend/generated/`, these files are in.
pub const INSIGHTS_DIR: &str = "insights";
/// The data contract the copybooks describe.
pub const CONTRACT: u32 = 2;
/// The copybooks' file names.
pub const QUERY_COPYBOOK: &str = "INSIGHT-QUERY.cpy";
pub const REQUEST_COPYBOOK: &str = "INSIGHT-REQUEST.cpy";
pub const RESULT_COPYBOOK: &str = "INSIGHT-RESULT.cpy";

/// One line of a group: level, name, picture, and what the field holds.
struct Item {
    level: u8,
    name: &'static str,
    pic: &'static str,
    occurs: Option<u32>,
    note: &'static str,
}

const fn item(level: u8, name: &'static str, pic: &'static str, note: &'static str) -> Item {
    Item { level, name, pic, occurs: None, note }
}

const fn table(level: u8, name: &'static str, pic: &'static str, times: u32, note: &'static str) -> Item {
    Item { level, name, pic, occurs: Some(times), note }
}

const QUERY: &[Item] = &[
    item(5, "IQ-CONTRACT", "9(3)", "2"),
    item(5, "IQ-INSIGHT", "X(64)", "the insight's id"),
    item(5, "IQ-VERSION", "X(16)", "draft or the version number"),
    item(5, "IQ-PAGE", "X(64)", "the page's id"),
    item(5, "IQ-VISUAL", "X(64)", "the visual's id, or the paper row source"),
    item(5, "IQ-LANG", "X(8)", "SQL or PARTIQL"),
    item(5, "IQ-TEXT-LEN", "9(6)", "the length of IQ-TEXT in use"),
    item(5, "IQ-TEXT", "X(16000)", "the SELECT"),
];

const REQUEST: &[Item] = &[
    item(5, "IR-CONTRACT", "9(3)", "1"),
    item(5, "IR-SOURCE", "X(30)", "the data source's name"),
    item(5, "IR-FIELD-COUNT", "9(3)", ""),
    table(5, "IR-FIELD", "X(30)", 64, "the logical columns to read"),
    item(5, "IR-FILTER-COUNT", "9(3)", ""),
    table(5, "IR-FILTER", "", 32, ""),
    item(10, "IR-F-FIELD", "X(30)", ""),
    item(10, "IR-F-OP", "X(4)", "EQ NE LT LE GT GE IN BTW"),
    item(10, "IR-F-VALUE", "X(256)", "IN: the values separated by X\"09\""),
    item(5, "IR-GROUP-COUNT", "9(3)", ""),
    table(5, "IR-GROUP", "X(30)", 16, ""),
    item(5, "IR-LIMIT", "9(9)", "0: no limit"),
    item(5, "IR-USER", "X(128)", "for the data program's own checks and audit"),
];

const RESULT: &[Item] = &[
    item(5, "IS-STATUS", "X(2)", "00 ok, 10 partial, 90 error"),
    item(5, "IS-MESSAGE", "X(256)", ""),
    item(5, "IS-PUSHED-DOWN", "X(1)", "Y = filters were applied at the source"),
    item(5, "IS-BATCH-HANDLE", "9(9)", "rows go to the runner's columnar batch"),
];

fn banner() -> String {
    let lines = [
        "───────────────────────────────────────────────────────────",
        " This code was generated automatically by PowerRustCOBOL RAD.",
        "",
        " DO NOT MODIFY IT DIRECTLY: it is regenerated on every Build,",
        " Run and Check of the project, so manual edits are lost. It",
        " is the Visual Insights data contract; change the project's",
        " data sources and semantic model instead.",
        "",
        " PowerRustCOBOL and its components are distributed under the",
        " Apache 2.0 License.",
        "───────────────────────────────────────────────────────────",
    ];
    lines.iter().map(|l| format!("      *>{}{l}\n", if l.is_empty() { "" } else { " " })).collect()
}

/// A group as data-division lines: one item per line, the note as a comment after it.
fn group(name: &str, items: &[Item]) -> String {
    let mut out = format!("       01 {name}.\n");
    for i in items {
        let indent = " ".repeat(7 + 3 + (usize::from(i.level) / 5 - 1) * 3);
        let mut line = format!("{indent}{:02} {}", i.level, i.name);
        if !i.pic.is_empty() {
            line.push_str(&format!(" PIC {}", i.pic));
        }
        if let Some(n) = i.occurs {
            line.push_str(&format!(" OCCURS {n} TIMES"));
        }
        line.push('.');
        if !i.note.is_empty() {
            let width = 48usize.max(line.chars().count() + 1);
            line = format!("{line:<width$}*> {}", i.note);
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

fn copybook(title: &str, name: &str, items: &[Item]) -> String {
    format!("{}      *> {title}\n{}", banner(), group(name, items))
}

/// `INSIGHT-QUERY.cpy`: what the page sends (contract 2).
pub fn query_copybook() -> String {
    copybook("INSIGHT-QUERY (contract 2): the SELECT a page sends, over logical tables.", "INSIGHT-QUERY", QUERY)
}

/// `INSIGHT-REQUEST.cpy`: what INSIGHT-SERVICE hands each data program (contract 1).
pub fn request_copybook() -> String {
    copybook("INSIGHT-REQUEST (contract 1): one data program's part of a checked query.", "INSIGHT-REQUEST", REQUEST)
}

/// `INSIGHT-RESULT.cpy`: what a data program answers.
pub fn result_copybook() -> String {
    copybook("INSIGHT-RESULT: a data program's answer.", "INSIGHT-RESULT", RESULT)
}

/// The three copybooks, by file name, in the order above.
pub fn copybooks() -> [(&'static str, String); 3] {
    [(QUERY_COPYBOOK, query_copybook()), (REQUEST_COPYBOOK, request_copybook()), (RESULT_COPYBOOK, result_copybook())]
}
