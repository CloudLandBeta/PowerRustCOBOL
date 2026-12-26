// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 §13: a page's data as CSV, JSON, XML and SQL, with the values that break a careless writer.

use std::collections::BTreeMap;

use cobolt_insight::export::{files, of_board, Format, Table};
use cobolt_insight::paper::data::{BoardData, NO_DATA};
use cobolt_insight::player::{Answered, PlayerDoc};
use serde_json::{json, Value};

fn page_of_three() -> (PlayerDoc, Vec<Table>) {
    let v = |id: &str| json!({ "id": id, "type": "column", "title": format!("{id} <1>"), "query": "q", "dim": "name", "measure": "amount", "layout": { "desktop": { "x": 0, "y": 0, "w": 6, "h": 4 } } });
    let insight = json!({ "format": 1, "id": "sales", "name": "Sales", "queries": [{ "id": "q", "name": "Q", "source": "x", "lang": "sql", "text": "" }], "pages": [{ "id": "p", "name": "P", "visuals": [v("v-a"), v("v-b"), v("v-c")] }] });
    let mut doc = PlayerDoc::new(&serde_json::from_value(insight).unwrap(), &Default::default());
    let field = |name: &str, kind: Value, ty: &str| json!({ "name": name, "label": name.to_uppercase(), "kind": kind, "ty": ty });
    doc.fields.insert("q".into(), serde_json::from_value(json!([field("name", json!("dimension"), "text"), field("amount", json!({ "measure": "avg" }), "integer")])).unwrap());
    let answer = |rows: Value| Answered { status: "00".into(), columns: vec!["name".into(), "amount".into()], rows: serde_json::from_value(rows).unwrap(), ..Answered::default() };
    let answers = BTreeMap::from([("v-a".to_owned(), answer(json!([["O'Hara, \"Bo\"\nLtd", 1.25], ["", null], ["a & <b>\\", 3]])))]);
    let messages = BTreeMap::from([("v-b".to_owned(), NO_DATA.to_owned()), ("v-c".to_owned(), "Not yours.".to_owned())]);
    let tables = of_board(&doc, &doc.insight.pages[0], &BoardData::of(Default::default(), answers, messages));
    (doc, tables)
}

fn write(format: Format, doc: &PlayerDoc, tables: &[Table]) -> Vec<(Option<String>, String)> {
    files(format, doc, "3", &doc.insight.pages[0], tables)
}

#[test]
fn a_visual_with_no_rows_is_exported_empty_and_a_refused_one_not_at_all() {
    let (doc, tables) = page_of_three();
    assert_eq!(tables.iter().map(|t| (t.id.as_str(), t.rows.len())).collect::<Vec<_>>(), [("v-a", 3), ("v-b", 0)]);
    let csv = write(Format::Csv, &doc, &tables);
    assert_eq!(csv.iter().map(|(part, _)| part.as_deref()).collect::<Vec<_>>(), [Some("v-a"), Some("v-b")], "a file for each visual");
    assert_eq!(write(Format::Csv, &doc, &tables[..1])[0].0, None);
    for f in [Format::Json, Format::Xml, Format::Sql] {
        let all = write(f, &doc, &tables);
        assert!(all.len() == 1 && all[0].0.is_none() && !all[0].1.contains("Not yours"));
    }
}

#[test]
fn every_format_keeps_quotes_commas_lines_marks_and_missing_values() {
    let (doc, tables) = page_of_three();
    assert_eq!(write(Format::Csv, &doc, &tables)[0].1, "name,amount\r\n\"O'Hara, \"\"Bo\"\"\nLtd\",1.25\r\n\"\",\r\na & <b>\\,3\r\n");

    let v: Value = serde_json::from_str(&write(Format::Json, &doc, &tables)[0].1).unwrap();
    assert_eq!(v["tables"][0]["rows"], json!([["O'Hara, \"Bo\"\nLtd", 1.25], ["", null], ["a & <b>\\", 3]]));
    assert_eq!(v["tables"][0]["columns"][1], json!({ "name": "amount", "label": "AMOUNT", "type": "integer" }));

    let xml = &write(Format::Xml, &doc, &tables)[0].1;
    assert!(xml.contains("<table id=\"v-a\" title=\"v-a &lt;1&gt;\">") && xml.contains("<value column=\"name\">a &amp; &lt;b&gt;\\</value>"), "{xml}");
    assert!(xml.contains("<value column=\"name\"></value><value column=\"amount\" null=\"true\"/>"), "an empty text is not a missing value");

    let sql = &write(Format::Sql, &doc, &tables)[0].1;
    assert!(sql.starts_with("-- A text here has a backslash."), "{sql}");
    assert!(sql.contains("CREATE TABLE \"p_v-a\" (\n  \"name\" VARCHAR(16),\n  \"amount\" DECIMAL(31, 2)\n);"), "an average of whole numbers has decimals: {sql}");
    assert!(sql.contains("VALUES ('O''Hara, \"Bo\"\nLtd', 1.25);") && sql.contains("VALUES ('', NULL);"), "{sql}");
    assert!(!sql.contains("v-b"), "a visual with no rows has no columns to make a table of");
}
