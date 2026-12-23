// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! PIC-aware display formatting and validation for grid browser cells (AC7/AC8).

use cobolt_ast::storage::{binary_len, packed_len, ItemStorage, StorageKind, StoredNumber};

use crate::model::{FieldUsage, IndexedField};

/// Parsed subset of COBOL PIC clauses used in `.cidx` definitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PicCategory {
    Alphanumeric,
    Alphabetic,
    Numeric,
    /// Single-byte `PIC 9` / `PIC 9(1)` used as an indicator.
    Indicator,
    /// `PIC N(n)` (spec 077): n UTF-16 code units, 2·n bytes, big-endian.
    National,
    /// `PIC U(n)` (spec 077): n characters in UTF-8, 4·n bytes, padded with
    /// spaces.
    Utf8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedPic {
    pub category: PicCategory,
    pub width: usize,
    pub signed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldEncodeError {
    InvalidCharacters,
    NumericOverflow,
    InvalidIndicator,
    WrongLength,
    Empty,
}

impl FieldEncodeError {
    pub fn as_str(self) -> &'static str {
        match self {
            FieldEncodeError::InvalidCharacters => "invalid characters for PIC",
            FieldEncodeError::NumericOverflow => "value too large for PIC",
            FieldEncodeError::InvalidIndicator => "indicator must be 0 or 1",
            FieldEncodeError::WrongLength => "value length exceeds PIC",
            FieldEncodeError::Empty => "value required",
        }
    }
}

/// Parse common PIC templates from `.cidx` (`X(20)`, `9(5)`, `9`, `A(10)`, `S9(4)`…).
pub fn parse_pic(pic: &str) -> ParsedPic {
    // Strip any custom-entry marker (zero-width) before parsing for display/encoding.
    let upper = pic
        .trim_start_matches('\u{200B}')
        .trim()
        .to_ascii_uppercase();
    let signed = upper.starts_with('S');
    let body = if signed { &upper[1..] } else { &upper[..] };

    // Compute total width by parsing body
    let mut width = 0;
    let mut category = PicCategory::Alphanumeric;

    let chars: Vec<char> = body.chars().collect();
    let mut i = 0;
    let mut has_numeric = false;
    let mut has_alphabetic = false;
    let mut has_alphanumeric = false;
    let mut has_national = false;
    let mut has_utf8 = false;

    while i < chars.len() {
        let c = chars[i];
        match c {
            '9' => {
                has_numeric = true;
                let (count, next_i) = parse_count(&chars, i + 1);
                width += count;
                i = next_i;
            }
            'X' => {
                has_alphanumeric = true;
                let (count, next_i) = parse_count(&chars, i + 1);
                width += count;
                i = next_i;
            }
            'A' => {
                has_alphabetic = true;
                let (count, next_i) = parse_count(&chars, i + 1);
                width += count;
                i = next_i;
            }
            // A national position is two bytes, a UTF-8 one four (spec 077).
            'N' => {
                has_national = true;
                let (count, next_i) = parse_count(&chars, i + 1);
                width += 2 * count;
                i = next_i;
            }
            'U' => {
                has_utf8 = true;
                let (count, next_i) = parse_count(&chars, i + 1);
                width += 4 * count;
                i = next_i;
            }
            'V' => {
                // V is implicit decimal point, it consumes 0 bytes of disk space
                i += 1;
            }
            '.' | ',' | '$' | '+' | '-' | 'Z' | 'C' | 'D' | 'R' => {
                // editing/insertion characters
                width += 1;
                i += 1;
            }
            _ => {
                // fallback: count it as 1 character
                width += 1;
                i += 1;
            }
        }
    }

    // Determine category
    if has_national {
        category = PicCategory::National;
    } else if has_utf8 {
        category = PicCategory::Utf8;
    } else if has_alphanumeric {
        category = PicCategory::Alphanumeric;
    } else if has_alphabetic {
        category = PicCategory::Alphabetic;
    } else if has_numeric {
        if width == 1 {
            category = PicCategory::Indicator;
        } else {
            category = PicCategory::Numeric;
        }
    }

    ParsedPic {
        category,
        width,
        signed,
    }
}

fn parse_count(chars: &[char], mut i: usize) -> (usize, usize) {
    if i < chars.len() && chars[i] == '(' {
        i += 1;
        let start = i;
        while i < chars.len() && chars[i] != ')' {
            i += 1;
        }
        let end = i;
        if i < chars.len() && chars[i] == ')' {
            i += 1;
        }
        let inner_str: String = chars[start..end].iter().collect();
        if let Ok(count) = inner_str.trim().parse::<usize>() {
            return (count, i);
        }
    }
    (1, i)
}

/// The bytes a computational field takes, by its USAGE and the digits of its PICTURE. `None` for a
/// `USAGE DISPLAY` field, a group, and a field whose PICTURE is no number: those take one character per
/// position.
pub fn storage_length(field: &IndexedField) -> Option<u32> {
    field_storage(field).map(|s| s.len as u32)
}

/// How a computational field is stored (see [`storage_length`]).
fn field_storage(field: &IndexedField) -> Option<ItemStorage> {
    if !field.is_leaf() {
        return None;
    }
    let (kind, digits, len) = match field.usage {
        FieldUsage::Display => return None,
        FieldUsage::Comp1 => (StorageKind::Float32, 0, 4),
        FieldUsage::Comp2 => (StorageKind::Float64, 0, 8),
        FieldUsage::Index | FieldUsage::Pointer => (StorageKind::LittleBinary, 9, 4),
        usage => {
            let digits = stored_digits(&field.pic)?;
            match usage {
                FieldUsage::Comp3 | FieldUsage::PackedDecimal => (StorageKind::Packed, digits, packed_len(digits)),
                FieldUsage::Comp5 => (StorageKind::LittleBinary, digits, binary_len(digits)),
                _ => (StorageKind::Binary, digits, binary_len(digits)),
            }
        }
    };
    let float = matches!(kind, StorageKind::Float32 | StorageKind::Float64);
    Some(ItemStorage { kind, digits, signed: float || parse_pic(&field.pic).signed, len })
}

/// The digit positions of a numeric PICTURE (a `P` holds none), or `None` for any other PICTURE.
fn stored_digits(pic: &str) -> Option<u32> {
    let upper = pic.trim_start_matches('\u{200B}').trim().to_ascii_uppercase();
    let chars: Vec<char> = upper.chars().collect();
    let (mut digits, mut i) = (0, 0);
    while i < chars.len() {
        match chars[i] {
            '9' => {
                let (count, next) = parse_count(&chars, i + 1);
                digits += count as u32;
                i = next;
            }
            'P' => i = parse_count(&chars, i + 1).1,
            'S' | 'V' => i += 1,
            _ => return None,
        }
    }
    (digits > 0).then_some(digits)
}

/// Format a field's bytes for a grid cell (AC7): a computational field shows its value.
pub fn format_field_display(field: &IndexedField, bytes: &[u8]) -> String {
    if let Some(storage) = field_storage(field) {
        return format_stored_number(storage, bytes);
    }
    let pic = parse_pic(&field.pic);
    let slice = fit_slice(
        bytes,
        field.length.map(|l| l as usize).unwrap_or(bytes.len()),
    );
    match pic.category {
        PicCategory::Alphanumeric | PicCategory::Alphabetic => {
            String::from_utf8_lossy(slice).trim_end().to_string()
        }
        PicCategory::Numeric => format_numeric_display(slice, pic.width, pic.signed),
        PicCategory::Indicator => format_indicator_display(slice),
        PicCategory::National => {
            let units = slice.chunks(2).map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)]));
            let text: String = char::decode_utf16(units).map(|r| r.unwrap_or('\u{FFFD}')).collect();
            text.trim_end().to_string()
        }
        PicCategory::Utf8 => String::from_utf8_lossy(slice).trim_end().to_string(),
    }
}

/// Encode user input into the field's bytes; returns exactly `len` bytes (AC8 validation).
pub fn encode_field_display(
    field: &IndexedField,
    input: &str,
    len: usize,
) -> Result<Vec<u8>, FieldEncodeError> {
    if let Some(storage) = field_storage(field) {
        return encode_stored_number(storage, input, len);
    }
    let pic = parse_pic(&field.pic);
    let mut out = vec![b' '; len];
    match pic.category {
        PicCategory::Alphanumeric => encode_alphanumeric(input, len, &mut out)?,
        PicCategory::Alphabetic => encode_alphabetic(input, len, &mut out)?,
        PicCategory::Numeric => encode_numeric(input, len, pic.width, pic.signed, &mut out)?,
        PicCategory::Indicator => encode_indicator(input, len, &mut out)?,
        PicCategory::National => encode_national(input, len, &mut out),
        PicCategory::Utf8 => encode_utf8(input, len, &mut out),
    }
    Ok(out)
}

/// A national field's bytes: UTF-16 big-endian, cut on a whole character and
/// padded with national spaces (X'0020').
fn encode_national(input: &str, len: usize, out: &mut [u8]) {
    let mut bytes: Vec<u8> = Vec::with_capacity(len);
    for c in input.chars() {
        let mut buf = [0u16; 2];
        let units = c.encode_utf16(&mut buf);
        if bytes.len() + 2 * units.len() > len {
            break;
        }
        for u in units.iter() {
            bytes.extend_from_slice(&u.to_be_bytes());
        }
    }
    while bytes.len() + 2 <= len {
        bytes.extend_from_slice(&[0x00, 0x20]);
    }
    out[..bytes.len()].copy_from_slice(&bytes);
}

/// A UTF-8 field's bytes: whole characters, padded with spaces.
fn encode_utf8(input: &str, len: usize, out: &mut [u8]) {
    let mut used = 0usize;
    for c in input.chars() {
        let n = c.len_utf8();
        if used + n > len {
            break;
        }
        c.encode_utf8(&mut out[used..used + n]);
        used += n;
    }
}

/// Encode from a checkbox widget (`true` → `1`, `false` → `0`).
pub fn encode_indicator_bool(checked: bool, len: usize) -> Vec<u8> {
    let mut out = vec![b' '; len];
    let ch = if checked { b'1' } else { b'0' };
    out[len.saturating_sub(1)] = ch;
    out
}

/// Parse indicator / checkbox bytes to bool.
pub fn indicator_bool(bytes: &[u8]) -> bool {
    bytes.iter().any(|&b| b == b'1')
}

fn fit_slice<'a>(bytes: &'a [u8], len: usize) -> &'a [u8] {
    &bytes[..bytes.len().min(len)]
}

fn format_numeric_display(slice: &[u8], width: usize, signed: bool) -> String {
    let s = String::from_utf8_lossy(slice);
    let trimmed = s.trim_end();
    if trimmed.is_empty() {
        return String::new();
    }
    if signed && trimmed.starts_with('-') {
        let digits: String = trimmed[1..]
            .chars()
            .filter(|c| c.is_ascii_digit())
            .collect();
        if digits.is_empty() {
            return String::new();
        }
        return format!("-{digits}");
    }
    let digits: String = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return String::new();
    }
    // Trim leading zeros for readability while preserving at least one digit.
    let mut d = digits.trim_start_matches('0').to_string();
    if d.is_empty() {
        d = "0".into();
    }
    if d.len() > width {
        d = digits;
    }
    d
}

fn format_indicator_display(slice: &[u8]) -> String {
    if indicator_bool(slice) {
        "1".into()
    } else {
        "0".into()
    }
}

/// A computational field's value: its digits with the point dropped, as a `DISPLAY` number is shown, or
/// a floating-point number as it is. Bytes that are no value of the field show nothing.
fn format_stored_number(storage: ItemStorage, bytes: &[u8]) -> String {
    if bytes.len() < storage.len || !storage.is_numeric(bytes) {
        return String::new();
    }
    match storage.decode(bytes) {
        StoredNumber::Units(n) => n.to_string(),
        StoredNumber::Float(f) => f.to_string(),
    }
}

/// The bytes of the number typed for a computational field.
fn encode_stored_number(storage: ItemStorage, input: &str, len: usize) -> Result<Vec<u8>, FieldEncodeError> {
    if len != storage.len {
        return Err(FieldEncodeError::WrongLength);
    }
    let text = input.trim();
    if text.is_empty() {
        return Err(FieldEncodeError::Empty);
    }
    if storage.is_float() {
        let f: f64 = text.parse().map_err(|_| FieldEncodeError::InvalidCharacters)?;
        return Ok(storage.encode(StoredNumber::Float(f)));
    }
    // As `encode_numeric` reads a DISPLAY number: its digits, and a sign the field can carry.
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return Err(FieldEncodeError::InvalidCharacters);
    }
    if digits.trim_start_matches('0').len() > storage.digits as usize {
        return Err(FieldEncodeError::NumericOverflow);
    }
    let n: i128 = digits.parse().map_err(|_| FieldEncodeError::NumericOverflow)?;
    Ok(storage.encode(StoredNumber::Units(if storage.signed && text.starts_with('-') { -n } else { n })))
}

fn encode_alphanumeric(input: &str, len: usize, out: &mut [u8]) -> Result<(), FieldEncodeError> {
    if input.as_bytes().len() > len {
        return Err(FieldEncodeError::WrongLength);
    }
    out.fill(b' ');
    out[..input.len()].copy_from_slice(input.as_bytes());
    Ok(())
}

fn encode_alphabetic(input: &str, len: usize, out: &mut [u8]) -> Result<(), FieldEncodeError> {
    if !input.chars().all(|c| c.is_ascii_alphabetic() || c == ' ') {
        return Err(FieldEncodeError::InvalidCharacters);
    }
    encode_alphanumeric(input, len, out)
}

fn encode_numeric(
    input: &str,
    len: usize,
    width: usize,
    signed: bool,
    out: &mut [u8],
) -> Result<(), FieldEncodeError> {
    let t = input.trim();
    if t.is_empty() {
        return Err(FieldEncodeError::Empty);
    }
    let (neg, digits): (bool, String) = if signed && t.starts_with('-') {
        (
            true,
            t[1..].chars().filter(|c| c.is_ascii_digit()).collect(),
        )
    } else {
        (false, t.chars().filter(|c| c.is_ascii_digit()).collect())
    };
    if digits.is_empty() {
        return Err(FieldEncodeError::InvalidCharacters);
    }
    if digits.len() > width {
        return Err(FieldEncodeError::NumericOverflow);
    }
    let padded = format!("{digits:0>width$}");
    let encoded = if neg { format!("-{padded}") } else { padded };
    if encoded.len() > len {
        return Err(FieldEncodeError::WrongLength);
    }
    out.fill(b' ');
    let start = len.saturating_sub(encoded.len());
    out[start..start + encoded.len()].copy_from_slice(encoded.as_bytes());
    Ok(())
}

fn encode_indicator(input: &str, len: usize, out: &mut [u8]) -> Result<(), FieldEncodeError> {
    let t = input.trim();
    let checked = match t {
        "1" | "Y" | "y" | "YES" | "yes" | "TRUE" | "true" => true,
        "0" | "N" | "n" | "NO" | "no" | "FALSE" | "false" | "" => false,
        _ => return Err(FieldEncodeError::InvalidIndicator),
    };
    let encoded = encode_indicator_bool(checked, len);
    out.copy_from_slice(&encoded);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::FieldUsage;

    fn field(pic: &str, len: u32) -> IndexedField {
        IndexedField {
            level: 5,
            name: "F".into(),
            pic: pic.into(),
            usage: FieldUsage::Display,
            offset: Some(0),
            length: Some(len),
            comment: String::new(),
            grid_control: None,
            occurs: None,
            redefines: None,
            synchronized: false,
            children: Vec::new(),
        }
    }

    #[test]
    fn format_numeric_alpha_indicator() {
        let n = field("9(5)", 5);
        assert_eq!(format_field_display(&n, b"00123"), "123");
        let x = field("X(20)", 20);
        assert_eq!(format_field_display(&x, b"HELLO               "), "HELLO");
        let ind = field("9", 1);
        assert_eq!(format_field_display(&ind, b"1"), "1");
        assert_eq!(format_field_display(&ind, b"0"), "0");
    }

    #[test]
    fn encode_rejects_bad_numeric_and_indicator() {
        let n = field("9(5)", 5);
        assert!(encode_field_display(&n, "abcde", 5).is_err());
        assert!(encode_field_display(&n, "123456", 5).is_err());
        assert!(encode_field_display(&n, "123", 5).is_ok());
        let ind = field("9", 1);
        assert!(encode_field_display(&ind, "2", 1).is_err());
        let enc = encode_indicator_bool(true, 1);
        assert_eq!(enc, vec![b'1']);
    }

    /// Spec 077 T19: `PIC N` and `PIC U` in a `.cidx` definition take their
    /// storage widths, and a grid cell shows and edits characters.
    #[test]
    fn national_and_utf8_fields() {
        let n = parse_pic("N(20)");
        assert_eq!((n.category, n.width), (PicCategory::National, 40));
        let u = parse_pic("U(5)");
        assert_eq!((u.category, u.width), (PicCategory::Utf8, 20));

        let fname = field("N(4)", 8);
        let bytes = encode_field_display(&fname, "Ação ok", 8).unwrap();
        assert_eq!(bytes, vec![0x00, 0x41, 0x00, 0xE7, 0x00, 0xE3, 0x00, 0x6F]);
        assert_eq!(format_field_display(&fname, &bytes), "Ação");
        let short = encode_field_display(&fname, "Ab", 8).unwrap();
        assert_eq!(short, vec![0x00, 0x41, 0x00, 0x62, 0x00, 0x20, 0x00, 0x20]);

        let fu = field("U(2)", 8);
        let bytes = encode_field_display(&fu, "日本語", 8).unwrap();
        assert_eq!(&bytes[..6], "日本".as_bytes());
        assert_eq!(&bytes[6..], b"  ");
        assert_eq!(format_field_display(&fu, &bytes), "日本");
    }

    #[test]
    fn a_computational_field_takes_the_bytes_of_its_usage() {
        let len = |pic: &str, usage| storage_length(&IndexedField { usage, ..field(pic, 99) });
        for (pic, usage, want) in [
            ("S9(7)V99", FieldUsage::Comp3, Some(5)),
            ("9(4)", FieldUsage::PackedDecimal, Some(3)),
            ("9(4)", FieldUsage::Comp, Some(2)),
            ("S9(5)", FieldUsage::Binary, Some(4)),
            ("9(10)", FieldUsage::Comp5, Some(8)),
            ("9(19)", FieldUsage::Comp4, Some(16)),
            ("\u{200B}9(3)PP", FieldUsage::Comp, Some(2)),
            ("", FieldUsage::Comp1, Some(4)),
            ("", FieldUsage::Comp2, Some(8)),
            ("", FieldUsage::Index, Some(4)),
            ("9(9)", FieldUsage::Display, None),
            ("X(9)", FieldUsage::Comp, None),
        ] {
            assert_eq!(len(pic, usage), want, "{pic} {usage:?}");
        }
    }

    #[test]
    fn a_computational_field_shows_its_value_and_takes_one() {
        for (pic, usage, typed, shown) in [
            ("S9(5)V99", FieldUsage::Comp3, "-12.50", "-1250"),
            ("9(4)", FieldUsage::Comp, "0021", "21"),
            ("S9(9)", FieldUsage::Comp5, "-7", "-7"),
            ("9(18)", FieldUsage::Binary, "123456789012345678", "123456789012345678"),
            ("9(3)", FieldUsage::PackedDecimal, "-5", "5"),
            ("9", FieldUsage::Comp, "8", "8"),
            ("", FieldUsage::Comp1, "0.1", "0.1"),
            ("", FieldUsage::Comp2, "-2.75", "-2.75"),
        ] {
            let f = IndexedField { usage, ..field(pic, 0) };
            let len = storage_length(&f).unwrap() as usize;
            let bytes = encode_field_display(&f, typed, len).unwrap();
            assert_eq!(bytes.len(), len);
            assert_eq!(format_field_display(&f, &bytes), shown, "{pic} {usage:?}");
        }
        let packed = IndexedField { usage: FieldUsage::Comp3, ..field("9(3)", 2) };
        assert_eq!(encode_field_display(&packed, "1234", 2), Err(FieldEncodeError::NumericOverflow));
        assert_eq!(encode_field_display(&packed, "abc", 2), Err(FieldEncodeError::InvalidCharacters));
        assert_eq!(encode_field_display(&packed, " ", 2), Err(FieldEncodeError::Empty));
        assert_eq!(format_field_display(&packed, b"  "), "", "spaces are no packed number");
    }
}
