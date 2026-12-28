// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 M9 (T69): a JSON file and an Excel workbook as data sources, in a new project. Each is listed, looked at and
//! added as the IDE's window does, and a chart then answers its rows on each engine. A COBOL data program may read a file
//! with the same built-in.

#[allow(dead_code)] // the example's own helpers are not needed here
mod insight_support;

use cobolt_insight::model::{ColumnType, DataSource, SourceKind};
use cobolt_insight::state::Actor;
use cobolt_project_tools::insight_draft::{self as draft, History};
use cobolt_project_tools::insight_source::{self as src, Place, Ticked};
use cobolt_project_tools::{insight, insight_flow, HeadlessHost, ProjectRoot};
use cobolt_server::backend::Backend;
use cobolt_server::engine::Engine;
use insight_support::ask;
use serde_json::json;

const WORKBOOK: &[u8] = include_bytes!("../../cobolt-insight-files/tests/fixtures/orders.xlsx");
const PARQUET: &[u8] = include_bytes!("../../cobolt-insight-files/tests/fixtures/orders-zstd-1.parquet");
const JSON: &str = r#"{"page": 1, "data": {"items": [
  {"code": "00123", "shop": {"brand": "ACME", "city": "Rio"}, "total": 1250.50, "paid": true},
  {"code": "00124", "shop": {"brand": "BOLTS"}, "total": 300, "paid": false},
  {"code": "00125", "shop": {"brand": "ACME", "city": "Rio"}, "total": null, "paid": false}
]}}"#;
const COLUMNS: (char, bool) = (',', true);

fn none(_: &str) -> Option<String> {
    None
}

/// A data program of the project's own that hands its request to the file reader.
const PROGRAM: &str = r#"       IDENTIFICATION DIVISION.
       PROGRAM-ID. OWN-ORDERS.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 ORDER-LINE.
          05 REGION PIC X(20).
          05 AMOUNT PIC S9(9)V99.
       01 COLUMN-NAMES PIC X(200).
       LINKAGE SECTION.
       COPY "backend/generated/insights/INSIGHT-REQUEST.cpy".
       COPY "backend/generated/insights/INSIGHT-RESULT.cpy".
       PROCEDURE DIVISION USING INSIGHT-REQUEST INSIGHT-RESULT.
       MAIN-PARA.
           MOVE "Region" TO COLUMN-NAMES

           IF IR-FIELD-COUNT = 2
               STRING "Region" X"09" "Net Amount" INTO COLUMN-NAMES
           END-IF

           COBOL::"INSIGHT-FILE-ROWS" ( IS-BATCH-HANDLE "data/orders.xlsx" "EXCEL" "Orders" "Y" COLUMN-NAMES IS-STATUS IS-MESSAGE )

           GOBACK.
"#;

#[test]
fn json_excel_and_parquet_files_are_data_sources_on_both_engines() {
    let dir = std::env::temp_dir().join(format!("prc-117-m9-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    cobolt_project_tools::create::create_project(&dir, "Orders").unwrap();
    let root = ProjectRoot::open(&dir).unwrap();
    let mut host = HeadlessHost::new(&dir, "test");
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::write(dir.join("data/orders.xlsx"), WORKBOOK).unwrap();
    std::fs::write(dir.join("data/~$orders.xlsx"), b"lock").unwrap();
    std::fs::write(dir.join("data/invoices.json"), JSON).unwrap();
    std::fs::write(dir.join("data/sales.parquet"), PARQUET).unwrap();
    std::fs::write(dir.join("settings.json"), "{}").unwrap();
    assert_eq!(src::document_files(&dir), ["data/invoices.json", "data/orders.xlsx", "data/sales.parquet"], "neither Excel's lock nor a tool's settings");

    // A workbook's tables are its sheets; the header is found under a title, a code keeps its zeros, a date is a date.
    let book = Place::File("data/orders.xlsx".into());
    assert_eq!(book.tables(&root, &none).unwrap(), ["Orders", "Sheet2"]);
    let look = src::read_table(&root, &book, "Orders", COLUMNS, &none).unwrap();
    let columns: Vec<_> = look.picks.iter().map(|p| (p.found.name.as_str(), p.found.from.as_str(), p.found.kind)).collect();
    assert_eq!(
        columns,
        [("order_no", "Order No", ColumnType::Text), ("ordered_on", "Ordered On", ColumnType::Date), ("region", "Region", ColumnType::Text), ("net_amount", "Net Amount", ColumnType::Decimal)]
    );
    assert_eq!(look.preview.rows, [["00017", "2026-01-05", "South", "1250.5"], ["00018", "2026-01-06", "North", "300"], ["00019", "2026-01-06", "South", ""]]);
    // With no header, a column is its letter.
    let letters = src::read_table(&root, &book, "Sheet2", (',', false), &none).unwrap();
    assert_eq!(letters.picks.iter().map(|p| (p.found.name.as_str(), p.found.from.as_str())).collect::<Vec<_>>(), [("a", "A"), ("b", "B")]);
    assert_eq!(letters.preview.rows, [["Code", "Name"], ["S", "South"]]);

    // The Guide's own `.cdsrc` reads part of a sheet.
    let guide = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/developers-guide-en.md")).unwrap();
    let from = &guide[guide.find("**A JSON file, an Excel workbook or a Parquet file as a data source.**").expect("the Guide's section")..];
    let part = DataSource::from_toml(from.split("```toml\n").nth(1).unwrap().split("```").next().unwrap()).unwrap();
    assert_eq!(src::file_rows(&dir, &part, 2).unwrap().rows, [["00017", "1250.5"], ["00018", "300"]]);

    // A JSON file's are its lists of objects; a member of a member is a column.
    let list = Place::File("data/invoices.json".into());
    assert_eq!(list.tables(&root, &none).unwrap(), ["$.data.items"]);
    let look = src::read_table(&root, &list, "$.data.items", COLUMNS, &none).unwrap();
    let columns: Vec<_> = look.picks.iter().map(|p| (p.found.name.as_str(), p.found.from.as_str(), p.found.kind)).collect();
    assert_eq!(
        columns,
        [
            ("code", "code", ColumnType::Text),
            ("shop_brand", "shop.brand", ColumnType::Text),
            ("shop_city", "shop.city", ColumnType::Text),
            ("total", "total", ColumnType::Decimal),
            ("paid", "paid", ColumnType::Boolean)
        ]
    );

    // A Parquet file is one table, and its columns have the types it says.
    let packed = Place::File("data/sales.parquet".into());
    assert_eq!((packed.tables(&root, &none).unwrap(), packed.has_header()), (vec!["$".to_string()], false));
    let look = src::read_table(&root, &packed, "$", COLUMNS, &none).unwrap();
    let kind = |name: &str| look.picks.iter().find(|p| p.found.from == name).unwrap_or_else(|| panic!("{name}")).found.kind;
    assert_eq!((kind("code"), kind("day"), kind("total"), kind("customer.address.city")), (ColumnType::Text, ColumnType::Date, ColumnType::Decimal, ColumnType::Text));

    // A program of the project's own reads the workbook with the same built-in.
    std::fs::create_dir_all(dir.join("backend/src")).unwrap();
    std::fs::write(dir.join("backend/src/own-orders.cbl"), PROGRAM).unwrap();
    let own = Place::Program("OWN-ORDERS".into());
    let look = src::read_table(&root, &own, "ORDER-LINE", COLUMNS, &none).unwrap();
    assert_eq!(look.preview.rows, [["South", "1250.5"], ["North", "300"], ["South", ""]]);

    // Added: named for the sheet, for the file when nobody named the sheet, and for the list.
    let ticked = |t: &str| vec![Ticked { table: t.into(), ..Default::default() }];
    let mut existing: Vec<DataSource> = Vec::new();
    for (place, table, name, kind) in [
        (&book, "Orders", "ORDERS", SourceKind::Excel),
        (&book, "Sheet2", "ORDERS-2", SourceKind::Excel),
        (&list, "$.data.items", "ITEMS", SourceKind::Json),
        (&own, "ORDER-LINE", "OWN-ORDERS", SourceKind::Program),
        (&packed, "$", "SALES", SourceKind::Parquet),
    ] {
        let found = src::sources_of(&root, place, ticked(table), COLUMNS, &none, &existing).unwrap();
        assert_eq!((found[0].name.as_str(), found[0].kind), (name, kind));
        assert!(place.read_by(&found[0], table) && !place.read_by(&found[0], "other"));
        let added = src::add_source(&mut host, &root, &found[0]).unwrap();
        assert_eq!(DataSource::from_toml(&std::fs::read_to_string(dir.join(&added.rel)).unwrap()).unwrap(), found[0]);
        existing.extend(found);
    }

    // A chart on a query of each, as the Studio makes them.
    let ana = Actor { who: "ana", when: "2026-12-24T10:00:00Z" };
    let id = draft::create(&mut host, &root, "Orders", "Page 1").unwrap();
    let mut history = History::default();
    let charts = [("ORDERS", "orders_q", "region", "net_amount"), ("ITEMS", "items_q", "shop_brand", "total"), ("OWN-ORDERS", "own_q", "region", "amount"), ("SALES", "sales_q", "customer_address_city", "total")];
    for (i, (source, query, dim, measure)) in charts.iter().enumerate() {
        let made = insight_flow::create_from_source(&mut host, &root, query, query, source).unwrap();
        assert_eq!(made["analysis"]["problems"], json!([]), "{made}");
        draft::use_query(&mut host, &root, &id, &ana, query, true, &mut history).unwrap();
        let chart = json!([{ "op": "add", "path": "/pages/0/visuals/-", "value": {
            "id": format!("v-{}", i + 1), "type": "column", "query": format!("q-{}", query.replace('_', "-")), "title": query, "dim": dim, "measure": measure,
            "layout": { "desktop": { "x": 0, "y": 4 * i, "w": 6, "h": 4 } } } }]);
        draft::apply_patch(&mut host, &root, &id, &ana, draft::Target::Draft, &chart, &mut history).unwrap();
    }
    let checked = insight::validate(&host, &root, &id).unwrap();
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);

    cobolt_compiler::backend_build::regenerate_insights(&dir).unwrap();
    cobolt_forms::assets::set_base(&dir);
    let backend = Backend::load(&dir.join("backend")).unwrap_or_else(|e| panic!("{e:#?}"));
    let compiled = cobolt_compiler::backend_module::generate(&backend, &[]).unwrap_or_else(|r| panic!("{r:#?}"));
    let module = cobolt_backend_runner::engine::WasmEngine::start(&compiled.wasm, None, &cobolt_backend_runner::provided()).unwrap();
    let engines = [("interpreter", &cobolt_server::exec::InterpreterEngine as &dyn Engine), ("module", &module as &dyn Engine)];
    let call = |visual: &str, filters: &str| json!({ "IQ-CONTRACT": 3, "IQ-INSIGHT": id, "IQ-VERSION": "draft", "IQ-PAGE": "page-1", "IQ-VISUAL": visual, "IQ-FILTERS-LEN": filters.len(), "IQ-FILTERS": filters });
    let sorted = |rows: &serde_json::Value| {
        let mut rows: Vec<String> = rows.as_array().into_iter().flatten().map(|r| r.to_string()).collect();
        rows.sort();
        rows
    };
    // The 5,000 rows of the Parquet file, as its writer made them: every seventh has only its number.
    let mut cents = [0i64; 3];
    for i in (0..5_000usize).filter(|i| i % 7 != 6) {
        cents[i % 3] += i as i64 * 101 - 500;
    }
    for (which, engine) in engines {
        let a = ask(engine, &backend, &call("v-4", ""), true);
        assert_eq!(a.status, "00", "{which}: {}", a.message);
        for (city, cents) in ["Rio", "São Paulo", "Belém"].into_iter().zip(cents) {
            let row = a.json["rows"].as_array().unwrap().iter().find(|r| r[0] == city).unwrap_or_else(|| panic!("{which}: {city}: {}", a.json));
            assert_eq!((row[1].as_f64().unwrap() * 100.0).round() as i64, cents, "{which}: {city}");
        }
        for (visual, rows) in [
            ("v-1", [r#"["North",300]"#, r#"["South",1250.5]"#]),
            ("v-2", [r#"["ACME",1250.5]"#, r#"["BOLTS",300]"#]),
            ("v-3", [r#"["North",300]"#, r#"["South",1250.5]"#]),
        ] {
            let a = ask(engine, &backend, &call(visual, ""), true);
            assert_eq!((a.status.as_str(), sorted(&a.json["rows"])), ("00", rows.map(String::from).to_vec()), "{which} {visual}: {}", a.message);
        }
        let a = ask(engine, &backend, &call("v-1", r#"{"slicers":[{"field":"region","values":["North"]}]}"#), true);
        assert_eq!((a.status.as_str(), &a.json["rows"]), ("00", &json!([["North", 300]])), "{which}: {}", a.message);
    }

    // The file changes, and the next answer has it; gone, the answer says so and names no folder.
    std::fs::write(dir.join("data/invoices.json"), JSON.replace("1250.50", "10")).unwrap();
    for (which, engine) in engines {
        let a = ask(engine, &backend, &call("v-2", ""), true);
        assert_eq!(sorted(&a.json["rows"]), [r#"["ACME",10]"#, r#"["BOLTS",300]"#], "{which}: {}", a.message);
    }
    std::fs::remove_file(dir.join("data/invoices.json")).unwrap();
    for (which, engine) in engines {
        let a = ask(engine, &backend, &call("v-2", ""), true);
        assert_eq!(a.status, "90", "{which}");
        assert!(a.message.contains("invoices.json: there is no such file") && !a.message.contains("prc-117"), "{which}: {}", a.message);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
