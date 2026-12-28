// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Data sources (`.cdsrc`) and semantic models (`.csem`), spec 117 T5 (R1, A2). The fixtures
//! are the prototype's sample: the sales ledger in PostgreSQL, the customer master as an indexed
//! file, service tickets as CSV, and the `sales` model over them.
//!
//! Planted credentials are built from fragments at run time, never written whole in this file
//! (the WASM-013 practice), and no message may contain the planted value.

use cobolt_insight::model::{
    Aggregation, Better, ColumnAction, ColumnType, DataSource, Field, IndexKey, JoinType, Lang, ModelError, SemanticModel, SourceKind,
};

const LEDGER: &str = include_str!("fixtures/LEDGER-PG.cdsrc");
const CUSTMAST: &str = include_str!("fixtures/CUSTMAST.cdsrc");
const TICKETS: &str = include_str!("fixtures/TICKETS.cdsrc");
const SALES: &str = include_str!("fixtures/sales.csem");

fn ds_err(text: &str) -> ModelError {
    DataSource::from_toml(text).expect_err("the data source must be refused")
}

fn sem_err(text: &str) -> ModelError {
    SemanticModel::from_toml(text).expect_err("the model must be refused")
}

#[test]
fn datasource_the_four_fixtures_load() {
    let ledger = DataSource::from_toml(LEDGER).unwrap();
    assert_eq!((ledger.kind, ledger.connection.as_deref(), ledger.lang()), (SourceKind::Sql, Some("LEDGER-PG"), Lang::Sql));
    assert_eq!(ledger.table.name, "ledger");
    assert_eq!(ledger.table.keys, ["cust_id", "month"]);
    assert_eq!(ledger.table.columns.len(), 8);
    assert!(ledger.table.columns[0].hidden);
    assert_eq!(ledger.table.columns[6].from.as_deref(), Some("revenue - cost"));

    let cust = DataSource::from_toml(CUSTMAST).unwrap();
    assert_eq!((cust.kind, cust.cidx.as_deref(), cust.lang()), (SourceKind::Indexed, Some("indexed/custmast.cidx"), Lang::Sql));
    assert_eq!(cust.table.columns[0].index, Some(IndexKey::Primary));
    // `custmast.cidx` has no alternate key, so the fixture marks none (T29); a mark reads back.
    assert_eq!(cust.table.columns[1].index, None);
    let mut marked = cust.clone();
    marked.table.columns[1].index = Some(IndexKey::Alternate);
    assert_eq!(DataSource::from_toml(&marked.to_toml()).unwrap(), marked);

    let tickets = DataSource::from_toml(TICKETS).unwrap();
    assert_eq!((tickets.kind, tickets.lang(), tickets.cache_seconds), (SourceKind::Csv, Lang::Partiql, Some(300)));
    assert_eq!(tickets.table.columns[3].kind, ColumnType::Decimal);

    let sales = SemanticModel::from_toml(SALES).unwrap();
    assert_eq!((sales.dimensions.len(), sales.measures.len(), sales.joins.len()), (5, 5, 2));
    let fields = sales.fields();
    assert_eq!(fields.len(), 10);
    match fields["csat"] {
        Field::Measure(m) => assert_eq!((m.agg, m.table.as_str()), (Aggregation::Avg, "tickets")),
        other => panic!("csat is a measure, not {other:?}"),
    }
    match fields["cost"] {
        Field::Measure(m) => assert_eq!(m.better, Better::Down),
        other => panic!("{other:?}"),
    }
    assert_eq!(sales.joins[1].kind, JoinType::Left);
    assert_eq!(sales.joins[1].on, [("cust_id".to_string(), "cust_id".to_string()), ("month".into(), "month".into())]);
    assert_eq!(sales.row_policies[0].all_rows.as_deref(), Some("*"));
    assert_eq!(sales.column_policies[0].action, ColumnAction::Hide);

    // What the IDE writes reads back as the same definition.
    for ds in [&ledger, &cust, &tickets] {
        assert_eq!(&DataSource::from_toml(&ds.to_toml()).unwrap(), ds, "{}", ds.to_toml());
    }
    assert_eq!(SemanticModel::from_toml(&sales.to_toml()).unwrap(), sales);
}

#[test]
fn datasource_a_password_is_refused_with_the_field_named() {
    let text = LEDGER.replacen("connection = \"LEDGER-PG\"\n", "connection = \"LEDGER-PG\"\npassword   = \"x\"\n", 1);
    let e = ds_err(&text);
    assert_eq!(e.path, "password", "{e}");
    assert!(e.message.starts_with("this key holds a secret; a credential never goes in a project file"), "{e}");
    assert_eq!((e.line, e.column), (8, 1), "{e}");

    // Anywhere in the file, and in any spelling the bundle's scan treats as a secret's name.
    let text = LEDGER.replacen("name   = \"month\"\n", "name   = \"month\"\ndb_password = \"x\"\n", 1);
    assert_eq!(ds_err(&text).path, "table.columns[1].db_password");
    let text = LEDGER.replacen("[table]\n", "[auth]\napi_key = \"x\"\n\n[table]\n", 1);
    assert_eq!(ds_err(&text).path, "auth.api_key");
    let text = SALES.replacen("name   = \"sales\"\n", "name   = \"sales\"\nclient_secret = \"x\"\n", 1);
    assert_eq!(sem_err(&text).path, "client_secret");

    // `key`, `keys`, `connection` and `index` are not secrets.
    assert!(DataSource::from_toml(CUSTMAST).is_ok());
}

#[test]
fn datasource_a_credential_in_a_value_is_refused_by_the_bundle_scan() {
    let pw = ["s3", "cr", "3t-", "Pw9"].concat();
    let url = format!("postgres://ana:{pw}@db.internal/ledger");
    let text = LEDGER.replacen("connection = \"LEDGER-PG\"", &format!("connection = \"{url}\""), 1);
    let e = ds_err(&text);
    assert_eq!(e.path, "connection", "{e}");
    assert!(e.message.starts_with("connection string with a password found in this value (not shown)"), "{e}");
    assert!(!e.to_string().contains(&pw), "the message must not show the value: {e}");

    let key = ["AK", "IA", "Q3EXAMPLE7KEY0ZZ"].concat();
    // A key pasted as a folder name. (The scan's cloud-key rule reads a run of base64url
    // characters, so a key straight after `/`, as in `s3://AKIA…@bucket`, is not found by it;
    // recorded in spec 117 tasks.md T5 for the scan's owner.)
    let text = TICKETS.replacen("path          = \"tickets-2026.csv\"", &format!("path          = \"{key}/tickets.csv\""), 1);
    let e = ds_err(&text);
    assert_eq!(e.path, "path", "{e}");
    assert!(e.message.starts_with("cloud access key id found in this value"), "{e}");
    assert!(!e.to_string().contains(&key), "{e}");
}

#[test]
fn datasource_an_unknown_key_or_a_wrong_value_names_its_path() {
    let text = LEDGER.replacen("name   = \"quarter\"\n", "name   = \"quarter\"\ncolour = \"red\"\n", 1);
    let e = ds_err(&text);
    assert_eq!(e.path, "table.columns[2].colour", "{e}");
    assert!(e.message.starts_with("unknown field `colour`"), "{e}");

    let text = LEDGER.replacen("name = \"revenue\"\ntype = \"decimal\"", "name = \"revenue\"\ntype = \"money\"", 1);
    let e = ds_err(&text);
    assert_eq!(e.path, "table.columns[4].type", "{e}");
    assert!(e.message.contains("unknown variant `money`"), "{e}");

    let e = ds_err(&LEDGER.replacen("kind       = \"sql\"", "kind       = \"avro\"", 1));
    assert_eq!(e.path, "kind", "{e}");

    let e = sem_err(&SALES.replacen("agg      = \"avg\"", "agg      = \"median\"", 1));
    assert_eq!(e.path, "measures[4].agg", "{e}");
}

#[test]
fn datasource_a_definition_that_does_not_fit_its_kind_is_refused() {
    let e = ds_err(&LEDGER.replacen("connection = \"LEDGER-PG\"\n", "", 1));
    assert_eq!((e.path.as_str(), e.message.as_str()), ("connection", "a SQL source needs the name of one of the project's SQL Connections"));
    let e = ds_err(&CUSTMAST.replacen("name = \"customers\"\n", "name = \"customers\"\nfrom = \"custmast\"\n", 1));
    assert_eq!((e.path.as_str(), e.message.as_str()), ("table.from", "is for SQL, COBOL program, JSON, Excel, Parquet and REST sources only, and this one is indexed"));
    let e = ds_err(&TICKETS.replacen("path          = \"tickets-2026.csv\"\n", "", 1));
    assert_eq!(e.path, "path");
    // A COBOL program (M9): it names one, never a generated one, and no other kind does.
    let program = LEDGER.replacen("kind       = \"sql\"", "kind       = \"program\"", 1).replacen("connection = \"LEDGER-PG\"\n", "program = \"BALANCES\"\n", 1);
    let ds = DataSource::from_toml(&program).unwrap();
    assert!(ds.physical_names().contains(&"BALANCES".to_string()), "a page never shows it");
    assert_eq!(DataSource::from_toml(&ds.to_toml()).unwrap(), ds);
    let e = ds_err(&program.replacen("program = \"BALANCES\"\n", "", 1));
    assert_eq!((e.path.as_str(), e.message.as_str()), ("program", "a COBOL program source needs the PROGRAM-ID of a program of the Backend"));
    assert_eq!(ds_err(&program.replacen("BALANCES", "DS-LEDGER", 1)).path, "program");
    assert_eq!(ds_err(&TICKETS.replacen("path          =", "program = \"BALANCES\"\npath          =", 1)).path, "program");
    // JSON and Excel files (M9): each names its table, a workbook always.
    let json = LEDGER.replacen("kind       = \"sql\"", "kind       = \"json\"", 1).replacen("connection = \"LEDGER-PG\"\n", "path = \"data/ledger.json\"\n", 1);
    assert_eq!(DataSource::from_toml(&json).unwrap().kind, SourceKind::Json);
    assert_eq!(ds_err(&json.replacen("path = ", "header = true\npath = ", 1)).path, "header");
    let excel = json.replacen("\"json\"", "\"excel\"", 1).replacen("ledger.json", "ledger.xlsx", 1);
    let from = excel.lines().find(|l| l.starts_with("from") && l.contains("ledger")).expect("the fixture names its table").to_string();
    assert_eq!(DataSource::from_toml(&excel.replacen("path = ", "header = false\npath = ", 1)).unwrap().header, Some(false));
    let e = ds_err(&excel.replacen(&format!("{from}\n"), "", 1));
    assert_eq!((e.path.as_str(), e.message.as_str()), ("table.from", "an Excel source needs the sheet its rows are in"));
    // A Parquet file (M9): its one table needs no name, and it has no header.
    let parquet = json.replacen("\"json\"", "\"parquet\"", 1).replacen("ledger.json", "ledger.parquet", 1);
    let ds = DataSource::from_toml(&parquet.replacen(&format!("{from}\n"), "", 1)).unwrap();
    assert_eq!((ds.kind, ds.kind.file(), ds.on_s3()), (SourceKind::Parquet, Some(cobolt_insight::files::FileKind::Parquet), false));
    assert_eq!(ds_err(&parquet.replacen("path = ", "header = true\npath = ", 1)).path, "header");
    // A REST service (M9): a connection by its name, and what follows its address, never an address of its own.
    let rest = LEDGER.replacen("kind       = \"sql\"", "kind       = \"rest\"", 1).replacen("connection = \"LEDGER-PG\"\n", "connection = \"Shop API\"\npath = \"/ledger?year=2026\"\ncache_seconds = 60\n", 1);
    let ds = DataSource::from_toml(&rest).unwrap();
    assert_eq!((ds.kind, DataSource::from_toml(&ds.to_toml()).unwrap()), (SourceKind::Rest, ds.clone()));
    assert!(ds.physical_names().contains(&"/ledger?year=2026".to_string()), "a page never shows it");
    assert_eq!(ds_err(&rest.replacen("connection = \"Shop API\"\n", "", 1)).message, "a REST source needs the name of one of the project's REST connections");
    assert_eq!(ds_err(&rest.replacen("/ledger?", "https://elsewhere.example/ledger?", 1)).path, "path");
    let e = ds_err(&LEDGER.replacen("keys = [\"cust_id\", \"month\"]", "keys = [\"cust_id\", \"period\"]", 1));
    assert_eq!((e.path.as_str(), e.message.as_str()), ("table.keys[1]", "`period` is not a column of the table"));
    let e = ds_err(&LEDGER.replacen("name   = \"quarter\"", "name   = \"month\"", 1));
    assert_eq!(e.path, "table.columns[2].name");
    let e = ds_err(&LEDGER.replacen("name = \"cost\"\ntype = \"decimal\"", "name = \"cost\"\ntype = \"decimal\"\nlength = 9", 1));
    assert_eq!(e.path, "table.columns[5].length");
    let e = ds_err(&LEDGER.replacen("name       = \"LEDGER-PG\"", "name       = \"ledger pg\"", 1));
    assert_eq!(e.path, "name");
    let e = ds_err(&LEDGER.replacen("name = \"ledger\"", "name = \"Ledger\"", 1));
    assert_eq!(e.path, "table.name");
}

#[test]
fn datasource_a_newer_or_missing_format_is_refused_first() {
    let e = ds_err(&LEDGER.replacen("format     = 1", "format     = 2\nwidgets = 1", 1));
    assert_eq!(e.path, "format");
    assert!(e.message.starts_with("format 2 is not one this version reads"), "{e}");
    assert_eq!(ds_err(&LEDGER.replacen("format     = 1\n", "", 1)).path, "format");
    assert_eq!(sem_err(&SALES.replacen("format = 1", "format = \"1\"", 1)).path, "format");
}

#[test]
fn datasource_a_model_that_contradicts_itself_is_refused() {
    let e = sem_err(&SALES.replacen("name   = \"orders\"", "name   = \"month\"", 1));
    assert_eq!((e.path.as_str(), e.message.as_str()), ("measures[3].name", "`month` is already the name of dimensions[0]"));
    let e = sem_err(&SALES.replacen("fields      = [\"cost\", \"margin\"]", "fields      = [\"cost\", \"profit\"]", 1));
    assert_eq!(e.path, "column_policies[0].fields[1]");
    let e = sem_err(&SALES.replacen("right = \"customers\"", "right = \"ledger\"", 1));
    assert_eq!(e.path, "joins[0].right");
    let e = sem_err(&SALES.replacen("deny_groups = [\"analysts-ne\"]", "deny_groups = []", 1));
    assert_eq!(e.path, "column_policies[0].deny_groups");
}

/// T71: a file on S3 is a CSV, JSON or Excel source whose path names it, with an AWS connection.
#[test]
fn datasource_a_file_on_s3_names_an_aws_connection() {
    let text = |kind: &str, more: &str| format!("format = 1\nname = \"ORDERS\"\nkind = \"{kind}\"\n{more}\n[table]\nname = \"orders\"\n\n[[table.columns]]\nname = \"region\"\ntype = \"text\"\n");
    let read = |kind: &str, more: &str| DataSource::from_toml(&text(kind, more));
    let ds = read("csv", "connection = \"Store\"\npath = \"s3://sales-2026/eu/orders.csv\"\ncache_seconds = 60\n").unwrap();
    assert!(ds.on_s3() && DataSource::from_toml(&ds.to_toml()).unwrap() == ds);
    assert!(read("json", "connection = \"Store\"\npath = \"s3://sales-2026/a.json\"\n").unwrap().on_s3());
    assert!(!read("csv", "path = \"data/orders.csv\"\n").unwrap().on_s3());
    for (kind, more, says) in [
        ("csv", "path = \"s3://sales-2026/a.csv\"\n", "AWS connections"),
        ("csv", "connection = \"Store\"\npath = \"data/a.csv\"\n", "SQL, REST and s3://"),
        ("json", "connection = \"Store\"\npath = \"s3://sales-2026/\"\n", "name one file"),
        ("json", "connection = \"Store\"\npath = \"s3://Sales/a.json\"\n", "not a bucket's name"),
    ] {
        let e = read(kind, more).unwrap_err().to_string();
        assert!(e.contains(says), "{more}: {e}");
    }
}
