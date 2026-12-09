// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T15: the Visual Insights data contract's copybooks (§7.2). They are the spec's
//! layouts field for field, carry the generated-code banner, are the same bytes on every call,
//! and parse and check clean inside a program.
//!
//! ```text
//! cargo test -p cobolt-codegen insights
//! ```

use cobolt_codegen::insights::{copybooks, query_copybook, request_copybook, result_copybook, CONTRACT};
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
    assert_eq!(names, ["INSIGHT-QUERY.cpy", "INSIGHT-REQUEST.cpy", "INSIGHT-RESULT.cpy"]);
}

#[test]
fn insights_copybooks_parse_and_check_clean_in_a_program() {
    let groups: String = copybooks().iter().map(|(_, t)| t.as_str()).collect();
    for section in ["WORKING-STORAGE", "LINKAGE"] {
        let using = if section == "LINKAGE" { " USING INSIGHT-QUERY INSIGHT-REQUEST INSIGHT-RESULT" } else { "" };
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
