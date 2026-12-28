// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 M9 (T72): the columns, their types and the rows of Parquet files. The files packed with Zstandard are fixtures,
//! written by [`sample`] with the C library, which the product does not link.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cobolt_insight::files::{FileAsk, FileKind, Row};
use cobolt_insight::model::ColumnType as T;
use cobolt_insight_files::{look, read, tables, types};
use parquet::basic::Compression;
use parquet::data_type::{BoolType, ByteArray, ByteArrayType, DoubleType, FixedLenByteArray, FixedLenByteArrayType, FloatType, Int32Type, Int64Type, Int96, Int96Type};
use parquet::file::properties::{WriterProperties, WriterVersion};
use parquet::file::writer::SerializedFileWriter;
use parquet::schema::parser::parse_message_type;

const SCHEMA: &str = "message orders {
    required int64 id;
    optional binary code (STRING);
    optional int32 day (DATE);
    optional int64 at (TIMESTAMP(MICROS,true));
    optional int32 hour (TIME(MILLIS,false));
    optional int64 total (DECIMAL(18,2));
    optional fixed_len_byte_array(16) big (DECIMAL(38,4));
    optional double rate;
    optional float share;
    optional boolean paid;
    optional int32 few (INTEGER(8,false));
    optional int96 old;
    optional fixed_len_byte_array(16) key (UUID);
    optional binary raw;
    optional group customer { optional binary name (STRING); optional group address { optional binary city (STRING); } }
    repeated int32 tags;
}";

/// `count` orders in groups of `group`, every seventh with nothing but its number.
fn sample(count: usize, group: usize, compression: Compression, version: WriterVersion) -> Vec<u8> {
    let props = WriterProperties::builder().set_compression(compression).set_writer_version(version).set_data_page_row_count_limit(700).set_write_batch_size(100).build();
    let mut file = SerializedFileWriter::new(Vec::new(), Arc::new(parse_message_type(SCHEMA).unwrap()), Arc::new(props)).unwrap();
    let all: Vec<usize> = (0..count).collect();
    for ids in all.chunks(group) {
        let there: Vec<usize> = ids.iter().copied().filter(|i| i % 7 != 6).collect();
        let level = |deep: i16| -> Vec<i16> { ids.iter().map(|i| if i % 7 == 6 { 0 } else { deep }).collect() };
        let mut row = file.next_row_group().unwrap();
        macro_rules! put {
            ($kind:ty, $levels:expr, $from:expr, $value:expr) => {{
                let mut column = row.next_column().unwrap().unwrap();
                let values: Vec<_> = $from.iter().map($value).collect();
                column.typed::<$kind>().write_batch(&values, $levels, None).unwrap();
                column.close().unwrap();
            }};
        }
        let one = level(1);
        put!(Int64Type, None, ids, |i| *i as i64 + 1);
        put!(ByteArrayType, Some(&one), there, |i| ByteArray::from(format!("{:05}", i % 40).as_str()));
        put!(Int32Type, Some(&one), there, |i| 20_454 + (*i % 365) as i32);
        put!(Int64Type, Some(&one), there, |i| 1_767_225_600_000_000 + *i as i64 * 1_500_000);
        put!(Int32Type, Some(&one), there, |i| (*i % 86_400) as i32 * 1_000);
        put!(Int64Type, Some(&one), there, |i| *i as i64 * 101 - 500);
        put!(FixedLenByteArrayType, Some(&one), there, |i| FixedLenByteArray::from((-(*i as i128) * 10i128.pow(30) - 1).to_be_bytes().to_vec()));
        put!(DoubleType, Some(&one), there, |i| if *i == 3 { f64::NAN } else { *i as f64 / 8.0 });
        put!(FloatType, Some(&one), there, |i| *i as f32 / 10.0);
        put!(BoolType, Some(&one), there, |i| i % 2 == 0);
        put!(Int32Type, Some(&one), there, |i| (*i % 256) as i32);
        put!(Int96Type, Some(&one), there, |i| {
            let mut v = Int96::new();
            v.set_data((*i as u32 % 4) * 1_000_000_000, 0, 2_440_588 + 20_454);
            v
        });
        put!(FixedLenByteArrayType, Some(&one), there, |i| FixedLenByteArray::from((0xc0b0_0000_0000 + *i as u128).to_be_bytes().to_vec()));
        put!(ByteArrayType, Some(&one), there, |i| ByteArray::from(vec![0xff, *i as u8]));
        put!(ByteArrayType, Some(&level(2)), there, |i| ByteArray::from(format!("Customer {}", i % 90).as_str()));
        put!(ByteArrayType, Some(&level(3)), there, |i| ByteArray::from(["Rio", "São Paulo", "Belém"][i % 3]));
        let mut tags = row.next_column().unwrap().unwrap();
        tags.typed::<Int32Type>().write_batch(&vec![7; ids.len()], Some(&vec![1; ids.len()]), Some(&vec![0; ids.len()])).unwrap();
        tags.close().unwrap();
        row.close().unwrap();
    }
    file.into_inner().unwrap()
}

const COUNT: usize = 5_000;
const GROUP: usize = 3_000;

fn at(name: &str, bytes: &[u8]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("prc-117-t72-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn rows(path: &Path, table: &str, columns: &[&str]) -> Result<Vec<Row>, String> {
    let ask = FileAsk { path: path.into(), kind: FileKind::Parquet, table: table.into(), header: true, columns: columns.iter().map(|c| c.to_string()).collect() };
    let mut out = Vec::new();
    read(&ask, &mut |r| {
        out.push(r);
        Ok(())
    })?;
    Ok(out)
}

const NAMES: [&str; 16] = ["id", "code", "day", "at", "hour", "total", "big", "rate", "share", "paid", "few", "old", "key", "raw", "customer.name", "customer.address.city"];

fn text(values: [&str; 16]) -> Row {
    values.iter().map(|v| (*v != "-").then(|| v.to_string())).collect()
}

#[test]
fn a_file_is_one_table_with_the_types_it_says() {
    let path = at("types.parquet", &sample(20, 20, Compression::UNCOMPRESSED, WriterVersion::PARQUET_1_0));
    assert_eq!(tables(&path, FileKind::Parquet).unwrap(), ["$"]);
    let (columns, first) = look(&path, FileKind::Parquet, "$", true, 7).unwrap();
    assert_eq!(columns, NAMES, "a list is not a column");
    assert_eq!(
        types(&path, FileKind::Parquet, "$").unwrap().unwrap(),
        [T::Integer, T::Text, T::Date, T::Date, T::Text, T::Decimal, T::Decimal, T::Decimal, T::Decimal, T::Boolean, T::Integer, T::Date, T::Text, T::Text, T::Text, T::Text]
    );
    assert_eq!(first[0], text(["1", "00000", "2026-01-01", "2026-01-01", "00:00:00", "-5.00", "-0.0001", "0", "0", "true", "0", "2026-01-01", "00000000-0000-0000-0000-c0b000000000", "ff00", "Customer 0", "Rio"]));
    assert_eq!(
        first[3],
        text(["4", "00003", "2026-01-04", "2026-01-01 00:00:04.5", "00:00:03", "-1.97", "-300000000000000000000000000.0001", "-", "0.3", "false", "3", "2026-01-01 00:00:03", "00000000-0000-0000-0000-c0b000000003", "ff03", "Customer 3", "Rio"]),
        "NaN is a missing value"
    );
    assert_eq!(first[6], text(["7", "-", "-", "-", "-", "-", "-", "-", "-", "-", "-", "-", "-", "-", "-", "-"]));
}

#[test]
fn every_compression_and_both_page_versions_read_the_same_rows() {
    let plain = at("plain.parquet", &sample(COUNT, GROUP, Compression::UNCOMPRESSED, WriterVersion::PARQUET_1_0));
    let want = rows(&plain, "$", &NAMES).unwrap();
    assert_eq!(want.len(), COUNT, "over several batches, pages and groups");
    assert!(want.iter().enumerate().all(|(i, r)| r[0].as_deref() == Some(&(i + 1).to_string()) && r[1].is_none() == (i % 7 == 6)));
    assert_eq!(want[4_999][14].as_deref(), Some("Customer 49"));
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut files = vec![fixtures.join("orders-zstd-1.parquet"), fixtures.join("orders-zstd-2.parquet")];
    for (n, version) in [(1, WriterVersion::PARQUET_1_0), (2, WriterVersion::PARQUET_2_0)] {
        for (name, how) in [("plain", Compression::UNCOMPRESSED), ("snappy", Compression::SNAPPY), ("gzip", Compression::GZIP(Default::default())), ("brotli", Compression::BROTLI(Default::default())), ("lz4", Compression::LZ4), ("lz4-raw", Compression::LZ4_RAW)] {
            files.push(at(&format!("{name}-{n}.parquet"), &sample(COUNT, GROUP, how, version)));
        }
    }
    for file in files {
        assert!(rows(&file, "$", &NAMES).unwrap() == want, "{}", file.display());
    }
}

#[test]
fn only_what_is_asked_is_read_and_a_wrong_ask_says_why() {
    let path = at("ask.parquet", &sample(20, 6, Compression::SNAPPY, WriterVersion::PARQUET_2_0));
    assert_eq!(rows(&path, "$", &["customer.address.city", "id"]).unwrap()[1], [Some("São Paulo".to_string()), Some("2".into())]);
    assert_eq!(rows(&path, "$", &[]).unwrap().len(), 20, "rows can be counted without a column");
    assert_eq!(rows(&path, "$", &["ID"]).unwrap_err(), "ask.parquet: it has no column ID");
    assert_eq!(rows(&path, "$", &["tags"]).unwrap_err(), "ask.parquet: tags is a list, which is not a column");
    assert_eq!(rows(&path, "orders", &["id"]).unwrap_err(), "ask.parquet: a Parquet file has one table, $, not orders");
    assert_eq!(tables(Path::new("/nowhere/x.parquet"), FileKind::Parquet).unwrap_err(), "x.parquet: there is no such file");
    assert_eq!(tables(&at("locked.parquet", b"PARE and the rest"), FileKind::Parquet).unwrap_err(), "locked.parquet: it is encrypted");
    let mut stop = 0;
    let ask = FileAsk { path, kind: FileKind::Parquet, table: "$".into(), header: true, columns: vec!["id".into()] };
    let said = read(&ask, &mut |_| {
        stop += 1;
        if stop == 3 { Err("enough".into()) } else { Ok(()) }
    });
    assert_eq!((said.unwrap_err().as_str(), stop), ("ask.parquet: enough", 3));
}

#[test]
fn a_damaged_file_is_an_answer() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/orders-zstd-1.parquet");
    let whole = std::fs::read(&path).unwrap();
    let want = rows(&path, "$", &NAMES).unwrap();
    for (name, cut, says) in [("empty", &whole[..0], "not a"), ("start", &whole[..3], "not a"), ("tail", &whole[100..], "not a"), ("half", &whole[..whole.len() / 2], "a damaged")] {
        let e = tables(&at(&format!("{name}.parquet"), cut), FileKind::Parquet).unwrap_err();
        assert!(e.starts_with(&format!("{name}.parquet: it is {says} Parquet file")), "{e}");
    }
    // One changed byte: refused with the file's name, or read to its end when nothing in the file can tell, as this one has
    // no checksums.
    let mut refused = 0;
    for i in 0..60 {
        let mut hurt = whole.clone();
        hurt[4 + i * (whole.len() - 12) / 60] ^= 0x55;
        match rows(&at("hurt.parquet", &hurt), "$", &NAMES) {
            Err(e) => {
                assert!(e.starts_with("hurt.parquet: "), "{e}");
                refused += 1;
            }
            Ok(got) => assert_eq!(got.len(), want.len()),
        }
    }
    assert!(refused > 0);
}
