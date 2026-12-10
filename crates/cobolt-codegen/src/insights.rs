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
//! - `INSIGHT-ANSWER`: what INSIGHT-SERVICE answers the page (T16d): the status, the message, the
//!   statement run and the rows as JSON.
//!
//! The layouts are the spec's, field for field. Where the spec is silent, the copybook says:
//! an `IN` filter carries its values in `IR-F-VALUE` separated by tab characters (`X"09"`), as
//! `COBOL::"PARTIQL-FETCH"` separates a row's values.
//! A data program hands its rows to the runner with `COBOL::"INSIGHT-ROW"` in the same way,
//! written as PostgreSQL's `COPY` text: `\N` alone for NULL, and a backslash before a tab, a line
//! break or a backslash inside a value (`cobolt_insight::exec::encode_value`).
//!
//! And the exported program **`INSIGHT-SERVICE`** ([`service_program`], T16d), with its
//! `exports.toml` fragment. It drives one call with the runtime's built-ins: `INSIGHT-SQL-PARSE`
//! checks the page's statement against its version and gives it the caller's policies (a refusal
//! is audited by the runtime), `INSIGHT-NEXT-REQUEST` hands each data program `DS-<SOURCE>` its
//! part, the data programs give their rows with `INSIGHT-ROW`, and `INSIGHT-ANSWER` combines them.
//! Like the identity programs, it holds its groups itself rather than `COPY` them, from the same
//! item tables as the copybooks, so the two cannot drift.

/// The folder, under `backend/generated/`, these files are in.
pub const INSIGHTS_DIR: &str = "insights";
/// The data contract the copybooks describe.
pub const CONTRACT: u32 = 2;
/// The copybooks' file names.
pub const QUERY_COPYBOOK: &str = "INSIGHT-QUERY.cpy";
pub const REQUEST_COPYBOOK: &str = "INSIGHT-REQUEST.cpy";
pub const RESULT_COPYBOOK: &str = "INSIGHT-RESULT.cpy";
pub const ANSWER_COPYBOOK: &str = "INSIGHT-ANSWER.cpy";
/// The exported program, and its file.
pub const SERVICE: &str = "INSIGHT-SERVICE";
pub const SERVICE_FILE: &str = "insight-service.cbl";
/// The bytes of JSON one answer holds (`IA-JSON`). An answer is sent as a JSON string inside the reply, where escaping
/// can double it, and a Backend's frame is 1 MiB unless `max_frame_bytes` says otherwise: 256 KiB leaves room for both.
/// A larger answer leaves whole rows out and says so (`IA-STATUS` 10), never a cut row.
pub const JSON_WIDTH: u32 = 262_144;
/// The data program of a data source.
pub fn data_program(source: &str) -> String {
    format!("DS-{source}")
}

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
    item(5, "IS-BATCH-HANDLE", "9(9)", "INSIGHT-ROW's handle; \\N is NULL"),
];

const ANSWER: &[Item] = &[
    item(5, "IA-STATUS", "X(2)", "00 rows, 10 rows left out, 20 no rows, 90 refused or failed"),
    item(5, "IA-TRUNCATED", "X(1)", "Y when rows were left out to fit IA-JSON"),
    item(5, "IA-MESSAGE", "X(256)", "why, or what the service added"),
    item(5, "IA-STATEMENT", "X(16000)", "the statement run, in canonical SQL"),
    item(5, "IA-JSON-LEN", "9(9)", "the length of IA-JSON in use"),
    item(5, "IA-JSON", "X(262144)", "{\"columns\":[...],\"rows\":[[...]]}"),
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

/// `INSIGHT-ANSWER.cpy`: what INSIGHT-SERVICE answers the page.
pub fn answer_copybook() -> String {
    copybook("INSIGHT-ANSWER: what INSIGHT-SERVICE answers the page.", "INSIGHT-ANSWER", ANSWER)
}

/// The four copybooks, by file name, in the order above.
pub fn copybooks() -> [(&'static str, String); 4] {
    [(QUERY_COPYBOOK, query_copybook()), (REQUEST_COPYBOOK, request_copybook()), (RESULT_COPYBOOK, result_copybook()), (ANSWER_COPYBOOK, answer_copybook())]
}

/// What INSIGHT-SERVICE is generated from: the project's data sources and settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceSettings {
    /// The project folder as the running Backend sees it, the folder that holds `insights/`. The Build gives `.`: the
    /// IDE starts the Backend in the project folder, and a deployment puts `insights/` in the Backend's own.
    pub root: String,
    /// The names of the project's data sources (`.cdsrc`), each answered by `DS-<name>`.
    pub sources: Vec<String>,
    /// `[insights] max_rows_per_query`; 0 for no cap.
    pub max_rows: u32,
    /// The claims that hold the caller's groups, separated by commas: the identity settings' roles claims, as the server
    /// reads them for a role check.
    pub groups_claims: String,
}

/// A data source's name as the data program's: 2 to 29 capital letters, digits or hyphens, a letter first and not a
/// hyphen last, so `DS-<name>` is a COBOL word.
fn source_name_ok(name: &str) -> bool {
    let b = name.as_bytes();
    (2..=29).contains(&b.len()) && b[0].is_ascii_uppercase() && b[b.len() - 1] != b'-' && b.iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == b'-')
}

/// A literal's text, its quotes doubled.
fn literal(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

/// `insight-service.cbl`: the exported program that answers a page's statement (spec 117 §7.1, T16d).
///
/// - The query comes in (`USING`) and the answer goes out (`RETURNING`), so the reply carries the answer only.
/// - The project folder is [`ServiceSettings::root`].
/// - A data program must answer `IS-STATUS` 00 or 10; anything else, or a source this Backend has no program for, ends the
///   call with 90 and its words.
///
/// Refused: a data source's name that is not one ([`ServiceSettings::sources`]), or one named twice.
pub fn service_program(settings: &ServiceSettings) -> Result<String, String> {
    let mut sources: Vec<&str> = Vec::new();
    for s in &settings.sources {
        if !source_name_ok(s) {
            return Err(format!("“{s}” is not a data source's name: use 2 to 29 capital letters, digits or hyphens, a letter first and not a hyphen last"));
        }
        if sources.contains(&s.as_str()) {
            return Err(format!("the data source {s} is named twice"));
        }
        sources.push(s);
    }
    let groups = settings.groups_claims.split([',', ' ']).filter(|g| !g.is_empty()).collect::<Vec<_>>().join(",");
    let mut calls = String::new();
    for s in &sources {
        calls.push_str(&format!("                   WHEN {}\n                       CALL {} USING INSIGHT-REQUEST INSIGHT-RESULT\n", literal(s), literal(&data_program(s))));
    }
    calls.push_str("                   WHEN OTHER\n                       MOVE \"90\" TO IA-STATUS\n                       MOVE SPACES TO IA-MESSAGE\n                       STRING \"This Backend has no data program for the data source \" DELIMITED BY SIZE\n                           FUNCTION TRIM(IR-SOURCE) DELIMITED BY SIZE\n                           \"; build the project again.\" DELIMITED BY SIZE\n                           INTO IA-MESSAGE\n                       GOBACK\n");
    Ok(format!(
        r#"{banner}      *> INSIGHT-SERVICE: answers a Visual Insights page's statement (spec 117 §7.1).
       IDENTIFICATION DIVISION.
       PROGRAM-ID. {SERVICE}.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
{request}{result}       01 WS-HANDLE PIC 9(9).
       LINKAGE SECTION.
{query}{answer}
       PROCEDURE DIVISION USING INSIGHT-QUERY RETURNING INSIGHT-ANSWER.
       MAIN-PARA.
           INITIALIZE INSIGHT-ANSWER
           MOVE "N" TO IA-TRUNCATED
      *> The statement checked against its version, with the caller's policies; a refusal is audited by the runtime.
           COBOL::"INSIGHT-SQL-PARSE" ( INSIGHT-QUERY {root} {max_rows} {groups} IA-STATUS IA-MESSAGE IA-STATEMENT )
           IF IA-STATUS NOT = "00"
               GOBACK
           END-IF
      *> Each data source's part, to its data program; its rows go to the runner by handle.
           PERFORM NEXT-REQUEST
           PERFORM UNTIL WS-HANDLE = 0
               INITIALIZE INSIGHT-RESULT
               MOVE WS-HANDLE TO IS-BATCH-HANDLE
               EVALUATE IR-SOURCE
{calls}               END-EVALUATE
               IF IS-STATUS NOT = "00" AND IS-STATUS NOT = "10"
                   MOVE "90" TO IA-STATUS
                   MOVE SPACES TO IA-MESSAGE
                   STRING "DS-" DELIMITED BY SIZE
                       FUNCTION TRIM(IR-SOURCE) DELIMITED BY SIZE
                       " answered " DELIMITED BY SIZE
                       IS-STATUS DELIMITED BY SIZE
                       ": " DELIMITED BY SIZE
                       FUNCTION TRIM(IS-MESSAGE) DELIMITED BY SIZE
                       INTO IA-MESSAGE
                   GOBACK
               END-IF
               PERFORM NEXT-REQUEST
           END-PERFORM
      *> The rows joined, filtered, grouped, sorted and limited, as JSON that fits IA-JSON.
           COBOL::"INSIGHT-ANSWER" ( IA-STATUS IA-MESSAGE IA-JSON IA-JSON-LEN )
           IF IA-STATUS = "10"
               MOVE "Y" TO IA-TRUNCATED
           END-IF
           GOBACK.
       NEXT-REQUEST.
           COBOL::"INSIGHT-NEXT-REQUEST" ( INSIGHT-REQUEST WS-HANDLE ).
"#,
        banner = banner(),
        request = group("INSIGHT-REQUEST", REQUEST),
        result = group("INSIGHT-RESULT", RESULT),
        query = group("INSIGHT-QUERY", QUERY),
        answer = group("INSIGHT-ANSWER", ANSWER),
        root = literal(&settings.root),
        max_rows = settings.max_rows,
        groups = literal(&groups),
    ))
}

/// The `exports.toml` fragment: INSIGHT-SERVICE for any signed-in caller (the policies decide what each one sees), the
/// query read only.
pub fn exports_toml() -> String {
    let mut out: String = banner().lines().map(|l| format!("#{}\n", l.trim_start().trim_start_matches("*>"))).collect();
    out.push_str(&format!("\n[[export]]\nprogram = \"{SERVICE}\"\ndirections = [\"in\"]\n"));
    out
}

/// Every file of `backend/generated/insights/`, by name, in a fixed order: the four copybooks, the service and the
/// `exports.toml` fragment.
pub fn files(settings: &ServiceSettings) -> Result<Vec<(String, String)>, String> {
    let mut out: Vec<(String, String)> = copybooks().into_iter().map(|(n, t)| (n.to_string(), t)).collect();
    out.push((SERVICE_FILE.to_string(), service_program(settings)?));
    out.push(("exports.toml".to_string(), exports_toml()));
    Ok(out)
}
