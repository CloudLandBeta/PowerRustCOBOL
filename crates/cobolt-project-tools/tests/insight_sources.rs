// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T29 (R1, A1, A2): the data-source wizard's model, on a copy of
//! `examples/PowerInsights`. Each of the example's three kinds of source is found, previewed and
//! written again under a new name, and the new file says what the hand-written one says.
//!
//! ```text
//! cargo test -p cobolt-project-tools --test insight_sources -- --nocapture
//! ```

use std::path::Path;

use cobolt_insight::model::{ColumnType, DataSource, IndexKey};
use cobolt_project_tools::insight_source::{self as src, Choice, Origin, Pick};
use cobolt_project_tools::{HeadlessHost, ProjectRoot};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights");

fn project(name: &str) -> (std::path::PathBuf, ProjectRoot, HeadlessHost) {
    fn copy(src: &Path, dst: &Path) {
        std::fs::create_dir_all(dst).unwrap();
        for e in std::fs::read_dir(src).unwrap().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if ["dist", "bin", "debug", "temp", "Knowledge Base", "versions", "state.toml"].contains(&n.as_str()) || n.ends_with(".lck") {
                continue;
            }
            let to = dst.join(&n);
            if e.path().is_dir() {
                copy(&e.path(), &to);
            } else {
                std::fs::copy(e.path(), to).unwrap();
            }
        }
    }
    let dir = std::env::temp_dir().join(format!("prc-117-t29-{name}-{}", std::process::id()));
    if dir.exists() {
        cobolt_insight::version::make_writable(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
    }
    copy(Path::new(EXAMPLE), &dir);
    let root = ProjectRoot::open(&dir).unwrap();
    let host = HeadlessHost::new(&dir, "test");
    (dir, root, host)
}

fn read(dir: &Path, rel: &str) -> DataSource {
    DataSource::from_toml(&std::fs::read_to_string(dir.join(rel)).unwrap()).unwrap()
}

/// The parts of a source the wizard decides: everything but its name.
fn same_shape(a: &DataSource, b: &DataSource) {
    assert_eq!((a.kind, &a.connection, &a.cidx, &a.path), (b.kind, &b.connection, &b.cidx, &b.path));
    assert_eq!(a.table.from, b.table.from);
    let cols = |d: &DataSource| d.table.columns.iter().map(|c| (c.name.clone(), c.from.clone(), c.kind, c.index)).collect::<Vec<_>>();
    assert_eq!(cols(a), cols(b));
}

/// T29's Verify: a `.cdsrc` of each kind through the wizard's model, no credential in any of them,
/// each listed in the project and given its data program.
#[test]
fn each_kind_of_source_is_found_previewed_and_written() {
    let (dir, root, mut host) = project("kinds");
    let no_env = |_: &str| None;

    // SQL: the connection LEDGER's table `ledger`.
    let target = src::sql_target(&root, "LEDGER", &no_env).unwrap();
    assert!(src::sql_tables(&target).unwrap().contains(&"ledger".to_string()));
    let found = src::sql_columns(&target, "ledger").unwrap();
    let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
    assert!(names.starts_with(&["cust_id", "period_month"]) || names.contains(&"period_month"), "{names:?}");
    let preview = src::sql_preview(&target, "ledger", &found).unwrap();
    assert!(!preview.rows.is_empty() && preview.rows.len() <= src::PREVIEW_ROWS, "{}", preview.rows.len());
    assert!(preview.rows.iter().all(|r| r.len() == found.len()));
    assert!(src::sql_columns(&target, "ledger; DROP TABLE ledger").is_err(), "only a listed table");
    let choice = Choice {
        name: "LEDGER-2".into(),
        table: "ledger2".into(),
        origin: Origin::Sql { connection: "LEDGER".into(), table: "ledger".into() },
        picks: found.into_iter().map(Pick::new).collect(),
    };
    let ds = choice.source().unwrap();
    // The database's own types are kept in the file, for the Studio to show beside each field.
    assert!(ds.table.columns.iter().all(|c| c.declared.as_ref().is_some_and(|d| !d.is_empty())), "{:?}", ds.table.columns);
    let added = src::add_source(&mut host, &root, &ds).unwrap();
    assert_eq!(added.rel, "insights/datasources/LEDGER-2.cdsrc");
    assert!(added.written.iter().any(|w| w.ends_with("ds-ledger-2.cbl")), "{:?}", added.written);
    let text = std::fs::read_to_string(dir.join(&added.rel)).unwrap();
    assert!(!text.to_ascii_lowercase().contains("password") && !text.contains("user ="), "{text}");
    assert_eq!(read(&dir, &added.rel), ds);

    // Indexed: custmast.cidx, read without changing its file.
    let data = dir.join("data/custmast.dat");
    let before = (std::fs::read(&data).unwrap(), std::fs::metadata(&data).unwrap().modified().unwrap());
    let found = src::indexed_columns(&dir, "indexed/custmast.cidx").unwrap();
    assert_eq!(found[0].name, "cust_id");
    assert_eq!((found[0].from.as_str(), found[0].index, found[0].length), ("CM-CUST-ID", Some(IndexKey::Primary), Some(10)));
    assert_eq!(found[0].declared.as_deref(), Some("X(10)"), "its picture, as the .cidx writes it");
    let preview = src::indexed_preview(&dir, "indexed/custmast.cidx", &found).unwrap();
    assert!(!preview.rows.is_empty() && preview.rows.len() <= src::PREVIEW_ROWS);
    assert!(preview.rows.iter().all(|r| !r[0].is_empty()), "every record has its key");
    assert_eq!(before, (std::fs::read(&data).unwrap(), std::fs::metadata(&data).unwrap().modified().unwrap()), "the preview wrote nothing");
    let example = read(&dir, "insights/datasources/CUSTMAST.cdsrc");
    let picks: Vec<Pick> = found
        .into_iter()
        .map(|f| {
            let mut p = Pick::new(f);
            p.include = example.table.columns.iter().any(|c| c.name == p.found.name);
            p.hidden = example.table.columns.iter().any(|c| c.name == p.found.name && c.hidden);
            p
        })
        .collect();
    let ds = Choice { name: "CUSTMAST-2".into(), table: "customers".into(), origin: Origin::Indexed { cidx: "indexed/custmast.cidx".into() }, picks }.source().unwrap();
    same_shape(&ds, &example);
    assert_eq!(ds.table.keys, example.table.keys);
    // The picture stays the .cidx's: the file does not keep a copy, and the IDE reads it back from there.
    assert!(ds.table.columns.iter().all(|c| c.declared.is_none()));
    let mut shown = [ds.clone()];
    src::declare_pictures(&dir, &mut shown);
    assert_eq!(shown[0].table.columns[0].type_name(), "X(10)");
    let mut other = ds.clone();
    other.table.columns[0].kind = ColumnType::Integer;
    src::declare_pictures(&dir, std::slice::from_mut(&mut other));
    assert_eq!(other.table.columns[0].type_name(), "int", "a type the developer chose is the one shown");
    let added = src::add_source(&mut host, &root, &ds).unwrap();
    assert!(added.written.iter().any(|w| w.ends_with("ds-custmast-2.cbl")), "{:?}", added.written);

    // CSV: targets-2026.csv, with a header.
    let (found, preview) = src::csv_columns(&dir, "data/targets-2026.csv", ',', true).unwrap();
    assert_eq!(found.iter().map(|f| (f.name.as_str(), f.kind)).collect::<Vec<_>>(), [("region", ColumnType::Text), ("month", ColumnType::Text), ("target", ColumnType::Decimal)]);
    assert_eq!(preview.rows[0], ["East", "Jan", "2400.00"]);
    assert_eq!(preview.rows.len(), src::PREVIEW_ROWS);
    let mut picks: Vec<Pick> = found.into_iter().map(Pick::new).collect();
    picks[0].key = true;
    picks[1].key = true;
    let ds = Choice { name: "TARGETS-2".into(), table: "targets2".into(), origin: Origin::Csv { path: "data/targets-2026.csv".into(), delimiter: ',', header: true }, picks }.source().unwrap();
    let example = read(&dir, "insights/datasources/TARGETS.cdsrc");
    same_shape(&ds, &example);
    assert_eq!(ds.table.keys, example.table.keys);
    src::add_source(&mut host, &root, &ds).unwrap();

    // Without a header, the columns are read by position.
    let (found, _) = src::csv_columns(&dir, "data/targets-2026.csv", ',', false).unwrap();
    assert_eq!(found.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["column_1", "column_2", "column_3"]);
    let ds = Choice { name: "RAW".into(), table: "raw".into(), origin: Origin::Csv { path: "data/targets-2026.csv".into(), delimiter: ',', header: false }, picks: found.into_iter().map(Pick::new).collect() }.source().unwrap();
    assert!(ds.table.columns.iter().all(|c| c.from.is_none()));

    // Every new source is listed, and the project still regenerates.
    let manifest = std::fs::read_to_string(root.manifest()).unwrap();
    for rel in ["LEDGER-2", "CUSTMAST-2", "TARGETS-2"] {
        assert!(manifest.contains(&format!("insights/datasources/{rel}.cdsrc")), "{rel}");
    }
    cobolt_compiler::backend_build::regenerate_insights(&dir).unwrap();
    cobolt_insight::version::make_writable(&dir);
    let _ = std::fs::remove_dir_all(&dir);
}

/// What the wizard refuses, leaving nothing behind: a name in use, a bad name, no column, a value
/// that looks like a secret (A2), a missing database file (never created).
#[test]
fn the_wizard_refuses_and_leaves_nothing() {
    let (dir, root, mut host) = project("refusals");
    let (found, _) = src::csv_columns(&dir, "data/targets-2026.csv", ',', true).unwrap();
    let choice = |name: &str, path: &str| Choice { name: name.into(), table: "t".into(), origin: Origin::Csv { path: path.into(), delimiter: ',', header: true }, picks: found.iter().cloned().map(Pick::new).collect() };
    let listed = || std::fs::read_to_string(root.manifest()).unwrap();
    let before = listed();

    let taken = choice("TARGETS", "data/targets-2026.csv").source().unwrap();
    assert!(src::add_source(&mut host, &root, &taken).unwrap_err().contains("already exists"));
    let lower = choice("targets", "data/targets-2026.csv").source().unwrap_err();
    assert!(lower[0].contains("not a data source's name"), "{lower:?}");
    let mut none = choice("NONE", "data/targets-2026.csv");
    none.picks.iter_mut().for_each(|p| p.include = false);
    assert!(none.source().unwrap_err().iter().any(|p| p.contains("at least one column")));
    let mut twice = choice("TWICE", "data/targets-2026.csv");
    twice.picks[1].found.name = "region".into();
    assert!(twice.source().unwrap_err().iter().any(|p| p.contains("Two columns")));

    // A cloud key ID as the file's path: the scan refuses the file before it is written.
    let secret = choice("LEAK", "data/AKIAIOSFODNN7EXAMPLE.csv").source().unwrap();
    let e = src::add_source(&mut host, &root, &secret).unwrap_err();
    assert!(!dir.join("insights/datasources/LEAK.cdsrc").exists(), "{e}");
    assert_eq!(listed(), before, "nothing recorded");

    // A SQLite file that is not there is reported, never created.
    let mut manifest = before.clone();
    manifest = manifest.replace("path = \"data/ledger.db\"", "path = \"data/missing.db\"");
    std::fs::write(root.manifest(), manifest).unwrap();
    let target = src::sql_target(&root, "LEDGER", &|_| None).unwrap();
    assert!(src::sql_tables(&target).is_err());
    assert!(!dir.join("data/missing.db").exists());
    cobolt_insight::version::make_writable(&dir);
    let _ = std::fs::remove_dir_all(&dir);
}
