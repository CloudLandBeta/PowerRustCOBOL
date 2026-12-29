// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The generated data program of a SQL source has its database add the rows up (spec 117 §7.3): each statement gets the
//! answer it gets from the rows, and few rows leave the database. SQLite always; PostgreSQL and MySQL when their
//! server is named, in a table of the test's own:
//!
//! ```text
//! PRC_TEST_PG_URL=postgresql://… PRC_TEST_MYSQL_URL=mysql://… cargo test -p cobolt-project-tools --test insight_groups -- --nocapture
//! ```

use std::path::{Path, PathBuf};

use cobolt_ast::program::Program;
use cobolt_codegen::insights::sql_data_program;
use cobolt_compiler::backend_build::sample_unit;
use cobolt_insight::exec::{plan, Plan, Rows, Run, SourceRequest};
use cobolt_insight::fields::Catalog;
use cobolt_insight::model::DataSource;
use cobolt_insight::sql::{parse_sent, Dialect};
use cobolt_runtime::esql::catalog::{Secret, Source, SqlCatalog};

const ROWS: usize = 240;

const SOURCE: &str = r#"
format     = 1
name       = "SALES"
kind       = "sql"
connection = "SALES"

[table]
name = "sales"
from = "TABLE"
keys = ["id"]
"#;

/// The columns: name, type in the source, what it reads, type in the database.
const COLUMNS: &[(&str, &str, &str, &str)] = &[
    ("id", "integer", "id", "INTEGER"),
    ("channel", "text", "channel", "VARCHAR(20)"),
    ("place", "text", "UPPER(place)", "VARCHAR(20)"),
    ("month", "text", "sold_month", "VARCHAR(3)"),
    ("day", "date", "sold_on", "DATE"),
    ("amount", "decimal", "amount", "DECIMAL(12,2)"),
    ("net", "decimal", "amount - cost", ""),
    ("cost", "decimal", "cost", "DECIMAL(12,3)"),
    ("pieces", "integer", "pieces", "INTEGER"),
    ("weight", "decimal", "weight", "DOUBLE PRECISION"),
    ("odd", "decimal", "odd", "DECIMAL(9,2)"),
];

fn source(table: &str) -> DataSource {
    let columns: String = COLUMNS.iter().map(|(name, kind, from, _)| format!("\n[[table.columns]]\nname = \"{name}\"\ntype = \"{kind}\"\nfrom = \"{from}\"\n")).collect();
    DataSource::from_toml(&format!("{}{columns}", SOURCE.replace("TABLE", table))).unwrap()
}

/// Makes the table: texts that differ in case, accent and trailing spaces, empty ones, NULLs, and, in SQLite, a text
/// among the numbers of `odd`.
fn setup(table: &str, any_type: bool) -> String {
    let mut seed = 11u64;
    let mut next = |n: u64| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) % n
    };
    let made: Vec<String> = COLUMNS.iter().filter(|c| !c.3.is_empty()).map(|(name, _, from, ty)| format!("{} {ty}", if from.contains('(') { name } else { from })).collect();
    let mut out = format!(
        "IDENTIFICATION DIVISION.\nPROGRAM-ID. SETUP.\nDATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-SAID.\n    05 SQLSTATE PIC X(5).\n    05 SQLMSG PIC X(200).\nPROCEDURE DIVISION.\nMAIN-PARA.\n    EXEC SQL CONNECT TO 'SALES' END-EXEC\n    EXEC SQL CREATE TABLE {table} ({}) END-EXEC\n    PERFORM CHECK-STATE\n",
        made.join(", ")
    );
    for chunk in 0..ROWS / 20 {
        let rows: Vec<String> = (0..20)
            .map(|i| {
                let text = |v: &str| if v == "-" { "NULL".to_string() } else { format!("'{v}'") };
                format!(
                    "({}, {}, {}, '{}', '2026-{:02}-{:02}', {}, {}.{:03}, {}, {}, {})",
                    chunk * 20 + i,
                    text(["Web", "web", "WEB ", "Retail", "", "-"][next(6) as usize]),
                    text(["Sao Paulo", "sao paulo", "São Paulo", "Rio"][next(4) as usize]),
                    ["Jan", "Feb", "Mar"][next(3) as usize],
                    next(2) + 1,
                    next(3) + 1,
                    if next(9) == 0 { "NULL".into() } else { format!("{}.{:02}", next(3000) as i64 - 900, next(100)) },
                    next(500),
                    next(1000),
                    next(7),
                    format!("{}.{}", next(90), next(1000)),
                    if any_type && next(40) == 0 { "'n/a'".into() } else { format!("{}.5", next(20)) },
                )
            })
            .collect();
        out.push_str(&format!("    EXEC SQL INSERT INTO {table} VALUES\n        {} END-EXEC\n    PERFORM CHECK-STATE\n", rows.join(",\n        ")));
    }
    out + "    EXEC SQL COMMIT END-EXEC\n    EXEC SQL DISCONNECT ALL END-EXEC\n    GOBACK.\nCHECK-STATE.\n    IF SQLSTATE NOT = \"00000\"\n        STOP RUN\n    END-IF.\n"
}

fn parsed(text: &str) -> Program {
    let read = cobolt_parser::parse(cobolt_lexer::tokenize(text, cobolt_lexer::SourceFormat::Free));
    read.program.unwrap_or_else(|| panic!("{:?}", read.diagnostics))
}

/// Runs `unit` as the Backend does: its run's rows, or a program that must end with its SQL in order.
fn run(unit: Program, catalog: &SqlCatalog, run: Option<Run>) -> Option<Rows> {
    let (_events, event_rx) = std::sync::mpsc::channel();
    let (state_tx, _state) = std::sync::mpsc::channel();
    let (display_tx, _display) = std::sync::mpsc::channel();
    let mut interp = cobolt_runtime::Interpreter::new_with_channels_and_store(unit, event_rx, state_tx, display_tx, cobolt_runtime::new_external_store());
    interp.set_sql_catalog(catalog.clone());
    interp.set_backend_hooks(cobolt_runtime::interpreter::remote::BackendHooks::default());
    let sampled = run.is_some();
    if let Some(run) = run {
        interp.set_insight_run(run);
    }
    let ended = interp.run();
    if !sampled {
        let state = interp.group_to_json("WS-SAID").unwrap();
        assert!(state.contains(r#""SQLSTATE":"00000""#), "{ended:?} {state}");
    }
    sampled.then(|| {
        let answer = interp.group_to_json("INSIGHT-RESULT").unwrap();
        assert!(answer.contains(r#""IS-STATUS":"00""#), "{ended:?} {}", answer.trim());
        interp.take_insight_run().unwrap().sampled().unwrap().0.clone()
    })
}

/// `v` with its numbers to nine places.
fn rounded(v: serde_json::Value) -> serde_json::Value {
    match v {
        serde_json::Value::Array(a) => a.into_iter().map(rounded).collect(),
        serde_json::Value::Object(o) => o.into_iter().map(|(k, v)| (k, rounded(v))).collect(),
        serde_json::Value::Number(n) => format!("{:.9}", n.as_f64().unwrap()).into(),
        other => other,
    }
}

struct Database<'a> {
    name: &'a str,
    dir: PathBuf,
    ds: DataSource,
    catalog: SqlCatalog,
}

impl Database<'_> {
    /// The rows the generated program hands for `request`.
    fn rows(&self, request: &SourceRequest) -> Rows {
        let unit = sample_unit(&self.dir, &self.ds.name, &sql_data_program(&self.ds).unwrap()).unwrap();
        run(unit, &self.catalog, Some(Run::sample(request.clone(), 100_000).unwrap())).unwrap()
    }

    /// The answer from the groups is the answer from the rows; how many rows came each way.
    fn compare(&self, statement: &str) -> (usize, usize) {
        let sources = [self.ds.clone()];
        let catalog = Catalog::new(&sources, None).unwrap();
        let p: Plan = plan(&parse_sent(statement, Dialect::Sql).unwrap(), &catalog).unwrap_or_else(|r| panic!("{}", r.message));
        assert!(p.requests[0].groups.is_some(), "{statement} asks for groups");
        let groups = self.rows(&p.requests[0]);
        let rows = self.rows(&SourceRequest { groups: None, ..p.requests[0].clone() });
        // SQLite computes in floating point: added row by row, `amount - cost` ends in digits it does not have.
        // A server's groups come by their columns, and its rows in no order it promises: SQLite keeps its rows' own.
        let any_order = self.name != "SQLite" && !statement.contains("ORDER BY");
        let answer = |rows: &Rows| {
            p.combine(std::slice::from_ref(rows)).map(|t| {
                let mut v = rounded(serde_json::from_str(&t.to_json()).unwrap());
                if any_order {
                    v["rows"].as_array_mut().unwrap().sort_by_key(|row| row.to_string());
                }
                v
            })
        };
        assert_eq!(answer(&groups), answer(&rows), "{}: {statement}", self.name);
        (rows.len(), groups.len())
    }
}

fn check(name: &str, url: String, dir: &Path) {
    let table = if name == "SQLite" { "sales".to_string() } else { format!("prc_groups_{}", std::process::id()) };
    let mut catalog = SqlCatalog::new("GROUPS", Vec::new(), dir.to_path_buf(), Source::Injected);
    catalog.injected_env.push(("GROUPS_SQL_SALES_URL".into(), Secret::new(url)));
    catalog.connections.push(serde_json::from_value(serde_json::json!({ "name": "SALES", "create-if-missing": true })).unwrap());
    let db = Database { name, dir: dir.to_path_buf(), ds: source(&table), catalog };
    run(parsed(&setup(&table, name == "SQLite")), &db.catalog, None);

    let all = "COUNT(*) AS n, COUNT(s.amount) AS filled, SUM(s.amount) AS amount, AVG(s.amount) AS mean, MIN(s.amount) AS low, MAX(s.amount) AS high, SUM(s.pieces) AS pieces, SUM(s.cost) AS cost, SUM(s.net) AS net";
    let mut said = Vec::new();
    for (statement, at_most) in [
        (format!("SELECT s.month, {all} FROM sales AS s GROUP BY s.month"), 3),
        // By their bytes: a database that takes Web for web, or São for Sao, would lose one of them.
        (format!("SELECT s.channel, {all} FROM sales AS s GROUP BY s.channel"), 6),
        (format!("SELECT s.place, s.channel, {all} FROM sales AS s WHERE s.month IN ('Jan', 'Mar') GROUP BY s.place, s.channel ORDER BY amount DESC"), 60),
        (format!("SELECT s.day, {all} FROM sales AS s GROUP BY s.day ORDER BY s.day"), 6),
        ("SELECT s.day, COUNT(s.channel) AS sold, COUNT(s.place) AS places, MAX(s.pieces) AS most FROM sales AS s WHERE s.pieces >= 3 GROUP BY s.day".into(), 42),
        ("SELECT s.month, COUNT(s.day) AS days FROM sales AS s GROUP BY s.month".into(), 3),
        (format!("SELECT {all} FROM sales AS s"), 1),
        (format!("SELECT {all} FROM sales AS s WHERE s.month = 'Dec'"), 1),
    ] {
        let (rows, groups) = db.compare(&statement);
        assert!(groups <= at_most, "{name}: {groups} groups for {statement}");
        said.push(format!("{rows}→{groups}"));
    }
    // A floating-point column: added up by SQLite, its digits cut to the ones it has; read row by row elsewhere.
    let (rows, groups) = db.compare("SELECT s.month, SUM(s.weight) AS weight FROM sales AS s GROUP BY s.month");
    assert_eq!(groups, if name == "SQLite" { 3 } else { rows }, "{name}: a floating-point sum");
    // A text among the numbers is said as it always was, and counts as a value.
    db.compare("SELECT s.month, SUM(s.odd) AS odd FROM sales AS s GROUP BY s.month");
    db.compare("SELECT s.month, COUNT(s.odd) AS odd, COUNT(*) AS n FROM sales AS s GROUP BY s.month");

    if name != "SQLite" {
        run(parsed(&format!("IDENTIFICATION DIVISION.\nPROGRAM-ID. DONE.\nDATA DIVISION.\nWORKING-STORAGE SECTION.\n01 WS-SAID.\n    05 SQLSTATE PIC X(5).\n    05 SQLMSG PIC X(200).\nPROCEDURE DIVISION.\n    EXEC SQL CONNECT TO 'SALES' END-EXEC\n    EXEC SQL DROP TABLE {table} END-EXEC\n    EXEC SQL COMMIT END-EXEC\n    EXEC SQL DISCONNECT ALL END-EXEC\n    GOBACK.\n")), &db.catalog, None);
    }
    println!("{name}: rows of the table and rows handed back: {}", said.join(", "));
}

#[test]
fn a_database_adds_the_rows_up_to_the_same_answer() {
    let dir = std::env::temp_dir().join(format!("prc-insight-groups-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("backend").join("src")).unwrap();
    check("SQLite", format!("sqlite:{}", dir.join("sales.db").display()), &dir);
    for (name, var) in [("PostgreSQL", "PRC_TEST_PG_URL"), ("MySQL", "PRC_TEST_MYSQL_URL")] {
        match std::env::var(var).ok().filter(|u| !u.trim().is_empty()) {
            Some(url) => check(name, url, &dir),
            None => println!("{name}: not run, {var} is not set"),
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
