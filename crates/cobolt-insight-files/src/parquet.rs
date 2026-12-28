// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Parquet files. A file is one **table**, `$`, and only the columns asked for are read from the disk.
//!
//! A **column** is a field's path, `name` or `address.city`, as in a JSON row. A field that repeats (a list, a map) is not a
//! column.
//!
//! Its types are the file's own, not guessed from its values. A moment in time is written as the file stores it, which is
//! UTC when the file says so; bytes that are not text are written in hexadecimal.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use cobolt_insight::files::{Columns, Sink};
use cobolt_insight::model::ColumnType;
use parquet::basic::{Compression, ConvertedType, LogicalType, TimeUnit, Type as Physical};
use parquet::column::page::{Page, PageMetadata, PageReader};
use parquet::column::reader::{get_column_reader, ColumnReader};
use parquet::data_type::Int96;
use parquet::errors::{ParquetError, Result as Read_};
use parquet::file::properties::ReaderProperties;
use parquet::file::reader::{FileReader, SerializedFileReader};
use parquet::file::serialized_reader::SerializedPageReader;
use parquet::schema::types::{ColumnDescPtr, ColumnDescriptor};

use crate::json::{step, steps};

/// The name of a file's one table.
const TABLE: &str = "$";
/// How many rows are held at a time.
const BATCH: usize = 4096;
/// The most one page may hold once it is unpacked.
const MAX_PAGE_BYTES: u64 = 1024 * 1024 * 1024;

fn open(path: &Path) -> Result<(Arc<File>, SerializedFileReader<File>), String> {
    let mut file = File::open(path).map_err(|e| crate::cannot(&e))?;
    let mut first = [0; 4];
    match file.read_exact(&mut first).map(|()| &first) {
        Ok(b"PAR1") => {}
        Ok(b"PARE") => return Err("it is encrypted".into()),
        _ => return Err("it is not a Parquet file".into()),
    }
    let pages = Arc::new(file.try_clone().map_err(|e| crate::cannot(&e))?);
    Ok((pages, SerializedFileReader::new(file).map_err(|e| format!("it is a damaged Parquet file ({})", why(&e)))?))
}

fn why(e: &ParquetError) -> String {
    e.to_string().trim_start_matches("Parquet error: ").to_string()
}

fn only_table(table: &str) -> Result<(), String> {
    if table.trim().is_empty() || table.trim() == TABLE {
        Ok(())
    } else {
        Err(format!("a Parquet file has one table, {TABLE}, not {table}"))
    }
}

fn name(column: &ColumnDescriptor) -> String {
    column.path().parts().iter().fold(String::new(), |path, part| step(&path, part))
}

pub(crate) fn tables(path: &Path) -> Result<Vec<String>, String> {
    open(path).map(|_| vec![TABLE.into()])
}

/// The columns, each with the type the file gives it.
pub(crate) fn columns(path: &Path, table: &str) -> Result<Vec<(String, ColumnType)>, String> {
    only_table(table)?;
    let (_, file) = open(path)?;
    let schema = file.metadata().file_metadata().schema_descr();
    Ok(schema.columns().iter().filter(|c| c.max_rep_level() == 0).map(|c| (name(c), kind(c))).collect())
}

pub(crate) fn read(path: &Path, table: &str, columns: &Columns, sink: &mut Sink) -> Result<(), String> {
    only_table(table)?;
    let (pages, file) = open(path)?;
    let schema = file.metadata().file_metadata().schema_descr();
    let mut wanted = Vec::with_capacity(columns.len());
    for asked in columns {
        let path = steps(asked)?;
        let at = schema.columns().iter().position(|c| c.path().parts() == path).ok_or_else(|| format!("it has no column {asked}"))?;
        if schema.column(at).max_rep_level() > 0 {
            return Err(format!("{asked} is a list, which is not a column"));
        }
        wanted.push((at, schema.column(at)));
    }
    let failed = |c: &ColumnDescriptor, e: ParquetError| format!("its column {} cannot be read ({})", name(c), why(&e));
    for group in file.metadata().row_groups() {
        let total = usize::try_from(group.num_rows()).map_err(|_| "it is damaged and cannot be read".to_string())?;
        let mut readers = Vec::with_capacity(wanted.len());
        for (at, column) in &wanted {
            let pages = Pages::of(&pages, group.column(*at), total).map_err(|e| failed(column, e))?;
            readers.push((column, get_column_reader(column.clone(), Box::new(pages))));
        }
        let mut done = 0;
        while done < total {
            let count = BATCH.min(total - done);
            let mut batch = Vec::with_capacity(readers.len());
            for (column, reader) in &mut readers {
                batch.push(values(column, reader, count).map_err(|e| failed(column, e))?.into_iter());
            }
            for _ in 0..count {
                sink(batch.iter_mut().map(|v| v.next().flatten()).collect())?;
            }
            done += count;
        }
    }
    Ok(())
}

// ── Pages ────────────────────────────────────────────────────────────────────────────────────────

/// The pages of one column. The crate hands over a page packed with Zstandard as the file has it, and it is unpacked here.
struct Pages {
    inner: SerializedPageReader<File>,
    zstd: bool,
}

impl Pages {
    fn of(file: &Arc<File>, column: &parquet::file::metadata::ColumnChunkMetaData, rows: usize) -> Read_<Pages> {
        let zstd = matches!(column.compression(), Compression::ZSTD(_));
        let as_it_is = if zstd { column.clone().into_builder().set_compression(Compression::UNCOMPRESSED).build()? } else { column.clone() };
        let inner = SerializedPageReader::new_with_properties(file.clone(), &as_it_is, rows, None, Arc::new(ReaderProperties::builder().build()))?;
        Ok(Pages { inner, zstd })
    }

    fn unpacked(&self, page: Page) -> Read_<Page> {
        if !self.zstd {
            return Ok(page);
        }
        Ok(match page {
            Page::DataPage { buf, num_values, encoding, def_level_encoding, rep_level_encoding, statistics } => {
                Page::DataPage { buf: unzstd(&buf, 0)?.into(), num_values, encoding, def_level_encoding, rep_level_encoding, statistics }
            }
            Page::DictionaryPage { buf, num_values, encoding, is_sorted } => Page::DictionaryPage { buf: unzstd(&buf, 0)?.into(), num_values, encoding, is_sorted },
            // The levels of a version 2 page come first, never packed.
            Page::DataPageV2 { buf, num_values, encoding, num_nulls, num_rows, def_levels_byte_len, rep_levels_byte_len, is_compressed: true, statistics } => {
                let buf = unzstd(&buf, def_levels_byte_len as usize + rep_levels_byte_len as usize)?.into();
                Page::DataPageV2 { buf, num_values, encoding, num_nulls, num_rows, def_levels_byte_len, rep_levels_byte_len, is_compressed: true, statistics }
            }
            as_it_is => as_it_is,
        })
    }
}

/// `packed` with everything after its first `plain` bytes unpacked.
fn unzstd(packed: &[u8], plain: usize) -> Read_<Vec<u8>> {
    let bad = |e: String| ParquetError::General(format!("a page is damaged: {e}"));
    let (levels, body) = packed.split_at_checked(plain).ok_or_else(|| bad("it is too short".into()))?;
    let mut out = levels.to_vec();
    // A page whose every value is missing has nothing after its levels.
    if !body.is_empty() {
        let mut unpacker = ruzstd::decoding::StreamingDecoder::new(body).map_err(|e| bad(e.to_string()))?;
        let read = unpacker.by_ref().take(MAX_PAGE_BYTES + 1).read_to_end(&mut out).map_err(|e| bad(e.to_string()))?;
        if read as u64 > MAX_PAGE_BYTES {
            return Err(bad("it is too large".into()));
        }
        // The unpacker reads the page's checksum, when its writer gave one, and leaves the comparing to its caller.
        if unpacker.decoder.get_checksum_from_data().is_some_and(|given| Some(given) != unpacker.decoder.get_calculated_checksum()) {
            return Err(bad("its checksum does not match".into()));
        }
    }
    Ok(out)
}

impl Iterator for Pages {
    type Item = Read_<Page>;
    fn next(&mut self) -> Option<Self::Item> {
        self.get_next_page().transpose()
    }
}

impl PageReader for Pages {
    fn get_next_page(&mut self) -> Read_<Option<Page>> {
        self.inner.get_next_page()?.map(|p| self.unpacked(p)).transpose()
    }
    fn peek_next_page(&mut self) -> Read_<Option<PageMetadata>> {
        self.inner.peek_next_page()
    }
    fn skip_next_page(&mut self) -> Read_<()> {
        self.inner.skip_next_page()
    }
    fn at_record_boundary(&mut self) -> Read_<bool> {
        self.inner.at_record_boundary()
    }
}

// ── Values ───────────────────────────────────────────────────────────────────────────────────────

/// What a stored number or run of bytes stands for. Files older than the logical types say it with a converted type.
#[derive(Clone, Copy, PartialEq)]
enum Means {
    Itself,
    Unsigned,
    Decimal(i32),
    Date,
    Time(i64),
    Moment(i64),
    Half,
    Uuid,
    /// Bytes that are never text.
    Bytes,
}

/// How many of `unit` make a second.
fn a_second(unit: &TimeUnit) -> i64 {
    match unit {
        TimeUnit::MILLIS => 1_000,
        TimeUnit::MICROS => 1_000_000,
        TimeUnit::NANOS => 1_000_000_000,
    }
}

fn means(c: &ColumnDescriptor) -> Means {
    match c.logical_type_ref() {
        Some(LogicalType::Decimal(d)) => return Means::Decimal(d.scale),
        Some(LogicalType::Date) => return Means::Date,
        Some(LogicalType::Time(t)) => return Means::Time(a_second(&t.unit)),
        Some(LogicalType::Timestamp(t)) => return Means::Moment(a_second(&t.unit)),
        Some(LogicalType::Integer(i)) if !i.is_signed => return Means::Unsigned,
        Some(LogicalType::Uuid) => return Means::Uuid,
        Some(LogicalType::Float16) => return Means::Half,
        Some(LogicalType::Bson | LogicalType::Variant(_) | LogicalType::Geometry(_) | LogicalType::Geography(_)) => return Means::Bytes,
        _ => {}
    }
    match c.converted_type() {
        ConvertedType::DECIMAL => Means::Decimal(c.type_scale()),
        ConvertedType::DATE => Means::Date,
        ConvertedType::TIME_MILLIS => Means::Time(1_000),
        ConvertedType::TIME_MICROS => Means::Time(1_000_000),
        ConvertedType::TIMESTAMP_MILLIS => Means::Moment(1_000),
        ConvertedType::TIMESTAMP_MICROS => Means::Moment(1_000_000),
        ConvertedType::UINT_8 | ConvertedType::UINT_16 | ConvertedType::UINT_32 | ConvertedType::UINT_64 => Means::Unsigned,
        ConvertedType::BSON | ConvertedType::INTERVAL => Means::Bytes,
        _ => Means::Itself,
    }
}

fn kind(c: &ColumnDescriptor) -> ColumnType {
    match (means(c), c.physical_type()) {
        (Means::Decimal(0), _) => ColumnType::Integer,
        (Means::Decimal(_) | Means::Half, _) => ColumnType::Decimal,
        (Means::Date | Means::Moment(_), _) | (_, Physical::INT96) => ColumnType::Date,
        (Means::Time(_) | Means::Uuid | Means::Bytes, _) => ColumnType::Text,
        (_, Physical::BOOLEAN) => ColumnType::Boolean,
        (_, Physical::INT32 | Physical::INT64) => ColumnType::Integer,
        (_, Physical::FLOAT | Physical::DOUBLE) => ColumnType::Decimal,
        (_, Physical::BYTE_ARRAY | Physical::FIXED_LEN_BYTE_ARRAY) => ColumnType::Text,
    }
}

/// The next `count` values of a column, a missing one as `None`.
fn values(column: &ColumnDescPtr, reader: &mut ColumnReader, count: usize) -> Read_<Vec<Option<String>>> {
    let how = means(column);
    macro_rules! of {
        ($r:expr, $text:expr) => {{
            let (mut levels, mut found) = (Vec::new(), Vec::new());
            let mut rows = 0;
            while rows < count {
                let (read, _, _) = $r.read_records(count - rows, Some(&mut levels), None, &mut found)?;
                if read == 0 {
                    return Err(ParquetError::General("it ends before its last row".into()));
                }
                rows += read;
            }
            let mut found = found.into_iter();
            let whole = column.max_def_level();
            // A column that is never missing has no levels.
            (0..count).map(|i| if whole == 0 || levels[i] == whole { found.next().and_then($text) } else { None }).collect()
        }};
    }
    Ok(match reader {
        ColumnReader::BoolColumnReader(r) => of!(r, |v: bool| Some(v.to_string())),
        ColumnReader::Int32ColumnReader(r) => of!(r, |v: i32| Some(match how {
            Means::Unsigned => (v as u32).to_string(),
            _ => whole_number(i64::from(v), how),
        })),
        ColumnReader::Int64ColumnReader(r) => of!(r, |v: i64| Some(match how {
            Means::Unsigned => (v as u64).to_string(),
            _ => whole_number(v, how),
        })),
        ColumnReader::Int96ColumnReader(r) => of!(r, |v: Int96| Some(old_moment(&v))),
        ColumnReader::FloatColumnReader(r) => of!(r, |v: f32| real(v.is_finite(), (v + 0.0).to_string())),
        ColumnReader::DoubleColumnReader(r) => of!(r, |v: f64| real(v.is_finite(), (v + 0.0).to_string())),
        ColumnReader::ByteArrayColumnReader(r) => of!(r, |v: parquet::data_type::ByteArray| bytes(v.data(), how)),
        ColumnReader::FixedLenByteArrayColumnReader(r) => of!(r, |v: parquet::data_type::FixedLenByteArray| bytes(v.data(), how)),
    })
}

/// A number that is not one (NaN, infinity) is a missing value.
fn real(finite: bool, text: String) -> Option<String> {
    finite.then_some(text)
}

fn whole_number(v: i64, how: Means) -> String {
    match how {
        Means::Decimal(scale) => with_point(&v.unsigned_abs().to_string(), v < 0, scale),
        Means::Date => date(v),
        Means::Time(second) => time(v, second),
        Means::Moment(second) => moment(v.div_euclid(second * 86_400), v.rem_euclid(second * 86_400), second),
        _ => v.to_string(),
    }
}

/// Whole digits with `scale` of them after the point.
fn with_point(digits: &str, negative: bool, scale: i32) -> String {
    let sign = if negative { "-" } else { "" };
    let scale = scale.max(0) as usize;
    if scale == 0 {
        return format!("{sign}{digits}");
    }
    let digits = format!("{digits:0>width$}", width = scale + 1);
    let (whole, fraction) = digits.split_at(digits.len() - scale);
    format!("{sign}{whole}.{fraction}")
}

/// The day `days` after 1970-01-01, in the Gregorian calendar carried back.
fn date(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let m = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * m + 2) / 5 + 1, if m < 10 { m + 3 } else { m - 9 });
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// A time of day, its fraction of a second only when it has one.
fn time(v: i64, second: i64) -> String {
    let (s, rest) = (v.div_euclid(second), v.rem_euclid(second));
    let clock = format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
    if rest == 0 {
        return clock;
    }
    let width = second.ilog10() as usize;
    format!("{clock}.{}", format!("{rest:0width$}").trim_end_matches('0'))
}

/// A date, with its time unless it is midnight, as a workbook's are.
fn moment(day: i64, of_day: i64, second: i64) -> String {
    if of_day == 0 {
        date(day)
    } else {
        format!("{} {}", date(day), time(of_day, second))
    }
}

/// The 12 bytes older programs write a moment in: nanoseconds of the day, and the Julian day.
fn old_moment(v: &Int96) -> String {
    let d = v.data();
    let nanos = (u64::from(d[1]) << 32 | u64::from(d[0])) as i64;
    let day = i64::from(d[2]) - 2_440_588 + nanos.div_euclid(86_400_000_000_000);
    moment(day, nanos.rem_euclid(86_400_000_000_000), 1_000_000_000)
}

fn bytes(b: &[u8], how: Means) -> Option<String> {
    Some(match how {
        Means::Decimal(scale) => {
            let (digits, negative) = big(b);
            with_point(&digits, negative, scale)
        }
        Means::Half => {
            let v = half(u16::from_le_bytes([*b.first()?, *b.get(1)?]));
            return real(v.is_finite(), (v + 0.0).to_string());
        }
        Means::Uuid if b.len() == 16 => {
            let h = hex(b);
            format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
        }
        Means::Bytes | Means::Uuid => hex(b),
        _ => std::str::from_utf8(b).map_or_else(|_| hex(b), String::from),
    })
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// A signed whole number of any length, its highest byte first: its digits, and whether it is negative.
fn big(b: &[u8]) -> (String, bool) {
    let negative = b.first().is_some_and(|b| b & 0x80 != 0);
    let mut left: Vec<u8> = b.to_vec();
    if negative {
        let mut carry = true;
        for b in left.iter_mut().rev() {
            (*b, carry) = (!*b).overflowing_add(u8::from(carry));
        }
    }
    let mut groups = Vec::new();
    while left.iter().any(|b| *b != 0) {
        let mut rest = 0u32;
        for b in &mut left {
            let n = rest << 8 | u32::from(*b);
            (*b, rest) = ((n / 100) as u8, n % 100);
        }
        groups.push(rest);
    }
    let digits: String = groups.iter().rev().map(|g| format!("{g:02}")).collect();
    let digits = digits.trim_start_matches('0');
    (if digits.is_empty() { "0" } else { digits }.to_string(), negative)
}

/// A number of 16 bits.
fn half(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let (exponent, fraction) = (i32::from(bits >> 10 & 0x1f), f32::from(bits & 0x3ff));
    sign * match exponent {
        0 => fraction * 2f32.powi(-24),
        31 if fraction == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        _ => (1.0 + fraction / 1024.0) * 2f32.powi(exponent - 15),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_a_time_and_a_moment_are_written_as_a_workbooks() {
        for (days, text) in [(0, "1970-01-01"), (-1, "1969-12-31"), (20_457, "2026-01-04"), (11_016, "2000-02-29"), (-719_162, "0001-01-01")] {
            assert_eq!(date(days), text);
        }
        assert_eq!(time(3_661_000, 1_000), "01:01:01");
        assert_eq!(time(3_661_050, 1_000), "01:01:01.05");
        assert_eq!(whole_number(-1, Means::Moment(1_000)), "1969-12-31 23:59:59.999");
        assert_eq!(whole_number(86_400_000_000, Means::Moment(1_000_000)), "1970-01-02");
    }

    #[test]
    fn a_decimal_keeps_every_digit_at_any_length() {
        assert_eq!(with_point("5", true, 2), "-0.05");
        assert_eq!(with_point("123450", false, 2), "1234.50");
        for v in [0i128, 1, -1, 99, 100, -256, i128::MAX, i128::MIN] {
            assert_eq!(big(&v.to_be_bytes()), (v.unsigned_abs().to_string(), v < 0), "{v}");
        }
        assert_eq!(big(&[0xff, 0x38]), ("200".into(), true));
        assert_eq!(big(&[]), ("0".into(), false));
    }

    #[test]
    fn a_number_of_16_bits_reads() {
        for (bits, v) in [(0x3c00, 1.0), (0xc100, -2.5), (0x0001, 5.960_464_5e-8), (0x7bff, 65504.0)] {
            assert_eq!(half(bits), v);
        }
        assert!(!half(0x7c00).is_finite() && half(0x7e00).is_nan());
    }

    /// A page is unpacked after the levels it starts with, and a page whose checksum does not match is refused.
    #[test]
    fn a_packed_page_is_checked_against_its_checksum() {
        let body = b"Rio, S\xc3\xa3o Paulo, Rio, Bel\xc3\xa9m, Rio, Rio".repeat(50);
        let mut page = b"LV".to_vec();
        page.extend(ruzstd::encoding::compress_to_vec(body.as_slice(), ruzstd::encoding::CompressionLevel::Fastest));
        assert_eq!(unzstd(&page, 2).unwrap(), [b"LV".as_slice(), &body].concat());
        assert_eq!(unzstd(b"LV", 2).unwrap(), b"LV");
        *page.last_mut().unwrap() ^= 1;
        assert!(unzstd(&page, 2).unwrap_err().to_string().contains("its checksum does not match"));
        assert!(unzstd(b"L", 2).is_err());
    }
}
