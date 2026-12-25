// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The linear types: Code 128, Code 39, EAN-13, EAN-8, UPC-A and ITF.

use super::{BarcodeType, Refusal, Symbol};

/// Code 128's patterns by code value: the widths of three bars and three spaces, the bar first. 106 is the stop.
const CODE128: [&str; 107] = [
    "212222", "222122", "222221", "121223", "121322", "131222", "122213", "122312", "132212", "221213", "221312", "231212", "112232", "122132",
    "122231", "113222", "123122", "123221", "223211", "221132", "221231", "213212", "223112", "312131", "311222", "321122", "321221", "312212",
    "322112", "322211", "212123", "212321", "232121", "111323", "131123", "131321", "112313", "132113", "132311", "211313", "231113", "231311",
    "112133", "112331", "132131", "113123", "113321", "133121", "313121", "211331", "231131", "213113", "213311", "213131", "311123", "311321",
    "331121", "312113", "312311", "332111", "314111", "221411", "431111", "111224", "111422", "121124", "121421", "141122", "141221", "112214",
    "112412", "122114", "122411", "142112", "142211", "241211", "221114", "413111", "241112", "134111", "111242", "121142", "121241", "114212",
    "124112", "124211", "411212", "421112", "421211", "212141", "214121", "412121", "111143", "111341", "131141", "114113", "114311", "411113",
    "411311", "113141", "114131", "311141", "411131", "211412", "211214", "211232", "2331112",
];

/// Code 39's characters and their nine elements, bar first: `1` is a wide one.
const CODE39: [(char, &str); 44] = [
    ('0', "000110100"), ('1', "100100001"), ('2', "001100001"), ('3', "101100000"), ('4', "000110001"), ('5', "100110000"), ('6', "001110000"),
    ('7', "000100101"), ('8', "100100100"), ('9', "001100100"), ('A', "100001001"), ('B', "001001001"), ('C', "101001000"), ('D', "000011001"),
    ('E', "100011000"), ('F', "001011000"), ('G', "000001101"), ('H', "100001100"), ('I', "001001100"), ('J', "000011100"), ('K', "100000011"),
    ('L', "001000011"), ('M', "101000010"), ('N', "000010011"), ('O', "100010010"), ('P', "001010010"), ('Q', "000000111"), ('R', "100000110"),
    ('S', "001000110"), ('T', "000010110"), ('U', "110000001"), ('V', "011000001"), ('W', "111000000"), ('X', "010010001"), ('Y', "110010000"),
    ('Z', "011010000"), ('-', "010000101"), ('.', "110000100"), (' ', "011000100"), ('$', "010101000"), ('/', "010100010"), ('+', "010001010"),
    ('%', "000101010"), ('*', "010010100"),
];

/// The widths of an EAN digit's two spaces and two bars in the left half's odd set.
const EAN: [&str; 10] = ["3211", "2221", "2122", "1411", "1132", "1231", "1114", "1312", "1213", "3112"];
/// Which of an EAN-13's first six digits take the even set, by the digit in front.
const EAN_FIRST: [&str; 10] = ["000000", "001011", "001101", "001110", "010011", "011001", "011100", "010101", "010110", "011010"];
/// ITF's five elements of a digit: `1` is a wide one.
const ITF: [&str; 10] = ["00110", "10001", "01001", "11000", "00101", "10100", "01100", "00011", "10010", "01010"];

/// Modules in a run, drawn from widths that start with a bar and alternate.
#[derive(Default)]
struct Row(Vec<bool>);

impl Row {
    fn widths(&mut self, widths: impl IntoIterator<Item = usize>, dark_first: bool) {
        let mut dark = dark_first;
        for w in widths {
            self.0.extend(std::iter::repeat_n(dark, w));
            dark = !dark;
        }
    }

    fn pattern(&mut self, p: &str, dark_first: bool) {
        self.widths(p.bytes().map(|b| usize::from(b - b'0')), dark_first);
    }
}

pub(super) fn encode(kind: BarcodeType, value: &str) -> Result<Symbol, Refusal> {
    let (rows, quiet, text) = match kind {
        BarcodeType::Code128 => (code128(value)?, 10, value.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()),
        BarcodeType::Code39 => (code39(value)?, 10, value.to_owned()),
        BarcodeType::Ean13 => {
            let v = checked(kind, value, 12)?;
            (ean13(&v), 11, v)
        }
        BarcodeType::UpcA => {
            let v = checked(kind, value, 11)?;
            (ean13(&format!("0{v}")), 11, v)
        }
        BarcodeType::Ean8 => {
            let v = checked(kind, value, 7)?;
            (ean8(&v), 10, v)
        }
        _ => {
            digits(kind, value)?;
            let v = if matches!(value.len(), 13 | 14) { checked(kind, value, 13)? } else { value.to_owned() };
            (itf(&v)?, 10, v)
        }
    };
    let bearer = kind == BarcodeType::Itf && text.len() == 14;
    Ok(Symbol { kind, rows: vec![rows.0], row_height: None, quiet: (quiet, 0), bearer, text: Some(text) })
}

fn digits(kind: BarcodeType, value: &str) -> Result<(), Refusal> {
    match value.chars().find(|c| !c.is_ascii_digit()) {
        Some(c) => Err(Refusal::Character(kind, c)),
        None => Ok(()),
    }
}

/// The GS1 check digit: the digits weigh 3 and 1 in turn from the right.
fn check_digit(v: &str) -> char {
    let sum: u32 = v.bytes().rev().enumerate().map(|(i, b)| u32::from(b - b'0') * if i % 2 == 0 { 3 } else { 1 }).sum();
    char::from(b'0' + ((10 - sum % 10) % 10) as u8)
}

/// `n` digits with their check digit, computed or, when it was given, checked.
fn checked(kind: BarcodeType, value: &str, n: usize) -> Result<String, Refusal> {
    digits(kind, value)?;
    if value.len() != n && value.len() != n + 1 {
        return Err(Refusal::Digits(kind, n, value.len()));
    }
    let expected = check_digit(&value[..n]);
    match value[n..].chars().next() {
        Some(got) if got != expected => Err(Refusal::CheckDigit { expected, got }),
        _ => Ok(format!("{}{expected}", &value[..n])),
    }
}

/// The shortest Code 128 of an ASCII text. Set A has the control characters and the capitals, B the printable ones, and
/// C two digits in one code.
fn code128(value: &str) -> Result<Row, Refusal> {
    let b = value.as_bytes();
    if let Some(c) = value.chars().find(|c| !c.is_ascii()) {
        return Err(Refusal::Character(BarcodeType::Code128, c));
    }
    // What a set writes at `i`: the code and how many characters it takes.
    let code = |set: usize, i: usize| -> Option<(u32, usize)> {
        let c = u32::from(b[i]);
        match set {
            0 if c < 32 => Some((c + 64, 1)),
            0 if c < 96 => Some((c - 32, 1)),
            1 if (32..128).contains(&c) => Some((c - 32, 1)),
            2 if i + 1 < b.len() && b[i].is_ascii_digit() && b[i + 1].is_ascii_digit() => Some((u32::from(b[i] - b'0') * 10 + u32::from(b[i + 1] - b'0'), 2)),
            _ => None,
        }
    };
    // `best[i][set]`: the fewest codes for the rest of the text from `i`, being in `set`, and whether to change set first.
    const FAR: usize = usize::MAX / 2;
    let mut best = vec![[(0usize, 0usize); 3]; b.len() + 1];
    for i in (0..b.len()).rev() {
        let stay: [usize; 3] = std::array::from_fn(|s| code(s, i).map_or(FAR, |(_, n)| 1 + best[i + n][s].0));
        for s in 0..3 {
            best[i][s] = (stay[s], s);
            for (t, cost) in stay.iter().enumerate() {
                if cost + 1 < best[i][s].0 {
                    best[i][s] = (cost + 1, t);
                }
            }
        }
    }
    // Of equal ones the set B, whose text any reader shows as it is.
    let mut set = [1, 2, 0].into_iter().min_by_key(|&s| best[0][s].0).unwrap_or(1);
    let mut codes = vec![103 + set as u32];
    let mut i = 0;
    while i < b.len() {
        let to = best[i][set].1;
        if to != set {
            codes.push([101, 100, 99][to]);
            set = to;
        }
        let (c, n) = code(set, i).ok_or(Refusal::Character(BarcodeType::Code128, char::from(b[i])))?;
        codes.push(c);
        i += n;
    }
    if codes.len() > 80 {
        return Err(Refusal::TooLong(BarcodeType::Code128));
    }
    let sum: u32 = codes[0] + codes.iter().enumerate().map(|(i, c)| i as u32 * c).sum::<u32>();
    codes.extend([sum % 103, 106]);
    let mut row = Row::default();
    codes.iter().for_each(|&c| row.pattern(CODE128[c as usize], true));
    Ok(row)
}

fn code39(value: &str) -> Result<Row, Refusal> {
    if value.len() > 60 {
        return Err(Refusal::TooLong(BarcodeType::Code39));
    }
    let mut row = Row::default();
    for (i, c) in std::iter::once('*').chain(value.chars()).chain(std::iter::once('*')).enumerate() {
        let inside = i > 0 && i <= value.chars().count();
        let (_, p) = CODE39.iter().find(|(k, _)| *k == c && !(inside && c == '*')).ok_or(Refusal::Character(BarcodeType::Code39, c))?;
        if i > 0 {
            row.0.push(false);
        }
        row.widths(p.bytes().map(|b| if b == b'1' { 3 } else { 1 }), true);
    }
    Ok(row)
}

/// A digit of an EAN: in the left half the space comes first, and the even set is the odd one read backwards.
fn ean_digit(row: &mut Row, d: u8, right: bool, even: bool) {
    let p = EAN[usize::from(d - b'0')];
    if even {
        row.pattern(&p.chars().rev().collect::<String>(), false);
    } else {
        row.pattern(p, right);
    }
}

fn ean13(v: &str) -> Row {
    let d = v.as_bytes();
    let sets = EAN_FIRST[usize::from(d[0] - b'0')].as_bytes();
    let mut row = Row::default();
    row.pattern("111", true);
    (1..7).for_each(|i| ean_digit(&mut row, d[i], false, sets[i - 1] == b'1'));
    row.pattern("11111", false);
    (7..13).for_each(|i| ean_digit(&mut row, d[i], true, false));
    row.pattern("111", true);
    row
}

fn ean8(v: &str) -> Row {
    let d = v.as_bytes();
    let mut row = Row::default();
    row.pattern("111", true);
    (0..4).for_each(|i| ean_digit(&mut row, d[i], false, false));
    row.pattern("11111", false);
    (4..8).for_each(|i| ean_digit(&mut row, d[i], true, false));
    row.pattern("111", true);
    row
}

fn itf(v: &str) -> Result<Row, Refusal> {
    if !v.len().is_multiple_of(2) {
        return Err(Refusal::Odd);
    }
    if v.len() > 80 {
        return Err(Refusal::TooLong(BarcodeType::Itf));
    }
    let mut row = Row::default();
    row.pattern("1111", true);
    for pair in v.as_bytes().chunks(2) {
        let (bars, spaces) = (ITF[usize::from(pair[0] - b'0')].bytes(), ITF[usize::from(pair[1] - b'0')].bytes());
        row.widths(bars.zip(spaces).flat_map(|(b, s)| [b, s]).map(|e| if e == b'1' { 3 } else { 1 }), true);
    }
    row.pattern("311", true);
    Ok(row)
}
