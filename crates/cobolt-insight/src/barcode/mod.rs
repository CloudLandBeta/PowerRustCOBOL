// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The barcodes a paper page prints (spec 117 §12.3.1; R20, plan D12).
//!
//! [`encode`] turns a value into a [`Symbol`]: rows of dark and light modules, which the preview, the PDF and the
//! printout draw alike, as rectangles. A value that the type cannot carry is refused with its reason, so a sheet
//! never carries a barcode that reads as something else. [`Symbol::fit`] places the symbol in an element's frame,
//! its quiet zone included.
//!
//! The QR code comes from the `qrcode` crate. The others are written here, from their standards.

mod datamatrix;
mod linear;
mod pdf417;
mod pdf417_patterns;

use serde::{Deserialize, Serialize};
use std::fmt;

/// The types of §12.3.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BarcodeType {
    #[default]
    Code128,
    Code39,
    Ean13,
    Ean8,
    UpcA,
    Itf,
    Qr,
    DataMatrix,
    Pdf417,
}

impl BarcodeType {
    pub const ALL: [BarcodeType; 9] = [
        BarcodeType::Code128,
        BarcodeType::Code39,
        BarcodeType::Ean13,
        BarcodeType::Ean8,
        BarcodeType::UpcA,
        BarcodeType::Itf,
        BarcodeType::Qr,
        BarcodeType::DataMatrix,
        BarcodeType::Pdf417,
    ];

    /// The standard's name, the same in every language.
    pub fn label(self) -> &'static str {
        match self {
            BarcodeType::Code128 => "Code 128",
            BarcodeType::Code39 => "Code 39",
            BarcodeType::Ean13 => "EAN-13",
            BarcodeType::Ean8 => "EAN-8",
            BarcodeType::UpcA => "UPC-A",
            BarcodeType::Itf => "ITF",
            BarcodeType::Qr => "QR code",
            BarcodeType::DataMatrix => "Data Matrix",
            BarcodeType::Pdf417 => "PDF417",
        }
    }

    pub fn is_linear(self) -> bool {
        !matches!(self, BarcodeType::Qr | BarcodeType::DataMatrix | BarcodeType::Pdf417)
    }

    /// The narrowest module a common scanner reads, in px of 1/96 inch: 0.19 mm for the free-width linear types and
    /// PDF417, 0.264 mm (80 % of the nominal size) for the retail ones, and 0.25 mm for the matrix types.
    pub fn min_module(self) -> f64 {
        match self {
            BarcodeType::Code128 | BarcodeType::Code39 | BarcodeType::Itf | BarcodeType::Pdf417 => 0.72,
            BarcodeType::Ean13 | BarcodeType::Ean8 | BarcodeType::UpcA => 1.0,
            BarcodeType::Qr | BarcodeType::DataMatrix => 0.95,
        }
    }
}

/// The QR code's error correction: how much of the symbol may be lost (7, 15, 25 or 30 %).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum QrLevel {
    L,
    #[default]
    M,
    Q,
    H,
}

/// The settings of a type that has any.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Options {
    pub qr: QrLevel,
    /// PDF417's error-correction level, 0 to 8; unset is chosen by the length.
    pub pdf417: Option<u8>,
}

/// Why a value has no barcode of its type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Empty,
    /// The type has no code for this character.
    Character(BarcodeType, char),
    /// The type takes a fixed count of digits: the two it accepts (without and with the check digit), and what came.
    Digits(BarcodeType, usize, usize),
    /// The last digit is not the check digit of the others.
    CheckDigit { expected: char, got: char },
    /// ITF writes its digits in pairs.
    Odd,
    /// Longer than the type's largest symbol.
    TooLong(BarcodeType),
    /// PDF417 has no such error-correction level.
    Level(u8),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Empty => write!(f, "The barcode has no value."),
            Refusal::Character(t, c) => write!(f, "{} cannot carry the character {c:?}.", t.label()),
            Refusal::Digits(t, need, got) => write!(f, "{} takes {need} digits, or {} with the check digit; the value has {got}.", t.label(), need + 1),
            Refusal::CheckDigit { expected, got } => write!(f, "The check digit is {got}, and the other digits give {expected}."),
            Refusal::Odd => write!(f, "ITF takes an even number of digits."),
            Refusal::TooLong(t) => write!(f, "The value is too long for {}.", t.label()),
            Refusal::Level(n) => write!(f, "PDF417 has error-correction levels 0 to 8, not {n}."),
        }
    }
}

/// A barcode as modules, `true` for a dark one, without its quiet zone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    pub kind: BarcodeType,
    /// Every row has the same length. A linear barcode has one row.
    pub rows: Vec<Vec<bool>>,
    /// How many modules high a row is; `None` for a linear barcode, whose bars are as high as the frame lets them.
    pub row_height: Option<usize>,
    /// The empty margin the standard asks for, in modules: left and right, and top and bottom.
    pub quiet: (usize, usize),
    /// ITF-14's frame of bearer bars.
    pub bearer: bool,
    /// What a linear barcode shows under its bars: the value with its check digit.
    pub text: Option<String>,
}

/// A dark rectangle, in px from the frame's top left corner.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Bar {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// A symbol placed in a frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    /// The width of a module, in px.
    pub module: f64,
    pub bars: Vec<Bar>,
    /// The text's place, when it has one: the middle of its line and its top.
    pub text: Option<(f64, f64)>,
}

/// The barcode of `value`.
pub fn encode(kind: BarcodeType, value: &str, options: Options) -> Result<Symbol, Refusal> {
    if value.is_empty() {
        return Err(Refusal::Empty);
    }
    let matrix = |rows, row_height, quiet| Symbol { kind, rows, row_height: Some(row_height), quiet: (quiet, quiet), bearer: false, text: None };
    match kind {
        BarcodeType::Qr => qr(value, options.qr).map(|r| matrix(r, 1, 4)),
        BarcodeType::DataMatrix => datamatrix::encode(value).map(|r| matrix(r, 1, 1)),
        BarcodeType::Pdf417 => pdf417::encode(value, options.pdf417).map(|r| matrix(r, pdf417::ROW_HEIGHT, 2)),
        _ => linear::encode(kind, value),
    }
}

impl Symbol {
    /// The modules a frame must hold across: the symbol, its quiet zone and its bearer bars.
    pub fn width(&self) -> usize {
        self.rows[0].len() + 2 * self.quiet.0 + if self.bearer { 2 * BEARER } else { 0 }
    }

    /// The symbol in a frame of `w` × `h` px, with `text` px kept at the bottom for the readable text of a linear
    /// barcode (0 for none). `None` when the modules would be narrower than a scanner reads.
    pub fn fit(&self, w: f64, h: f64, text: f64) -> Option<Placed> {
        let across = self.width() as f64;
        let text = if self.text.is_some() { text } else { 0.0 };
        let bearer = if self.bearer { BEARER as f64 } else { 0.0 };
        let (module, row_h, rows_h) = match self.row_height {
            None => (w / across, 0.0, 0.0),
            Some(n) => {
                let down = (self.rows.len() * n + 2 * self.quiet.1) as f64;
                let m = (w / across).min(h / down);
                (m, m * n as f64, m * (self.rows.len() * n) as f64)
            }
        };
        // A bar shorter than 5 mm is hard to aim at.
        let bar_h = h - text - 2.0 * bearer * module;
        if module < self.kind.min_module() || (self.row_height.is_none() && bar_h < 18.0) {
            return None;
        }
        let (row_h, rows_h) = if self.row_height.is_none() { (bar_h, bar_h) } else { (row_h, rows_h) };
        let used = self.rows[0].len() as f64 * module;
        let (x0, y0) = ((w - used) / 2.0, (h - text - rows_h) / 2.0);
        let mut bars = Vec::new();
        if self.bearer {
            let (t, left, right) = (bearer * module, x0 - (self.quiet.0 + BEARER) as f64 * module, across * module);
            bars.push(Bar { x: left, y: 0.0, w: right, h: t });
            bars.push(Bar { x: left, y: h - text - t, w: right, h: t });
            bars.push(Bar { x: left, y: t, w: t, h: bar_h });
            bars.push(Bar { x: left + right - t, y: t, w: t, h: bar_h });
        }
        for (r, row) in self.rows.iter().enumerate() {
            let mut c = 0;
            while c < row.len() {
                let end = (c..row.len()).find(|&i| row[i] != row[c]).unwrap_or(row.len());
                if row[c] {
                    bars.push(Bar { x: x0 + c as f64 * module, y: y0 + r as f64 * row_h, w: (end - c) as f64 * module, h: row_h });
                }
                c = end;
            }
        }
        Some(Placed { module, bars, text: (text > 0.0).then_some((w / 2.0, h - text)) })
    }
}

/// The width of a bearer bar, in modules.
const BEARER: usize = 2;

/// Whether a scanner tells `dark` modules from a `light` background: it lights them in red, so what counts is how much
/// red each gives back. The light must give back 40 % more of the light than the dark (grade C of ISO/IEC 15416).
pub fn scans(dark: crate::contrast::Rgb, light: crate::contrast::Rgb) -> bool {
    let red = |c: crate::contrast::Rgb| {
        let v = f64::from(c[0]) / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    red(light) - red(dark) >= 0.4
}

/// The smallest QR code that holds the value. Text beyond ASCII is marked as UTF-8 (ECI 26) and written as bytes: the
/// crate's own choice of segments may take a pair of UTF-8 bytes for a Shift JIS character.
fn qr(value: &str, level: QrLevel) -> Result<Vec<Vec<bool>>, Refusal> {
    use qrcode::{bits::Bits, Color, EcLevel, QrCode, Version};
    let ec = match level {
        QrLevel::L => EcLevel::L,
        QrLevel::M => EcLevel::M,
        QrLevel::Q => EcLevel::Q,
        QrLevel::H => EcLevel::H,
    };
    let try_version = |v: i16| {
        let mut bits = Bits::new(Version::Normal(v));
        if value.is_ascii() {
            bits.push_optimal_data(value.as_bytes())?;
        } else {
            bits.push_eci_designator(26)?;
            bits.push_byte_data(value.as_bytes())?;
        }
        bits.push_terminator(ec)?;
        QrCode::with_bits(bits, ec)
    };
    let code = (1..=40).find_map(|v| try_version(v).ok()).ok_or(Refusal::TooLong(BarcodeType::Qr))?;
    let n = code.width();
    Ok(code.to_colors().chunks(n).map(|r| r.iter().map(|c| *c == Color::Dark).collect()).collect())
}
