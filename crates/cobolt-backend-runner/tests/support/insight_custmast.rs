// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T18: the customer master the CUSTMAST fixture reads, and the Backend program that writes it, shared by the
//! insight tests that read it (`insight_file_sources`, and `insight_sql_source` for its join with the ledger).

use std::path::Path;

use cobolt_codegen::indexed::{generate_indexed_fd, generate_indexed_select};
use cobolt_indexed::{FieldUsage, IndexedDefinition, IndexedField, KeyDef, KeyEncodingDef, KeyOrderingDef, KeyPartDef, KeySchema, RecordFormatDef};

/// The customer master, its file in `dir`: a 10-byte key, a region, a segment, and a packed balance no column reads.
pub fn custmast_cidx(dir: &Path) -> IndexedDefinition {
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
    let mut def = IndexedDefinition::new("CUSTMAST", dir.join("custmast.dat").to_string_lossy());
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

/// The program, `program`, that writes the customer master and returns "00".
pub fn setup(cidx: &IndexedDefinition, program: &str) -> String {
    let mut s = format!("       IDENTIFICATION DIVISION.\n       PROGRAM-ID. {program}.\n       ENVIRONMENT DIVISION.\n       INPUT-OUTPUT SECTION.\n       FILE-CONTROL.\n");
    s.push_str(&generate_indexed_select(cidx));
    s.push_str("       DATA DIVISION.\n       FILE SECTION.\n");
    s.push_str(&generate_indexed_fd(cidx));
    s.push_str("       WORKING-STORAGE SECTION.\n       LINKAGE SECTION.\n       01 WS-STATE PIC X(2).\n       PROCEDURE DIVISION RETURNING WS-STATE.\n       MAIN-PARA.\n           OPEN OUTPUT CUSTMAST\n");
    for (id, region, segment) in [("C1", "East", "Retail"), ("C2", "West", "Small\\Biz"), ("C3", "East", "Enterprise"), ("C4", "North", "Retail")] {
        s.push_str(&format!(
            "           MOVE \"{id}\" TO CM-CUST-ID\n           MOVE \"{region}\" TO CM-REGION\n           MOVE \"{segment}\" TO CM-SEGMENT\n           MOVE 12.5 TO CM-BALANCE\n           WRITE CM-REC\n"
        ));
    }
    s.push_str("           MOVE \"00\" TO WS-STATE\n           CLOSE CUSTMAST\n           GOBACK.\n");
    s
}

