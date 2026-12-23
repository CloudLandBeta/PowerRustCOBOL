// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! IDE helpers: grid browser sessions and empty-file creation from `.cidx` defs.

use std::path::Path;

use cobolt_indexed::{IndexedDefinition, IndexedField, RecordFormatDef, StorageMode};

use crate::indexed::{
    status, IndexedFileInfo, IndexedStore, KeySpec, OpenMode, ReadDir, StartOp,
};

/// Schema comparison result for drift detection (R26).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaDrift {
    Ok,
    Mismatch { detail: String },
    NoSchemaOnDisk,
}

/// Compare a `.cidx` definition against on-disk `IndexedFileInfo`.
pub fn compare_schema(def: &IndexedDefinition, info: &IndexedFileInfo) -> SchemaDrift {
    let fp = cobolt_indexed::structural_fingerprint(def);
    let mut disk = String::new();
    use std::fmt::Write;
    let _ = write!(disk, "rf:{:?}", info.record_format);
    for p in &info.primary.parts {
        let _ = write!(disk, ";k:{}:{}:{}", p.offset, p.length, p.encoding as u8);
    }
    for alt in &info.alternates {
        for p in &alt.parts {
            let _ = write!(disk, ";k:{}:{}:{}", p.offset, p.length, p.encoding as u8);
        }
    }
    let def_len = def.record_length();
    let disk_len = info.record_format.max_len();
    if def_len != disk_len {
        return SchemaDrift::Mismatch {
            detail: format!("record length {def_len} vs on-disk {disk_len}"),
        };
    }
    if !fp.contains(&format!(";k:")) && disk.contains(";k:") {
        // loose check — key offsets must match primary part
        if let (Some(dp), Some(kp)) = (info.primary.parts.first(), def.keys.primary.parts.first()) {
            if dp.offset != kp.offset || dp.length != kp.length {
                return SchemaDrift::Mismatch {
                    detail: format!(
                        "primary key offset/length mismatch ({}/{} vs {}/{})",
                        kp.offset, kp.length, dp.offset, dp.length
                    ),
                };
            }
        }
    }
    SchemaDrift::Ok
}

/// Which physical container a `STORAGE IS DISK` file actually is, read from its
/// own leading bytes rather than assumed from the `.cidx`.
///
/// `StorageMode::Disk` names a COBOL-level storage class, not a physical
/// format: which of the Rust (`PRCIDXD1`), RmCOBOL, Fujitsu or **redb** engines
/// actually wrote the bytes is chosen at OPEN time, by `rcrun --indexed-engine`
/// or `COBOL_INDEXED_ENGINE` — a run-time choice the `.cidx` definition has no
/// field to record. A file created once with `--indexed-engine redb` therefore
/// looks identical to any other on the definition alone, and opening it as the
/// default `DiskIndexedFile` fails outright: the bytes do not even parse as
/// `PRCIDXD1`, so the engine correctly (if confusingly) reports FILE STATUS 39
/// — "conflicting file attributes" is exactly what a wrong container is.
pub(crate) enum DiskFormat {
    /// The default Rust engine's own container, or no file yet (nothing to
    /// sniff — the definition's own choice governs what gets CREATED).
    Prcidxd1,
    /// A `redb::Database`.
    Redb,
}

pub(crate) fn sniff_disk_format(path: &Path) -> DiskFormat {
    let Ok(mut f) = std::fs::File::open(path) else {
        return DiskFormat::Prcidxd1;
    };
    use std::io::Read;
    let mut head = [0u8; 4];
    if f.read_exact(&mut head).is_ok() && &head == b"redb" {
        return DiskFormat::Redb;
    }
    DiskFormat::Prcidxd1
}

/// The FD of a `.cidx` as the text a data file carries (`cobolt_ast::fd_text`):
/// the record's fields with their PICTURE, USAGE, REDEFINES and OCCURS, and the
/// bytes each one takes. What Finalize writes into the file it creates, and what
/// the grid browser gives a file that has none.
pub fn definition_text_of(def: &IndexedDefinition) -> String {
    use cobolt_ast::data::{DataDecl, FileDescription, OccursClause, PicClause, PicKind, RecordSizing, Usage};
    use cobolt_indexed::FieldUsage;
    use cobolt_lexer::Span;

    fn decl(f: &IndexedField) -> DataDecl {
        let leaf = f.is_leaf();
        let children: Vec<DataDecl> = f.children.iter().map(decl).collect();
        let kind = match f.pic.trim_start_matches('\u{200B}').chars().next().map(|c| c.to_ascii_uppercase()) {
            Some('X') => PicKind::Alphanumeric,
            Some('A') => PicKind::Alphabetic,
            Some('N') => PicKind::National,
            Some('U') => PicKind::Utf8,
            Some('9' | 'S' | 'V' | 'P') => PicKind::Numeric,
            _ => PicKind::NumericEdited,
        };
        DataDecl {
            level: f.level,
            name: Some(f.name.clone()),
            picture: (leaf && !f.pic.is_empty()).then(|| PicClause {
                template: f.pic.trim_start_matches('\u{200B}').to_owned(),
                kind,
                digits: 0,
                decimals: 0,
                span: Span::new(0, 0, 1, 1),
            }),
            value: None,
            usage: match f.usage {
                FieldUsage::Display => Usage::Display,
                FieldUsage::Comp => Usage::Comp,
                FieldUsage::Comp3 => Usage::Comp3,
                FieldUsage::Comp4 | FieldUsage::Binary => Usage::Binary,
                FieldUsage::PackedDecimal => Usage::PackedDecimal,
                FieldUsage::Index => Usage::Index,
                FieldUsage::Pointer => Usage::Pointer,
                FieldUsage::Comp1 => Usage::Comp1,
                FieldUsage::Comp2 => Usage::Comp2,
                FieldUsage::Comp5 => Usage::Comp5,
            },
            object_class: None,
            occurs: f.occurs.map(|n| OccursClause {
                min: 0,
                max: n,
                depending_on: None,
                indexed_by: Vec::new(),
                keys: Vec::new(),
                span: Span::new(0, 0, 1, 1),
            }),
            redefines: f.redefines.clone(),
            renames: None,
            condition_values: Vec::new(),
            is_global: false,
            is_external: false,
            blank_when_zero: false,
            children,
            span: Span::new(0, 0, 1, 1),
            justified: false,
            sign: None,
            byte_length: None,
            format: None,
        }
    }

    /// Each field's extent, in listing order (the field, then its members).
    fn extents_of(f: &IndexedField, out: &mut cobolt_ast::fd_text::Extents) -> Option<(usize, usize)> {
        let slot = out.len();
        out.push(None);
        let times = f.occurs.map(|n| n.max(1) as usize).unwrap_or(1);
        let own = match (f.offset, f.length) {
            (Some(o), Some(l)) => Some((o as usize, l as usize * times)),
            _ => None,
        };
        let mut span: Option<(usize, usize)> = own;
        for c in &f.children {
            if let Some((o, l)) = extents_of(c, out) {
                span = Some(match span {
                    None => (o, l),
                    Some((so, sl)) => {
                        let start = so.min(o);
                        (start, (so + sl).max(o + l) - start)
                    }
                });
            }
        }
        out[slot] = span;
        span
    }

    let mut records = Vec::new();
    let mut extents: Vec<cobolt_ast::fd_text::Extents> = Vec::new();
    for root in &def.fields {
        records.push(decl(root));
        let mut list = Vec::new();
        extents_of(root, &mut list);
        extents.push(list);
    }
    let fd = FileDescription {
        name: def.name.clone(),
        is_global: false,
        records,
        linage: None,
        record_sizing: Some(match def.record_format {
            RecordFormatDef::Fixed { length } => {
                RecordSizing { min: Some(length), max: Some(length), varying: false, depending_on: None }
            }
            RecordFormatDef::Variable { min_length, max_length } => {
                RecordSizing { min: Some(min_length), max: Some(max_length), varying: true, depending_on: None }
            }
        }),
        is_external: false,
        span: Span::new(0, 0, 1, 1),
    };
    cobolt_ast::fd_text::render_file_description_with(&fd, &extents)
}

/// Build runtime key specs from a definition.
pub fn key_specs_from_def(def: &IndexedDefinition) -> (KeySpec, Vec<KeySpec>) {
    // Every part of a key: a definition whose key joins several fields
    // is a split key, and taking only its first part would index the wrong
    // bytes.
    let spec_of = |parts: &[cobolt_indexed::KeyPartDef], duplicates: bool| -> Option<KeySpec> {
        match parts {
            [] => None,
            [p] => Some(KeySpec { parts: Vec::new(), offset: p.offset as usize, len: p.length as usize, duplicates }),
            many => Some(KeySpec::split(many.iter().map(|p| (p.offset as usize, p.length as usize)).collect(), duplicates)),
        }
    };
    let primary = spec_of(&def.keys.primary.parts, false).unwrap_or(KeySpec {
        parts: Vec::new(),
        offset: 0,
        len: 1,
        duplicates: false,
    });
    let alternates: Vec<KeySpec> = def
        .keys
        .alternates
        .iter()
        .map(|alt| match spec_of(&alt.parts, alt.duplicates_allowed) {
            Some(spec) => spec,
            // An alternate with no parts takes the primary's range — which
            // itself falls back when the primary has none. It used to index
            // the primary's first part directly and panicked when a
            // definition had no key parts at all.
            None => KeySpec {
                duplicates: alt.duplicates_allowed,
                ..primary.clone()
            },
        })
        .collect();
    (primary, alternates)
}

/// Create/truncate an empty indexed data file matching `def` (finalize, R9).
pub fn create_empty_from_definition(def: &IndexedDefinition, path: &Path) -> std::io::Result<()> {
    let record_len = match def.record_format {
        RecordFormatDef::Fixed { length } => length as usize,
        RecordFormatDef::Variable { max_length, .. } => max_length as usize,
    };
    let (primary, alternates) = key_specs_from_def(def);

    // One at-rest format (1.80.37): a definition that says MEMORY names how a
    // program holds the records, not how they are stored, so its data file is
    // created as `PRCIDXD1` like any other.
    let mut file: Box<dyn IndexedStore> = match def.storage {
        StorageMode::Disk => {
            let mut f =
                crate::indexed_disk::DiskIndexedFile::new(path, record_len, primary, alternates);
            f.set_definition(Some(definition_text_of(def)));
            Box::new(f)
        }
        StorageMode::Memory => {
            let mut f =
                crate::indexed_disk::DiskIndexedFile::new(path, record_len, primary, alternates);
            f.set_definition(Some(definition_text_of(def)));
            f.set_compressing(def.compression);
            let names: Vec<Option<String>> = std::iter::once(def.keys.primary.name.clone())
                .chain(def.keys.alternates.iter().map(|k| k.name.clone()))
                .collect();
            f.set_key_names(names);
            Box::new(f)
        }
    };

    let st = file.open(OpenMode::Output);
    if st != status::OK {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            format!("OPEN OUTPUT failed: FILE STATUS {st}"),
        ));
    }
    let st = file.close();
    if st != status::OK {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            format!("CLOSE failed: FILE STATUS {st}"),
        ));
    }
    Ok(())
}

/// The store for `def`'s file at `path`, by the engine that wrote it. `describe`: give a file that
/// carries no description this definition's, on its first open that may write (the grid browser);
/// a reader that must write nothing passes false.
fn store_for(def: &IndexedDefinition, path: &Path, record_len: usize, describe: bool) -> Box<dyn IndexedStore> {
    let (primary, alternates) = key_specs_from_def(def);
    match def.storage {
        // The definition says DISK, but that names a COBOL storage class,
        // not a physical format — sniff the file's own bytes for which
        // engine actually wrote it (see `sniff_disk_format`). A file that
        // does not exist yet sniffs as `Prcidxd1`, matching what
        // `create_empty_from_definition` would create for this same
        // definition.
        // MEMORY too (1.80.37): edits made here must reach the file, and a
        // MEMORY program never writes one. The disk engine edits it in
        // place, and turns a legacy `PRCIDX1` file into `PRCIDXD1` on this
        // I-O open, every record kept.
        StorageMode::Disk | StorageMode::Memory => match sniff_disk_format(path) {
            DiskFormat::Redb => {
                let mut f = crate::indexed_redb::RedbIndexedFile::new(
                    path, record_len, primary, alternates,
                );
                // Lenient, like the in-memory arm below: the browser is
                // for looking at rows, not for enforcing the schema a
                // COBOL program's own OPEN would.
                f.set_strict_metadata(false);
                if describe {
                    f.set_definition(Some(definition_text_of(def)));
                }
                Box::new(f)
            }
            DiskFormat::Prcidxd1 => {
                let mut f = crate::indexed_disk::DiskIndexedFile::new(
                    path, record_len, primary, alternates,
                );
                // Browsing a file that carries no description gives it the
                // one this definition has: the first open that may write.
                if describe {
                    f.set_definition(Some(definition_text_of(def)));
                }
                Box::new(f)
            }
        },
    }
}

/// The first `limit` records of an indexed file in primary-key order, read with OPEN INPUT: the
/// file is not changed, not even given a description (spec 117 T29, a data source's preview). A
/// file that does not exist is reported, never created.
pub fn read_first(def: &IndexedDefinition, path: &Path, limit: usize) -> Result<Vec<Vec<u8>>, String> {
    if !path.is_file() {
        return Err(format!("{} does not exist", path.display()));
    }
    let record_len = match def.record_format {
        RecordFormatDef::Fixed { length } => length as usize,
        RecordFormatDef::Variable { max_length, .. } => max_length as usize,
    };
    let mut file = store_for(def, path, record_len, false);
    let st = file.open(OpenMode::Input);
    if st != status::OK {
        return Err(format!("OPEN INPUT failed: FILE STATUS {st}"));
    }
    file.set_key_of_reference(0);
    let _ = file.start(StartOp::Ge, &[]);
    let mut rows = Vec::new();
    while rows.len() < limit {
        let (rec, st) = file.read_seq(ReadDir::Next);
        match (st, rec) {
            (s, Some(r)) if s == status::OK => rows.push(r.to_vec()),
            (s, _) if s == status::EOF => break,
            (s, _) if s == status::OK => continue,
            (s, _) => {
                file.close();
                return Err(format!("READ NEXT failed: FILE STATUS {s}"));
            }
        }
    }
    file.close();
    Ok(rows)
}

/// In-memory grid session over an indexed file (IDE grid browser).
pub struct GridSession {
    file: Box<dyn IndexedStore>,
    rows: Vec<Vec<u8>>,
    primary_offset: usize,
    primary_len: usize,
}

impl GridSession {
    pub fn open(def: &IndexedDefinition, path: &Path) -> Result<Self, String> {
        let record_len = match def.record_format {
            RecordFormatDef::Fixed { length } => length as usize,
            RecordFormatDef::Variable { max_length, .. } => max_length as usize,
        };
        let (primary, _) = key_specs_from_def(def);
        let primary_offset = primary.offset;
        let primary_len = primary.len;

        let mut file = store_for(def, path, record_len, true);

        let st = file.open(OpenMode::Io);
        if st != status::OK {
            return Err(format!("OPEN I-O failed: FILE STATUS {st}"));
        }
        let mut session = Self {
            file,
            rows: Vec::new(),
            primary_offset,
            primary_len,
        };
        session.reload_rows();
        Ok(session)
    }

    pub fn rows(&self) -> &[Vec<u8>] {
        &self.rows
    }

    /// Position the file for REWRITE/DELETE on the row at `index`.
    pub fn select_row(&mut self, index: usize) -> Result<(), String> {
        let row = self
            .rows
            .get(index)
            .ok_or_else(|| format!("row {index} out of range"))?;
        let end = (self.primary_offset + self.primary_len).min(row.len());
        let key = &row[self.primary_offset..end];
        let (_, st) = self.file.read_key(key);
        if st != status::OK {
            return Err(format!(
                "Could not position on row {index}: FILE STATUS {st}"
            ));
        }
        Ok(())
    }

    pub fn write_row(&mut self, record: &[u8]) -> Result<(), String> {
        let st = self.file.write(record);
        if st != status::OK {
            return Err(format!("WRITE failed: FILE STATUS {st}"));
        }
        self.reload_rows();
        Ok(())
    }

    pub fn rewrite_row(&mut self, record: &[u8]) -> Result<(), String> {
        let st = self.file.rewrite(record, None);
        if st != status::OK {
            return Err(format!("REWRITE failed: FILE STATUS {st}"));
        }
        self.reload_rows();
        Ok(())
    }

    pub fn delete_current(&mut self) -> Result<(), String> {
        let st = self.file.delete(None);
        if st != status::OK {
            return Err(format!("DELETE failed: FILE STATUS {st}"));
        }
        self.reload_rows();
        Ok(())
    }

    pub fn commit(&mut self) {
        self.file.commit();
    }

    pub fn rollback(&mut self) {
        self.file.rollback();
        self.reload_rows();
    }

    fn reload_rows(&mut self) {
        self.rows.clear();
        self.file.set_key_of_reference(0);
        let _ = self.file.start(StartOp::Ge, &[]);
        loop {
            let (rec, st) = self.file.read_seq(ReadDir::Next);
            if st == status::EOF {
                break;
            }
            if st == status::OK {
                if let Some(r) = rec {
                    self.rows.push(r.to_vec());
                }
            } else {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cobolt_indexed::{
        IndexedField, KeyDef, KeyEncodingDef, KeyOrderingDef, KeyPartDef, KeySchema,
    };
    use tempfile::tempdir;

    /// A definition whose keys have no parts at all — a `.cidx` written by
    /// hand, or cut short — gives fallback key specs instead of panicking.
    #[test]
    fn key_specs_survive_keys_with_no_parts() {
        let mut def = IndexedDefinition::new("T-FILE", "t.idx");
        def.keys.alternates.push(cobolt_indexed::KeyDef {
            name: None,
            parts: Vec::new(),
            duplicates_allowed: true,
            ordering: cobolt_indexed::KeyOrderingDef::Ascending,
        });
        let (primary, alternates) = key_specs_from_def(&def);
        assert_eq!((primary.offset, primary.len), (0, 1));
        assert_eq!(alternates.len(), 1);
        assert_eq!((alternates[0].offset, alternates[0].len), (0, 1));
        assert!(alternates[0].duplicates);
    }

    fn test_def() -> IndexedDefinition {
        let mut def = IndexedDefinition::new("T-FILE", "t.idx");
        def.record_format = RecordFormatDef::Fixed { length: 10 };
        def.keys.primary = KeyDef {
            name: Some("K".into()),
            parts: vec![KeyPartDef {
                field_name: "K".into(),
                offset: 0,
                length: 3,
                encoding: KeyEncodingDef::Bytes,
            }],
            duplicates_allowed: false,
            ordering: KeyOrderingDef::Ascending,
        };
        def.fields = vec![IndexedField {
            level: 1,
            name: "REC".into(),
            pic: String::new(),
            usage: cobolt_indexed::FieldUsage::Display,
            offset: None,
            length: None,
            comment: String::new(),
            grid_control: None,
            occurs: None,
            redefines: None,
            synchronized: false,
            children: vec![IndexedField {
                level: 5,
                name: "K".into(),
                pic: "X(3)".into(),
                usage: cobolt_indexed::FieldUsage::Display,
                offset: Some(0),
                length: Some(3),
                comment: String::new(),
                grid_control: None,
                occurs: None,
                redefines: None,
                synchronized: false,
                children: Vec::new(),
            }],
        }];
        def.finalized = true;
        def
    }

    /// What Finalize writes: the data file carries the definition's fields.
    #[test]
    fn finalize_writes_the_definition_into_the_file() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("t.idx");
        let def = test_def();
        create_empty_from_definition(&def, &path).unwrap();
        let info = crate::indexed_import::inspect_any_path(&path).unwrap().unwrap();
        let text = info.definition.clone().expect("the file carries its definition");
        assert_eq!(
            text,
            "FD T-FILE\n    RECORD CONTAINS 10 CHARACTERS.\n01 REC. *> @0+3\n    05 K PIC X(3). *> @0+3\n"
        );
        // …and importing it back gives the same fields.
        let again = crate::indexed_import::definition_from_inspect("T-FILE", dir.path(), &path, &info);
        assert_eq!(again.fields[0].name, "REC");
        assert_eq!(again.fields[0].children[0].name, "K");
    }

    #[test]
    fn create_empty_round_trip() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("t.idx");
        let def = test_def();
        create_empty_from_definition(&def, &path).unwrap();
        let info = crate::indexed_import::inspect_any_path(&path).unwrap();
        assert!(info.is_some());
    }

    #[test]
    fn grid_write_rewrite_delete() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("t.idx");
        let def = test_def();
        create_empty_from_definition(&def, &path).unwrap();
        let mut grid = GridSession::open(&def, &path).unwrap();
        assert!(grid.rows().is_empty());
        let mut rec = vec![b' '; 10];
        rec[0..3].copy_from_slice(b"001");
        grid.write_row(&rec).unwrap();
        assert_eq!(grid.rows().len(), 1);
        rec[3..6].copy_from_slice(b"ABC");
        grid.select_row(0).unwrap();
        grid.rewrite_row(&rec).unwrap();
        grid.select_row(0).unwrap();
        grid.delete_current().unwrap();
        assert!(grid.rows().is_empty());
    }
}
