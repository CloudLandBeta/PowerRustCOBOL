// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 M9 (T69): the tables, the columns and the rows of JSON files and Excel workbooks.

use std::io::Write;
use std::path::PathBuf;

use cobolt_insight::files::{FileAsk, FileKind, Row};
use cobolt_insight_files::{look, read, tables};

fn file(name: &str, bytes: &[u8]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("prc-117-t69-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn rows(path: &std::path::Path, kind: FileKind, table: &str, header: bool, columns: &[&str]) -> Result<Vec<Row>, String> {
    let ask = FileAsk { path: path.to_path_buf(), kind, table: table.into(), header, columns: columns.iter().map(|c| c.to_string()).collect() };
    let mut out = Vec::new();
    read(&ask, &mut |r| {
        out.push(r);
        Ok(())
    })?;
    Ok(out)
}

fn row(values: &[Option<&str>]) -> Row {
    values.iter().map(|v| v.map(String::from)).collect()
}

#[test]
fn a_json_file_lists_its_lists_and_flattens_a_row() {
    let path = file(
        "orders.json",
        "\u{FEFF}{\"page\": 1, \"data\": {\"items\": [
            {\"id\": 10, \"total\": 12345678901234567.89, \"when\": \"2026-01-05\", \"customer\": {\"name\": \"Ana \\u00e9\", \"address\": {\"city\": \"Rio\"}}, \"tags\": [\"a\", \"b\"], \"paid\": true},
            null,
            {\"id\": 11, \"total\": 1.5e3, \"when\": null, \"customer\": {\"name\": \"Bo\\tb\"}, \"note\": \"late\", \"a.b\": \"dotted\"}
        ], \"empty\": []}, \"regions\": [{\"code\": \"S\"}], \"numbers\": [1, 2]}"
            .as_bytes(),
    );
    assert_eq!(tables(&path, FileKind::Json).unwrap(), ["$.data.items", "$.regions"]);
    let (columns, first) = look(&path, FileKind::Json, "$.data.items", true, 1).unwrap();
    assert_eq!(columns, ["id", "total", "when", "customer.name", "customer.address.city", "paid", "note", "[\"a.b\"]"], "a list in a row is no column");
    assert_eq!(first, [row(&[Some("10"), Some("12345678901234567.89"), Some("2026-01-05"), Some("Ana é"), Some("Rio"), Some("true"), None, None])]);
    let got = rows(&path, FileKind::Json, "$.data.items", true, &["[\"a.b\"]", "customer.address.city", "total", "customer.name", "tags"]).unwrap();
    assert_eq!(got[0], row(&[None, Some("Rio"), Some("12345678901234567.89"), Some("Ana é"), Some("[\"a\", \"b\"]")]));
    assert_eq!(got[1], row(&[Some("dotted"), None, Some("1500"), Some("Bo\tb"), None]), "a missing member is a missing value");
    assert_eq!(rows(&path, FileKind::Json, "$.data.orders", true, &["id"]).unwrap_err(), "orders.json: it has no $.data.orders");
    assert_eq!(rows(&path, FileKind::Json, "$.numbers", true, &["id"]).unwrap_err(), "orders.json: row 1 of $.numbers is not an object");
    assert_eq!(rows(&path, FileKind::Json, "$.page", true, &["id"]).unwrap_err(), "orders.json: $.page is not a list of objects");
}

#[test]
fn a_list_json_lines_and_one_object_are_each_a_table() {
    let list = file("list.json", b"[{\"a\": 1, \"a\": 2}, {\"a\": -0.5}]");
    assert_eq!(tables(&list, FileKind::Json).unwrap(), ["$"]);
    assert_eq!(rows(&list, FileKind::Json, "$", true, &["a"]).unwrap(), [row(&[Some("2")]), row(&[Some("-0.5")])]);
    let lines = file("lines.jsonl", b"{\"a\": 1}\n{\"a\": 2, \"b\": \"x\"}\n\n");
    assert_eq!(tables(&lines, FileKind::Json).unwrap(), ["$"]);
    assert_eq!(rows(&lines, FileKind::Json, "$", true, &["b", "a"]).unwrap(), [row(&[None, Some("1")]), row(&[Some("x"), Some("2")])]);
    let one = file("one.json", b"{\"rate\": 5.4, \"base\": {\"code\": \"USD\"}}");
    assert_eq!(tables(&one, FileKind::Json).unwrap(), ["$"]);
    assert_eq!(look(&one, FileKind::Json, "$", true, 9).unwrap().0, ["rate", "base.code"]);
}

#[test]
fn a_json_file_that_cannot_be_read_says_why() {
    let e = |name: &str, text: &[u8]| tables(&file(name, text), FileKind::Json).unwrap_err();
    assert_eq!(e("empty.json", b"  "), "empty.json: it is empty");
    assert!(e("cut.json", b"{\"a\": [1, ").starts_with("cut.json: it is not JSON: EOF"), "{}", e("cut.json", b"{\"a\": [1, "));
    assert_eq!(e("latin.json", b"{\"a\": \"\xe9\"}"), "latin.json: it is not UTF-8 text");
    assert_eq!(e("flat.json", b"[1, 2]"), "flat.json: it has no list of objects to read rows from");
    let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    assert!(tables(&file("deep.json", deep.as_bytes()), FileKind::Json).is_err(), "a hostile depth is an answer, not a stopped program");
    assert_eq!(tables(std::path::Path::new("/nowhere/x.json"), FileKind::Json).unwrap_err(), "x.json: there is no such file");
}

/// A workbook of `sheets`: each cell `(reference, type, style, value)`, as Excel writes them.
fn workbook(sheets: &[(&str, &[(&str, &str, &str, &str)])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let mut put = |name: &str, text: String| {
        zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    };
    let ns = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let each = |f: &dyn Fn(usize, &str) -> String| sheets.iter().enumerate().map(|(i, (n, _))| f(i + 1, n)).collect::<String>();
    put("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>".into());
    put("_rels/.rels", format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"r1\" Type=\"{rel}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>"));
    put("xl/workbook.xml", format!("<workbook xmlns=\"{ns}\" xmlns:r=\"{rel}\"><sheets>{}</sheets></workbook>", each(&|i, n| format!("<sheet name=\"{n}\" sheetId=\"{i}\" r:id=\"r{i}\"/>"))));
    put(
        "xl/_rels/workbook.xml.rels",
        format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}<Relationship Id=\"s\" Type=\"{rel}/styles\" Target=\"styles.xml\"/></Relationships>",
            each(&|i, _| format!("<Relationship Id=\"r{i}\" Type=\"{rel}/worksheet\" Target=\"worksheets/sheet{i}.xml\"/>"))
        ),
    );
    // Style 1 is a date.
    put("xl/styles.xml", format!("<styleSheet xmlns=\"{ns}\"><cellXfs count=\"2\"><xf numFmtId=\"0\"/><xf numFmtId=\"14\"/></cellXfs></styleSheet>"));
    for (i, (_, cells)) in sheets.iter().enumerate() {
        let mut body = String::new();
        let mut at = "";
        for (r, t, s, v) in *cells {
            let line = r.trim_start_matches(|c: char| c.is_ascii_alphabetic());
            if line != at {
                body.push_str(if at.is_empty() { "" } else { "</row>" });
                body.push_str(&format!("<row r=\"{line}\">"));
                at = line;
            }
            let value = if *t == "inlineStr" { format!("<is><t>{v}</t></is>") } else { format!("<v>{v}</v>") };
            body.push_str(&format!("<c r=\"{r}\" t=\"{t}\" s=\"{s}\">{value}</c>"));
        }
        body.push_str(if at.is_empty() { "" } else { "</row>" });
        put(&format!("xl/worksheets/sheet{}.xml", i + 1), format!("<worksheet xmlns=\"{ns}\"><sheetData>{body}</sheetData></worksheet>"));
    }
    zip.finish().unwrap().into_inner()
}

const S: &str = "inlineStr";

#[test]
fn a_sheet_is_a_table_whose_header_may_have_a_title_above_it() {
    let sales: &[(&str, &str, &str, &str)] = &[
        ("A1", S, "0", "Sales of 2026"),
        ("A3", S, "0", "Region"),
        ("B3", S, "0", "Sold\non"),
        ("C3", S, "0", "Amount"),
        ("D3", S, "0", "Paid"),
        ("A4", S, "0", "South "),
        ("B4", "n", "1", "46027"),
        ("C4", "n", "0", "1250.10"),
        ("D4", "b", "0", "1"),
        ("A6", S, "0", "North"),
        ("B6", "n", "1", "46028.5"),
        ("C6", "e", "0", "#N/A"),
        ("D6", "b", "0", "0"),
        ("A8", S, "0", "Total"),
    ];
    let path = file("sales.xlsx", &workbook(&[("Sales", sales), ("Empty", &[]), ("It's 2", &[("B2", S, "0", "x"), ("B3", "n", "0", "3")])]));
    assert_eq!(tables(&path, FileKind::Excel).unwrap(), ["Sales", "It's 2"], "a sheet with no value is not a table");
    let (columns, first) = look(&path, FileKind::Excel, "Sales", true, 2).unwrap();
    assert_eq!(columns, ["Region", "Sold on", "Amount", "Paid"]);
    assert_eq!(
        first,
        [row(&[Some("South"), Some("2026-01-05"), Some("1250.1"), Some("true")]), row(&[Some("North"), Some("2026-01-06 12:00:00"), None, Some("false")])],
        "a blank row is no row, and an error is a missing value"
    );
    assert_eq!(rows(&path, FileKind::Excel, "sales", true, &["amount", "REGION"]).unwrap().len(), 3, "names in any case");

    // Cells named as Excel names them; the first is then the header.
    assert_eq!(rows(&path, FileKind::Excel, "Sales!A3:C6", true, &["Region"]).unwrap(), [row(&[Some("South")]), row(&[Some("North")])], "the total left out");
    assert_eq!(rows(&path, FileKind::Excel, "Sales!$A$4:C", false, &["C", "A"]).unwrap()[0], row(&[Some("1250.1"), Some("South")]), "a column by its letter");
    assert_eq!(rows(&path, FileKind::Excel, "'It''s 2'!B2:B", true, &["x"]).unwrap(), [row(&[Some("3")])]);
    assert_eq!(look(&path, FileKind::Excel, "It's 2", false, 5).unwrap().0, ["B"]);

    assert_eq!(rows(&path, FileKind::Excel, "Costs", true, &["x"]).unwrap_err(), "sales.xlsx: it has no sheet Costs; it has Sales, Empty, It's 2");
    assert_eq!(rows(&path, FileKind::Excel, "Sales!4:9", true, &["x"]).unwrap_err(), "sales.xlsx: “4:9” does not name cells: write them as A4:F200 or A4:F");
    assert_eq!(rows(&path, FileKind::Excel, "Sales", true, &["Tax"]).unwrap_err(), "sales.xlsx: Sales has no column Tax");
    assert_eq!(rows(&path, FileKind::Excel, "Sales!A90:B99", true, &["x"]).unwrap_err(), "sales.xlsx: its sheet Sales has no value in Sales!A90:B99");
}

#[test]
fn a_workbook_that_cannot_be_read_says_so_and_a_sink_stops_the_reading() {
    let path = file("text.xlsx", b"not a workbook");
    assert!(tables(&path, FileKind::Excel).unwrap_err().starts_with("text.xlsx: it is not an Excel workbook that can be read"));
    let list = file("stop.json", b"[{\"a\": 1}, {\"a\": 2}, {\"a\": 3}]");
    let ask = FileAsk { path: list, kind: FileKind::Json, table: "$".into(), header: true, columns: vec!["a".into()] };
    let mut seen = 0;
    let stopped = read(&ask, &mut |_| {
        seen += 1;
        if seen == 2 { Err("enough".into()) } else { Ok(()) }
    });
    assert_eq!((stopped.unwrap_err().as_str(), seen), ("stop.json: enough", 2));
}
