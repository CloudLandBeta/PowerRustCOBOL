// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Generate COBOL `SELECT` / `FD` fragments from `.cidx` definitions.

use cobolt_indexed::{
    AccessMode, FieldUsage, IndexedDefinition, IndexedField, RecordFormatDef, StorageMode,
};

/// Generate a COBOL source fragment for one indexed-file definition.
pub fn generate_indexed(def: &IndexedDefinition) -> String {
    let mut out = String::with_capacity(2048);
    write_indexed_header(&mut out);
    write_environment(&mut out, def);
    write_file_section(&mut out, def);
    out
}

/// A key that joins several fields, as a split key in Micro Focus's form —
/// `name = field-1 field-2 …` — named after the key, or `fallback` when the
/// definition gives it no name. `None` for a key of one field, which is
/// written as it always was.
///
/// The key's name must not be a data item of the record — a `START … KEY`
/// naming it would be ambiguous — so a name the record already uses gives
/// way to `fallback`.
fn split_key_phrase(def: &IndexedDefinition, key: &cobolt_indexed::KeyDef, fallback: &str) -> Option<String> {
    if key.parts.len() < 2 {
        return None;
    }
    fn names(f: &cobolt_indexed::IndexedField, out: &mut Vec<String>) {
        out.push(f.name.to_ascii_uppercase());
        f.children.iter().for_each(|c| names(c, out));
    }
    let mut taken = Vec::new();
    def.fields.iter().for_each(|f| names(f, &mut taken));
    taken.extend(key.parts.iter().map(|p| p.field_name.to_ascii_uppercase()));
    let name = key
        .name
        .as_deref()
        .map(|n| n.trim().to_ascii_uppercase().replace(' ', "-"))
        .filter(|n| !n.is_empty() && !taken.contains(n))
        .unwrap_or_else(|| fallback.to_ascii_uppercase());
    let fields: Vec<&str> = key.parts.iter().map(|p| p.field_name.as_str()).collect();
    Some(format!("{name} = {}", fields.join(" ")))
}

fn write_indexed_header(out: &mut String) {
    out.push_str("      *> ───────────────────────────────────────────────────────────\n");
    out.push_str("      *>  This code was generated automatically by PowerRustCOBOL RAD.\n");
    out.push_str("      *>\n");
    out.push_str("      *>  DO NOT MODIFY IT DIRECTLY: it is regenerated the next time\n");
    out.push_str("      *>  you interact with the Indexed File Editor, so manual edits\n");
    out.push_str("      *>  are lost. Edit the `.cidx` definition instead.\n");
    out.push_str("      *> ───────────────────────────────────────────────────────────\n\n");
}

pub fn generate_indexed_select(def: &IndexedDefinition) -> String {
    indexed_select(def, None)
}

/// [`generate_indexed_select`] with `FILE STATUS IS <status>`, for a program that reads the file itself (spec 117 T18,
/// the data program of an indexed Visual Insights source).
pub fn generate_indexed_select_with_status(def: &IndexedDefinition, status: &str) -> String {
    indexed_select(def, Some(status))
}

fn indexed_select(def: &IndexedDefinition, status: Option<&str>) -> String {
    let mut out = String::with_capacity(512);
    out.push_str(&format!(
        "           SELECT {} ASSIGN TO \"{}\"\n",
        def.name, def.assign_path
    ));
    out.push_str("               ORGANIZATION IS INDEXED\n");
    out.push_str(&format!(
        "               ACCESS MODE IS {}\n",
        access_mode_cobol(def.access_mode)
    ));
    if let Some(key_field) = def.keys.primary.parts.first() {
        let key = split_key_phrase(def, &def.keys.primary, &format!("{}-KEY", def.name))
            .unwrap_or_else(|| key_field.field_name.clone());
        out.push_str(&format!("               RECORD KEY IS {key}\n"));
    }
    for (i, alt) in def.keys.alternates.iter().enumerate() {
        let split = split_key_phrase(def, alt, &format!("{}-ALT{}", def.name, i + 1));
        let name = split.as_deref().unwrap_or_else(|| {
            alt.name
                .as_deref()
                .or_else(|| alt.parts.first().map(|p| p.field_name.as_str()))
                .unwrap_or("ALT-KEY")
        });
        if alt.duplicates_allowed {
            out.push_str(&format!(
                "               ALTERNATE RECORD KEY IS {} WITH DUPLICATES\n",
                name
            ));
        } else {
            out.push_str(&format!(
                "               ALTERNATE RECORD KEY IS {}\n",
                name
            ));
        }
    }
    let mut clauses = String::new();
    match def.storage {
        StorageMode::Memory => clauses.push_str("STORAGE MODE IS MEMORY"),
        StorageMode::Disk => clauses.push_str("STORAGE MODE IS DISK"),
    }
    if def.compression {
        clauses.push_str(" WITH DATA COMPRESSION");
    }
    if def.persistence && def.storage == StorageMode::Memory {
        clauses.push_str(" WITH PERSISTENCE");
    }
    if let Some(status) = status {
        out.push_str(&format!("               FILE STATUS IS {status}\n"));
    }
    out.push_str(&format!("               {clauses}.\n"));
    out
}

pub fn generate_indexed_fd(def: &IndexedDefinition) -> String {
    let mut out = String::with_capacity(1024);
    write_file_purpose(&mut out, def);
    // No period after the name: `RECORD CONTAINS` is a clause of this FD
    // entry, and a period here ended the entry, so the clause became a
    // sentence of its own and the parser dropped the record under it.
    out.push_str(&format!("       FD  {}\n", def.name));
    match def.record_format {
        RecordFormatDef::Fixed { length } => {
            out.push_str(&format!(
                "           RECORD CONTAINS {length} CHARACTERS.\n"
            ));
        }
        RecordFormatDef::Variable {
            min_length,
            max_length,
        } => {
            out.push_str(&format!(
                "           RECORD CONTAINS {min_length} TO {max_length} CHARACTERS.\n"
            ));
        }
    }
    for field in &def.fields {
        write_field(&mut out, field, 11);
    }
    out
}

fn write_environment(out: &mut String, def: &IndexedDefinition) {
    out.push_str("       ENVIRONMENT DIVISION.\n");
    out.push_str("       INPUT-OUTPUT SECTION.\n");
    out.push_str("       FILE-CONTROL.\n");
    out.push_str(&format!(
        "           SELECT {} ASSIGN TO \"{}\"\n",
        def.name, def.assign_path
    ));
    out.push_str("               ORGANIZATION IS INDEXED\n");
    out.push_str(&format!(
        "               ACCESS MODE IS {}\n",
        access_mode_cobol(def.access_mode)
    ));
    if let Some(key_field) = def.keys.primary.parts.first() {
        let key = split_key_phrase(def, &def.keys.primary, &format!("{}-KEY", def.name))
            .unwrap_or_else(|| key_field.field_name.clone());
        out.push_str(&format!("               RECORD KEY IS {key}\n"));
    }
    for (i, alt) in def.keys.alternates.iter().enumerate() {
        let split = split_key_phrase(def, alt, &format!("{}-ALT{}", def.name, i + 1));
        let name = split.as_deref().unwrap_or_else(|| {
            alt.name
                .as_deref()
                .or_else(|| alt.parts.first().map(|p| p.field_name.as_str()))
                .unwrap_or("ALT-KEY")
        });
        if alt.duplicates_allowed {
            out.push_str(&format!(
                "               ALTERNATE RECORD KEY IS {} WITH DUPLICATES\n",
                name
            ));
        } else {
            out.push_str(&format!(
                "               ALTERNATE RECORD KEY IS {}\n",
                name
            ));
        }
    }
    let mut clauses = String::new();
    match def.storage {
        StorageMode::Memory => clauses.push_str("STORAGE MODE IS MEMORY"),
        StorageMode::Disk => clauses.push_str("STORAGE MODE IS DISK"),
    }
    if def.compression {
        clauses.push_str(" WITH DATA COMPRESSION");
    }
    if def.persistence && def.storage == StorageMode::Memory {
        clauses.push_str(" WITH PERSISTENCE");
    }
    out.push_str(&format!("               {clauses}.\n\n"));
}

fn access_mode_cobol(mode: AccessMode) -> &'static str {
    match mode {
        AccessMode::Sequential => "SEQUENTIAL",
        AccessMode::Random => "RANDOM",
        AccessMode::Dynamic => "DYNAMIC",
    }
}

fn write_file_section(out: &mut String, def: &IndexedDefinition) {
    out.push_str("       DATA DIVISION.\n");
    out.push_str("       FILE SECTION.\n");
    write_file_purpose(out, def);
    // No period after the name: `RECORD CONTAINS` is a clause of this FD
    // entry, and a period here ended the entry, so the clause became a
    // sentence of its own and the parser dropped the record under it.
    out.push_str(&format!("       FD  {}\n", def.name));
    match def.record_format {
        RecordFormatDef::Fixed { length } => {
            out.push_str(&format!(
                "           RECORD CONTAINS {length} CHARACTERS.\n"
            ));
        }
        RecordFormatDef::Variable {
            min_length,
            max_length,
        } => {
            out.push_str(&format!(
                "           RECORD CONTAINS {min_length} TO {max_length} CHARACTERS.\n"
            ));
        }
    }
    for field in &def.fields {
        write_field(out, field, 11);
    }
    out.push('\n');
}

fn write_field(out: &mut String, field: &IndexedField, indent: usize) {
    let pad = " ".repeat(indent);
    if field.children.is_empty() {
        // Strip any custom PIC marker so the emitted COBOL source code is clean.
        let pic = field.pic.trim_start_matches('\u{200B}');
        if pic.is_empty() && !field.usage.without_picture() {
            return;
        }
        let usage = usage_suffix(field.usage);
        out.push_str(&format!("{pad}{:02} {}", field.level, field.name));
        if !field.usage.without_picture() {
            out.push_str(&format!(" PIC {pic}"));
        }
        if !usage.is_empty() {
            out.push_str(&format!(" {usage}"));
        }
        out.push('.');
        write_field_comment(out, field);
        out.push('\n');
    } else {
        out.push_str(&format!("{pad}{:02} {}.", field.level, field.name));
        write_field_comment(out, field);
        out.push('\n');
        for child in &field.children {
            write_field(out, child, indent + 4);
        }
    }
}

/// The developer's column description, trailing its field as an inline `*>`
/// comment — the same form [`cobolt_indexed::raw_text::record_to_text`] uses in
/// the editor's raw-text view.
///
/// Without this the description was written in the Indexed File Editor, stored
/// in the `.cidx`, shown back in the raw-text view, and then silently absent
/// from the generated `.cbl` — the one artefact the developer actually reads.
/// Two renderers of one record that disagreed.
fn write_field_comment(out: &mut String, field: &IndexedField) {
    // The comment may span lines (the editor's text area): on this line it is one, so a second line
    // is never read as code.
    let one = cobolt_indexed::comment_on_one_line(&field.comment);
    if !one.is_empty() {
        out.push_str(&format!(" *> {one}"));
    }
}

/// The file's stated purpose, as comment lines above its `FD` — one `*>` line for each line the developer wrote.
///
/// Emitted by both FD writers so the two stay in step.
fn write_file_purpose(out: &mut String, def: &IndexedDefinition) {
    for line in def.comment.lines().map(str::trim).filter(|l| !l.is_empty()) {
        out.push_str(&format!("      *> {line}\n"));
    }
}

fn usage_suffix(usage: FieldUsage) -> &'static str {
    match usage {
        FieldUsage::Display => "",
        FieldUsage::Comp => "USAGE IS COMP",
        FieldUsage::Comp3 => "USAGE IS COMP-3",
        FieldUsage::Comp4 => "USAGE IS COMP-4",
        FieldUsage::Binary => "USAGE IS BINARY",
        FieldUsage::PackedDecimal => "USAGE IS PACKED-DECIMAL",
        FieldUsage::Index => "USAGE IS INDEX",
        FieldUsage::Pointer => "USAGE IS POINTER",
        FieldUsage::Comp1 => "USAGE IS COMP-1",
        FieldUsage::Comp2 => "USAGE IS COMP-2",
        FieldUsage::Comp5 => "USAGE IS COMP-5",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cobolt_indexed::{
        IndexedField, KeyDef, KeyEncodingDef, KeyOrderingDef, KeyPartDef, KeySchema,
    };

    fn sample() -> IndexedDefinition {
        let mut def = IndexedDefinition::new("CUSTOMER-FILE", "data/customers.idx");
        def.keys = KeySchema {
            primary: KeyDef {
                name: Some("CUST-ID".into()),
                parts: vec![KeyPartDef {
                    field_name: "CUST-ID".into(),
                    offset: 0,
                    length: 8,
                    encoding: KeyEncodingDef::Bytes,
                }],
                duplicates_allowed: false,
                ordering: KeyOrderingDef::Ascending,
            },
            alternates: Vec::new(),
        };
        def.fields = vec![IndexedField {
            level: 1,
            name: "CUSTOMER-RECORD".into(),
            pic: String::new(),
            usage: FieldUsage::Display,
            offset: None,
            length: None,
            comment: String::new(),
            grid_control: None,
            occurs: None,
            redefines: None,
            synchronized: false,
            children: vec![IndexedField {
                level: 5,
                name: "CUST-ID".into(),
                pic: "9(8)".into(),
                usage: FieldUsage::Display,
                offset: Some(0),
                length: Some(8),
                comment: String::new(),
                grid_control: None,
                occurs: None,
                redefines: None,
                synchronized: false,
                children: Vec::new(),
            }],
        }];
        def
    }

    #[test]
    fn banner_and_select() {
        let out = generate_indexed(&sample());
        assert!(out.contains("Indexed File Editor"));
        assert!(out.contains("SELECT CUSTOMER-FILE"));
        assert!(out.contains("RECORD KEY IS CUST-ID"));
        assert!(out.contains("FD  CUSTOMER-FILE"));
        assert!(out.contains("PIC 9(8)"));
    }

    /// A key the Indexed File Editor built from several fields is written
    /// as a split key, every field in order; it used to be written as its
    /// first field alone, indexing the wrong bytes.
    #[test]
    fn a_key_of_several_fields_is_generated_as_a_split_key() {
        let mut def = sample();
        let template = def.keys.primary.parts[0].clone();
        let part = |name: &str| cobolt_indexed::KeyPartDef { field_name: name.into(), ..template.clone() };
        def.keys.primary.parts = vec![part("CUST-REGION"), part("CUST-ID")];
        def.keys.alternates = vec![cobolt_indexed::KeyDef {
            name: Some("by name".into()),
            parts: vec![part("CUST-NAME"), part("CUST-CITY")],
            duplicates_allowed: true,
            ordering: def.keys.primary.ordering,
        }];
        let out = generate_indexed_select(&def);
        assert!(out.contains("RECORD KEY IS CUSTOMER-FILE-KEY = CUST-REGION CUST-ID"), "{out}");
        assert!(out.contains("ALTERNATE RECORD KEY IS BY-NAME = CUST-NAME CUST-CITY WITH DUPLICATES"), "{out}");
    }

    /// The developer's descriptions reach the generated source.
    ///
    /// They were written in the Indexed File Editor, stored in the `.cidx` and
    /// shown back in the raw-text view, but the generator never read them — so
    /// the one artefact the developer actually reads carried none of them.
    #[test]
    fn purpose_and_column_descriptions_are_generated() {
        let mut def = sample();
        def.comment = "Customer master — one row per account".into();
        def.fields[0].comment = "The record".into();
        def.fields[0].children[0].comment = "Primary key".into();

        let out = generate_indexed(&def);

        // The file's purpose, as a comment line above its FD.
        assert!(
            out.contains("      *> Customer master — one row per account"),
            "file purpose missing:\n{out}"
        );
        // Each column's description, trailing its field — the same form
        // `cobolt_indexed::raw_text` uses in the editor.
        assert!(
            out.contains("01 CUSTOMER-RECORD. *> The record"),
            "group description missing:\n{out}"
        );
        assert!(
            out.contains("PIC 9(8). *> Primary key"),
            "leaf description missing:\n{out}"
        );
        // Both FD writers agree.
        assert!(generate_indexed_fd(&def).contains("      *> Customer master"));
    }

    /// The FD's records reach the parser. `FD  NAME.` followed by
    /// `RECORD CONTAINS n CHARACTERS.` ended the entry at the name, so the
    /// clause became a sentence of its own and the parser skipped the `01`
    /// under it: the copybook declared a file with no record. Both writers
    /// — the `COPYBOOKS/<stem>.FD` copybook and `generate_indexed` — must
    /// parse cleanly and leave the record and its length on the FD.
    #[test]
    fn the_generated_fd_keeps_its_record() {
        use cobolt_ast::program::DataSection;
        use cobolt_lexer::{tokenize, SourceFormat};

        let def = sample();
        let copybook = format!(
            "       IDENTIFICATION DIVISION.\n       PROGRAM-ID. FD-CHECK.\n{}       DATA DIVISION.\n       FILE SECTION.\n{}       PROCEDURE DIVISION.\n           STOP RUN.\n",
            {
                let mut env = String::new();
                write_environment(&mut env, &def);
                env
            },
            generate_indexed_fd(&def)
        );
        // `generate_indexed` is the ENVIRONMENT and DATA divisions a form
        // pastes in; give it the head and tail of a program to parse.
        let divisions = format!(
            "       IDENTIFICATION DIVISION.\n       PROGRAM-ID. FD-CHECK.\n{}       PROCEDURE DIVISION.\n           STOP RUN.\n",
            generate_indexed(&def)
        );
        for (what, src) in [("FD copybook", copybook), ("generated divisions", divisions)] {
            let parsed = cobolt_parser::parse(tokenize(&src, SourceFormat::Free));
            let errors: Vec<_> = parsed.diagnostics.iter().filter(|d| d.is_error()).collect();
            assert!(errors.is_empty(), "{what}: parse errors {errors:?}\n{src}");
            let program = parsed.program.expect("no program");
            let fd = program
                .data
                .as_ref()
                .and_then(|d| {
                    d.sections.iter().find_map(|s| match s {
                        DataSection::FileSection(fds) => fds.first().cloned(),
                        _ => None,
                    })
                })
                .unwrap_or_else(|| panic!("{what}: no FD\n{src}"));
            assert_eq!(fd.name, def.name, "{what}");
            assert_eq!(fd.records.len(), 1, "{what}: the record was dropped\n{src}");
            assert!(fd.record_sizing.is_some(), "{what}: RECORD CONTAINS was lost\n{src}");
        }
    }

    /// A field with nothing to say gets no marker — the common case must stay
    /// byte-identical to what it generated before.
    #[test]
    fn no_description_emits_no_comment_marker() {
        let out = generate_indexed(&sample());
        assert!(!out.contains("*> \n"), "empty comment emitted:\n{out}");
        assert!(
            out.contains("PIC 9(8).\n"),
            "undescribed field changed shape:\n{out}"
        );
        // Whitespace-only is treated as nothing to say.
        let mut def = sample();
        def.fields[0].children[0].comment = "   ".into();
        assert!(generate_indexed(&def).contains("PIC 9(8).\n"));
    }

    /// The Indexed File Editor's comment is a text area: a comment of several lines must not leak a
    /// second line into the program as code. The field's rides on its own line, joined; the file's
    /// purpose is one `*>` line for each line written.
    #[test]
    fn a_multi_line_comment_never_becomes_code() {
        let mut def = sample();
        def.comment = "Customer master\n  kept by sales\n\nsee 4.2".into();
        def.fields[0].children[0].comment = "Key of the\r\ncustomer".into();
        let out = generate_indexed(&def);
        for line in out.lines() {
            let t = line.trim();
            assert!(
                !(t == "kept by sales" || t == "see 4.2" || t == "customer"),
                "a comment line escaped as code: {line:?}\n{out}"
            );
        }
        assert!(out.contains("*> Customer master\n"), "{out}");
        assert!(out.contains("*> kept by sales\n") && out.contains("*> see 4.2\n"), "{out}");
        assert!(out.contains(" *> Key of the customer\n"), "{out}");
    }

    #[test]
    fn variable_and_compression() {
        let mut def = sample();
        def.record_format = RecordFormatDef::Variable {
            min_length: 10,
            max_length: 200,
        };
        def.storage = StorageMode::Memory;
        def.compression = true;
        def.persistence = true;
        let out = generate_indexed(&def);
        assert!(out.contains("10 TO 200"));
        assert!(out.contains("STORAGE MODE IS MEMORY"));
        assert!(out.contains("WITH DATA COMPRESSION"));
        assert!(out.contains("WITH PERSISTENCE"));
    }
}
