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
    assert_eq!(CONTRACT, 3);
    assert_eq!(
        items(&query_copybook()),
        [
            "01 INSIGHT-QUERY.",
            "05 IQ-CONTRACT PIC 9(3).",
            "05 IQ-INSIGHT PIC X(64).",
            "05 IQ-VERSION PIC X(16).",
            "05 IQ-PAGE PIC X(64).",
            "05 IQ-VISUAL PIC X(64).",
            "05 IQ-FILTERS-LEN PIC 9(6).",
            "05 IQ-FILTERS PIC X(16000).",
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
    assert_eq!(names, ["INSIGHT-QUERY.cpy", "INSIGHT-REQUEST.cpy", "INSIGHT-RESULT.cpy", "INSIGHT-ANSWER.cpy", "INSIGHT-PRINT-REQUEST.cpy", "INSIGHT-PRINT-RESULT.cpy", "INSIGHT-DELIVERY.cpy"]);
}

#[test]
fn insights_copybooks_parse_and_check_clean_in_a_program() {
    let groups: String = copybooks().iter().map(|(_, t)| t.as_str()).collect();
    for section in ["WORKING-STORAGE", "LINKAGE"] {
        let using = if section == "LINKAGE" { " USING INSIGHT-QUERY INSIGHT-REQUEST INSIGHT-RESULT INSIGHT-ANSWER" } else { "" };
        let src = format!(
            "       IDENTIFICATION DIVISION.\n       PROGRAM-ID. INSIGHT-CHECK.\n       DATA DIVISION.\n       {section} SECTION.\n{groups}       PROCEDURE DIVISION{using}.\n           MOVE 3 TO IQ-CONTRACT\n           MOVE \"EQ\" TO IR-F-OP (1)\n           MOVE \"00\" TO IS-STATUS\n           GOBACK.\n"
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

/// §13: what a subscription hands its program is what the copybook declares.
#[test]
fn insights_delivery_copybook_is_the_record_a_subscription_hands_over() {
    use cobolt_insight::subscribe::{DELIVERY_FILES, DELIVERY_LAYOUT, DELIVERY_PATH};
    let text = cobolt_codegen::insights::delivery_copybook();
    let names: Vec<String> = items(&text).iter().skip(1).map(|l| l.split_whitespace().nth(1).unwrap().to_string()).collect();
    assert_eq!(names, DELIVERY_LAYOUT);
    assert!(text.contains(&format!("05 IV-FILE PIC X({DELIVERY_PATH}) OCCURS {DELIVERY_FILES} TIMES.")), "{text}");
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

/// T83: the print request is the layout INSIGHT-PRINT-OPEN reads.
#[test]
fn the_print_request_is_what_the_built_in_reads() {
    use cobolt_insight::print::{FILTERS, FILTER_LAYOUT, PARAMS, PARAM_COUNT, PARAM_LAYOUT, REQUEST_LAYOUT};
    let text = cobolt_codegen::insights::print_request_copybook();
    let one = |l: &[(&str, usize)]| l.iter().map(|(_, w)| w).sum::<usize>();
    assert_eq!(record_len(&text), one(&REQUEST_LAYOUT) + FILTERS * one(&FILTER_LAYOUT) + PARAM_COUNT.1 + PARAMS * one(&PARAM_LAYOUT));
    let mut at = 0;
    for (name, width) in REQUEST_LAYOUT.iter().chain(&FILTER_LAYOUT).chain([&PARAM_COUNT]).chain(&PARAM_LAYOUT) {
        let line = text[at..].find(&format!("{name} PIC ")).map(|p| at + p).unwrap_or_else(|| panic!("{name} is not in its place"));
        assert!(text[line..].split('\n').next().unwrap().contains(&format!("({width}).")), "{name}");
        at = line;
    }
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
        filters: vec![Filter { field: "month".into(), values: vec!["Mar".into(), "Apr".into()], test: cobolt_insight::exec::Test::Is }],
        limit: Some(25),
        groups: Some(cobolt_insight::grouped::Grouping { by: vec!["channel".into()], numbers: vec![false, true] }),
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
    let groups = filters + 3 + MAX_FILTERS * 290;
    assert_eq!((&rec[groups..groups + 3], rec[groups + 3..groups + 33].trim_end()), ("001", "channel"), "IR-GROUP");
    let tail = REQUEST_LEN - 128 - 9;
    assert_eq!(&rec[tail..tail + 9], "000000025", "IR-LIMIT");
    assert_eq!(rec[tail + 9..].trim_end(), "ana", "IR-USER");
}

fn settings(sources: &[&str]) -> ServiceSettings {
    ServiceSettings { root: ".".into(), sources: sources.iter().map(|s| s.to_string()).collect(), max_rows: 50_000 }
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
        assert!(text.contains(r#"COBOL::"INSIGHT-SQL-PARSE" ( INSIGHT-QUERY "." 50000 " " IA-STATUS IA-MESSAGE WS-STATEMENT )"#), "{text}");
        // T39b: the statement run is the service's own; the answer to the page has no place for it.
        assert!(text.contains("01 WS-STATEMENT PIC X(16000)."), "{text}");
        assert!(!text.contains("IA-STATEMENT") && !answer_copybook().contains("STATEMENT"), "the answer carries no statement");
        assert!(text.lines().take(4).any(|l| l.contains(cobolt_codegen::remote_controls::GENERATED_MARK)));
        assert!(text.lines().all(|l| l == l.trim_end()) && !text.contains('\t'));
    }
    // The programs hold the copybooks' groups, item for item: INSIGHT-PRINT the query, the answer and its own two (T83).
    let print = cobolt_codegen::insights::print_program(".");
    check_clean(&print).unwrap();
    assert!(print.contains("CALL \"INSIGHT-SERVICE\" USING INSIGHT-QUERY RETURNING INSIGHT-ANSWER") && !print.contains('\t'), "{print}");
    // The developer writes the program that takes INSIGHT-DELIVERY.
    let text = service_program(&settings(&["LEDGER-PG"])).unwrap() + &print + &cobolt_codegen::insights::delivery_copybook();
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
    // T19: no claim's name is baked in; the caller's groups are the roles the Backend resolves.
    let text = service_program(&settings(&[])).unwrap();
    assert!(text.contains(r#"50000 " " IA-STATUS"#), "{text}");
    check_clean(&text).unwrap();
}

/// The folder's files, in a fixed order, and the export: any signed-in caller, the query read only.
#[test]
fn insights_service_files_and_export() {
    let all = files(&settings(&["LEDGER-PG"])).unwrap();
    let names: Vec<&str> = all.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["INSIGHT-QUERY.cpy", "INSIGHT-REQUEST.cpy", "INSIGHT-RESULT.cpy", "INSIGHT-ANSWER.cpy", "INSIGHT-PRINT-REQUEST.cpy", "INSIGHT-PRINT-RESULT.cpy", "INSIGHT-DELIVERY.cpy", "insight-service.cbl", "insight-print.cbl", "exports.toml"]);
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

/// The customer master the CUSTMAST fixture reads: a 10-byte key, a region and a segment, and a packed balance no column
/// reads.
fn custmast_cidx() -> cobolt_indexed::IndexedDefinition {
    use cobolt_indexed::{FieldUsage, IndexedDefinition, IndexedField, KeyDef, KeyEncodingDef, KeyOrderingDef, KeyPartDef, KeySchema, RecordFormatDef};
    let leaf = |name: &str, pic: &str, usage: FieldUsage, offset: u32, length: u32| IndexedField {
        level: 5,
        name: name.into(),
        pic: pic.into(),
        usage,
        offset: Some(offset),
        length: Some(length),
        comment: String::new(),
        grid_control: None,
        occurs: None,
        redefines: None,
        synchronized: false,
        children: Vec::new(),
    };
    let mut def = IndexedDefinition::new("CUSTMAST", "data/custmast.dat");
    def.record_format = RecordFormatDef::Fixed { length: 39 };
    def.keys = KeySchema {
        primary: KeyDef {
            name: Some("CM-CUST-ID".into()),
            parts: vec![KeyPartDef { field_name: "CM-CUST-ID".into(), offset: 0, length: 10, encoding: KeyEncodingDef::Bytes }],
            duplicates_allowed: false,
            ordering: KeyOrderingDef::Ascending,
        },
        alternates: Vec::new(),
    };
    let mut root = leaf("CM-REC", "", FieldUsage::Display, 0, 39);
    root.level = 1;
    root.offset = None;
    root.length = None;
    root.children = vec![
        leaf("CM-CUST-ID", "X(10)", FieldUsage::Display, 0, 10),
        leaf("CM-REGION", "X(12)", FieldUsage::Display, 10, 12),
        leaf("CM-SEGMENT", "X(12)", FieldUsage::Display, 22, 12),
        leaf("CM-BALANCE", "S9(7)V99", FieldUsage::Comp3, 34, 5),
    ];
    def.fields = vec![root];
    def
}

/// T18: the indexed data program parses and checks clean, reads the record's own fields by the columns' `from`, and
/// binds every filter value as a parameter: one call site per count of them.
#[test]
fn insights_indexed_data_program_parses_checks_and_binds_its_values() {
    use cobolt_codegen::insights::{data_program_file, indexed_data_program};
    use cobolt_insight::model::DataSource;
    let ds = DataSource::from_toml(include_str!("../../cobolt-insight/tests/fixtures/CUSTMAST.cdsrc")).unwrap();
    let cidx = custmast_cidx();
    let text = indexed_data_program(&ds, &cidx).unwrap();
    check_clean(&text).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
    assert_eq!(text, indexed_data_program(&ds, &cidx).unwrap(), "the same bytes on every call");
    assert_eq!(data_program_file(&ds.name), "ds-custmast.cbl");
    assert!(text.contains(GENERATED_MARK), "the banner");
    assert!(text.contains("PROGRAM-ID. DS-CUSTMAST."));
    assert!(text.contains("FILE STATUS IS WS-FS"), "{text}");
    assert!(text.contains("OPEN INPUT DS-CUSTMAST-FILE"), "its own file name");
    for (column, field) in [("cust_id", "CM-CUST-ID"), ("region", "CM-REGION"), ("segment", "CM-SEGMENT")] {
        assert!(text.contains(&format!("WHEN \"{column}\"\n                   MOVE \"{field}\" TO WS-COLUMN\n                   MOVE \"Y\" TO WS-TEXT")), "{column}");
    }
    // A call site for 0 to 16 parameters, each value a parameter: the text never quotes a filter's value.
    for k in 0..=16 {
        assert!(text.contains(&format!("WHEN {k}\n                       COBOL::\"PARTIQL\" ( \"DS-CUSTMAST-FILE\" WS-PQ WS-PQ-COUNT WS-PQ-STATUS")), "{k}");
    }
    assert!(text.contains("WS-P (16) )"));
    assert!(!text.contains("WS-P (17)"));
    // The longest name a data source may have still names a program, a file and its key the compiler takes.
    let mut long = ds.clone();
    long.name = "ABCDEFGHIJKLMNOPQRSTUVWXYZ-12".into();
    check_clean(&indexed_data_program(&long, &cidx).unwrap()).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(!text.contains("IR-F-VALUE (WS-F) TO WS-PQ") && !text.lines().any(|l| l.contains("WS-PQ") && l.contains("WS-ITEM")), "no value in the text");
}

/// T18: refused, naming why: a source that is not indexed, a file kept in memory only, and a column whose field the
/// record does not have.
#[test]
fn insights_indexed_data_program_refuses_what_it_cannot_read() {
    use cobolt_codegen::insights::indexed_data_program;
    use cobolt_insight::model::DataSource;
    let ds = DataSource::from_toml(include_str!("../../cobolt-insight/tests/fixtures/CUSTMAST.cdsrc")).unwrap();
    let csv = DataSource::from_toml(include_str!("../../cobolt-insight/tests/fixtures/TARGETS.cdsrc")).unwrap();
    assert_eq!(indexed_data_program(&csv, &custmast_cidx()).unwrap_err(), "the data source TARGETS is not an indexed source");
    let mut memory = custmast_cidx();
    memory.storage = cobolt_indexed::StorageMode::Memory;
    assert!(indexed_data_program(&ds, &memory).unwrap_err().contains("kept in memory only"));
    let mut missing = ds.clone();
    missing.table.columns[2].from = Some("CM-TIER".into());
    assert_eq!(
        indexed_data_program(&missing, &custmast_cidx()).unwrap_err(),
        "the column segment of the data source CUSTMAST reads “CM-TIER”, which is not an elementary field of CUSTMAST's record"
    );
    // A group is not a field a value is read from.
    let mut group = ds.clone();
    group.table.columns[2].from = Some("CM-REC".into());
    assert!(indexed_data_program(&group, &custmast_cidx()).is_err());
    // T29: a column marked as a key must be that key of the file (§6.2, a pushdown candidate).
    let mut marked = ds.clone();
    marked.table.columns[1].index = Some(cobolt_insight::model::IndexKey::Alternate);
    assert_eq!(
        indexed_data_program(&marked, &custmast_cidx()).unwrap_err(),
        "the column region of the data source CUSTMAST is marked as an alternate key, but CM-REGION is not an alternate key of CUSTMAST"
    );
    let mut with_alternate = custmast_cidx();
    with_alternate.keys.alternates.push(cobolt_indexed::KeyDef {
        name: Some("CM-REGION".into()),
        parts: vec![cobolt_indexed::KeyPartDef { field_name: "CM-REGION".into(), offset: 10, length: 12, encoding: cobolt_indexed::KeyEncodingDef::Bytes }],
        duplicates_allowed: true,
        ordering: cobolt_indexed::KeyOrderingDef::Ascending,
    });
    assert!(indexed_data_program(&marked, &with_alternate).is_ok(), "the file has that key");
    let mut wrong_primary = ds.clone();
    wrong_primary.table.columns[2].index = Some(cobolt_insight::model::IndexKey::Primary);
    assert!(indexed_data_program(&wrong_primary, &custmast_cidx()).unwrap_err().contains("is not the primary key of CUSTMAST"));
}

/// T18: the CSV data program parses and checks clean with a header and without one, splits by the source's delimiter, and
/// finds a column by `from` (`csat_score`) or by its own name.
#[test]
fn insights_csv_data_program_parses_and_checks_clean() {
    use cobolt_codegen::insights::{csv_data_program, data_program_file};
    use cobolt_insight::model::DataSource;
    let ds = DataSource::from_toml(include_str!("../../cobolt-insight/tests/fixtures/TICKETS.cdsrc")).unwrap();
    let text = csv_data_program(&ds).unwrap();
    check_clean(&text).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
    assert_eq!(text, csv_data_program(&ds).unwrap(), "the same bytes on every call");
    assert_eq!(data_program_file(&ds.name), "ds-tickets.cbl");
    assert!(text.contains("PROGRAM-ID. DS-TICKETS."));
    assert!(text.contains("SELECT DS-TICKETS-FILE ASSIGN TO \"tickets-2026.csv\""), "{text}");
    assert!(text.contains("DELIMITED BY X\"2C\""));
    assert!(text.contains("MOVE \"csat_score\" TO WS-COLUMN\n                   MOVE \"N\" TO WS-TEXT"));
    assert!(text.contains("PERFORM READ-LINE\n               IF WS-EOF = \"Y\""), "the header is read");
    let mut no_header = DataSource::from_toml(include_str!("../../cobolt-insight/tests/fixtures/TARGETS.cdsrc")).unwrap();
    no_header.header = Some(false);
    no_header.delimiter = Some(";".into());
    let text = csv_data_program(&no_header).unwrap();
    check_clean(&text).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
    assert!(text.contains("MOVE WS-ORDINAL TO WS-POSITION"));
    assert!(!text.contains("WS-HEADER (WS-C) = WS-WANTED"));
    assert!(text.contains("DELIMITED BY X\"3B\""));
    // The longest name a data source may have still names a program and a file the compiler takes.
    let mut long = ds.clone();
    long.name = "ABCDEFGHIJKLMNOPQRSTUVWXYZ-12".into();
    check_clean(&csv_data_program(&long).unwrap()).unwrap_or_else(|e| panic!("{e:?}"));
    let mut tab = no_header.clone();
    tab.delimiter = Some("\t".into());
    assert!(csv_data_program(&tab).unwrap().contains("DELIMITED BY X\"09\""));
}

/// T18: refused, naming why: a source that is not CSV, a delimiter that is a quote or more than one character, a path on
/// two lines, and `from` on a file without a header.
#[test]
fn insights_csv_data_program_refuses_what_it_cannot_read() {
    use cobolt_codegen::insights::csv_data_program;
    use cobolt_insight::model::DataSource;
    let ds = DataSource::from_toml(include_str!("../../cobolt-insight/tests/fixtures/TICKETS.cdsrc")).unwrap();
    let indexed = DataSource::from_toml(include_str!("../../cobolt-insight/tests/fixtures/CUSTMAST.cdsrc")).unwrap();
    assert_eq!(csv_data_program(&indexed).unwrap_err(), "the data source CUSTMAST is not a CSV source");
    for bad in ["\"", ",,", "é", ""] {
        let mut d = ds.clone();
        d.delimiter = Some(bad.into());
        assert!(csv_data_program(&d).unwrap_err().contains("separates its values with"), "{bad:?}");
    }
    let mut path = ds.clone();
    path.path = Some("a.csv\nb".into());
    assert!(csv_data_program(&path).unwrap_err().contains("reads the file"));
    let mut no_header = ds.clone();
    no_header.header = Some(false);
    assert!(csv_data_program(&no_header).unwrap_err().starts_with("the column csat of the data source TICKETS names “csat_score”, but the file has no header"));
}

/// T70: the data program of a REST source parses and checks clean, keeps the answer in the Backend's folder, names the
/// variable of the connection's key and holds no key; refused, naming why, when its connection cannot be asked.
#[test]
fn insights_rest_data_program_asks_its_connection_and_holds_no_key() {
    use cobolt_codegen::insights::{file_data_program, rest_data_program};
    use cobolt_forms::connections::RestConnection;
    use cobolt_insight::model::DataSource;
    let source = |path: &str| {
        DataSource::from_toml(&format!(
            "format = 1\nname = \"ORDERS\"\nkind = \"rest\"\nconnection = \"Shop API\"\npath = \"{path}\"\ncache_seconds = 60\n\n[table]\nname = \"orders\"\nfrom = \"$.items\"\n\n[[table.columns]]\nname = \"region\"\ntype = \"text\"\nfrom = \"shop.region\"\n"
        ))
        .unwrap()
    };
    let mut shop = RestConnection::new("shop-1", "Shop API");
    shop.base_url = "https://api.example.com/v2/".into();
    shop.auth_type = "Bearer".into();
    shop.default_headers = "Accept: application/json\nX-Tenant: \"7\"".into();
    let ds = source("/orders?status=open");
    let text = rest_data_program(&ds, std::slice::from_ref(&shop)).unwrap();
    check_clean(&text).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
    for held in [
        "PROGRAM-ID. DS-ORDERS.",
        "\"address: https://api.example.com/v2/orders?status=open\" X\"0A\"",
        "\"header: X-Tenant: \"\"7\"\"\" X\"0A\"",
        "\"sign-in: Bearer COBOLT_CONNECTION_KEY_SHOP_1\" X\"0A\"",
        "\"keep: 60\" X\"0A\"",
        "COBOL::\"INSIGHT-FETCH\" ( WS-REQUEST \"data/insights/answers/ORDERS.json\" IS-STATUS IS-MESSAGE )",
        "COBOL::\"INSIGHT-FILE-ROWS\" ( IS-BATCH-HANDLE \"data/insights/answers/ORDERS.json\" \"JSON\" \"$.items\"",
    ] {
        assert!(text.contains(held), "{held}\n{text}");
    }
    assert!(text.find("INSIGHT-FETCH\"").unwrap() < text.find("INSIGHT-FILE-ROWS\"").unwrap());
    // What follows the address: nothing, a query, or a path with or without its slash.
    for (path, address) in [("", "https://api.example.com/v2/"), ("?a=1", "https://api.example.com/v2/?a=1"), ("orders", "https://api.example.com/v2/orders")] {
        assert!(rest_data_program(&source(path), std::slice::from_ref(&shop)).unwrap().contains(&format!("\"address: {address}\"")), "{path}");
    }
    let refused = |c: &RestConnection, says: &str| {
        let e = rest_data_program(&ds, std::slice::from_ref(c)).unwrap_err();
        assert!(e.contains(says), "{says}: {e}");
    };
    refused(&RestConnection::new("x", "Other"), "the REST connection “Shop API”, which the project does not have");
    refused(&RestConnection { auth_type: "OAuth".into(), ..shop.clone() }, "signs in with “OAuth”");
    refused(&RestConnection { base_url: "http://api.example.com".into(), ..shop.clone() }, "https");
    refused(&RestConnection { base_url: String::new(), ..shop.clone() }, "the REST connection Shop API");
    assert!(file_data_program(&ds).unwrap_err().contains("not a JSON, Excel or Parquet source"));
}

/// T71: the data program of a file on S3 parses and checks clean for each kind, brings the file into the Backend's folder
/// before it opens it, and names the connection's variable, region and profile.
#[test]
fn insights_s3_data_program_brings_its_file_before_it_reads_it() {
    use cobolt_codegen::insights::{csv_data_program, s3_data_program};
    use cobolt_forms::connections::AwsConnection;
    use cobolt_insight::model::DataSource;
    let source = |kind: &str, path: &str, from: &str| {
        DataSource::from_toml(&format!(
            "format = 1\nname = \"ORDERS\"\nkind = \"{kind}\"\nconnection = \"Store\"\npath = \"{path}\"\n\n[table]\nname = \"orders\"\n{from}\n[[table.columns]]\nname = \"region\"\ntype = \"text\"\n"
        ))
        .unwrap()
    };
    let store = AwsConnection { id: "st-1".into(), name: "Store".into(), profile: "My team".into(), region: "sa-east-1".into(), ..Default::default() };
    for (kind, path, from, kept, opened) in [
        ("csv", "s3://sales-2026/eu/orders.csv", "", "ORDERS.csv", "OPEN INPUT DS-ORDERS-FILE"),
        ("json", "s3://sales-2026/orders.jsonl", "from = \"$\"\n", "ORDERS.jsonl", "COBOL::\"INSIGHT-FILE-ROWS\""),
        ("excel", "s3://sales-2026/orders.ODS", "from = \"Sales\"\n", "ORDERS.ods", "COBOL::\"INSIGHT-FILE-ROWS\""),
        ("parquet", "s3://sales-2026/orders.parquet", "from = \"$\"\n", "ORDERS.parquet", "COBOL::\"INSIGHT-FILE-ROWS\""),
    ] {
        let ds = source(kind, path, from);
        let text = s3_data_program(&ds, std::slice::from_ref(&store)).unwrap();
        check_clean(&text).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
        for held in [
            format!("\"address: {path}\" X\"0A\""),
            "\"sign-in: AWS COBOLT_CONNECTION_KEY_ST_1\" X\"0A\"".into(),
            "\"region: sa-east-1\" X\"0A\"".into(),
            "\"profile: My team\" X\"0A\"".into(),
            "\"keep: 300\" X\"0A\"".into(),
            format!("COBOL::\"INSIGHT-FETCH\" ( WS-REQUEST \"data/insights/answers/{kept}\" IS-STATUS IS-MESSAGE )"),
        ] {
            assert!(text.contains(&held), "{held}\n{text}");
        }
        assert!(text.matches(&format!("data/insights/answers/{kept}")).count() == 2, "it reads what it brought: {text}");
        assert!(text.find("INSIGHT-FETCH\"").unwrap() < text.find(opened).unwrap(), "{text}");
    }
    let ds = source("csv", "s3://sales-2026/a.csv", "");
    let refused = |c: &AwsConnection, says: &str| {
        let e = s3_data_program(&ds, std::slice::from_ref(c)).unwrap_err();
        assert!(e.contains(says), "{says}: {e}");
    };
    refused(&AwsConnection { name: "Other".into(), ..store.clone() }, "the AWS connection “Store”, which the project does not have");
    refused(&AwsConnection { region: String::new(), ..store.clone() }, "the AWS connection Store: a file on S3 needs its bucket's region");
    // A file of the project is read as before, with no request.
    let here = DataSource { connection: None, path: Some("data/a.csv".into()), ..ds };
    assert!(!csv_data_program(&here).unwrap().contains("INSIGHT-FETCH"));
}
