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

// ── T17b: the data program of a SQL data source ─────────────────────────────────────────────────────────────────────

/// A data program's file in `backend/generated/insights/`: `ds-<name>.cbl`, lower case.
pub fn data_program_file(source: &str) -> String {
    format!("ds-{}.cbl", source.to_ascii_lowercase())
}

/// The bytes one row of a data program takes, its values escaped and separated (`WS-ROW`): 64 values of 1024 bytes,
/// escaping doubling them at most. A longer row ends the call with 90, never a cut row.
pub const ROW_WIDTH: u32 = 131_072;
/// The bytes of the SELECT a data program writes (`WS-STMT`).
pub const STATEMENT_WIDTH: u32 = 32_000;
/// The bytes of one physical column or expression.
const COLUMN_WIDTH: usize = 4_000;
/// The parameters one statement binds: the entries of `INCLUDE SQLDA`.
const MAX_PARAMETERS: u32 = 100;

/// `STRING <operands> … INTO <target> WITH POINTER <pointer>`, setting `WS-LONG` when it does not fit.
fn append(indent: usize, target: &str, pointer: &str, operands: &[&str]) -> String {
    let pad = " ".repeat(indent);
    let mut out = format!("{pad}STRING");
    for (i, o) in operands.iter().enumerate() {
        if i == 0 {
            out.push_str(&format!(" {o} DELIMITED BY SIZE\n"));
        } else {
            out.push_str(&format!("{pad}    {o} DELIMITED BY SIZE\n"));
        }
    }
    out.push_str(&format!("{pad}    INTO {target} WITH POINTER {pointer}\n{pad}    ON OVERFLOW MOVE \"Y\" TO WS-LONG\n{pad}END-STRING\n"));
    out
}

fn sql(indent: usize, operands: &[&str]) -> String {
    append(indent, "WS-STMT", "WS-STMT-PTR", operands)
}

fn row(indent: usize, operands: &[&str]) -> String {
    append(indent, "WS-ROW", "WS-ROW-PTR", operands)
}

/// A project SQL Connection's name as `CONNECT TO` reads a name: letters, digits, `-` and `_`, so it is never taken for a
/// path or a connection string (A2: a data source names a connection, never a database).
fn connection_name_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Physical SQL text (a table, a column or an expression of the `.cdsrc`): one line, no control character, short enough
/// for its item.
fn physical_ok(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= COLUMN_WIDTH && !text.chars().any(char::is_control)
}

/// `ds-<name>.cbl` for a SQL data source (spec 117 §7.3, T17b): the data program INSIGHT-SERVICE calls with the source's
/// part of a query (`INSIGHT-REQUEST`), which reads the rows with `EXEC SQL` through the source's SQL Connection and hands
/// each to the runner with `COBOL::"INSIGHT-ROW"`.
///
/// - **SQL text.** The only text it sends is its own: `SELECT <columns> FROM <table>`, where each logical field the request
///   names is looked up in the `.cdsrc`'s columns, written into the program. A field the source does not have answers 90.
///   Nothing from the request becomes SQL text; every value is a `?` parameter, bound through the SQL descriptor area.
/// - **What is pushed down.** `EQ` and `IN` filters on **text** columns become `WHERE <column> IN (?, …)`. A value bound as
///   text compares portably only with text (PostgreSQL refuses `integer = text`), and the runner applies every filter
///   again, so a filter left with the runner costs rows read, never a wrong answer. `IR-LIMIT` becomes `LIMIT n` only
///   when every filter was pushed: a limit before a filter the database did not apply would drop rows that match.
///   `IS-PUSHED-DOWN` is `Y` when every filter was pushed.
/// - **Rows.** Each value as text, NULL as `\N`, a tab, line break, carriage return or backslash escaped (T17a).
/// - **Failures.** `IS-STATUS` 90 with words that name the data source and the `SQLSTATE`, never a table or column of the
///   database; the database's own message is `DISPLAY`ed for the developer.
/// - **The connection** is opened for the call and closed before it returns, on every path.
///
/// Refused: a source that is not SQL, a connection name that is not one, or physical text that cannot be written.
pub fn sql_data_program(ds: &cobolt_insight::model::DataSource) -> Result<String, String> {
    use cobolt_insight::model::{ColumnType, SourceKind};
    if ds.kind != SourceKind::Sql {
        return Err(format!("the data source {} is not a SQL source", ds.name));
    }
    if !source_name_ok(&ds.name) {
        return Err(format!("“{}” is not a data source's name: use 2 to 29 capital letters, digits or hyphens, a letter first and not a hyphen last", ds.name));
    }
    let name = ds.name.as_str();
    let connection = ds.connection.as_deref().unwrap_or_default();
    if !connection_name_ok(connection) {
        return Err(format!("the data source {name} names the SQL Connection “{connection}”: a connection's name is letters, digits, - and _"));
    }
    let table = ds.table.from.as_deref().unwrap_or_default();
    if !physical_ok(table) {
        return Err(format!("the data source {name} reads the table “{table}”, which cannot be written into its program: one line of at most {COLUMN_WIDTH} characters"));
    }
    let mut columns = String::new();
    for c in &ds.table.columns {
        let physical = c.from.as_deref().unwrap_or(&c.name);
        if !physical_ok(physical) {
            return Err(format!("the column {} of the data source {name} reads “{physical}”, which cannot be written into its program: one line of at most {COLUMN_WIDTH} characters", c.name));
        }
        columns.push_str(&format!(
            "               WHEN {}\n                   MOVE {} TO WS-COLUMN\n                   MOVE \"{}\" TO WS-TEXT\n",
            literal(&c.name),
            literal(physical),
            if c.kind == ColumnType::Text { "Y" } else { "N" }
        ));
    }
    let suffix = name.replace('-', "_");
    let (alias, statement, cursor) = (format!("DS_{suffix}"), format!("DSS_{suffix}"), format!("DSC_{suffix}"));
    let words = |text: String| literal(&text);
    Ok(format!(
        r#"{banner}      *> DS-{name}: the data program of the SQL data source {name}, through the project's SQL Connection
      *> {connection} (spec 117 §7.3). Only the columns below become SQL text; every value is a parameter.
       IDENTIFICATION DIVISION.
       PROGRAM-ID. DS-{name}.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
           EXEC SQL INCLUDE SQLCA END-EXEC.
           EXEC SQL INCLUDE SQLDA END-EXEC.
       01 WS-STMT PIC X({STATEMENT_WIDTH}).
       01 WS-STMT-PTR PIC 9(9).
       01 WS-NAME PIC X(30).
       01 WS-COLUMN PIC X({COLUMN_WIDTH}).
       01 WS-TEXT PIC X(1).
       01 WS-F PIC 9(3).
       01 WS-V PIC 9(3).
       01 WS-N PIC 9(3).
       01 WS-PARAMS PIC 9(3).
       01 WS-PUSHED PIC 9(3).
       01 WS-WHERE PIC X(1).
       01 WS-ITEM PIC X(256).
       01 WS-AT PIC 9(5).
       01 WS-LIMIT PIC Z(8)9.
       01 WS-ROW PIC X({ROW_WIDTH}).
       01 WS-ROW-PTR PIC 9(9).
       01 WS-ROW-USED PIC 9(9) VALUE 0.
       01 WS-ROW-STATUS PIC X(2).
       01 WS-VALUE PIC X(1024).
       01 WS-VALUE-LEN PIC 9(5).
       01 WS-PIECE PIC X(1024).
       01 WS-PIECE-LEN PIC 9(5).
       01 WS-DELIM PIC X(1).
       01 WS-SPECIAL PIC 9(5).
       01 WS-LONG PIC X(1).
       01 WS-CONNECTED PIC X(1).
       01 WS-OPEN PIC X(1).
       01 WS-DONE PIC X(1).
       LINKAGE SECTION.
{request}{result}
       PROCEDURE DIVISION USING INSIGHT-REQUEST INSIGHT-RESULT.
       MAIN-PARA.
           MOVE "00" TO IS-STATUS
           MOVE SPACES TO IS-MESSAGE
           MOVE "N" TO IS-PUSHED-DOWN WS-LONG WS-CONNECTED WS-OPEN
           PERFORM WRITE-SELECT
           IF IS-STATUS = "00"
               PERFORM WRITE-WHERE
           END-IF
           IF IS-STATUS = "00" AND WS-LONG = "Y"
               MOVE "90" TO IS-STATUS
               MOVE {too_long} TO IS-MESSAGE
           END-IF
           IF IS-STATUS = "00"
               PERFORM READ-ROWS
           END-IF
           PERFORM FINISH
           GOBACK.
      *> SELECT <the request's fields, as the source's columns> FROM <the source's table>.
       WRITE-SELECT.
           MOVE SPACES TO WS-STMT
           MOVE 1 TO WS-STMT-PTR
{sql_select}           PERFORM VARYING WS-F FROM 1 BY 1 UNTIL WS-F > IR-FIELD-COUNT OR IS-STATUS NOT = "00"
               MOVE IR-FIELD (WS-F) TO WS-NAME
               PERFORM FIND-COLUMN
               IF IS-STATUS = "00"
                   IF WS-F > 1
{sql_comma}                   END-IF
{sql_column}               END-IF
           END-PERFORM
{sql_from}           CONTINUE.
      *> The column a logical field reads, and whether it is text; 90 for a field the source does not have.
       FIND-COLUMN.
           MOVE "N" TO WS-TEXT
           EVALUATE WS-NAME
{columns}               WHEN OTHER
                   MOVE "90" TO IS-STATUS
                   MOVE SPACES TO IS-MESSAGE
                   STRING {no_column} DELIMITED BY SIZE
                       FUNCTION TRIM (WS-NAME) DELIMITED BY SIZE
                       "." DELIMITED BY SIZE
                       INTO IS-MESSAGE
                   END-STRING
           END-EVALUATE.
      *> EQ and IN filters on text columns, as parameters; a LIMIT only when every filter was pushed.
       WRITE-WHERE.
           MOVE 0 TO WS-PARAMS WS-PUSHED
           MOVE "N" TO WS-WHERE
           PERFORM VARYING WS-F FROM 1 BY 1 UNTIL WS-F > IR-FILTER-COUNT OR IS-STATUS NOT = "00"
               MOVE IR-F-FIELD (WS-F) TO WS-NAME
               PERFORM FIND-COLUMN
               IF IS-STATUS = "00" AND WS-TEXT = "Y"
                  AND (IR-F-OP (WS-F) = "EQ" OR IR-F-OP (WS-F) = "IN")
                   MOVE 0 TO WS-N
                   INSPECT IR-F-VALUE (WS-F) TALLYING WS-N FOR ALL X"09"
                   ADD 1 TO WS-N
                   IF WS-PARAMS + WS-N NOT > {MAX_PARAMETERS}
                       PERFORM PUSH-FILTER
                   END-IF
               END-IF
           END-PERFORM
           IF IS-STATUS = "00" AND WS-PUSHED = IR-FILTER-COUNT
               MOVE "Y" TO IS-PUSHED-DOWN
               IF IR-LIMIT > 0
                   MOVE IR-LIMIT TO WS-LIMIT
{sql_limit}               END-IF
           END-IF.
       PUSH-FILTER.
           IF WS-WHERE = "N"
{sql_where}               MOVE "Y" TO WS-WHERE
           ELSE
{sql_and}           END-IF
{sql_in}           MOVE 1 TO WS-AT
           PERFORM VARYING WS-V FROM 1 BY 1 UNTIL WS-V > WS-N
               MOVE SPACES TO WS-ITEM
               UNSTRING IR-F-VALUE (WS-F) DELIMITED BY X"09" INTO WS-ITEM WITH POINTER WS-AT
               END-UNSTRING
               ADD 1 TO WS-PARAMS
               MOVE WS-ITEM TO SQLDA-VALUE (WS-PARAMS)
               MOVE 0 TO SQLDA-IND (WS-PARAMS)
               IF WS-V > 1
{sql_next}               ELSE
{sql_first}               END-IF
           END-PERFORM
{sql_close}           ADD 1 TO WS-PUSHED.
      *> Connect, prepare, open with the parameters, and hand each row to the runner.
       READ-ROWS.
           PERFORM VARYING WS-V FROM 1 BY 1 UNTIL WS-V > {MAX_PARAMETERS}
               SET SQLDA-DATA (WS-V) TO NULL
               SET SQLDA-IND-PTR (WS-V) TO NULL
           END-PERFORM
           EXEC SQL CONNECT TO '{connection}' AS {alias} END-EXEC
           IF SQLSTATE NOT = "00000"
               PERFORM SQL-FAILED
           ELSE
               MOVE "Y" TO WS-CONNECTED
               EXEC SQL PREPARE {statement} FROM :WS-STMT END-EXEC
               IF SQLSTATE NOT = "00000"
                   PERFORM SQL-FAILED
               END-IF
           END-IF
           EXEC SQL DECLARE {cursor} CURSOR FOR {statement} END-EXEC
           IF IS-STATUS = "00"
               MOVE WS-PARAMS TO SQLDA-COUNT
               EXEC SQL OPEN {cursor} USING DESCRIPTOR SQLDA END-EXEC
               IF SQLSTATE NOT = "00000"
                   PERFORM SQL-FAILED
               ELSE
                   MOVE "Y" TO WS-OPEN
               END-IF
           END-IF
           IF IS-STATUS = "00"
               MOVE IR-FIELD-COUNT TO SQLDA-COUNT
               MOVE "N" TO WS-DONE
               PERFORM UNTIL WS-DONE = "Y"
                   EXEC SQL FETCH {cursor} USING DESCRIPTOR SQLDA END-EXEC
                   EVALUATE SQLSTATE
                       WHEN "00000"
                           PERFORM HAND-ROW
                       WHEN "02000"
                           MOVE "Y" TO WS-DONE
                       WHEN "01004"
                           MOVE "90" TO IS-STATUS
                           MOVE {value_too_long} TO IS-MESSAGE
                       WHEN OTHER
                           PERFORM SQL-FAILED
                   END-EVALUATE
                   IF IS-STATUS NOT = "00"
                       MOVE "Y" TO WS-DONE
                   END-IF
               END-PERFORM
           END-IF.
      *> One row: its values separated by X"09", NULL as \N, a tab, line break, carriage return or backslash escaped.
       HAND-ROW.
           IF WS-ROW-USED > 0
               MOVE SPACES TO WS-ROW (1:WS-ROW-USED)
           END-IF
           MOVE 1 TO WS-ROW-PTR
           PERFORM VARYING WS-V FROM 1 BY 1 UNTIL WS-V > IR-FIELD-COUNT OR WS-LONG = "Y"
               IF WS-V > 1
{row_tab}               END-IF
               IF SQLDA-IND (WS-V) < 0
{row_null}               ELSE
                   MOVE SQLDA-VALUE (WS-V) TO WS-VALUE
      *> Its length without the field's trailing spaces (FUNCTION TRIM would take leading ones, tabs and line breaks too).
                   MOVE FUNCTION REVERSE (WS-VALUE) TO WS-PIECE
                   MOVE 0 TO WS-VALUE-LEN
                   INSPECT WS-PIECE TALLYING WS-VALUE-LEN FOR LEADING SPACES
                   COMPUTE WS-VALUE-LEN = 1024 - WS-VALUE-LEN
                   MOVE 0 TO WS-SPECIAL
                   INSPECT WS-VALUE TALLYING WS-SPECIAL FOR ALL X"09" ALL X"0A" ALL X"0D" ALL "\"
                   IF WS-SPECIAL > 0
                       PERFORM ESCAPE-VALUE
                   ELSE
                       IF WS-VALUE-LEN > 0
{row_value}                       END-IF
                   END-IF
               END-IF
           END-PERFORM
           COMPUTE WS-ROW-USED = WS-ROW-PTR - 1
           IF WS-LONG = "Y"
               MOVE {ROW_WIDTH} TO WS-ROW-USED
               MOVE "90" TO IS-STATUS
               MOVE {row_too_long} TO IS-MESSAGE
           ELSE
               COBOL::"INSIGHT-ROW" ( IS-BATCH-HANDLE WS-ROW WS-ROW-STATUS )
               IF WS-ROW-STATUS NOT = "00"
                   MOVE "90" TO IS-STATUS
                   MOVE {row_refused} TO IS-MESSAGE
               END-IF
           END-IF.
       ESCAPE-VALUE.
           MOVE 1 TO WS-AT
           PERFORM UNTIL WS-AT > WS-VALUE-LEN OR WS-LONG = "Y"
               MOVE SPACE TO WS-DELIM
               MOVE 0 TO WS-PIECE-LEN
               UNSTRING WS-VALUE (1:WS-VALUE-LEN) DELIMITED BY X"09" OR X"0A" OR X"0D" OR "\"
                   INTO WS-PIECE DELIMITER IN WS-DELIM COUNT IN WS-PIECE-LEN
                   WITH POINTER WS-AT
               END-UNSTRING
               IF WS-PIECE-LEN > 0
{row_piece}               END-IF
               EVALUATE WS-DELIM
                   WHEN X"09"
{row_t}                   WHEN X"0A"
{row_n}                   WHEN X"0D"
{row_r}                   WHEN "\"
{row_backslash}               END-EVALUATE
           END-PERFORM.
      *> 90 in the source's words; the database's own message, which may name its tables, only to DISPLAY.
       SQL-FAILED.
           MOVE "90" TO IS-STATUS
           MOVE SPACES TO IS-MESSAGE
           STRING {failed} DELIMITED BY SIZE
               SQLSTATE DELIMITED BY SIZE
               ")." DELIMITED BY SIZE
               INTO IS-MESSAGE
           END-STRING
           DISPLAY "DS-{name}: SQLSTATE " SQLSTATE " " FUNCTION TRIM (SQLCA-MESSAGE).
      *> The cursor and the connection closed on every path.
       FINISH.
           IF WS-OPEN = "Y"
               EXEC SQL CLOSE {cursor} END-EXEC
               MOVE "N" TO WS-OPEN
           END-IF
           IF WS-CONNECTED = "Y"
               EXEC SQL DISCONNECT {alias} END-EXEC
               MOVE "N" TO WS-CONNECTED
           END-IF.
"#,
        banner = banner(),
        request = group("INSIGHT-REQUEST", REQUEST),
        result = group("INSIGHT-RESULT", RESULT),
        too_long = words(format!("The statement for the data source {name} is longer than {STATEMENT_WIDTH} characters; ask for fewer fields or values.")),
        no_column = words(format!("The data source {name} has no field ")),
        value_too_long = words(format!("A value of the data source {name} is longer than the 1024 characters a data program reads.")),
        row_too_long = words(format!("A row of the data source {name} is longer than the {ROW_WIDTH} bytes a data program hands back; ask for fewer fields.")),
        row_refused = words(format!("The Backend refused a row of the data source {name}: more rows than one call takes, or a handle that is not this call's.")),
        failed = words(format!("The data source {name} could not be read (SQLSTATE ")),
        sql_select = sql(11, &["\"SELECT \""]),
        sql_comma = sql(23, &["\", \""]),
        sql_column = sql(19, &["FUNCTION TRIM (WS-COLUMN)"]),
        sql_from = sql(11, &["\" FROM \"", &literal(table)]),
        sql_limit = sql(19, &["\" LIMIT \"", "FUNCTION TRIM (WS-LIMIT)"]),
        sql_where = sql(15, &["\" WHERE \""]),
        sql_and = sql(15, &["\" AND \""]),
        sql_in = sql(11, &["FUNCTION TRIM (WS-COLUMN)", "\" IN (\""]),
        sql_next = sql(19, &["\", ?\""]),
        sql_first = sql(19, &["\"?\""]),
        sql_close = sql(11, &["\")\""]),
        row_tab = row(19, &["X\"09\""]),
        row_null = row(19, &["\"\\N\""]),
        row_value = row(27, &["WS-VALUE (1:WS-VALUE-LEN)"]),
        row_piece = row(19, &["WS-PIECE (1:WS-PIECE-LEN)"]),
        row_t = row(23, &["\"\\t\""]),
        row_n = row(23, &["\"\\n\""]),
        row_r = row(23, &["\"\\r\""]),
        row_backslash = row(23, &["\"\\\\\""]),
    ))
}
