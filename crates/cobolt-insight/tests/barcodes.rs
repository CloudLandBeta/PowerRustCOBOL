// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The barcodes of a paper page (spec 117 §12.3.1; A21).
//!
//! `barcodes.golden` holds the digest of each symbol. Every one was drawn at the type's smallest module, at a printer's
//! 600 dpi, and read back to its value by macOS's own reader (Vision) on 2026-12-24. A symbol that changes fails here,
//! and is recorded again (`PRC_RECORD_BARCODES=1`) only after a reader has read the new one.

use cobolt_insight::barcode::{encode, scans, BarcodeType, Options, QrLevel, Refusal, Symbol};
use sha2::{Digest, Sha256};
use BarcodeType::*;

fn long(n: usize) -> String {
    (0..n).map(|i| char::from(33 + (i * 37 % 90) as u8)).collect()
}

fn cases() -> Vec<(BarcodeType, String)> {
    let mut all: Vec<(BarcodeType, String)> = Vec::new();
    let mut add = |k, values: &[&str]| all.extend(values.iter().map(|v| (k, (*v).to_owned())));
    add(Code128, &["INV-2026-000123", "1234567890", "ABC123456def78", "a", "00", "tab\there", "~{|}", "X1234567Y12"]);
    add(Code39, &["ABC-123", "0123456789", "A B.C$/+%", "WXYZ"]);
    add(Ean13, &["789100031550", "4006381333931", "0000000000000", "978020137962"]);
    add(Ean8, &["9638507", "73513537"]);
    add(UpcA, &["03600029145", "012345678905"]);
    add(Itf, &["1234567890", "1540014128876", "15400141288763", "23793381286000782713695000063305975520000370"]);
    for k in [Qr, DataMatrix, Pdf417] {
        add(
            k,
            &[
                "A",
                "https://example.com/invoice/2026-000123?t=9",
                "\u{e7}\u{e3}o \u{e9} \u{fc} \u{6f22}\u{5b57} \u{1f600}",
                "00020126580014br.gov.bcb.pix0136123e4567-e12b-12d3-a456-426655440000520400005303986540510.005802BR",
                "12345678901234567890123456789012345678901234567890",
                "Hello World, This is MIXED text: 12,34 (ok) #5",
                "line one\r\nline two",
                "\u{1}\u{2}bin",
            ],
        );
    }
    for k in [Qr, DataMatrix, Pdf417] {
        all.extend([5, 12, 13, 30, 62, 86, 114, 144, 174, 204, 280, 368, 456, 576, 696].map(|n| (k, long(n))));
    }
    all.extend([(DataMatrix, long(816)), (DataMatrix, long(1050)), (DataMatrix, long(1304)), (Qr, long(1500))]);
    all
}

fn symbol(k: BarcodeType, v: &str) -> Symbol {
    encode(k, v, Options::default()).unwrap_or_else(|e| panic!("{k:?} {v:?}: {e}"))
}

#[test]
fn every_symbol_is_the_one_a_reader_read_back() {
    let now: String = cases()
        .iter()
        .map(|(k, v)| {
            let s = symbol(*k, v);
            assert!(s.rows.iter().all(|r| r.len() == s.rows[0].len()), "{k:?} {v:?}: rows of different lengths");
            let bits: String = s.rows.iter().flat_map(|r| r.iter().map(|m| if *m { '1' } else { '0' }).chain(['\n'])).collect();
            let digest: String = Sha256::digest(bits).iter().take(12).map(|b| format!("{b:02x}")).collect();
            format!("{k:?} {} {}x{} {digest}\n", v.len(), s.rows[0].len(), s.rows.len())
        })
        .collect();
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/barcodes.golden");
    if std::env::var_os("PRC_RECORD_BARCODES").is_some() {
        std::fs::write(file, &now).unwrap();
    }
    assert_eq!(now, std::fs::read_to_string(file).expect("the recorded symbols"));
}

#[test]
fn a_value_the_type_cannot_carry_is_refused_with_its_reason() {
    let refuse = |k, v: &str| encode(k, v, Options::default()).expect_err(v);
    assert_eq!(refuse(Code128, ""), Refusal::Empty);
    assert_eq!(refuse(Code128, "caf\u{e9}"), Refusal::Character(Code128, '\u{e9}'));
    assert_eq!(refuse(Code39, "abc"), Refusal::Character(Code39, 'a'));
    assert_eq!(refuse(Code39, "A*B"), Refusal::Character(Code39, '*'));
    assert_eq!(refuse(Ean13, "78910003155A"), Refusal::Character(Ean13, 'A'));
    assert_eq!(refuse(Ean13, "12345"), Refusal::Digits(Ean13, 12, 5));
    assert_eq!(refuse(Ean13, "4006381333932"), Refusal::CheckDigit { expected: '1', got: '2' });
    assert_eq!(refuse(Itf, "123"), Refusal::Odd);
    assert_eq!(refuse(Itf, "15400141288760"), Refusal::CheckDigit { expected: '3', got: '0' });
    for k in [Qr, DataMatrix, Pdf417] {
        assert_eq!(refuse(k, &long(4000)), Refusal::TooLong(k));
    }
    assert_eq!(encode(Pdf417, "A", Options { pdf417: Some(9), ..Options::default() }), Err(Refusal::Level(9)));
    assert_eq!(Refusal::Digits(Ean13, 12, 5).to_string(), "EAN-13 takes 12 digits, or 13 with the check digit; the value has 5.");
}

#[test]
fn a_linear_barcode_shows_its_value_with_the_check_digit() {
    for (k, v, text) in [(Ean13, "789100031550", "7891000315507"), (UpcA, "03600029145", "036000291452"), (Ean8, "9638507", "96385074"), (Code128, "INV-1", "INV-1")] {
        assert_eq!(symbol(k, v).text.as_deref(), Some(text));
    }
    assert!(BarcodeType::ALL.iter().filter(|k| !k.is_linear()).all(|k| symbol(*k, "A").text.is_none()));
    let itf14 = symbol(Itf, "1540014128876");
    assert_eq!((itf14.text.as_deref(), itf14.bearer), (Some("15400141288763"), true));
    assert!(!symbol(Itf, "1234").bearer);
}

#[test]
fn more_error_correction_makes_a_larger_symbol() {
    let side = |qr| encode(Qr, &long(100), Options { qr, pdf417: None }).unwrap().rows.len();
    assert!(side(QrLevel::L) < side(QrLevel::M) && side(QrLevel::M) < side(QrLevel::Q) && side(QrLevel::Q) < side(QrLevel::H));
    let area = |n| encode(Pdf417, "A", Options { pdf417: Some(n), ..Options::default() }).map(|s| s.rows.len() * s.rows[0].len()).unwrap();
    assert!(area(0) < area(4) && area(4) < area(8));
}

#[test]
fn a_symbol_stays_in_its_frame_with_its_quiet_zone_and_refuses_a_small_one() {
    for (k, v) in cases() {
        let s = symbol(k, &v);
        let m = 1.5;
        let (w, text) = (s.width() as f64 * m, if s.text.is_some() { 12.0 } else { 0.0 });
        let h = s.row_height.map_or(60.0, |n| (s.rows.len() * n + 2 * s.quiet.1) as f64 * m) + text;
        let p = s.fit(w, h, 12.0).unwrap_or_else(|| panic!("{k:?} {v:?}"));
        assert!((p.module - m).abs() < 1e-9, "{k:?}: the module follows the frame");
        assert_eq!(p.text, s.text.is_some().then_some((w / 2.0, h - 12.0)), "{k:?}");
        let quiet = if s.bearer { 0.0 } else { s.quiet.0 as f64 * m };
        for b in &p.bars {
            assert!(b.x >= quiet - 1e-6 && b.x + b.w <= w - quiet + 1e-6 && b.y >= -1e-6 && b.y + b.h <= h - text + 1e-6, "{k:?}: {b:?} in {w} x {h}");
        }
        let small = s.width() as f64 * k.min_module() * 0.99;
        assert_eq!(s.fit(small, h, 12.0), None, "{k:?}: a module too narrow to read");
    }
}

#[test]
fn a_scanner_reads_in_red_light() {
    assert!(scans([0, 0, 0], [255, 255, 255]) && scans([0, 40, 120], [255, 240, 200]) && scans([0, 0, 0], [255, 0, 0]));
    assert!(!scans([230, 30, 30], [255, 255, 255]), "red bars on white are invisible to it");
    assert!(!scans([255, 255, 255], [0, 0, 0]), "light bars on a dark ground");
    assert!(!scans([90, 90, 90], [140, 140, 140]));
}
