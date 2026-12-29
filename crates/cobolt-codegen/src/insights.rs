// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The Visual Insights backend (spec 117 §7): the data contract's copybooks (§7.2), written by
//! the Build into `backend/generated/insights/` with the generated-code banner and rewritten
//! whole, like the identity programs' `AUTH-GROUPS.cpy`.
//!
//! - `INSIGHT-QUERY` (contract 3): what the page sends, the visual it asks for and the filters that
//!   reach it as field names and values. No statement: the Backend builds it (T39b).
//! - `INSIGHT-REQUEST` (contract 1): the parsed form INSIGHT-SERVICE hands each data program, so
//!   contract-1 data programs, hand-written ones included, keep working.
//! - `INSIGHT-RESULT`: what a data program answers.
//! - `INSIGHT-ANSWER`: what INSIGHT-SERVICE answers the page (T16d): the status, the message and the
//!   rows as JSON. The statement run stays in the service's own storage (T39b).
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
//! builds the visual's statement from its version and the page's filters, checks it and gives it
//! the caller's policies (a refusal is audited by the runtime), `INSIGHT-NEXT-REQUEST` hands each data program `DS-<SOURCE>` its
//! part, the data programs give their rows with `INSIGHT-ROW`, and `INSIGHT-ANSWER` combines them.
//! Like the identity programs, it holds its groups itself rather than `COPY` them, from the same
//! item tables as the copybooks, so the two cannot drift.

use cobolt_forms::connections::{AwsConnection, RestConnection};

/// The folder, under `backend/generated/`, these files are in.
pub const INSIGHTS_DIR: &str = "insights";
/// The data contract the copybooks describe.
pub const CONTRACT: u32 = 3;
/// The copybooks' file names.
pub const QUERY_COPYBOOK: &str = "INSIGHT-QUERY.cpy";
pub const REQUEST_COPYBOOK: &str = "INSIGHT-REQUEST.cpy";
pub const RESULT_COPYBOOK: &str = "INSIGHT-RESULT.cpy";
pub const ANSWER_COPYBOOK: &str = "INSIGHT-ANSWER.cpy";
pub const PRINT_REQUEST_COPYBOOK: &str = "INSIGHT-PRINT-REQUEST.cpy";
pub const PRINT_RESULT_COPYBOOK: &str = "INSIGHT-PRINT-RESULT.cpy";
/// What a subscription's program receives (§13), which the developer writes.
pub const DELIVERY_COPYBOOK: &str = "INSIGHT-DELIVERY.cpy";
/// The program that prints a page (T83), and its file. A program of the Backend calls it; no page can.
pub const PRINT: &str = "INSIGHT-PRINT";
pub const PRINT_FILE: &str = "insight-print.cbl";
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
    item(5, "IQ-CONTRACT", "9(3)", "3"),
    item(5, "IQ-INSIGHT", "X(64)", "the insight's id"),
    item(5, "IQ-VERSION", "X(16)", "draft or the version number"),
    item(5, "IQ-PAGE", "X(64)", "the page's id"),
    item(5, "IQ-VISUAL", "X(64)", "the visual's id, or the paper row source"),
    item(5, "IQ-FILTERS-LEN", "9(6)", "the length of IQ-FILTERS in use"),
    item(5, "IQ-FILTERS", "X(16000)", "the slicers and selections, JSON"),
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
    item(5, "IA-JSON-LEN", "9(9)", "the length of IA-JSON in use"),
    item(5, "IA-JSON", "X(262144)", "{\"columns\":[...],\"rows\":[[...]]}"),
];

const PRINT_REQUEST: &[Item] = &[
    item(5, "IP-VERSION", "X(16)", "live when blank, a version number, or draft"),
    item(5, "IP-FOLDER", "X(256)", "in data/: a folder, or a .pdf file; its own when blank"),
    item(5, "IP-SPLIT-BY", "X(30)", "a file for each value of this field"),
    item(5, "IP-LANGUAGE", "X(16)", "how numbers and dates are written; en-US when blank"),
    item(5, "IP-FILTER-COUNT", "9(3)", ""),
    table(5, "IP-FILTER", "", 16, ""),
    item(10, "IP-F-FIELD", "X(30)", ""),
    item(10, "IP-F-VALUES", "X(256)", "values separated by commas, or FROM..TO"),
    item(5, "IP-PARAM-COUNT", "9(3)", ""),
    table(5, "IP-PARAM", "", 16, ""),
    item(10, "IP-P-NAME", "X(30)", "a parameter of the insight"),
    item(10, "IP-P-VALUES", "X(256)", "its value, or values separated by commas"),
];

const PRINT_RESULT: &[Item] = &[
    item(5, "IT-STATUS", "X(2)", "00 printed, 20 no rows to split, 90 refused or failed"),
    item(5, "IT-MESSAGE", "X(256)", "why, or what did not print as asked"),
    item(5, "IT-SHEETS", "9(9)", ""),
    item(5, "IT-FILES", "9(9)", ""),
    item(5, "IT-PATH", "X(256)", "the file, or the folder of a split"),
];

/// `cobolt_insight::subscribe::Delivery` writes it; a test holds the two together.
const DELIVERY: &[Item] = &[
    item(5, "IV-SUBSCRIPTION", "X(64)", ""),
    item(5, "IV-RECIPIENT", "X(256)", "the name of its recipient"),
    item(5, "IV-INSIGHT", "X(64)", ""),
    item(5, "IV-VERSION", "X(16)", "a version number, or draft"),
    item(5, "IV-PAGE", "X(64)", "the name on the page's tab"),
    item(5, "IV-TIME", "X(16)", "the time it is for: 2026-12-28 07:30"),
    item(5, "IV-ALERT", "X", "Y when its condition holds, N for a page with none"),
    item(5, "IV-ROWS", "9(9)", ""),
    item(5, "IV-FILE-COUNT", "9(3)", ""),
    table(5, "IV-FILE", "X(512)", 50, "whole paths"),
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

/// `INSIGHT-QUERY.cpy`: what the page sends (contract 3).
pub fn query_copybook() -> String {
    copybook("INSIGHT-QUERY (contract 3): the visual a page asks for, and its filters as values.", "INSIGHT-QUERY", QUERY)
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

/// `INSIGHT-PRINT-REQUEST.cpy`: what a program asks INSIGHT-PRINT for.
pub fn print_request_copybook() -> String {
    copybook("INSIGHT-PRINT-REQUEST: how INSIGHT-PRINT prints a page.", "INSIGHT-PRINT-REQUEST", PRINT_REQUEST)
}

/// `INSIGHT-PRINT-RESULT.cpy`: what INSIGHT-PRINT answers.
pub fn print_result_copybook() -> String {
    copybook("INSIGHT-PRINT-RESULT: what INSIGHT-PRINT wrote, or why it wrote nothing.", "INSIGHT-PRINT-RESULT", PRINT_RESULT)
}

/// `INSIGHT-DELIVERY.cpy`: what a subscription hands the program that sends it.
pub fn delivery_copybook() -> String {
    copybook("INSIGHT-DELIVERY: a subscription's files, for the program its deliver names.", "INSIGHT-DELIVERY", DELIVERY)
}

/// The seven copybooks, by file name, in the order above.
pub fn copybooks() -> [(&'static str, String); 7] {
    [
        (QUERY_COPYBOOK, query_copybook()),
        (REQUEST_COPYBOOK, request_copybook()),
        (RESULT_COPYBOOK, result_copybook()),
        (ANSWER_COPYBOOK, answer_copybook()),
        (PRINT_REQUEST_COPYBOOK, print_request_copybook()),
        (PRINT_RESULT_COPYBOOK, print_result_copybook()),
        (DELIVERY_COPYBOOK, delivery_copybook()),
    ]
}

/// What INSIGHT-SERVICE is generated from: the project's data sources and settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceSettings {
    /// The project folder as the running Backend sees it, the folder that holds `insights/`. The Build gives `.`, which
    /// the runtime resolves against the Backend's anchor, as every relative file path (plan P5): `rcrun backend run` sets
    /// it to the project folder; a deployment's is the deployment's (M8).
    pub root: String,
    /// The names of the project's data sources (`.cdsrc`), each answered by `DS-<name>`.
    pub sources: Vec<String>,
    /// `[insights] max_rows_per_query`; 0 for no cap.
    pub max_rows: u32,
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

/// `insight-service.cbl`: the exported program that answers a page's request for one visual (spec 117 §7.1, T16d,
/// T39b).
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
    let mut calls = String::new();
    for s in &sources {
        calls.push_str(&format!("                   WHEN {}\n                       CALL {} USING INSIGHT-REQUEST INSIGHT-RESULT\n", literal(s), literal(&data_program(s))));
    }
    calls.push_str("                   WHEN OTHER\n                       MOVE \"90\" TO IA-STATUS\n                       MOVE SPACES TO IA-MESSAGE\n                       STRING \"This Backend has no data program for the data source \" DELIMITED BY SIZE\n                           FUNCTION TRIM(IR-SOURCE) DELIMITED BY SIZE\n                           \"; build the project again.\" DELIMITED BY SIZE\n                           INTO IA-MESSAGE\n                       GOBACK\n");
    Ok(format!(
        r#"{banner}      *> INSIGHT-SERVICE: answers a Visual Insights page's request for one visual (spec 117 §7.1).
       IDENTIFICATION DIVISION.
       PROGRAM-ID. {SERVICE}.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
{request}{result}       01 WS-HANDLE PIC 9(9).
      *> The statement run: the Backend's own, never in the answer.
       01 WS-STATEMENT PIC X(16000).
       LINKAGE SECTION.
{query}{answer}
       PROCEDURE DIVISION USING INSIGHT-QUERY RETURNING INSIGHT-ANSWER.
       MAIN-PARA.
           INITIALIZE INSIGHT-ANSWER
           MOVE "N" TO IA-TRUNCATED
      *> The visual's statement, built from its version and the page's filters, checked, with the caller's policies;
      *> a refusal is audited by the runtime.
      *> No groups claims: the caller's groups are the roles the Backend resolved from its identity settings.
           COBOL::"INSIGHT-SQL-PARSE" ( INSIGHT-QUERY {root} {max_rows} " " IA-STATUS IA-MESSAGE WS-STATEMENT )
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
    ))
}

/// `insight-print.cbl`: a page printed as PDF files from a program of the Backend (spec 117 §12.7, T83).
///
/// - The rows come from INSIGHT-SERVICE, called here as a page calls it, so they are the ones the caller's identity may see.
/// - It is not exported: a page asks a program of the developer's, which decides what may be printed.
/// - The project folder is `root`, as INSIGHT-SERVICE's; the files go under the Backend's `data` folder only.
pub fn print_program(root: &str) -> String {
    format!(
        r#"{banner}      *> INSIGHT-PRINT: prints a page of an insight as PDF files, with the rows the caller may see
      *> (spec 117 §12.7).
       IDENTIFICATION DIVISION.
       PROGRAM-ID. {PRINT}.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
{query}{answer}       LINKAGE SECTION.
       01 LK-INSIGHT PIC X(64).
       01 LK-PAGE PIC X(64).
       01 LK-FORMAT PIC X(3).
{request}{result}
       PROCEDURE DIVISION USING LK-INSIGHT LK-PAGE LK-FORMAT INSIGHT-PRINT-REQUEST INSIGHT-PRINT-RESULT.
       MAIN-PARA.
           INITIALIZE INSIGHT-PRINT-RESULT
           COBOL::"INSIGHT-PRINT-OPEN" ( LK-INSIGHT LK-PAGE LK-FORMAT INSIGHT-PRINT-REQUEST {root} INSIGHT-QUERY IT-STATUS IT-MESSAGE )
      *> The rows, as many at a time as an answer holds.
           PERFORM UNTIL IT-STATUS NOT = "00"
               CALL "{SERVICE}" USING INSIGHT-QUERY RETURNING INSIGHT-ANSWER
               COBOL::"INSIGHT-PRINT-ROWS" ( IA-STATUS IA-MESSAGE IA-JSON INSIGHT-QUERY IT-STATUS IT-MESSAGE )
           END-PERFORM
           IF IT-STATUS = "10"
               COBOL::"INSIGHT-PRINT-WRITE" ( IT-STATUS IT-MESSAGE IT-SHEETS IT-FILES IT-PATH )
           END-IF
           GOBACK.
"#,
        banner = banner(),
        query = group("INSIGHT-QUERY", QUERY),
        answer = group("INSIGHT-ANSWER", ANSWER),
        request = group("INSIGHT-PRINT-REQUEST", PRINT_REQUEST),
        result = group("INSIGHT-PRINT-RESULT", PRINT_RESULT),
        root = literal(root),
    )
}

/// The `exports.toml` fragment: INSIGHT-SERVICE for any signed-in caller (the policies decide what each one sees), the
/// query read only.
pub fn exports_toml() -> String {
    let mut out: String = banner().lines().map(|l| format!("#{}\n", l.trim_start().trim_start_matches("*>"))).collect();
    out.push_str(&format!("\n[[export]]\nprogram = \"{SERVICE}\"\ndirections = [\"in\"]\n"));
    out
}

/// Every file of `backend/generated/insights/`, by name, in a fixed order: the seven copybooks, the service, the program
/// that prints and the `exports.toml` fragment.
pub fn files(settings: &ServiceSettings) -> Result<Vec<(String, String)>, String> {
    let mut out: Vec<(String, String)> = copybooks().into_iter().map(|(n, t)| (n.to_string(), t)).collect();
    out.push((SERVICE_FILE.to_string(), service_program(settings)?));
    out.push((PRINT_FILE.to_string(), print_program(&settings.root)));
    out.push(("exports.toml".to_string(), exports_toml()));
    Ok(out)
}

// ── T19: the folder, from the project ───────────────────────────────────────────────────────────────────────────────

/// The project folder a draft's data sources are in.
pub const DATASOURCES_DIR: &str = "insights/datasources";

/// A project's Visual Insights as the Build reads them from its manifest (T19).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectInsights {
    /// The project folder: the `.cdsrc` paths, and an indexed source's `.cidx`, are relative to it.
    pub project_dir: std::path::PathBuf,
    /// `[files] datasources`: the `.cdsrc` files, as project paths.
    pub datasources: Vec<String>,
    /// `[insights] max_rows_per_query`.
    pub max_rows: u32,
    /// `[[integrations.rest_connections]]`: what a REST source names.
    pub rest: Vec<RestConnection>,
    /// `[[integrations.aws_connections]]`: what a file on S3 names.
    pub aws: Vec<AwsConnection>,
}

/// Every file of `backend/generated/insights/` for `project`, by name: [`files`], then each data source's program
/// ([`data_program_file`]) in the manifest's order.
///
/// - The service's root is `.`, resolved against the Backend's anchor (plan P5).
/// - A data source's file is `<name>.cdsrc`, so its data program can be found from its name.
/// - An indexed source's `.cidx` is read from the project.
///
/// Refused, naming the file: a `.cdsrc` outside [`DATASOURCES_DIR`], one that cannot be read or is not one, a file not
/// named for its source, two sources of one name, and whatever its data program refuses.
pub fn project_files(project: &ProjectInsights) -> Result<Vec<(String, String)>, String> {
    use cobolt_insight::model::{DataSource, SourceKind};
    let mut sources: Vec<String> = Vec::new();
    let mut programs: Vec<(String, String)> = Vec::new();
    for rel in &project.datasources {
        // Where the service reads a draft's sources (`cobolt_insight::service`), so the two always agree.
        let path = std::path::Path::new(rel);
        let in_folder = path.parent() == Some(std::path::Path::new(DATASOURCES_DIR)) && path.components().all(|c| matches!(c, std::path::Component::Normal(_)));
        if !in_folder {
            return Err(format!("{rel}: a data source belongs in {DATASOURCES_DIR}/, where the Backend reads it"));
        }
        let text = std::fs::read_to_string(project.project_dir.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
        let ds = DataSource::from_toml(&text).map_err(|e| format!("{rel}: {e}"))?;
        let stem = std::path::Path::new(rel).file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if stem != ds.name {
            return Err(format!("{rel} defines the data source {}: name the file {}.cdsrc", ds.name, ds.name));
        }
        if sources.contains(&ds.name) {
            return Err(format!("{rel}: the data source {} is defined twice", ds.name));
        }
        let program = match ds.kind {
            SourceKind::Sql => sql_data_program(&ds),
            SourceKind::Csv | SourceKind::Json | SourceKind::Excel | SourceKind::Parquet if ds.on_s3() => s3_data_program(&ds, &project.aws),
            SourceKind::Csv => csv_data_program(&ds),
            SourceKind::Program => program_data_program(&ds),
            SourceKind::Json | SourceKind::Excel | SourceKind::Parquet => file_data_program(&ds),
            SourceKind::Rest => rest_data_program(&ds, &project.rest),
            SourceKind::Indexed => {
                let cidx = ds.cidx.as_deref().ok_or_else(|| format!("{rel}: an indexed data source names its .cidx"))?;
                let def = cobolt_indexed::load_indexed(project.project_dir.join(cidx)).map_err(|e| format!("{rel}: its .cidx {cidx} cannot be read: {e}"))?;
                indexed_data_program(&ds, &def)
            }
        }
        .map_err(|e| format!("{rel}: {e}"))?;
        programs.push((data_program_file(&ds.name), program));
        sources.push(ds.name);
    }
    // Spec 118 T19: each materialized flow's extract, read by a CSV data program of its own, `DS-X-<FLOW>`.
    for ds in cobolt_insight::service::materialized_sources(&project.project_dir) {
        if sources.contains(&ds.name) {
            return Err(format!("the data source {} has the name of the materialized query {}'s extract: rename the data source", ds.name, ds.table.name));
        }
        let program = extract_data_program(&ds).map_err(|e| format!("the materialized query {}: {e}", ds.table.name))?;
        programs.push((data_program_file(&ds.name), program));
        sources.push(ds.name);
    }
    let mut out = files(&ServiceSettings { root: ".".into(), sources, max_rows: project.max_rows })?;
    out.extend(programs);
    Ok(out)
}

/// Bring `backend/generated/insights/` in line with `project` (T19): written whole while the project has insights,
/// removed once it has none (`None`), but for the data contract's two copybooks while a program of the developer's
/// copies them (`contract`): a data program is written before the insight that reads it (M9). Only that folder is touched, and a file in it without the generated mark is
/// never overwritten or removed ([`crate::generated_dir::sync`]). Answers the files written or removed.
pub fn sync(backend_dir: &std::path::Path, project: Option<&ProjectInsights>, contract: bool) -> Result<Vec<std::path::PathBuf>, String> {
    let wanted = match project {
        Some(p) => Some(project_files(p)?),
        None => contract.then(|| vec![("INSIGHT-REQUEST.cpy".to_string(), request_copybook()), ("INSIGHT-RESULT.cpy".to_string(), result_copybook())]),
    };
    crate::generated_dir::sync(&backend_dir.join(crate::remote_controls::GENERATED_DIR).join(INSIGHTS_DIR), wanted.as_deref())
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

/// Appends `pieces` to the statement with the column between each two of them, after `lead`. A quotation mark in a piece is
/// already doubled, as COBOL writes it.
fn joined(indent: usize, lead: &str, pieces: &[&str]) -> String {
    let quoted: Vec<String> = pieces.iter().enumerate().map(|(i, p)| format!("\"{}{p}\"", if i == 0 { lead } else { "" })).collect();
    let mut operands: Vec<&str> = Vec::new();
    for (i, q) in quoted.iter().enumerate() {
        if i > 0 {
            operands.push("FUNCTION TRIM (WS-COLUMN)");
        }
        if q != "\"\"" {
            operands.push(q);
        }
    }
    sql(indent, &operands)
}

/// A field's part of the grouping SELECT, after a comma from the second field on.
fn part(pieces: &[&str]) -> String {
    format!("                   IF WS-F > 1\n{}                   END-IF\n{}", sql(23, &["\", \""]), joined(19, "", pieces))
}

/// A paragraph that appends `source` (of `length` bytes) to `WS-ROW`, escaped as a row's text is (T17a): a backslash before
/// `n`, `r` or a backslash for a line feed, a carriage return or a backslash, and before `t` for a tab when `tabs` (a
/// whole row, its values already separated by tabs, keeps them). It copies the value in pieces between those characters.
fn escape_paragraph(name: &str, source: &str, length: &str, tabs: bool) -> String {
    let delimiters = if tabs { r#"X"09" OR X"0A" OR X"0D" OR "\""# } else { r#"X"0A" OR X"0D" OR "\""# };
    let tab = if tabs { format!("                   WHEN X\"09\"\n{}", row(23, &["\"\\t\""])) } else { String::new() };
    format!(
        r#"       {name}.
           MOVE 1 TO WS-AT
           PERFORM UNTIL WS-AT > {length} OR WS-LONG = "Y"
               MOVE SPACE TO WS-DELIM
               MOVE 0 TO WS-PIECE-LEN
               UNSTRING {source} DELIMITED BY {delimiters}
                   INTO WS-PIECE DELIMITER IN WS-DELIM COUNT IN WS-PIECE-LEN
                   WITH POINTER WS-AT
               END-UNSTRING
               IF WS-PIECE-LEN > 0
{piece}               END-IF
               EVALUATE WS-DELIM
{tab}                   WHEN X"0A"
{n}                   WHEN X"0D"
{r}                   WHEN "\"
{backslash}               END-EVALUATE
           END-PERFORM.
"#,
        piece = row(19, &["WS-PIECE (1:WS-PIECE-LEN)"]),
        n = row(23, &["\"\\n\""]),
        r = row(23, &["\"\\r\""]),
        backslash = row(23, &["\"\\\\\""]),
    )
}

/// The `WHEN` arms of `FIND-COLUMN`: each logical column's physical name (`WS-COLUMN`), whether it is text (`WS-TEXT`)
/// and its place in the `.cdsrc` (`WS-ORDINAL`).
fn column_map(ds: &cobolt_insight::model::DataSource, physical: impl Fn(&cobolt_insight::model::Column) -> String) -> String {
    column_arms(ds, physical, |_| String::new())
}

/// [`column_map`], with what `more` adds to a column's arm.
fn column_arms(ds: &cobolt_insight::model::DataSource, physical: impl Fn(&cobolt_insight::model::Column) -> String, more: impl Fn(&cobolt_insight::model::Column) -> String) -> String {
    use cobolt_insight::model::ColumnType;
    let mut out = String::new();
    for (i, c) in ds.table.columns.iter().enumerate() {
        out.push_str(&format!(
            "               WHEN {}\n                   MOVE {} TO WS-COLUMN\n                   MOVE \"{}\" TO WS-TEXT\n                   MOVE {} TO WS-ORDINAL\n{}",
            literal(&c.name),
            literal(&physical(c)),
            if c.kind == ColumnType::Text { "Y" } else { "N" },
            i + 1,
            more(c)
        ));
    }
    out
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
/// - **Groups.** A request with `IR-GROUP-COUNT` asks for groups of rows ([`cobolt_insight::grouped`]): the group's
///   columns, and for each other field how many values it has, a number with its sum, lowest and highest too, then
///   `COUNT(*)`. The database adds up only what it adds up exactly: a whole or a decimal number, and SQLite's
///   floating-point ones, whose sum says how large it is so the runner cuts the digits it does not have. Groups are
///   never coarser than the runner's own: text is compared by its bytes, whatever the column's collation. When a column
///   is of another type, the statement is too long or the database refuses it, the program hands the rows instead.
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
    for c in &ds.table.columns {
        let physical = c.from.as_deref().unwrap_or(&c.name);
        if !physical_ok(physical) {
            return Err(format!("the column {} of the data source {name} reads “{physical}”, which cannot be written into its program: one line of at most {COLUMN_WIDTH} characters", c.name));
        }
    }
    let number = |c: &cobolt_insight::model::Column| format!("                   MOVE \"{}\" TO WS-NUMBER\n", if matches!(c.kind, ColumnType::Integer | ColumnType::Decimal) { "Y" } else { "N" });
    let columns = column_arms(ds, |c| c.from.clone().unwrap_or_else(|| c.name.clone()), number);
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
       01 WS-ROWS-STMT PIC X({STATEMENT_WIDTH}).
       01 WS-ROWS-PTR PIC 9(9).
       01 WS-WHERE-AT PIC 9(9).
       01 WS-GROUPED PIC X(1).
       01 WS-ROWID PIC X(1).
       01 WS-IN-GROUP PIC X(1).
       01 WS-NUMBER PIC X(1).
       01 WS-WIDTH PIC 9(3).
       01 WS-PLACE PIC 9(3).
       01 WS-KEYS PIC 9(3).
       01 WS-POSITION PIC ZZ9.
       01 WS-NAME PIC X(30).
       01 WS-COLUMN PIC X({COLUMN_WIDTH}).
       01 WS-TEXT PIC X(1).
       01 WS-ORDINAL PIC 9(3).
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
           MOVE "N" TO IS-PUSHED-DOWN WS-LONG WS-CONNECTED WS-OPEN WS-GROUPED
           MOVE IR-FIELD-COUNT TO WS-WIDTH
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
           PERFORM WRITE-FROM.
       WRITE-FROM.
{sql_from}           CONTINUE.
      *> The column a logical field reads, and whether it is text; 90 for a field the source does not have.
       FIND-COLUMN.
           MOVE "N" TO WS-TEXT WS-NUMBER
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
           MOVE WS-STMT-PTR TO WS-WHERE-AT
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
           IF IS-STATUS = "00" AND IR-GROUP-COUNT > 0
               PERFORM WRITE-GROUPS
           END-IF
           EXEC SQL DECLARE {cursor} CURSOR FOR {statement} END-EXEC
           IF IS-STATUS = "00"
               MOVE WS-PARAMS TO SQLDA-COUNT
               EXEC SQL OPEN {cursor} USING DESCRIPTOR SQLDA END-EXEC
               IF SQLSTATE NOT = "00000" AND WS-GROUPED = "Y"
                   PERFORM ROWS-INSTEAD
                   MOVE WS-PARAMS TO SQLDA-COUNT
                   EXEC SQL OPEN {cursor} USING DESCRIPTOR SQLDA END-EXEC
               END-IF
               IF SQLSTATE NOT = "00000"
                   PERFORM SQL-FAILED
               ELSE
                   MOVE "Y" TO WS-OPEN
               END-IF
           END-IF
           IF IS-STATUS = "00"
               MOVE WS-WIDTH TO SQLDA-COUNT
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
           PERFORM VARYING WS-V FROM 1 BY 1 UNTIL WS-V > WS-WIDTH OR WS-LONG = "Y"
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
{escape}      *> 90 in the source's words; the database's own message, which may name its tables, only to DISPLAY.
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
      *> The rows' statement as one that has the database add them up; the rows' own is kept, for a database that cannot.
       WRITE-GROUPS.
           MOVE WS-STMT TO WS-ROWS-STMT
           MOVE WS-STMT-PTR TO WS-ROWS-PTR
           MOVE "Y" TO WS-GROUPED
           EXEC SQL DESCRIBE {statement} INTO SQLDA END-EXEC
           IF SQLSTATE NOT = "00000"
               MOVE "N" TO WS-GROUPED
           END-IF
      *> SQLite's groups come in the order of their rows, when its table has one.
           MOVE "N" TO WS-ROWID
           IF WS-GROUPED = "Y" AND SQLCA-DATABASE = "SQLite"
               MOVE "Y" TO WS-ROWID
           END-IF
           IF WS-GROUPED = "Y"
               PERFORM WRITE-GROUPED
           END-IF
           IF WS-GROUPED = "Y"
               EXEC SQL PREPARE {statement} FROM :WS-STMT END-EXEC
               IF WS-ROWID = "Y"
                   EXEC SQL DESCRIBE {statement} INTO SQLDA END-EXEC
                   IF SQLSTATE NOT = "00000"
                       MOVE "N" TO WS-ROWID
                       PERFORM WRITE-GROUPED
                       EXEC SQL PREPARE {statement} FROM :WS-STMT END-EXEC
                   END-IF
               END-IF
           END-IF
           IF WS-GROUPED = "N"
               PERFORM ROWS-INSTEAD
           END-IF.
       ROWS-INSTEAD.
           MOVE "N" TO WS-GROUPED WS-LONG
           MOVE WS-ROWS-STMT TO WS-STMT
           MOVE IR-FIELD-COUNT TO WS-WIDTH
           EXEC SQL PREPARE {statement} FROM :WS-STMT END-EXEC.
      *> SELECT <each field's part>, COUNT(*) FROM <the table> <the rows' WHERE> GROUP BY <the groups' columns> ORDER BY.
       WRITE-GROUPED.
           MOVE SPACES TO WS-STMT
           MOVE 1 TO WS-STMT-PTR
           MOVE 0 TO WS-WIDTH
{sql_select}           PERFORM VARYING WS-F FROM 1 BY 1 UNTIL WS-F > IR-FIELD-COUNT
               PERFORM FIND-FIELD
               PERFORM WRITE-PART
           END-PERFORM
{count_rows}           ADD 1 TO WS-WIDTH
           PERFORM WRITE-FROM
           IF WS-ROWS-PTR > WS-WHERE-AT
{rows_where}           END-IF
           MOVE 0 TO WS-KEYS
           PERFORM VARYING WS-F FROM 1 BY 1 UNTIL WS-F > IR-FIELD-COUNT
               PERFORM FIND-FIELD
               PERFORM WRITE-KEY
           END-PERFORM
           PERFORM WRITE-ORDER
           IF WS-LONG = "Y"
               MOVE "N" TO WS-GROUPED
           END-IF.
      *> A field's column, and whether it makes the groups.
       FIND-FIELD.
           MOVE IR-FIELD (WS-F) TO WS-NAME
           PERFORM FIND-COLUMN
           MOVE "N" TO WS-IN-GROUP
           PERFORM VARYING WS-V FROM 1 BY 1 UNTIL WS-V > IR-GROUP-COUNT
               IF IR-GROUP (WS-V) = WS-NAME
                   MOVE "Y" TO WS-IN-GROUP
               END-IF
           END-PERFORM.
      *> The group's own column; or how many values the field has, and a number's sum, lowest, highest and mark.
       WRITE-PART.
           EVALUATE TRUE
               WHEN WS-IN-GROUP = "Y"
{part_key}                   ADD 1 TO WS-WIDTH
               WHEN WS-NUMBER = "Y"
{part_number}                   ADD 5 TO WS-WIDTH
                   EVALUATE TRUE
                       WHEN SQLCA-DATABASE = "SQLite"
{mark_sqlite}                       WHEN SQLDA-TYPE (WS-F) = 1 OR 2
{mark_exact}                       WHEN OTHER
                           MOVE "N" TO WS-GROUPED
                   END-EVALUATE
               WHEN SQLDA-TYPE (WS-F) = 4 OR SQLCA-DATABASE = "SQLite"
{part_text}                   ADD 1 TO WS-WIDTH
               WHEN OTHER
{part_other}                   ADD 1 TO WS-WIDTH
           END-EVALUATE.
      *> A column of the groups, its text by its bytes; in SQLite, a text in a column of numbers is a group of its own.
       WRITE-KEY.
           IF WS-IN-GROUP = "Y" OR (WS-NUMBER = "Y" AND SQLCA-DATABASE = "SQLite")
               ADD 1 TO WS-KEYS
               IF WS-KEYS = 1
{group_by}               ELSE
{key_comma}               END-IF
               IF WS-IN-GROUP = "N"
{key_odd}               ELSE
{key_column}                   EVALUATE TRUE
                       WHEN SQLCA-DATABASE = "SQLite"
{key_sqlite}                       WHEN SQLDA-TYPE (WS-F) NOT = 4
                           CONTINUE
                       WHEN SQLCA-DATABASE = "MySQL"
{key_mysql}                       WHEN SQLCA-DATABASE = "PostgreSQL"
{key_postgres}                       WHEN OTHER
                           MOVE "N" TO WS-GROUPED
                   END-EVALUATE
               END-IF
           END-IF.
      *> One order on every call: the rows' own in a SQLite table, the groups' columns elsewhere.
       WRITE-ORDER.
           IF WS-ROWID = "Y"
{order_rowid}           ELSE
               MOVE 0 TO WS-KEYS
               MOVE 1 TO WS-PLACE
               PERFORM VARYING WS-F FROM 1 BY 1 UNTIL WS-F > IR-FIELD-COUNT
                   PERFORM FIND-FIELD
                   IF WS-IN-GROUP = "Y"
                       ADD 1 TO WS-KEYS
                       MOVE WS-PLACE TO WS-POSITION
                       IF WS-KEYS = 1
{order_by}                       ELSE
{order_comma}                       END-IF
                       ADD 1 TO WS-PLACE
                   ELSE
                       IF WS-NUMBER = "Y"
                           ADD 5 TO WS-PLACE
                       ELSE
                           ADD 1 TO WS-PLACE
                       END-IF
                   END-IF
               END-PERFORM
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
        count_rows = sql(11, &["\", COUNT(*)\""]),
        rows_where = sql(15, &["WS-ROWS-STMT (WS-WHERE-AT:WS-ROWS-PTR - WS-WHERE-AT)"]),
        part_key = part(&["", ""]),
        part_number = part(&["COUNT(", "), SUM(", "), MIN(", "), MAX(", ")"]),
        mark_sqlite = joined(27, ", ", &["CASE WHEN MAX(typeof(", ")) = 'text' THEN 'T' WHEN typeof(SUM(", ")) = 'real' THEN SUM(ABS(", ")) ELSE 0 END"]),
        mark_exact = sql(27, &["\", 0\""]),
        part_text = part(&["COUNT(NULLIF(TRIM(", "), ''))"]),
        part_other = part(&["COUNT(", ")"]),
        group_by = sql(19, &["\" GROUP BY \""]),
        key_comma = sql(19, &["\", \""]),
        key_column = joined(19, "", &["", ""]),
        key_odd = joined(19, "", &["CASE WHEN typeof(", ") = 'text' THEN (", ") END COLLATE BINARY"]),
        key_sqlite = joined(27, ", ", &["(", ") COLLATE BINARY"]),
        key_mysql = joined(27, ", ", &["CAST((", ") AS BINARY)"]),
        key_postgres = joined(27, ", ", &["(", ") COLLATE \"\"C\"\""]),
        order_rowid = sql(15, &["\" ORDER BY MIN(rowid)\""]),
        order_by = sql(27, &["\" ORDER BY \"", "FUNCTION TRIM (WS-POSITION)"]),
        order_comma = sql(27, &["\", \"", "FUNCTION TRIM (WS-POSITION)"]),
        row_tab = row(19, &["X\"09\""]),
        row_null = row(19, &["\"\\N\""]),
        row_value = row(27, &["WS-VALUE (1:WS-VALUE-LEN)"]),
        escape = escape_paragraph("ESCAPE-VALUE", "WS-VALUE (1:WS-VALUE-LEN)", "WS-VALUE-LEN", true),
    ))
}

// ── T18: the data programs of indexed and CSV sources ──────────────────────────────────────────────────────────────

/// The working-storage items every non-SQL data program shares: the request's fields and filters as it reads them, and a
/// row as it is written (T17a). `value` is the width of one value.
fn shared_items() -> String {
    format!(
        r#"       01 WS-NAME PIC X(30).
       01 WS-COLUMN PIC X({COLUMN_WIDTH}).
       01 WS-TEXT PIC X(1).
       01 WS-ORDINAL PIC 9(3).
       01 WS-F PIC 9(3).
       01 WS-V PIC 9(3).
       01 WS-K PIC 9(5).
       01 WS-N PIC 9(3).
       01 WS-PUSHED PIC 9(3).
       01 WS-ITEM PIC X(256).
       01 WS-AT PIC 9(9).
       01 WS-HANDED PIC 9(9).
       01 WS-ROW PIC X({ROW_WIDTH}).
       01 WS-ROW-PTR PIC 9(9).
       01 WS-ROW-USED PIC 9(9) VALUE 0.
       01 WS-ROW-STATUS PIC X(2).
       01 WS-VALUE PIC X(1024).
       01 WS-VALUE-LEN PIC 9(5).
       01 WS-PIECE PIC X(1024).
       01 WS-PIECE-LEN PIC 9(5).
       01 WS-DELIM PIC X(1).
       01 WS-SPECIAL PIC 9(9).
       01 WS-LONG PIC X(1).
       01 WS-DONE PIC X(1).
"#
    )
}

/// `FIND-COLUMN`: the column a logical field reads; 90 naming the field when the source has none.
fn find_column_paragraph(name: &str, columns: &str) -> String {
    format!(
        r#"      *> The column a logical field reads, whether it is text, and its place; 90 for a field the source does not have.
       FIND-COLUMN.
           MOVE "N" TO WS-TEXT
           MOVE 0 TO WS-ORDINAL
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
"#,
        no_column = literal(&format!("The data source {name} has no field ")),
    )
}

/// `SEND-ROW`: `WS-ROW`'s used part to the runner, or 90 when the row did not fit or the runner refused it.
fn send_row_paragraph(name: &str) -> String {
    format!(
        r#"       SEND-ROW.
           COMPUTE WS-ROW-USED = WS-ROW-PTR - 1
           IF WS-LONG = "Y"
               MOVE {ROW_WIDTH} TO WS-ROW-USED
               MOVE "90" TO IS-STATUS
               MOVE {row_too_long} TO IS-MESSAGE
           ELSE
               COBOL::"INSIGHT-ROW" ( IS-BATCH-HANDLE WS-ROW WS-ROW-STATUS )
               PERFORM ROW-SENT
           END-IF.
       ROW-SENT.
           IF WS-ROW-STATUS NOT = "00"
               MOVE "90" TO IS-STATUS
               MOVE {row_refused} TO IS-MESSAGE
           ELSE
               ADD 1 TO WS-HANDED
           END-IF.
       CLEAR-ROW.
           IF WS-ROW-USED > 0
               MOVE SPACES TO WS-ROW (1:WS-ROW-USED)
           END-IF
           MOVE 1 TO WS-ROW-PTR.
"#,
        row_too_long = literal(&format!("A row of the data source {name} is longer than the {ROW_WIDTH} bytes a data program hands back; ask for fewer fields.")),
        row_refused = literal(&format!("The Backend refused a row of the data source {name}: more rows than one call takes, or a handle that is not this call's.")),
    )
}

/// An elementary field of a `.cidx` record by name (case ignored): its name as declared.
fn cidx_field(fields: &[cobolt_indexed::IndexedField], name: &str) -> Option<String> {
    for f in fields {
        if f.children.is_empty() && f.name.eq_ignore_ascii_case(name) {
            return Some(f.name.to_ascii_uppercase());
        }
        if let Some(n) = cidx_field(&f.children, name) {
            return Some(n);
        }
    }
    None
}

/// The PartiQL parameters one indexed data program binds; a filter that would need more stays with the runner.
const MAX_INDEXED_PARAMETERS: usize = 16;
/// The bytes of one item `PARTIQL-FETCH` hands back (`WS-FETCHED`); a record wider than a quarter of it is refused, as
/// a number's text may be wider than its storage.
const FETCH_WIDTH: u32 = 65_536;

/// `ds-<name>.cbl` for an indexed data source (spec 117 §7.3, T18): it opens the file its `.cidx` describes for input,
/// reads it with one `COBOL::"PARTIQL"` SELECT and hands each item to the runner with `COBOL::"INSIGHT-ROW"`.
///
/// - **PartiQL text.** `SELECT <fields> FROM <file>`, each logical field looked up in the `.cdsrc`'s columns: `from` names
///   an elementary field of the record (unset: the column's name upper-cased, `_` as `-`). A field the source does not
///   have answers 90. Every value is a `?` parameter.
/// - **What is pushed down.** `EQ` and `IN` filters on text columns, as `<field> IN (?, …)`, up to 16 values in all
///   (a `?` takes the next argument by its picture, so a value given as text compares only with text; the runner
///   applies every filter again). With every filter pushed, the program stops after `IR-LIMIT` rows: PartiQL here has no
///   `LIMIT`. `IS-PUSHED-DOWN` is `Y` when every filter was pushed.
/// - **Rows.** `PARTIQL-FETCH`'s item, its values already separated by tabs (a tab inside a value is a space there); a line
///   break, carriage return or backslash is escaped (T17a). A record has no NULL.
/// - **Failures.** 90 naming the data source and the file status; `PARTIQL-ERROR`'s text only to `DISPLAY`.
///
/// Refused: a source that is not indexed, a file path that cannot be one line of the program, a `.cidx` held in memory only (a Backend would read it empty), a record wider
/// than 16,384 bytes, and a column whose field is not an elementary field of the record.
pub fn indexed_data_program(ds: &cobolt_insight::model::DataSource, cidx: &cobolt_indexed::IndexedDefinition) -> Result<String, String> {
    use cobolt_indexed::{RecordFormatDef, StorageMode};
    use cobolt_insight::model::SourceKind;
    if ds.kind != SourceKind::Indexed {
        return Err(format!("the data source {} is not an indexed source", ds.name));
    }
    if !source_name_ok(&ds.name) {
        return Err(format!("“{}” is not a data source's name: use 2 to 29 capital letters, digits or hyphens, a letter first and not a hyphen last", ds.name));
    }
    let name = ds.name.as_str();
    if !physical_ok(&cidx.assign_path) || cidx.assign_path.contains('"') {
        return Err(format!("the data source {name} reads {}, whose file “{}” cannot be written into its program: one line without a quote", cidx.name, cidx.assign_path));
    }
    if cidx.storage == StorageMode::Memory && !cidx.persistence {
        return Err(format!("the data source {name} reads {}, which is kept in memory only: a Backend would read it empty", cidx.name));
    }
    let width = match cidx.record_format {
        RecordFormatDef::Fixed { length } => length,
        RecordFormatDef::Variable { max_length, .. } => max_length,
    };
    if width > FETCH_WIDTH / 4 {
        return Err(format!("the data source {name} reads {}, whose record of {width} bytes is wider than the {} a data program reads", cidx.name, FETCH_WIDTH / 4));
    }
    // The file under a name of its own: a served Backend keys its files by name across the programs of a call, so the
    // .cidx's name would be the same file as another program's SELECT of it, with that program's path.
    let file = format!("DS-{name}-FILE");
    let mut own = cidx.clone();
    own.name = file.clone();
    let mut fields = Vec::new();
    for c in &ds.table.columns {
        let wanted = c.from.clone().unwrap_or_else(|| c.name.to_ascii_uppercase().replace('_', "-"));
        match cidx_field(&cidx.fields, &wanted) {
            Some(f) => {
                // §6.2: a column marked as a key is a pushdown candidate, so it must be that key.
                let is = |k: &cobolt_indexed::KeyDef| k.parts.iter().any(|p| p.field_name.eq_ignore_ascii_case(&f));
                let ok = match c.index {
                    None => true,
                    Some(cobolt_insight::model::IndexKey::Primary) => is(&cidx.keys.primary),
                    Some(cobolt_insight::model::IndexKey::Alternate) => cidx.keys.alternates.iter().any(is),
                };
                if !ok {
                    let which = if c.index == Some(cobolt_insight::model::IndexKey::Primary) { "the primary key" } else { "an alternate key" };
                    return Err(format!("the column {} of the data source {name} is marked as {which}, but {f} is not {which} of {}", c.name, cidx.name));
                }
                fields.push((c.name.clone(), f))
            }
            None => return Err(format!("the column {} of the data source {name} reads “{wanted}”, which is not an elementary field of {}'s record", c.name, cidx.name)),
        }
    }
    let columns = column_map(ds, |c| fields.iter().find(|(n, _)| *n == c.name).map(|(_, f)| f.clone()).unwrap_or_default());
    let pq = |indent: usize, operands: &[&str]| append(indent, "WS-PQ", "WS-PQ-PTR", operands);
    let mut run = String::from("               EVALUATE WS-PARAMS\n");
    for k in 0..=MAX_INDEXED_PARAMETERS {
        let args: String = (1..=k).map(|i| format!(" WS-P ({i})")).collect();
        run.push_str(&format!("                   WHEN {k}\n                       COBOL::\"PARTIQL\" ( {} WS-PQ WS-PQ-COUNT WS-PQ-STATUS{args} )\n", literal(&file)));
    }
    run.push_str("               END-EVALUATE\n");
    Ok(format!(
        r#"{banner}      *> DS-{name}: the data program of the indexed data source {name}, over the file {file} its .cidx describes
      *> (spec 117 §7.3). Only the fields below become PartiQL text; every value is a parameter.
       IDENTIFICATION DIVISION.
       PROGRAM-ID. DS-{name}.
       ENVIRONMENT DIVISION.
       INPUT-OUTPUT SECTION.
       FILE-CONTROL.
{select}       DATA DIVISION.
       FILE SECTION.
{fd}       WORKING-STORAGE SECTION.
       01 WS-FS PIC X(2).
       01 WS-OPENED PIC X(1).
       01 WS-PQ PIC X(16000).
       01 WS-PQ-PTR PIC 9(9).
       01 WS-PQ-STATUS PIC X(2).
       01 WS-PQ-COUNT PIC 9(9).
       01 WS-PQ-ERROR PIC X(512).
       01 WS-PARAMETERS.
           05 WS-P PIC X(256) OCCURS {MAX_INDEXED_PARAMETERS} TIMES.
       01 WS-PARAMS PIC 9(3).
       01 WS-WHERE PIC X(1).
       01 WS-LIMITED PIC X(1).
       01 WS-FETCHED PIC X({FETCH_WIDTH}).
       01 WS-FETCHED-LEN PIC 9(9).
       01 WS-LO PIC 9(9).
       01 WS-HI PIC 9(9).
       01 WS-MID PIC 9(9).
{shared}       LINKAGE SECTION.
{request}{result}
       PROCEDURE DIVISION USING INSIGHT-REQUEST INSIGHT-RESULT.
       MAIN-PARA.
           MOVE "00" TO IS-STATUS
           MOVE SPACES TO IS-MESSAGE
           MOVE "N" TO IS-PUSHED-DOWN WS-LONG WS-OPENED WS-LIMITED
           MOVE 0 TO WS-HANDED
           PERFORM WRITE-SELECT
           IF IS-STATUS = "00"
               PERFORM WRITE-WHERE
           END-IF
           IF IS-STATUS = "00" AND WS-LONG = "Y"
               MOVE "90" TO IS-STATUS
               MOVE {too_long} TO IS-MESSAGE
           END-IF
           MOVE "N" TO WS-LONG
           IF IS-STATUS = "00"
               PERFORM READ-ROWS
           END-IF
           IF WS-OPENED = "Y"
               CLOSE {file}
           END-IF
           GOBACK.
      *> SELECT <the request's fields, as the record's fields> FROM <the file>.
       WRITE-SELECT.
           MOVE SPACES TO WS-PQ
           MOVE 1 TO WS-PQ-PTR
{pq_select}           PERFORM VARYING WS-F FROM 1 BY 1 UNTIL WS-F > IR-FIELD-COUNT OR IS-STATUS NOT = "00"
               MOVE IR-FIELD (WS-F) TO WS-NAME
               PERFORM FIND-COLUMN
               IF IS-STATUS = "00"
                   IF WS-F > 1
{pq_comma}                   END-IF
{pq_column}               END-IF
           END-PERFORM
{pq_from}           CONTINUE.
{find_column}      *> EQ and IN filters on text fields, as parameters; with every filter pushed, IR-LIMIT rows at most.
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
                   IF WS-PARAMS + WS-N NOT > {MAX_INDEXED_PARAMETERS}
                       PERFORM PUSH-FILTER
                   END-IF
               END-IF
           END-PERFORM
           IF IS-STATUS = "00" AND WS-PUSHED = IR-FILTER-COUNT
               MOVE "Y" TO IS-PUSHED-DOWN
               IF IR-LIMIT > 0
                   MOVE "Y" TO WS-LIMITED
               END-IF
           END-IF.
       PUSH-FILTER.
           IF WS-WHERE = "N"
{pq_where}               MOVE "Y" TO WS-WHERE
           ELSE
{pq_and}           END-IF
{pq_in}           MOVE 1 TO WS-AT
           PERFORM VARYING WS-V FROM 1 BY 1 UNTIL WS-V > WS-N
               MOVE SPACES TO WS-ITEM
               UNSTRING IR-F-VALUE (WS-F) DELIMITED BY X"09" INTO WS-ITEM WITH POINTER WS-AT
               END-UNSTRING
               ADD 1 TO WS-PARAMS
               MOVE WS-ITEM TO WS-P (WS-PARAMS)
               IF WS-V > 1
{pq_next}               ELSE
{pq_first}               END-IF
           END-PERFORM
{pq_close}           ADD 1 TO WS-PUSHED.
      *> Open the file, run the SELECT, and hand each item to the runner.
       READ-ROWS.
           OPEN INPUT {file}
           IF WS-FS NOT = "00"
               PERFORM FILE-FAILED
           ELSE
               MOVE "Y" TO WS-OPENED
{run}               IF WS-PQ-STATUS NOT = "00"
                   MOVE WS-PQ-STATUS TO WS-FS
                   PERFORM FILE-FAILED
               END-IF
           END-IF
           MOVE "N" TO WS-DONE
           IF IS-STATUS NOT = "00"
               MOVE "Y" TO WS-DONE
           END-IF
           PERFORM UNTIL WS-DONE = "Y"
               COBOL::"PARTIQL-FETCH" ( {file_literal} WS-FETCHED WS-PQ-STATUS )
               EVALUATE WS-PQ-STATUS
                   WHEN "00"
                       PERFORM HAND-ROW
                   WHEN "10"
                       MOVE "Y" TO WS-DONE
                   WHEN OTHER
                       MOVE WS-PQ-STATUS TO WS-FS
                       PERFORM FILE-FAILED
               END-EVALUATE
               IF IS-STATUS NOT = "00"
                   MOVE "Y" TO WS-DONE
               END-IF
               IF WS-LIMITED = "Y" AND WS-HANDED NOT < IR-LIMIT
                   MOVE "Y" TO WS-DONE
               END-IF
           END-PERFORM.
      *> One item: its values are already separated by tabs; a line break, carriage return or backslash is escaped.
       HAND-ROW.
           MOVE 0 TO WS-SPECIAL
           INSPECT WS-FETCHED TALLYING WS-SPECIAL FOR ALL X"0A" ALL X"0D" ALL "\"
           IF WS-SPECIAL = 0
               COBOL::"INSIGHT-ROW" ( IS-BATCH-HANDLE WS-FETCHED WS-ROW-STATUS )
               PERFORM ROW-SENT
           ELSE
               PERFORM CLEAR-ROW
               PERFORM FETCHED-LENGTH
               PERFORM ESCAPE-ROW
               PERFORM SEND-ROW
           END-IF.
      *> The item's length without its padding: the shortest prefix after which only spaces follow, found by halving.
       FETCHED-LENGTH.
           MOVE 0 TO WS-LO
           MOVE {FETCH_WIDTH} TO WS-HI
           PERFORM UNTIL WS-LO NOT < WS-HI
               COMPUTE WS-MID = (WS-LO + WS-HI) / 2
               IF WS-FETCHED (WS-MID + 1:{FETCH_WIDTH} - WS-MID) = SPACES
                   MOVE WS-MID TO WS-HI
               ELSE
                   COMPUTE WS-LO = WS-MID + 1
               END-IF
           END-PERFORM
           MOVE WS-LO TO WS-FETCHED-LEN.
{escape}{send_row}      *> 90 in the source's words; PartiQL's own text, which names the file's fields, only to DISPLAY.
       FILE-FAILED.
           MOVE "90" TO IS-STATUS
           MOVE SPACES TO IS-MESSAGE
           STRING {failed} DELIMITED BY SIZE
               WS-FS DELIMITED BY SIZE
               ")." DELIMITED BY SIZE
               INTO IS-MESSAGE
           END-STRING
           MOVE SPACES TO WS-PQ-ERROR
           IF WS-OPENED = "Y"
               COBOL::"PARTIQL-ERROR" ( {file_literal} WS-PQ-ERROR )
           END-IF
           DISPLAY "DS-{name}: file status " WS-FS " " FUNCTION TRIM (WS-PQ-ERROR).
"#,
        banner = banner(),
        select = crate::indexed::generate_indexed_select_with_status(&own, "WS-FS"),
        fd = crate::indexed::generate_indexed_fd(&own),
        shared = shared_items(),
        request = group("INSIGHT-REQUEST", REQUEST),
        result = group("INSIGHT-RESULT", RESULT),
        too_long = literal(&format!("The statement for the data source {name} is longer than 16000 characters; ask for fewer fields or values.")),
        file_literal = literal(&file),
        pq_select = pq(11, &["\"SELECT \""]),
        pq_comma = pq(23, &["\", \""]),
        pq_column = pq(19, &["FUNCTION TRIM (WS-COLUMN)"]),
        pq_from = pq(11, &["\" FROM \"", &literal(&file)]),
        pq_where = pq(15, &["\" WHERE \""]),
        pq_and = pq(15, &["\" AND \""]),
        pq_in = pq(11, &["FUNCTION TRIM (WS-COLUMN)", "\" IN (\""]),
        pq_next = pq(19, &["\", ?\""]),
        pq_first = pq(19, &["\"?\""]),
        pq_close = pq(11, &["\")\""]),
        find_column = find_column_paragraph(name, &columns),
        escape = escape_paragraph("ESCAPE-ROW", "WS-FETCHED (1:WS-FETCHED-LEN)", "WS-FETCHED-LEN", false),
        send_row = send_row_paragraph(name),
        failed = literal(&format!("The data source {name} could not be read (file status ")),
    ))
}

/// `ds-<name>.cbl` for a COBOL program data source (spec 117 §6.2, §7.2, M9): it calls the Backend program the source
/// names with the data contract, `USING INSIGHT-REQUEST INSIGHT-RESULT`.
///
/// - **Fields.** The program sees its own names, not the queries': every logical field of the request, a filter's too, is
///   replaced by the column's `from`, a field of the record the source was made from (unset: the column's name
///   upper-cased, `_` as `-`). Renaming a field in the IDE therefore never touches the program. A field the source does
///   not have answers 90 before the program runs.
/// - **Defaults.** `IS-STATUS` starts as `00` and `IS-PUSHED-DOWN` as `N`, so a program sets them only to say otherwise.
///   The runner applies every filter again, whatever the program answers.
/// - **Failures.** A program the Backend does not have answers 90 naming it, not a stopped call.
///
/// Refused: a source of another kind, a program name that is not one, and a column whose field is not a COBOL word of at
/// most 30 characters.
pub fn program_data_program(ds: &cobolt_insight::model::DataSource) -> Result<String, String> {
    use cobolt_insight::model::{is_program_name, SourceKind};
    if ds.kind != SourceKind::Program {
        return Err(format!("the data source {} is not a COBOL program source", ds.name));
    }
    if !source_name_ok(&ds.name) {
        return Err(format!("“{}” is not a data source's name: use 2 to 29 capital letters, digits or hyphens, a letter first and not a hyphen last", ds.name));
    }
    let name = ds.name.as_str();
    let program = ds.program.as_deref().unwrap_or_default().to_ascii_uppercase();
    if !is_program_name(&program) {
        return Err(format!("the data source {name} reads the program “{program}”, which is not a program's name"));
    }
    let mut columns = String::new();
    for c in &ds.table.columns {
        let field = program_field(c);
        if field.is_empty() || field.len() > 30 || !field.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return Err(format!("the column {} of the data source {name} reads “{field}”, which is not a COBOL field's name of at most 30 characters", c.name));
        }
        columns.push_str(&format!("               WHEN {}\n                   MOVE {} TO WS-COLUMN\n", literal(&c.name), literal(&field)));
    }
    Ok(format!(
        r#"{banner}      *> DS-{name}: the data program of the data source {name}, whose rows the Backend program {program} hands over
      *> (spec 117 §7.2). It gives the request's fields the names {program} knows them by.
       IDENTIFICATION DIVISION.
       PROGRAM-ID. DS-{name}.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 WS-NAME PIC X(30).
       01 WS-COLUMN PIC X(30).
       01 WS-F PIC 9(3).
       LINKAGE SECTION.
{request}{result}
       PROCEDURE DIVISION USING INSIGHT-REQUEST INSIGHT-RESULT.
       MAIN-PARA.
           MOVE "00" TO IS-STATUS
           MOVE SPACES TO IS-MESSAGE
           MOVE "N" TO IS-PUSHED-DOWN
           PERFORM VARYING WS-F FROM 1 BY 1 UNTIL WS-F > IR-FIELD-COUNT OR IS-STATUS NOT = "00"
               MOVE IR-FIELD (WS-F) TO WS-NAME
               PERFORM FIND-COLUMN
               MOVE WS-COLUMN TO IR-FIELD (WS-F)
           END-PERFORM
           PERFORM VARYING WS-F FROM 1 BY 1 UNTIL WS-F > IR-FILTER-COUNT OR IS-STATUS NOT = "00"
               MOVE IR-F-FIELD (WS-F) TO WS-NAME
               PERFORM FIND-COLUMN
               MOVE WS-COLUMN TO IR-F-FIELD (WS-F)
           END-PERFORM
           IF IS-STATUS = "00"
               CALL {called} USING INSIGHT-REQUEST INSIGHT-RESULT
                   ON EXCEPTION
                       MOVE "90" TO IS-STATUS
                       MOVE {no_program} TO IS-MESSAGE
               END-CALL
           END-IF
           GOBACK.
       FIND-COLUMN.
           MOVE SPACES TO WS-COLUMN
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
"#,
        banner = banner(),
        request = group("INSIGHT-REQUEST", REQUEST),
        result = group("INSIGHT-RESULT", RESULT),
        called = literal(&program),
        no_program = literal(&format!("The Backend has no program for the data source {name}; put it in backend/src and build again.")),
        no_column = literal(&format!("The data source {name} has no field ")),
    ))
}

/// `ds-<name>.cbl` for a JSON, Excel or Parquet data source (spec 117 §7.3, T69): it names the file, the table and the request's
/// columns, and `COBOL::"INSIGHT-FILE-ROWS"` reads the rows into the batch in one step.
///
/// - **The file** is the project's, by the path of the `.cdsrc`, read again on every request.
/// - **Fields.** Each logical field becomes the column's `from`, a member's path or a header. A field the source does not
///   have answers 90.
/// - **Filters** are left to the runner, which applies every one: a file has no index to read less of it with.
///
/// Refused: a source of another kind, and a path, a table or a column that cannot be written into the program.
pub fn file_data_program(ds: &cobolt_insight::model::DataSource) -> Result<String, String> {
    let Some(kind) = ds.kind.file() else {
        return Err(format!("the data source {} is not a JSON, Excel or Parquet source", ds.name));
    };
    table_data_program(ds, kind, ds.path.as_deref().unwrap_or_default(), None)
}

/// `ds-<name>.cbl` for a REST data source (spec 117 §7.3, T70): `COBOL::"INSIGHT-FETCH"` leaves what the service answers in
/// a file of the Backend, unless the one there is still new enough, and the rest is [`file_data_program`]'s.
///
/// The program holds the connection's address and headers and the **name** of the environment variable with its key, as
/// the project does. `rest` is the project's REST connections.
pub fn rest_data_program(ds: &cobolt_insight::model::DataSource, rest: &[RestConnection]) -> Result<String, String> {
    if ds.kind != cobolt_insight::model::SourceKind::Rest {
        return Err(format!("the data source {} is not a REST source", ds.name));
    }
    let named = ds.connection.as_deref().unwrap_or_default().trim();
    let connection = rest.iter().find(|c| c.name.trim() == named).ok_or_else(|| format!("the data source {} reads the REST connection “{named}”, which the project does not have", ds.name))?;
    let ask = rest_request(connection, ds.path.as_deref().unwrap_or_default(), ds.cache_seconds)?;
    table_data_program(ds, cobolt_insight::files::FileKind::Json, &format!("{ANSWERS_DIR}/{}.json", ds.name), Some(&ask))
}

/// `ds-<name>.cbl` for a file on S3 (spec 117 §7.3, T71): `COBOL::"INSIGHT-FETCH"` brings the file, signed, unless the one
/// brought before is still new enough, and the rest is the program of the same file in the Backend's folder. It names the
/// variable that may hold the connection's keys and the connection's profile, as the project does. `aws` is the project's
/// AWS connections.
pub fn s3_data_program(ds: &cobolt_insight::model::DataSource, aws: &[AwsConnection]) -> Result<String, String> {
    let path = ds.path.as_deref().unwrap_or_default().trim();
    if !ds.on_s3() {
        return Err(format!("the data source {} is not a file on S3", ds.name));
    }
    let named = ds.connection.as_deref().unwrap_or_default().trim();
    let connection = aws.iter().find(|c| c.name.trim() == named).ok_or_else(|| format!("the data source {} reads the AWS connection “{named}”, which the project does not have", ds.name))?;
    let ask = s3_request(connection, path, ds.cache_seconds)?;
    let brought = format!("{ANSWERS_DIR}/{}.{}", ds.name, path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase());
    match ds.kind.file() {
        Some(kind) => {
            // The reader goes by the kind, and a workbook's own ending says which of its formats it is.
            let brought = if kind.endings().iter().any(|e| brought.ends_with(&format!(".{e}"))) { brought } else { format!("{ANSWERS_DIR}/{}.{}", ds.name, kind.endings()[0]) };
            table_data_program(ds, kind, &brought, Some(&ask))
        }
        None => csv_program(ds, &format!("{ANSWERS_DIR}/{}.csv", ds.name), Some(&ask)),
    }
}

/// How long one file of S3 may take: it may have 256 MB.
const S3_SECONDS: u32 = 300;

/// What a file on S3 is asked with: `path` (`s3://bucket/folder/file`), signed for `connection`'s region.
pub fn s3_request(connection: &AwsConnection, path: &str, keep_seconds: Option<u32>) -> Result<cobolt_insight::files::Fetch, String> {
    use cobolt_insight::files::{Fetch, SignIn, KEEP_SECONDS};
    let given = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
    let mut ask = Fetch::new(path.trim());
    ask.sign_in = Some((SignIn::Aws, cobolt_forms::connections::connection_key_env(&connection.id)));
    (ask.region, ask.profile) = (given(&connection.region), given(&connection.profile));
    (ask.keep_seconds, ask.timeout_seconds) = (keep_seconds.unwrap_or(KEEP_SECONDS), S3_SECONDS);
    Fetch::of_text(&ask.to_text()).map_err(|e| format!("the AWS connection {}: {e}", connection.name))
}

/// Where the Backend keeps what the services of its REST sources answered, and the files it brought from S3.
pub const ANSWERS_DIR: &str = "data/insights/answers";

/// What a REST source asks: `connection`'s address with `path` after it, its headers, and its key by the name of the
/// variable a form's RestClient also reads.
pub fn rest_request(connection: &RestConnection, path: &str, keep_seconds: Option<u32>) -> Result<cobolt_insight::files::Fetch, String> {
    use cobolt_insight::files::{Fetch, SignIn, KEEP_SECONDS};
    let name = &connection.name;
    let (base, path) = (connection.base_url.trim(), path.trim());
    let address = match path.chars().next() {
        None => base.to_string(),
        Some('?') => format!("{base}{path}"),
        Some(_) => format!("{}/{}", base.trim_end_matches('/'), path.trim_start_matches('/')),
    };
    let mut ask = Fetch::new(address);
    ask.headers = connection.default_headers.lines().filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).filter(|(k, _)| !k.is_empty()).collect();
    ask.sign_in = match connection.auth_type.trim() {
        "" | "None" => None,
        how => Some((SignIn::of_word(how).ok_or_else(|| format!("the REST connection {name} signs in with “{how}”, which a data source does not know"))?, cobolt_forms::connections::connection_key_env(&connection.id))),
    };
    ask.keep_seconds = keep_seconds.unwrap_or(KEEP_SECONDS);
    (ask.timeout_seconds, ask.redirects, ask.verify_tls) = (connection.timeout_seconds, connection.follow_redirects, connection.verify_tls);
    // Read back, so what the program would be refused is refused here, when it is written.
    Fetch::of_text(&ask.to_text()).map_err(|e| format!("the REST connection {name}: {e}"))
}

/// The program both read their rows with: `INSIGHT-FILE-ROWS` over the table of `path`, after `ask` when there is one.
fn table_data_program(ds: &cobolt_insight::model::DataSource, kind: cobolt_insight::files::FileKind, path: &str, ask: Option<&cobolt_insight::files::Fetch>) -> Result<String, String> {
    if !source_name_ok(&ds.name) {
        return Err(format!("“{}” is not a data source's name: use 2 to 29 capital letters, digits or hyphens, a letter first and not a hyphen last", ds.name));
    }
    let name = ds.name.as_str();
    let table = ds.table.from.as_deref().unwrap_or("$");
    for (what, text) in [("file", path), ("table", table)] {
        if !physical_ok(text) || text.len() > FILE_NAME_WIDTH {
            return Err(format!("the data source {name} reads the {what} “{text}”, which cannot be written into its program: one line of at most {FILE_NAME_WIDTH} characters"));
        }
    }
    for c in &ds.table.columns {
        let physical = c.from.as_deref().unwrap_or(&c.name);
        if !physical_ok(physical) || physical.len() > FILE_NAME_WIDTH {
            return Err(format!("the column {} of the data source {name} reads “{physical}”, which cannot be written into its program: one line of at most {FILE_NAME_WIDTH} characters", c.name));
        }
    }
    let columns = column_map(ds, |c| c.from.clone().unwrap_or_else(|| c.name.clone()));
    let (request_item, fetch) = match ask {
        None => (String::new(), String::new()),
        Some(ask) => fetch_step(name, ask, path)?,
    };
    let word_of_source = if ds.kind == cobolt_insight::model::SourceKind::Rest { "REST" } else { kind.word() };
    Ok(format!(
        r#"{banner}      *> DS-{name}: the data program of the {word_of_source} data source {name} (spec 117 §7.3). The runner reads the table
      *> of the file into the batch, and applies the request's filters.
       IDENTIFICATION DIVISION.
       PROGRAM-ID. DS-{name}.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 WS-NAME PIC X(30).
       01 WS-COLUMN PIC X({FILE_NAME_WIDTH}).
       01 WS-TEXT PIC X(1).
       01 WS-ORDINAL PIC 9(3).
       01 WS-F PIC 9(3).
       01 WS-COLUMNS PIC X({all_columns}).
       01 WS-COLUMNS-PTR PIC 9(9).
{request_item}       LINKAGE SECTION.
{request}{result}
       PROCEDURE DIVISION USING INSIGHT-REQUEST INSIGHT-RESULT.
       MAIN-PARA.
           MOVE "00" TO IS-STATUS
           MOVE SPACES TO IS-MESSAGE
           MOVE "N" TO IS-PUSHED-DOWN
           MOVE SPACES TO WS-COLUMNS
           MOVE 1 TO WS-COLUMNS-PTR
           PERFORM VARYING WS-F FROM 1 BY 1 UNTIL WS-F > IR-FIELD-COUNT OR IS-STATUS NOT = "00"
               MOVE IR-FIELD (WS-F) TO WS-NAME
               PERFORM FIND-COLUMN
               IF WS-F > 1
                   STRING X"09" DELIMITED BY SIZE
                       INTO WS-COLUMNS WITH POINTER WS-COLUMNS-PTR
                   END-STRING
               END-IF
               STRING FUNCTION TRIM (WS-COLUMN) DELIMITED BY SIZE
                   INTO WS-COLUMNS WITH POINTER WS-COLUMNS-PTR
               END-STRING
           END-PERFORM
{fetch}           IF IS-STATUS = "00"
               COBOL::"INSIGHT-FILE-ROWS" ( IS-BATCH-HANDLE {path} "{word}" {table} "{header}" WS-COLUMNS IS-STATUS IS-MESSAGE )
           END-IF
           GOBACK.
{find_column}"#,
        banner = banner(),
        word = kind.word(),
        all_columns = (FILE_NAME_WIDTH + 1) * cobolt_insight::exec::MAX_FIELDS,
        request = group("INSIGHT-REQUEST", REQUEST),
        result = group("INSIGHT-RESULT", RESULT),
        path = literal(path),
        table = literal(table),
        header = if ds.header.unwrap_or(true) { "Y" } else { "N" },
        find_column = find_column_paragraph(name, &columns),
    ))
}

/// The item that holds `ask`'s text, and the statements that bring what it asks for into `path`.
fn fetch_step(name: &str, ask: &cobolt_insight::files::Fetch, path: &str) -> Result<(String, String), String> {
    let text = ask.to_text();
    let lines: Vec<&str> = text.lines().collect();
    if let Some(long) = lines.iter().find(|l| !physical_ok(l)) {
        let what = long.split(':').next().unwrap_or_default();
        return Err(format!("the data source {name}: the {what} of its request cannot be written into its program: one line of at most {COLUMN_WIDTH} characters"));
    }
    let lines: String = lines.iter().map(|l| format!("                   {} X\"0A\"\n", literal(l))).collect();
    Ok((
        format!("       01 WS-REQUEST PIC X({}).\n", text.len()),
        format!("           IF IS-STATUS = \"00\"\n               STRING\n{lines}                   DELIMITED BY SIZE INTO WS-REQUEST\n               END-STRING\n               COBOL::\"INSIGHT-FETCH\" ( WS-REQUEST {} IS-STATUS IS-MESSAGE )\n           END-IF\n", literal(path)),
    ))
}

/// The longest path, table or column name of a file a data program holds.
const FILE_NAME_WIDTH: usize = 1000;

/// The COBOL field a program source's column reads.
fn program_field(c: &cobolt_insight::model::Column) -> String {
    c.from.clone().unwrap_or_else(|| c.name.replace('_', "-")).to_ascii_uppercase()
}

/// The PROGRAM-ID of [`sample_program`].
pub const SAMPLE: &str = "INSIGHT-SAMPLE";

/// The program that asks one data program for its first rows (`Run::sample`): what the IDE runs to preview a source as
/// the Backend would read it. It is never written into a project.
pub fn sample_program(source: &str) -> String {
    format!(
        r#"       IDENTIFICATION DIVISION.
       PROGRAM-ID. {SAMPLE}.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
{request}{result}       01 WS-HANDLE PIC 9(9).
       PROCEDURE DIVISION.
       MAIN-PARA.
           COBOL::"INSIGHT-NEXT-REQUEST" ( INSIGHT-REQUEST WS-HANDLE )
           INITIALIZE INSIGHT-RESULT
           MOVE WS-HANDLE TO IS-BATCH-HANDLE
           CALL {called} USING INSIGHT-REQUEST INSIGHT-RESULT
           GOBACK.
"#,
        request = group("INSIGHT-REQUEST", REQUEST),
        result = group("INSIGHT-RESULT", RESULT),
        called = literal(&data_program(source)),
    )
}

/// The bytes of one CSV record as the file holds it (a line), and of a line once a quoted value's line breaks join its
/// records.
const CSV_RECORD_WIDTH: u32 = 65_536;
const CSV_LINE_WIDTH: u32 = 131_072;
/// The columns one CSV line may have.
const CSV_MAX_CELLS: u32 = 256;

/// `ds-<name>.cbl` for a CSV data source (spec 117 §7.3, T18): it reads the file line by line (`LINE SEQUENTIAL`), splits
/// each line into its values as RFC 4180 does, and hands the request's fields to the runner with `COBOL::"INSIGHT-ROW"`.
///
/// - **Columns.** With a header (`header`, the default), each field's column is found by name in the first line: `from`,
///   or the column's own name, case ignored, so the file's columns may come in any order. A field whose column the
///   header lacks answers 90. Without a header, the columns are the `.cdsrc`'s, in its order, and `from` is refused.
/// - **Values.** A value may be quoted (`"…"`, a quote inside doubled), and then hold the delimiter and line breaks; a
///   UTF-8 byte-order mark before the first line is dropped, and so is a carriage return ending a line. An empty value is
///   empty text in a text column and NULL in any other; a value the line does not have (a short line) is NULL. Blank
///   lines are skipped.
/// - **Filters.** `EQ` and `IN` on text columns are applied here, comparing as the runner does (exactly, trailing spaces
///   ignored); other filters stay with the runner, which applies every filter again. With every filter applied, the
///   program stops after `IR-LIMIT` rows.
/// - **Failures.** 90 naming the data source and the file status, a value longer than 1,024 bytes, a line longer than
///   65,536 bytes, or more than 256 columns: never a cut value.
///
/// Refused: a source that is not CSV, a path that cannot be written into the program, a delimiter that is not one
/// printable ASCII character other than a quote, and `from` on a source without a header.
/// `DS-X-<FLOW>`, the data program of a materialized flow's extract (spec 118 T19): [`csv_data_program`], and one
/// difference. The extract writes NULL as an empty value and an empty text as `""` (`cobolt_insight::extract`), so
/// here an empty value is NULL in every column unless it was quoted. A CSV source's program reads an empty value in a
/// text column as an empty text, as a spreadsheet writes it.
pub fn extract_data_program(ds: &cobolt_insight::model::DataSource) -> Result<String, String> {
    let mut text = csv_data_program(ds)?;
    // Each value remembers whether it was quoted: set when NEW-CELL starts it, marked when a quote opens.
    let edits = [
        ("               10 WS-CELL-LEN PIC 9(9).\n", "               10 WS-CELL-LEN PIC 9(9).\n               10 WS-CELL-QUOTED PIC X(1).\n"),
        ("               MOVE 0 TO WS-CELL-LEN (WS-CELL-COUNT)\n", "               MOVE 0 TO WS-CELL-LEN (WS-CELL-COUNT)\n               MOVE \"N\" TO WS-CELL-QUOTED (WS-CELL-COUNT)\n"),
        ("                   WHEN WS-CH = X\"22\"\n                       MOVE \"Y\" TO WS-IN-QUOTES\n", "                   WHEN WS-CH = X\"22\"\n                       MOVE \"Y\" TO WS-IN-QUOTES\n                       MOVE \"Y\" TO WS-CELL-QUOTED (WS-CELL-COUNT)\n"),
        (
            "               IF WS-C > WS-CELL-COUNT OR (WS-VALUE-LEN = 0 AND WS-FIELD-TEXT (WS-F) = \"N\")\n",
            "      *> The extract's NULL: an empty value not quoted, in a text column too.\n               IF WS-C > WS-CELL-COUNT OR (WS-VALUE-LEN = 0 AND (WS-FIELD-TEXT (WS-F) = \"N\" OR WS-CELL-QUOTED (WS-C) = \"N\"))\n",
        ),
    ];
    for (from, to) in edits {
        if text.matches(from).count() != 1 {
            return Err(format!("the extract's data program could not be written from the CSV one (at “{}”)", from.trim()));
        }
        text = text.replacen(from, to, 1);
    }
    Ok(text.replacen(&format!("the data program of the CSV data source {}", ds.name), &format!("the data program of the extract of the materialized query {}", ds.table.name), 1))
}

pub fn csv_data_program(ds: &cobolt_insight::model::DataSource) -> Result<String, String> {
    csv_program(ds, ds.path.as_deref().unwrap_or_default(), None)
}

/// [`csv_data_program`] over the file `path`, after `ask` when there is one.
fn csv_program(ds: &cobolt_insight::model::DataSource, path: &str, ask: Option<&cobolt_insight::files::Fetch>) -> Result<String, String> {
    use cobolt_insight::model::SourceKind;
    if ds.kind != SourceKind::Csv {
        return Err(format!("the data source {} is not a CSV source", ds.name));
    }
    if !source_name_ok(&ds.name) {
        return Err(format!("“{}” is not a data source's name: use 2 to 29 capital letters, digits or hyphens, a letter first and not a hyphen last", ds.name));
    }
    let name = ds.name.as_str();
    let (request_item, fetch) = match ask {
        None => (String::new(), String::new()),
        Some(ask) => {
            let (item, step) = fetch_step(name, ask, path)?;
            (item, format!("{step}           IF IS-STATUS NOT = \"00\"\n               GOBACK\n           END-IF\n"))
        }
    };
    if !physical_ok(path) {
        return Err(format!("the data source {name} reads the file “{path}”, which cannot be written into its program: one line of at most {COLUMN_WIDTH} characters"));
    }
    let delimiter = ds.delimiter.as_deref().unwrap_or(",");
    let d = match delimiter.as_bytes() {
        [b] if (b' '..=b'~').contains(b) && *b != b'"' || *b == b'\t' => *b,
        _ => return Err(format!("the data source {name} separates its values with “{delimiter}”: use one printable ASCII character other than a quote, or a tab")),
    };
    let header = ds.header.unwrap_or(true);
    if !header {
        if let Some(c) = ds.table.columns.iter().find(|c| c.from.is_some()) {
            return Err(format!("the column {} of the data source {name} names “{}”, but the file has no header: its columns are read in the order of the source's", c.name, c.from.as_deref().unwrap_or_default()));
        }
    }
    for c in &ds.table.columns {
        let physical = c.from.as_deref().unwrap_or(&c.name);
        if !physical_ok(physical) || physical.len() > 1024 {
            return Err(format!("the column {} of the data source {name} reads “{physical}”, which cannot be written into its program", c.name));
        }
    }
    let columns = column_map(ds, |c| c.from.clone().unwrap_or_else(|| c.name.clone()));
    let delim = format!("X\"{d:02X}\"");
    let find_position = if header {
        r#"           MOVE 0 TO WS-POSITION
           MOVE FUNCTION UPPER-CASE (WS-COLUMN) TO WS-WANTED
           PERFORM VARYING WS-C FROM 1 BY 1 UNTIL WS-C > WS-HEADER-COUNT OR WS-POSITION > 0
               IF WS-HEADER (WS-C) = WS-WANTED
                   MOVE WS-C TO WS-POSITION
               END-IF
           END-PERFORM
"#
    } else {
        "           MOVE WS-ORDINAL TO WS-POSITION\n"
    };
    let read_header = if header {
        r#"      *> The header: each column's name, upper-cased, for FIND-POSITION.
           IF IS-STATUS = "00"
               PERFORM READ-LINE
               IF WS-EOF = "Y"
                   MOVE "Y" TO WS-EMPTY
               ELSE
                   PERFORM SPLIT-LINE
                   MOVE WS-CELL-COUNT TO WS-HEADER-COUNT
                   PERFORM VARYING WS-C FROM 1 BY 1 UNTIL WS-C > WS-CELL-COUNT
                       MOVE SPACES TO WS-HEADER (WS-C)
                       IF WS-CELL-LEN (WS-C) > 0
                           MOVE WS-CELL-LEN (WS-C) TO WS-K
                           MOVE FUNCTION UPPER-CASE (WS-CELL-TEXT (WS-C) (1:WS-K)) TO WS-HEADER (WS-C)
                       END-IF
                   END-PERFORM
               END-IF
           END-IF
"#
    } else {
        ""
    };
    Ok(format!(
        r#"{banner}      *> DS-{name}: the data program of the CSV data source {name} (spec 117 §7.3). It reads the file line by
      *> line and hands the fields the request names to the runner.
       IDENTIFICATION DIVISION.
       PROGRAM-ID. DS-{name}.
       ENVIRONMENT DIVISION.
       INPUT-OUTPUT SECTION.
       FILE-CONTROL.
           SELECT DS-{name}-FILE ASSIGN TO {path}
               ORGANIZATION IS LINE SEQUENTIAL
               FILE STATUS IS WS-FS.
       DATA DIVISION.
       FILE SECTION.
       FD DS-{name}-FILE
           RECORD IS VARYING IN SIZE FROM 0 TO {CSV_RECORD_WIDTH} CHARACTERS
           DEPENDING ON WS-REC-LEN.
       01 DS-{name}-REC PIC X({CSV_RECORD_WIDTH}).
       WORKING-STORAGE SECTION.
       01 WS-FS PIC X(2).
       01 WS-REC-LEN PIC 9(9).
       01 WS-REC-FROM PIC 9(9).
       01 WS-OPENED PIC X(1).
       01 WS-EOF PIC X(1).
       01 WS-EMPTY PIC X(1).
       01 WS-FIRST PIC X(1).
       01 WS-LINE PIC X({CSV_LINE_WIDTH}).
       01 WS-LINE-LEN PIC 9(9).
       01 WS-QUOTES PIC 9(9).
       01 WS-I PIC 9(9).
       01 WS-CH PIC X(1).
       01 WS-IN-QUOTES PIC X(1).
       01 WS-C PIC 9(5).
       01 WS-CELL-COUNT PIC 9(5).
       01 WS-CELLS.
           05 WS-CELL OCCURS {CSV_MAX_CELLS} TIMES.
               10 WS-CELL-TEXT PIC X(1024).
               10 WS-CELL-LEN PIC 9(9).
       01 WS-HEADER-COUNT PIC 9(5).
       01 WS-HEADERS.
           05 WS-HEADER PIC X(1024) OCCURS {CSV_MAX_CELLS} TIMES.
       01 WS-WANTED PIC X(1024).
       01 WS-POSITION PIC 9(5).
       01 WS-FIELDS.
           05 WS-FIELD OCCURS 64 TIMES.
               10 WS-FIELD-POS PIC 9(5).
               10 WS-FIELD-TEXT PIC X(1).
       01 WS-FILTER-COUNT PIC 9(3).
       01 WS-FILTERS.
           05 WS-FILTER OCCURS 32 TIMES.
               10 WS-FILTER-POS PIC 9(5).
               10 WS-FILTER-N PIC 9(3).
               10 WS-FILTER-VALUE PIC X(256) OCCURS 32 TIMES.
       01 WS-MATCH PIC X(1).
       01 WS-HIT PIC X(1).
       01 WS-LIMITED PIC X(1).
{shared}{request_item}       LINKAGE SECTION.
{request}{result}
       PROCEDURE DIVISION USING INSIGHT-REQUEST INSIGHT-RESULT.
       MAIN-PARA.
           MOVE "00" TO IS-STATUS
           MOVE SPACES TO IS-MESSAGE
           MOVE "N" TO IS-PUSHED-DOWN WS-LONG WS-OPENED WS-EOF WS-EMPTY WS-LIMITED
           MOVE "Y" TO WS-FIRST
           MOVE 0 TO WS-HANDED WS-HEADER-COUNT WS-FILTER-COUNT
{fetch}           OPEN INPUT DS-{name}-FILE
           IF WS-FS NOT = "00"
               PERFORM FILE-FAILED
           ELSE
               MOVE "Y" TO WS-OPENED
           END-IF
{read_header}           IF IS-STATUS = "00" AND WS-EMPTY = "N"
               PERFORM PLAN-FIELDS
           END-IF
           IF IS-STATUS = "00" AND WS-EMPTY = "N"
               PERFORM PLAN-FILTERS
           END-IF
           IF IS-STATUS = "00" AND WS-EMPTY = "N"
               PERFORM READ-ROWS
           END-IF
           IF WS-OPENED = "Y"
               CLOSE DS-{name}-FILE
           END-IF
           GOBACK.
      *> Each field's column in the line, and whether it is text.
       PLAN-FIELDS.
           PERFORM VARYING WS-F FROM 1 BY 1 UNTIL WS-F > IR-FIELD-COUNT OR IS-STATUS NOT = "00"
               MOVE IR-FIELD (WS-F) TO WS-NAME
               PERFORM FIND-COLUMN
               IF IS-STATUS = "00"
                   PERFORM FIND-POSITION
                   MOVE WS-POSITION TO WS-FIELD-POS (WS-F)
                   MOVE WS-TEXT TO WS-FIELD-TEXT (WS-F)
               END-IF
           END-PERFORM.
{find_column}       FIND-POSITION.
{find_position}           IF WS-POSITION = 0
               MOVE "90" TO IS-STATUS
               MOVE SPACES TO IS-MESSAGE
               STRING {no_header} DELIMITED BY SIZE
                   FUNCTION TRIM (WS-NAME) DELIMITED BY SIZE
                   "." DELIMITED BY SIZE
                   INTO IS-MESSAGE
               END-STRING
           END-IF.
      *> EQ and IN filters on text columns, applied to each line; with all of them applied, IR-LIMIT rows at most.
       PLAN-FILTERS.
           MOVE 0 TO WS-PUSHED
           PERFORM VARYING WS-F FROM 1 BY 1 UNTIL WS-F > IR-FILTER-COUNT OR IS-STATUS NOT = "00"
               MOVE IR-F-FIELD (WS-F) TO WS-NAME
               PERFORM FIND-COLUMN
               IF IS-STATUS = "00" AND WS-TEXT = "Y"
                  AND (IR-F-OP (WS-F) = "EQ" OR IR-F-OP (WS-F) = "IN")
                   PERFORM FIND-POSITION
                   IF IS-STATUS = "00"
                       ADD 1 TO WS-FILTER-COUNT WS-PUSHED
                       MOVE WS-POSITION TO WS-FILTER-POS (WS-FILTER-COUNT)
                       MOVE 0 TO WS-FILTER-N (WS-FILTER-COUNT)
                       MOVE 1 TO WS-AT
                       PERFORM UNTIL WS-AT > 256 OR WS-FILTER-N (WS-FILTER-COUNT) = 32
                           ADD 1 TO WS-FILTER-N (WS-FILTER-COUNT)
                           MOVE WS-FILTER-N (WS-FILTER-COUNT) TO WS-V
                           MOVE SPACES TO WS-FILTER-VALUE (WS-FILTER-COUNT WS-V)
                           UNSTRING IR-F-VALUE (WS-F) DELIMITED BY X"09"
                               INTO WS-FILTER-VALUE (WS-FILTER-COUNT WS-V) WITH POINTER WS-AT
                           END-UNSTRING
                       END-PERFORM
                   END-IF
               END-IF
           END-PERFORM
           IF IS-STATUS = "00" AND WS-PUSHED = IR-FILTER-COUNT
               MOVE "Y" TO IS-PUSHED-DOWN
               IF IR-LIMIT > 0
                   MOVE "Y" TO WS-LIMITED
               END-IF
           END-IF.
      *> Each line: split, filtered, and its fields handed to the runner.
       READ-ROWS.
           MOVE "N" TO WS-DONE
           PERFORM UNTIL WS-DONE = "Y"
               PERFORM READ-LINE
               IF WS-EOF = "Y"
                   MOVE "Y" TO WS-DONE
               ELSE
                   IF WS-LINE-LEN > 0 AND IS-STATUS = "00"
                       PERFORM SPLIT-LINE
                   END-IF
                   IF WS-LINE-LEN > 0 AND IS-STATUS = "00"
                       PERFORM MATCH-FILTERS
                       IF WS-MATCH = "Y"
                           PERFORM HAND-ROW
                       END-IF
                   END-IF
               END-IF
               IF IS-STATUS NOT = "00"
                   MOVE "Y" TO WS-DONE
               END-IF
               IF WS-LIMITED = "Y" AND WS-HANDED NOT < IR-LIMIT
                   MOVE "Y" TO WS-DONE
               END-IF
           END-PERFORM.
      *> One line of values: a record, and the next ones while a quoted value is open (an odd number of quotes).
       READ-LINE.
           MOVE 0 TO WS-LINE-LEN
           PERFORM READ-RECORD
           IF WS-EOF = "N"
               PERFORM ADD-RECORD
               MOVE 0 TO WS-QUOTES
               IF WS-LINE-LEN > 0
                   INSPECT WS-LINE (1:WS-LINE-LEN) TALLYING WS-QUOTES FOR ALL X"22"
               END-IF
               PERFORM UNTIL FUNCTION MOD (WS-QUOTES, 2) = 0 OR WS-EOF = "Y" OR IS-STATUS NOT = "00"
                   PERFORM READ-RECORD
                   IF WS-EOF = "N"
                       IF WS-LINE-LEN < {CSV_LINE_WIDTH}
                           ADD 1 TO WS-LINE-LEN
                           MOVE X"0A" TO WS-LINE (WS-LINE-LEN:1)
                       END-IF
                       PERFORM ADD-RECORD
                       MOVE 0 TO WS-QUOTES
                       INSPECT WS-LINE (1:WS-LINE-LEN) TALLYING WS-QUOTES FOR ALL X"22"
                   END-IF
               END-PERFORM
               MOVE "N" TO WS-EOF
           END-IF.
       READ-RECORD.
           READ DS-{name}-FILE
               AT END
                   MOVE "Y" TO WS-EOF
           END-READ
           IF WS-EOF = "N" AND WS-FS NOT = "00"
               MOVE "Y" TO WS-EOF
               PERFORM FILE-FAILED
           END-IF.
      *> The record onto the line: a byte-order mark first in the file and a carriage return last are not data. The mark is
      *> known by its first byte, X"EF" (ORD 240): the interpreter reads a reference to the 2nd or 3rd byte of a character
      *> as the whole character, so X"EFBBBF" cannot be compared byte by byte on both engines.
       ADD-RECORD.
           MOVE 1 TO WS-REC-FROM
           IF WS-FIRST = "Y"
               MOVE "N" TO WS-FIRST
               IF WS-REC-LEN NOT < 3 AND FUNCTION ORD (DS-{name}-REC (1:1)) = 240
                   MOVE 4 TO WS-REC-FROM
               END-IF
           END-IF
           IF WS-REC-LEN NOT < WS-REC-FROM AND DS-{name}-REC (WS-REC-LEN:1) = X"0D"
               SUBTRACT 1 FROM WS-REC-LEN
           END-IF
           IF WS-REC-LEN = {CSV_RECORD_WIDTH}
               MOVE "90" TO IS-STATUS
               MOVE {line_too_long} TO IS-MESSAGE
           ELSE
               IF WS-REC-LEN NOT < WS-REC-FROM
                   COMPUTE WS-K = WS-REC-LEN - WS-REC-FROM + 1
                   IF WS-LINE-LEN + WS-K > {CSV_LINE_WIDTH}
                       MOVE "90" TO IS-STATUS
                       MOVE {line_too_long} TO IS-MESSAGE
                   ELSE
                       MOVE DS-{name}-REC (WS-REC-FROM:WS-K) TO WS-LINE (WS-LINE-LEN + 1:WS-K)
                       ADD WS-K TO WS-LINE-LEN
                   END-IF
               END-IF
           END-IF.
      *> The line's values into WS-CELL: UNSTRING when it holds no quote, else one character at a time.
       SPLIT-LINE.
           MOVE 0 TO WS-QUOTES
           INSPECT WS-LINE (1:WS-LINE-LEN) TALLYING WS-QUOTES FOR ALL X"22"
           IF WS-QUOTES = 0
               PERFORM SPLIT-PLAIN
           ELSE
               PERFORM SPLIT-QUOTED
           END-IF.
       SPLIT-PLAIN.
           MOVE 0 TO WS-CELL-COUNT
           MOVE 1 TO WS-AT
           PERFORM UNTIL WS-AT > WS-LINE-LEN OR IS-STATUS NOT = "00"
               PERFORM NEW-CELL
               IF IS-STATUS = "00"
                   MOVE 0 TO WS-K
                   UNSTRING WS-LINE (1:WS-LINE-LEN) DELIMITED BY {delim}
                       INTO WS-CELL-TEXT (WS-CELL-COUNT) COUNT IN WS-K
                       WITH POINTER WS-AT
                   END-UNSTRING
                   MOVE WS-K TO WS-CELL-LEN (WS-CELL-COUNT)
                   IF WS-K > 1024
                       PERFORM VALUE-TOO-LONG
                   END-IF
               END-IF
           END-PERFORM
      *> A delimiter last on the line ends with an empty value.
           IF IS-STATUS = "00" AND WS-LINE (WS-LINE-LEN:1) = {delim}
               PERFORM NEW-CELL
           END-IF.
       SPLIT-QUOTED.
           MOVE 0 TO WS-CELL-COUNT
           PERFORM NEW-CELL
           MOVE "N" TO WS-IN-QUOTES
           PERFORM VARYING WS-I FROM 1 BY 1 UNTIL WS-I > WS-LINE-LEN OR IS-STATUS NOT = "00"
               MOVE WS-LINE (WS-I:1) TO WS-CH
               EVALUATE TRUE
                   WHEN WS-IN-QUOTES = "Y" AND WS-CH = X"22"
                       IF WS-I < WS-LINE-LEN AND WS-LINE (WS-I + 1:1) = X"22"
                           PERFORM ADD-CHAR
                           ADD 1 TO WS-I
                       ELSE
                           MOVE "N" TO WS-IN-QUOTES
                       END-IF
                   WHEN WS-IN-QUOTES = "Y"
                       PERFORM ADD-CHAR
                   WHEN WS-CH = X"22"
                       MOVE "Y" TO WS-IN-QUOTES
                   WHEN WS-CH = {delim}
                       PERFORM NEW-CELL
                   WHEN OTHER
                       PERFORM ADD-CHAR
               END-EVALUATE
           END-PERFORM.
       NEW-CELL.
           IF WS-CELL-COUNT = {CSV_MAX_CELLS}
               MOVE "90" TO IS-STATUS
               MOVE {too_many} TO IS-MESSAGE
           ELSE
               ADD 1 TO WS-CELL-COUNT
               MOVE SPACES TO WS-CELL-TEXT (WS-CELL-COUNT)
               MOVE 0 TO WS-CELL-LEN (WS-CELL-COUNT)
           END-IF.
       ADD-CHAR.
           ADD 1 TO WS-CELL-LEN (WS-CELL-COUNT)
           MOVE WS-CELL-LEN (WS-CELL-COUNT) TO WS-K
           IF WS-K > 1024
               PERFORM VALUE-TOO-LONG
           ELSE
               MOVE WS-CH TO WS-CELL-TEXT (WS-CELL-COUNT) (WS-K:1)
           END-IF.
       VALUE-TOO-LONG.
           MOVE "90" TO IS-STATUS
           MOVE {value_too_long} TO IS-MESSAGE.
      *> Whether the line passes every filter applied here, as the runner compares: exactly, trailing spaces ignored.
       MATCH-FILTERS.
           MOVE "Y" TO WS-MATCH
           PERFORM VARYING WS-V FROM 1 BY 1 UNTIL WS-V > WS-FILTER-COUNT OR WS-MATCH = "N"
               MOVE WS-FILTER-POS (WS-V) TO WS-C
               MOVE "N" TO WS-HIT
               IF WS-C NOT > WS-CELL-COUNT
                   MOVE SPACES TO WS-VALUE
                   IF WS-CELL-LEN (WS-C) > 0
                       MOVE WS-CELL-LEN (WS-C) TO WS-K
                       MOVE WS-CELL-TEXT (WS-C) (1:WS-K) TO WS-VALUE
                   END-IF
                   PERFORM VARYING WS-N FROM 1 BY 1 UNTIL WS-N > WS-FILTER-N (WS-V) OR WS-HIT = "Y"
                       IF WS-VALUE = WS-FILTER-VALUE (WS-V WS-N)
                           MOVE "Y" TO WS-HIT
                       END-IF
                   END-PERFORM
               END-IF
               IF WS-HIT = "N"
                   MOVE "N" TO WS-MATCH
               END-IF
           END-PERFORM.
      *> The request's fields of the line: a missing value, or an empty one outside a text column, is NULL (\N).
       HAND-ROW.
           PERFORM CLEAR-ROW
           PERFORM VARYING WS-F FROM 1 BY 1 UNTIL WS-F > IR-FIELD-COUNT OR WS-LONG = "Y"
               IF WS-F > 1
{row_tab}               END-IF
               MOVE WS-FIELD-POS (WS-F) TO WS-C
               MOVE 0 TO WS-VALUE-LEN
               IF WS-C NOT > WS-CELL-COUNT
                   MOVE WS-CELL-LEN (WS-C) TO WS-VALUE-LEN
               END-IF
               IF WS-C > WS-CELL-COUNT OR (WS-VALUE-LEN = 0 AND WS-FIELD-TEXT (WS-F) = "N")
{row_null}               ELSE
                   IF WS-VALUE-LEN > 0
                       MOVE WS-CELL-TEXT (WS-C) (1:WS-VALUE-LEN) TO WS-VALUE
                       MOVE 0 TO WS-SPECIAL
                       INSPECT WS-VALUE (1:WS-VALUE-LEN) TALLYING WS-SPECIAL FOR ALL X"09" ALL X"0A" ALL X"0D" ALL "\"
                       IF WS-SPECIAL > 0
                           PERFORM ESCAPE-VALUE
                       ELSE
{row_value}                       END-IF
                   END-IF
               END-IF
           END-PERFORM
           PERFORM SEND-ROW.
{escape}{send_row}      *> 90 in the source's words: the data source and the file status.
       FILE-FAILED.
           MOVE "90" TO IS-STATUS
           MOVE SPACES TO IS-MESSAGE
           STRING {failed} DELIMITED BY SIZE
               WS-FS DELIMITED BY SIZE
               ")." DELIMITED BY SIZE
               INTO IS-MESSAGE
           END-STRING
           DISPLAY "DS-{name}: file status " WS-FS.
"#,
        banner = banner(),
        path = literal(path),
        shared = shared_items(),
        request = group("INSIGHT-REQUEST", REQUEST),
        result = group("INSIGHT-RESULT", RESULT),
        find_column = find_column_paragraph(name, &columns),
        no_header = literal(&format!("The file of the data source {name} has no column for the field ")),
        line_too_long = literal(&format!("A line of the data source {name}'s file is longer than {CSV_RECORD_WIDTH} bytes.")),
        too_many = literal(&format!("A line of the data source {name}'s file has more than {CSV_MAX_CELLS} values.")),
        value_too_long = literal(&format!("A value of the data source {name} is longer than the 1024 characters a data program reads.")),
        row_tab = row(19, &["X\"09\""]),
        row_null = row(19, &["\"\\N\""]),
        row_value = row(27, &["WS-VALUE (1:WS-VALUE-LEN)"]),
        escape = escape_paragraph("ESCAPE-VALUE", "WS-VALUE (1:WS-VALUE-LEN)", "WS-VALUE-LEN", true),
        send_row = send_row_paragraph(name),
        failed = literal(&format!("The data source {name} could not be read (file status ")),
    ))
}
