// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T15: the Visual Insights data contract's copybooks (§7.2). They are the spec's
//! layouts field for field, carry the generated-code banner, are the same bytes on every call,
//! and parse and check clean inside a program. T16d: `INSIGHT-ANSWER`, and the generated
//! `INSIGHT-SERVICE`, which parses and checks clean and holds the copybooks' groups.
//!
//! ```text
//! cargo test -p cobolt-codegen insights
//! ```

use cobolt_codegen::insights::{
    answer_copybook, copybooks, exports_toml, files, query_copybook, request_copybook, result_copybook, service_program, ServiceSettings, CONTRACT, JSON_WIDTH, SERVICE,
};
use cobolt_codegen::remote_controls::GENERATED_MARK;

/// The data items of a copybook, as `level name picture [OCCURS n]`, comments dropped.
fn items(copybook: &str) -> Vec<String> {
    copybook
        .lines()
        .filter(|l| !l.trim_start().starts_with("*>"))
        .map(|l| l.split("*>").next().unwrap().split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

#[test]
fn insights_copybooks_are_the_spec_layouts() {
    assert_eq!(CONTRACT, 2);
    assert_eq!(
        items(&query_copybook()),
        [
            "01 INSIGHT-QUERY.",
            "05 IQ-CONTRACT PIC 9(3).",
            "05 IQ-INSIGHT PIC X(64).",
            "05 IQ-VERSION PIC X(16).",
            "05 IQ-PAGE PIC X(64).",
            "05 IQ-VISUAL PIC X(64).",
            "05 IQ-LANG PIC X(8).",
            "05 IQ-TEXT-LEN PIC 9(6).",
            "05 IQ-TEXT PIC X(16000).",
        ]
    );
    assert_eq!(
        items(&request_copybook()),
        [
            "01 INSIGHT-REQUEST.",
            "05 IR-CONTRACT PIC 9(3).",
            "05 IR-SOURCE PIC X(30).",
            "05 IR-FIELD-COUNT PIC 9(3).",
            "05 IR-FIELD PIC X(30) OCCURS 64 TIMES.",
            "05 IR-FILTER-COUNT PIC 9(3).",
            "05 IR-FILTER OCCURS 32 TIMES.",
            "10 IR-F-FIELD PIC X(30).",
            "10 IR-F-OP PIC X(4).",
            "10 IR-F-VALUE PIC X(256).",
            "05 IR-GROUP-COUNT PIC 9(3).",
            "05 IR-GROUP PIC X(30) OCCURS 16 TIMES.",
            "05 IR-LIMIT PIC 9(9).",
            "05 IR-USER PIC X(128).",
        ]
    );
    assert_eq!(
        items(&result_copybook()),
        ["01 INSIGHT-RESULT.", "05 IS-STATUS PIC X(2).", "05 IS-MESSAGE PIC X(256).", "05 IS-PUSHED-DOWN PIC X(1).", "05 IS-BATCH-HANDLE PIC 9(9)."]
    );
    assert_eq!(
        items(&answer_copybook()),
        [
            "01 INSIGHT-ANSWER.",
            "05 IA-STATUS PIC X(2).",
            "05 IA-TRUNCATED PIC X(1).",
            "05 IA-MESSAGE PIC X(256).",
            "05 IA-STATEMENT PIC X(16000).",
            "05 IA-JSON-LEN PIC 9(9).",
            &format!("05 IA-JSON PIC X({JSON_WIDTH})."),
        ]
    );
    // The convention the spec leaves open is written where a data program's author reads it.
    assert!(request_copybook().contains("10 IR-F-VALUE PIC X(256)."));
    assert!(request_copybook().contains("*> IN: the values separated by X\"09\""));
}

#[test]
fn insights_copybooks_carry_the_banner_and_are_byte_stable() {
    let first = copybooks();
    for ((name, text), (_, again)) in first.iter().zip(copybooks()) {
        assert_eq!(*text, again, "{name} is the same bytes on every call");
        assert!(text.lines().take(4).any(|l| l.contains(GENERATED_MARK)), "{name} carries the generated-code mark");
        assert!(text.ends_with('\n') && !text.contains('\t') && !text.contains("\r"), "{name}");
        assert!(text.lines().all(|l| l == l.trim_end()), "{name} has no trailing blanks");
    }
    let names: Vec<&str> = first.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, ["INSIGHT-QUERY.cpy", "INSIGHT-REQUEST.cpy", "INSIGHT-RESULT.cpy", "INSIGHT-ANSWER.cpy"]);
}

#[test]
fn insights_copybooks_parse_and_check_clean_in_a_program() {
    let groups: String = copybooks().iter().map(|(_, t)| t.as_str()).collect();
    for section in ["WORKING-STORAGE", "LINKAGE"] {
        let using = if section == "LINKAGE" { " USING INSIGHT-QUERY INSIGHT-REQUEST INSIGHT-RESULT INSIGHT-ANSWER" } else { "" };
        let src = format!(
            "       IDENTIFICATION DIVISION.\n       PROGRAM-ID. INSIGHT-CHECK.\n       DATA DIVISION.\n       {section} SECTION.\n{groups}       PROCEDURE DIVISION{using}.\n           MOVE 2 TO IQ-CONTRACT\n           MOVE \"EQ\" TO IR-F-OP (1)\n           MOVE \"00\" TO IS-STATUS\n           GOBACK.\n"
        );
        let parsed = cobolt_parser::parse(cobolt_lexer::tokenize(&src, cobolt_lexer::SourceFormat::Free));
        let errors: Vec<String> =
            parsed.diagnostics.iter().filter(|d| d.is_error()).map(|d| format!("line {}: {}", d.span.line, d.message)).collect();
        assert!(errors.is_empty(), "{errors:?}\n{src}");
        let program = parsed.program.expect("a program");
        let sem: Vec<String> = cobolt_semantic::analyze(&program).errors().map(|d| d.message.clone()).collect();
        assert!(sem.is_empty(), "{section}: {sem:?}\n{src}");
    }
}

/// T13: the built-in reads `INSIGHT-QUERY` by the widths this copybook declares.
#[test]
fn insights_query_copybook_is_the_layout_the_built_in_reads() {
    let declared: Vec<(String, usize)> = items(&query_copybook())
        .iter()
        .skip(1)
        .map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            let pic = w[3].trim_end_matches('.');
            let n: usize = pic[pic.find('(').unwrap() + 1..pic.len() - 1].parse().unwrap();
            (w[1].to_string(), n)
        })
        .collect();
    let read: Vec<(String, usize)> = cobolt_insight::service::QUERY_LAYOUT.iter().map(|(n, w)| (n.to_string(), *w)).collect();
    assert_eq!(declared, read);
    assert_eq!(cobolt_insight::service::QUERY_CONTRACT, CONTRACT);
}

/// The bytes a copybook's record holds: each elementary item's width times the `OCCURS` of the
/// item and of every group around it.
fn record_len(copybook: &str) -> usize {
    let mut around: Vec<(u32, usize)> = Vec::new();
    let mut total = 0;
    for line in items(copybook).iter().filter(|l| !l.is_empty()) {
        let w: Vec<&str> = line.trim_end_matches('.').split(' ').collect();
        let level: u32 = w[0].parse().unwrap();
        around.retain(|(l, _)| *l < level);
        let occurs = w.iter().position(|x| *x == "OCCURS").map_or(1, |i| w[i + 1].parse::<usize>().unwrap());
        let outer: usize = around.iter().map(|(_, n)| n).product();
        match w.iter().position(|x| *x == "PIC") {
            Some(i) => {
                let pic = w[i + 1].trim_end_matches('.');
                total += pic[pic.find('(').unwrap() + 1..pic.find(')').unwrap()].parse::<usize>().unwrap() * occurs * outer;
            }
            None => around.push((level, occurs)),
        }
    }
    total
}

/// Spec 117 T16a: `INSIGHT-REQUEST` is the record the runner writes for a data program
/// (`cobolt_insight::exec`), byte for byte: its length, and its fields where the copybook puts them.
#[test]
fn insights_request_copybook_is_the_record_the_runner_writes() {
    use cobolt_insight::exec::{Filter, SourceRequest, MAX_FIELDS, MAX_FILTERS, MAX_GROUPS, REQUEST_CONTRACT, REQUEST_LEN};
    let cpy = request_copybook();
    assert_eq!(record_len(&cpy), REQUEST_LEN);
    for (name, n) in [("IR-FIELD ", MAX_FIELDS), ("IR-FILTER ", MAX_FILTERS), ("IR-GROUP ", MAX_GROUPS)] {
        assert!(items(&cpy).iter().any(|l| l.contains(name) && l.contains(&format!("OCCURS {n} TIMES"))), "{name}OCCURS {n}");
    }
    let r = SourceRequest {
        source: "LEDGER-PG".into(),
        table: "ledger".into(),
        alias: "l".into(),
        fields: vec!["channel".into(), "revenue".into()],
        filters: vec![Filter { field: "month".into(), values: vec!["Mar".into(), "Apr".into()] }],
        limit: Some(25),
    };
    let rec = String::from_utf8(r.to_record("ana")).unwrap();
    assert_eq!(rec.len(), REQUEST_LEN);
    assert_eq!(&rec[..3], format!("{REQUEST_CONTRACT:03}"));
    assert_eq!(rec[3..33].trim_end(), "LEDGER-PG", "IR-SOURCE");
    assert_eq!(&rec[33..36], "002", "IR-FIELD-COUNT");
    assert_eq!(rec[36..66].trim_end(), "channel");
    let filters = 36 + MAX_FIELDS * 30;
    assert_eq!(&rec[filters..filters + 3], "001", "IR-FILTER-COUNT");
    assert_eq!(rec[filters + 3..filters + 33].trim_end(), "month");
    assert_eq!(&rec[filters + 33..filters + 37], "IN  ");
    assert_eq!(rec[filters + 37..filters + 293].trim_end(), "Mar\tApr");
    let tail = REQUEST_LEN - 128 - 9;
    assert_eq!(&rec[tail..tail + 9], "000000025", "IR-LIMIT");
    assert_eq!(rec[tail + 9..].trim_end(), "ana", "IR-USER");
}

fn settings(sources: &[&str]) -> ServiceSettings {
    ServiceSettings { root: ".".into(), sources: sources.iter().map(|s| s.to_string()).collect(), max_rows: 50_000, groups_claims: "cognito:groups".into() }
}

/// Parse (with COPY and `EXEC SQL INCLUDE` expanded, as the Backend loads a program) and check.
fn check_clean(src: &str) -> Result<(), Vec<String>> {
    let tokens = match cobolt_lexer::preprocess_program(src, std::path::Path::new("generated/insights/x.cbl"), cobolt_lexer::SourceFormat::Free) {
        Some(exp) if exp.errors.is_empty() => cobolt_lexer::tokenize_expansion(&exp),
        Some(exp) => return Err(exp.errors.iter().map(|e| format!("copybook: {e}")).collect()),
        None => cobolt_lexer::tokenize(src, cobolt_lexer::SourceFormat::Free),
    };
    let parsed = cobolt_parser::parse(tokens);
    let mut errors: Vec<String> = parsed.diagnostics.iter().filter(|d| d.is_error()).map(|d| format!("line {}: {}", d.span.line, d.message)).collect();
    if let Some(program) = parsed.program {
        errors.extend(cobolt_semantic::analyze(&program).errors().map(|d| d.message.clone()));
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// T16d: INSIGHT-SERVICE parses and checks clean with no data source, one and several; it calls each source's data
/// program by name, passes the settings to the parse, and is the same bytes on every call.
#[test]
fn insights_service_program_parses_and_checks_clean() {
    for sources in [&[][..], &["LEDGER-PG"][..], &["LEDGER-PG", "CUSTMAST", "TICKETS-2026"][..]] {
        let text = service_program(&settings(sources)).unwrap();
        check_clean(&text).unwrap_or_else(|e| panic!("{sources:?}: {e:?}\n{text}"));
        assert_eq!(text, service_program(&settings(sources)).unwrap(), "the same bytes on every call");
        assert!(text.contains(&format!("PROGRAM-ID. {SERVICE}.")) && text.contains("PROCEDURE DIVISION USING INSIGHT-QUERY RETURNING INSIGHT-ANSWER."));
        for s in sources {
            assert!(text.contains(&format!("WHEN \"{s}\"\n                       CALL \"DS-{s}\" USING INSIGHT-REQUEST INSIGHT-RESULT")), "{s}");
        }
        assert!(text.contains(r#"COBOL::"INSIGHT-SQL-PARSE" ( INSIGHT-QUERY "." 50000 "cognito:groups" IA-STATUS IA-MESSAGE IA-STATEMENT )"#), "{text}");
        assert!(text.lines().take(4).any(|l| l.contains(cobolt_codegen::remote_controls::GENERATED_MARK)));
        assert!(text.lines().all(|l| l == l.trim_end()) && !text.contains('\t'));
    }
    // The program holds the copybooks' groups, item for item.
    let text = service_program(&settings(&["LEDGER-PG"])).unwrap();
    for (name, cpy) in copybooks() {
        for line in items(&cpy).iter().filter(|l| !l.is_empty()) {
            assert!(items(&text).contains(line), "{name}: {line}");
        }
    }
}

/// A source the model allows but that would not make a COBOL word, or one named twice, is refused by name.
#[test]
fn insights_service_program_refuses_a_name_that_is_no_data_program() {
    for bad in ["SALES-", "sales", "1SALES", "S", "SALES_2026", "A234567890123456789012345678901"] {
        let e = service_program(&settings(&[bad])).unwrap_err();
        assert!(e.contains(&format!("“{bad}”")), "{bad}: {e}");
    }
    assert_eq!(service_program(&settings(&["LEDGER", "LEDGER"])).unwrap_err(), "the data source LEDGER is named twice");
    // A quote in a claim's name stays inside its literal.
    let mut s = settings(&[]);
    s.groups_claims = r#"a"b, roles"#.into();
    let text = service_program(&s).unwrap();
    assert!(text.contains(r#"50000 "a""b,roles" IA-STATUS"#), "{text}");
    check_clean(&text).unwrap();
}

/// The folder's files, in a fixed order, and the export: any signed-in caller, the query read only.
#[test]
fn insights_service_files_and_export() {
    let all = files(&settings(&["LEDGER-PG"])).unwrap();
    let names: Vec<&str> = all.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["INSIGHT-QUERY.cpy", "INSIGHT-REQUEST.cpy", "INSIGHT-RESULT.cpy", "INSIGHT-ANSWER.cpy", "insight-service.cbl", "exports.toml"]);
    let exports = exports_toml();
    let lines: Vec<&str> = exports.lines().filter(|l| !l.starts_with('#') && !l.is_empty()).collect();
    assert_eq!(lines, ["[[export]]", "program = \"INSIGHT-SERVICE\"", "directions = [\"in\"]"]);
    assert!(exports.lines().any(|l| l.starts_with('#') && l.contains(cobolt_codegen::remote_controls::GENERATED_MARK)), "{exports}");
}

/// T17b: the data program of a SQL source parses and checks clean, connects by the connection's name, and holds the
/// source's physical names in its column map and its FROM only: never in a message, never a credential.
#[test]
fn insights_sql_data_program_parses_checks_and_keeps_physical_names_to_its_sql() {
    use cobolt_codegen::insights::{data_program_file, sql_data_program};
    use cobolt_insight::model::DataSource;
    let ds = DataSource::from_toml(include_str!("../../cobolt-insight/tests/fixtures/LEDGER-PG.cdsrc")).unwrap();
    let text = sql_data_program(&ds).unwrap();
    check_clean(&text).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
    assert_eq!(text, sql_data_program(&ds).unwrap(), "the same bytes on every call");
    assert_eq!(data_program_file(&ds.name), "ds-ledger-pg.cbl");
    assert!(text.starts_with(&format!("      *> {:-<1}", "─").replace('-', "")) || text.contains(GENERATED_MARK), "the banner");
    assert!(text.contains("PROGRAM-ID. DS-LEDGER-PG."));
    assert!(text.contains("EXEC SQL CONNECT TO 'LEDGER-PG' AS DS_LEDGER_PG END-EXEC"), "{text}");
    assert!(text.contains("EXEC SQL DISCONNECT DS_LEDGER_PG END-EXEC"));
    // Each physical name on one line: the column map's MOVE, or the FROM.
    for (physical, at) in [("public.ledger", "\"public.ledger\""), ("period_month", "MOVE \"period_month\" TO WS-COLUMN"), ("revenue - cost", "MOVE \"revenue - cost\" TO WS-COLUMN"), ("order_count", "MOVE \"order_count\" TO WS-COLUMN")] {
        let lines: Vec<&str> = text.lines().filter(|l| l.contains(physical)).collect();
        assert_eq!(lines.len(), 1, "{physical}: {lines:?}");
        assert!(lines[0].contains(at) && !lines[0].contains("IS-MESSAGE"), "{physical}: {}", lines[0]);
    }
    // Only text columns are pushed down.
    let marks: Vec<(String, String)> = ds.table.columns.iter().map(|c| (c.name.clone(), text.split(&format!("WHEN \"{}\"\n", c.name)).nth(1).unwrap().lines().nth(1).unwrap().trim().to_string())).collect();
    for (name, mark) in marks {
        let text_column = matches!(name.as_str(), "cust_id" | "month" | "quarter" | "channel");
        assert_eq!(mark, format!("MOVE \"{}\" TO WS-TEXT", if text_column { "Y" } else { "N" }), "{name}");
    }
    let lower = text.to_ascii_lowercase();
    for word in ["password", "secret", "using :"] {
        assert!(!lower.contains(word), "no credential: {word}");
    }
    let connects: Vec<&str> = text.lines().filter(|l| l.contains("EXEC SQL") && l.contains("CONNECT")).collect();
    assert_eq!(connects.len(), 2, "CONNECT and DISCONNECT only: {connects:?}");
    assert!(connects.iter().all(|l| !l.contains(" USER ")), "the connection's user comes from the connection, never the program");
}

/// T17b: refused, naming why: a source that is not SQL, a connection named like a path, and physical text that cannot
/// be one line of a program.
#[test]
fn insights_sql_data_program_refuses_what_it_cannot_write() {
    use cobolt_codegen::insights::sql_data_program;
    use cobolt_insight::model::DataSource;
    let ds = DataSource::from_toml(include_str!("../../cobolt-insight/tests/fixtures/LEDGER-PG.cdsrc")).unwrap();
    let mut indexed = DataSource::from_toml(include_str!("../../cobolt-insight/tests/fixtures/CUSTMAST.cdsrc")).unwrap();
    indexed.name = "CUSTMAST".into();
    assert_eq!(sql_data_program(&indexed).unwrap_err(), "the data source CUSTMAST is not a SQL source");
    let mut path = ds.clone();
    path.connection = Some("data/ledger.db".into());
    assert!(sql_data_program(&path).unwrap_err().contains("names the SQL Connection “data/ledger.db”"));
    let mut quote = ds.clone();
    quote.connection = Some("LEDGER' AS X".into());
    assert!(sql_data_program(&quote).is_err());
    let mut two_lines = ds.clone();
    two_lines.table.columns[1].from = Some("period_month\n-- x".into());
    assert!(sql_data_program(&two_lines).unwrap_err().starts_with("the column month of the data source LEDGER-PG reads"));
    // A quote in an expression is doubled in its literal, and still checks clean.
    let mut quoted = ds.clone();
    quoted.table.columns[1].from = Some("CASE WHEN period_month = 'Q\"1' THEN 1 END".into());
    check_clean(&sql_data_program(&quoted).unwrap()).unwrap();
}
