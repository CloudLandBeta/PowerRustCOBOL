// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The bytes a computational item takes: how many, and which.
//!
//! `USAGE DISPLAY` stores one character per digit. Every other numeric usage
//! has a form of its own, and a record that holds one can only be exchanged
//! with another program when both write that form:
//!
//! | USAGE | Bytes |
//! |---|---|
//! | `COMP-3`, `PACKED-DECIMAL` | two digits per byte, the sign in the last half byte (`C` +, `D` −, `F` unsigned) |
//! | `BINARY`, `COMP`, `COMP-4` | two's complement, the high-order byte first: 2, 4, 8 or 16 bytes for up to 4, 9, 18 or 38 digits |
//! | `COMP-5` | the same sizes, the low-order byte first |
//! | `COMP-1`, `COMP-2` | an IEEE 754 number of 4 or 8 bytes, the low-order byte first |
//! | `INDEX`, `POINTER` | a whole number of 4 bytes, the low-order byte first |
//!
//! These are the forms a WebAssembly module gives the same items
//! (`cobolt-wasm`'s layout and `cobolt-wasm-rt`'s codec), so a program writes
//! one record whether it is interpreted or compiled.

use crate::data::{DataDecl, PicKind, Usage};

/// The form a computational item's bytes take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageKind {
    /// `BINARY`, `COMP`, `COMP-4`: high-order byte first.
    Binary,
    /// `COMP-5`, `INDEX`, `POINTER`: low-order byte first.
    LittleBinary,
    /// `COMP-3`, `PACKED-DECIMAL`.
    Packed,
    /// `COMP-1`.
    Float32,
    /// `COMP-2`.
    Float64,
}

/// How one computational item is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemStorage {
    pub kind: StorageKind,
    /// The digit positions the item stores (a `P` position is not stored).
    pub digits: u32,
    /// The item is `PIC S…`, or a usage that always carries a sign.
    pub signed: bool,
    /// The bytes one occurrence takes.
    pub len: usize,
}

/// What an item's bytes hold: a whole number of the item's smallest stored
/// unit, or a floating-point value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StoredNumber {
    Units(i128),
    Float(f64),
}

/// The bytes a `BINARY`, `COMP` or `COMP-5` item of `digits` digits takes.
pub const fn binary_len(digits: u32) -> usize {
    match digits {
        0..=4 => 2,
        5..=9 => 4,
        10..=18 => 8,
        _ => 16,
    }
}

/// The bytes a `COMP-3` item of `digits` digits takes: two digits to a byte,
/// and half a byte for the sign.
pub const fn packed_len(digits: u32) -> usize {
    digits as usize / 2 + 1
}

/// How `d` is stored when it is a computational item, by its own `USAGE` (the
/// parser has already given an item the `USAGE` written on its group). `None`
/// for a group, a `USAGE DISPLAY` item and any item that is not a number.
pub fn item_storage(d: &DataDecl) -> Option<ItemStorage> {
    if d.children.iter().any(|c| c.level != 88) {
        return None;
    }
    let float = |kind, len| Some(ItemStorage { kind, digits: 0, signed: true, len });
    let handle = Some(ItemStorage { kind: StorageKind::LittleBinary, digits: 9, signed: false, len: 4 });
    let Some(pic) = &d.picture else {
        return match d.usage {
            Usage::Comp1 => float(StorageKind::Float32, 4),
            Usage::Comp2 => float(StorageKind::Float64, 8),
            Usage::Index | Usage::Pointer => handle,
            _ => None,
        };
    };
    if pic.kind != PicKind::Numeric {
        return None;
    }
    let digits = pic.digits as u32 + pic.decimals as u32;
    let signed = pic.template.to_ascii_uppercase().contains('S');
    match d.usage {
        Usage::Binary | Usage::Comp => {
            Some(ItemStorage { kind: StorageKind::Binary, digits, signed, len: binary_len(digits) })
        }
        Usage::Comp5 => Some(ItemStorage { kind: StorageKind::LittleBinary, digits, signed, len: binary_len(digits) }),
        Usage::Comp3 | Usage::PackedDecimal => {
            Some(ItemStorage { kind: StorageKind::Packed, digits, signed, len: packed_len(digits) })
        }
        Usage::Comp1 => float(StorageKind::Float32, 4),
        Usage::Comp2 => float(StorageKind::Float64, 8),
        Usage::Index | Usage::Pointer => handle,
        _ => None,
    }
}

impl ItemStorage {
    pub fn is_float(&self) -> bool {
        matches!(self.kind, StorageKind::Float32 | StorageKind::Float64)
    }

    /// The bytes that hold `n`. A whole number too large for the item keeps its
    /// low-order part, and a negative one in an unsigned item its magnitude, as
    /// a `MOVE` leaves them.
    pub fn encode(&self, n: StoredNumber) -> Vec<u8> {
        let units = |n: StoredNumber| match n {
            StoredNumber::Units(m) => m,
            StoredNumber::Float(f) => f as i128,
        };
        let float = |n: StoredNumber| match n {
            StoredNumber::Units(m) => m as f64,
            StoredNumber::Float(f) => f,
        };
        match self.kind {
            StorageKind::Float32 => (float(n) as f32).to_le_bytes().to_vec(),
            StorageKind::Float64 => float(n).to_le_bytes().to_vec(),
            StorageKind::Binary | StorageKind::LittleBinary => {
                let m = units(n);
                let m = if self.signed { m } else { m.wrapping_abs() };
                let all = m.to_be_bytes();
                let mut out = all[all.len() - self.len.min(all.len())..].to_vec();
                if self.kind == StorageKind::LittleBinary {
                    out.reverse();
                }
                out
            }
            StorageKind::Packed => {
                let m = units(n);
                let sign = match (self.signed, m < 0) {
                    (false, _) => 0x0F,
                    (true, false) => 0x0C,
                    (true, true) => 0x0D,
                };
                let mut rest = m.unsigned_abs();
                let mut digit = || {
                    let d = (rest % 10) as u8;
                    rest /= 10;
                    d
                };
                let mut out = vec![0u8; self.len];
                let last = self.len - 1;
                out[last] = digit() << 4 | sign;
                for b in out[..last].iter_mut().rev() {
                    let low = digit();
                    *b = digit() << 4 | low;
                }
                out
            }
        }
    }

    /// What `bytes` hold. Fewer bytes than the item takes read as if spaces
    /// followed them, as every short record does.
    pub fn decode(&self, bytes: &[u8]) -> StoredNumber {
        let mut b = bytes[..bytes.len().min(self.len)].to_vec();
        b.resize(self.len, b' ');
        match self.kind {
            // Read as the shortest decimal the four bytes stand for, so a
            // `COMP-1` that was given 0.1 reads back as 0.1 and not as
            // 0.10000000149011612.
            StorageKind::Float32 => {
                let f = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                StoredNumber::Float(f.to_string().parse().unwrap_or(f as f64))
            }
            StorageKind::Float64 => {
                let mut a = [0u8; 8];
                a.copy_from_slice(&b);
                StoredNumber::Float(f64::from_le_bytes(a))
            }
            StorageKind::Binary | StorageKind::LittleBinary => {
                if self.kind == StorageKind::LittleBinary {
                    b.reverse();
                }
                let negative = self.signed && b[0] & 0x80 != 0;
                let fill = if negative { 0xFF } else { 0 };
                let mut all = [fill; 16];
                all[16 - b.len()..].copy_from_slice(&b);
                StoredNumber::Units(i128::from_be_bytes(all))
            }
            StorageKind::Packed => {
                let last = b.len() - 1;
                let mut m: i128 = 0;
                let mut push = |d: u8| m = m.saturating_mul(10).saturating_add(d.min(9) as i128);
                for (i, c) in b.iter().enumerate() {
                    push(c >> 4);
                    if i != last {
                        push(c & 0x0F);
                    }
                }
                let negative = self.signed && matches!(b[last] & 0x0F, 0x0B | 0x0D);
                StoredNumber::Units(if negative { -m } else { m })
            }
        }
    }

    /// Whether `bytes` are a value of this item — what `IS NUMERIC` asks. Any
    /// bytes are a binary or a floating-point number; packed digits have to be
    /// digits, with a sign the item can carry.
    pub fn is_numeric(&self, bytes: &[u8]) -> bool {
        if self.kind != StorageKind::Packed {
            return true;
        }
        let Some((last, head)) = bytes.split_last() else { return false };
        let sign = last & 0x0F;
        head.iter().all(|c| c >> 4 <= 9 && c & 0x0F <= 9)
            && last >> 4 <= 9
            && if self.signed { sign >= 0x0A } else { matches!(sign, 0x0C | 0x0F) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(kind: StorageKind, digits: u32, signed: bool) -> ItemStorage {
        let len = match kind {
            StorageKind::Packed => packed_len(digits),
            StorageKind::Float32 => 4,
            StorageKind::Float64 => 8,
            _ => binary_len(digits),
        };
        ItemStorage { kind, digits, signed, len }
    }

    /// The bytes GnuCOBOL 3.2 writes for the same items
    /// (`cobc -fbinary-size=2-4-8`, little-endian machine).
    #[test]
    fn the_bytes_are_the_ones_other_compilers_write() {
        use StorageKind::*;
        let units = StoredNumber::Units;
        assert_eq!(st(Packed, 9, false).encode(units(123_456_789)), [0x12, 0x34, 0x56, 0x78, 0x9F]);
        assert_eq!(st(Packed, 9, true).encode(units(-123_456_789)), [0x12, 0x34, 0x56, 0x78, 0x9D]);
        assert_eq!(st(Packed, 4, true).encode(units(42)), [0x00, 0x04, 0x2C]);
        assert_eq!(st(Binary, 4, true).encode(units(-2)), [0xFF, 0xFE]);
        assert_eq!(st(Binary, 9, false).encode(units(1)), [0, 0, 0, 1]);
        assert_eq!(st(LittleBinary, 4, true).encode(units(-2)), [0xFE, 0xFF]);
        assert_eq!(st(LittleBinary, 18, false).encode(units(258)), [2, 1, 0, 0, 0, 0, 0, 0]);
        assert_eq!(st(Float32, 0, true).encode(StoredNumber::Float(7.0)), [0, 0, 0xE0, 0x40]);
        assert_eq!(st(Float64, 0, true).encode(StoredNumber::Float(7.0)), [0, 0, 0, 0, 0, 0, 0x1C, 0x40]);
    }

    #[test]
    fn every_value_reads_back() {
        use StorageKind::*;
        for kind in [Binary, LittleBinary, Packed] {
            for (digits, top) in [(1, 9i128), (4, 9_999), (9, 999_999_999), (18, 10i128.pow(18) - 1), (31, 10i128.pow(31) - 1)] {
                for v in [0, 1, top / 3, top] {
                    let s = st(kind, digits, true);
                    for v in [v, -v] {
                        assert_eq!(s.decode(&s.encode(StoredNumber::Units(v))), StoredNumber::Units(v), "{kind:?} {digits}");
                    }
                    let u = st(kind, digits, false);
                    assert_eq!(u.decode(&u.encode(StoredNumber::Units(v))), StoredNumber::Units(v), "{kind:?} {digits}");
                }
            }
        }
        for f in [0.0, 0.1, -1.5, 1e10] {
            for kind in [Float32, Float64] {
                let s = st(kind, 0, true);
                assert_eq!(s.decode(&s.encode(StoredNumber::Float(f))), StoredNumber::Float(f));
            }
        }
    }

    #[test]
    fn characters_are_not_packed_digits() {
        let s = st(StorageKind::Packed, 5, true);
        assert!(s.is_numeric(&[0x12, 0x34, 0x5C]) && s.is_numeric(&[0x12, 0x34, 0x5F]));
        assert!(!s.is_numeric(b"   ") && !s.is_numeric(b"123") && !s.is_numeric(&[0, 0, 0]));
        let u = st(StorageKind::Packed, 5, false);
        assert!(u.is_numeric(&[0x12, 0x34, 0x5F]) && !u.is_numeric(&[0x12, 0x34, 0x5D]));
    }
}
