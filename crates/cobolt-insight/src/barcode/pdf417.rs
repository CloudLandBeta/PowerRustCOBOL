// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! PDF417 (ISO/IEC 15438): text, numeric and byte compaction, in the shape closest to three wide by one high.

use super::pdf417_patterns::PATTERNS;
use super::{BarcodeType, Refusal};

/// A row is three modules high, the least the standard advises.
pub(super) const ROW_HEIGHT: usize = 3;
const PRIME: u32 = 929;
const MIXED: &[u8] = b"0123456789&\r\t,:#-.$/+%*=^";
const PUNCTUATION: &[u8] = b";<>@[\\]_`~!\r\t,:\n-.$/\"|*()?{}'";

pub(super) fn encode(value: &str, level: Option<u8>) -> Result<Vec<Vec<bool>>, Refusal> {
    if let Some(n) = level.filter(|n| *n > 8) {
        return Err(Refusal::Level(n));
    }
    let data = codewords(value);
    let level = usize::from(level.unwrap_or(match data.len() + 1 {
        0..=40 => 2,
        41..=160 => 3,
        161..=320 => 4,
        _ => 5,
    }));
    let ec = 2usize << level;
    let need = data.len() + 1 + ec;
    let shape = |c: usize| (c, need.div_ceil(c).max(3));
    let off = |(c, r): (usize, usize)| ((17 * c + 69) as f64 / (r * ROW_HEIGHT) as f64 / 3.0).ln().abs();
    let (columns, rows) = (1..=30)
        .map(shape)
        .filter(|&(c, r)| r <= 90 && c * r <= 928)
        .min_by(|a, b| off(*a).total_cmp(&off(*b)))
        .ok_or(Refusal::TooLong(BarcodeType::Pdf417))?;
    let room = columns * rows - ec;
    let mut all = vec![room as u32];
    all.extend(data);
    all.resize(room, 900);
    all.extend(correction(&all, ec));
    Ok((0..rows)
        .map(|y| {
            let (high, rest) = ((rows - 1) / 3, level * 3 + (rows - 1) % 3);
            let of = [high, rest, columns - 1];
            let base = 30 * (y / 3);
            let mut line = Vec::with_capacity(17 * columns + 69);
            let mut bits = |v: u32, n: usize| line.extend((0..n).rev().map(|i| v >> i & 1 == 1));
            bits(0b1_1111_1110_1010_1000, 17);
            bits(PATTERNS[y % 3][base + of[y % 3]], 17);
            all[y * columns..][..columns].iter().for_each(|&c| bits(PATTERNS[y % 3][c as usize], 17));
            bits(PATTERNS[y % 3][base + of[(y + 2) % 3]], 17);
            bits(0b11_1111_1010_0010_1001, 18);
            line
        })
        .collect())
}

fn codewords(value: &str) -> Vec<u32> {
    let b = value.as_bytes();
    if b.len() >= 13 && b.iter().all(u8::is_ascii_digit) {
        return numeric(b);
    }
    // Text beyond ASCII is marked as UTF-8 (ECI 26); a control character that text has no code for goes as bytes too.
    match text(b) {
        Some(t) => t,
        None => {
            let mut out = if value.is_ascii() { vec![] } else { vec![927, 26] };
            bytes(b, &mut out);
            out
        }
    }
}

/// 44 digits at a time, with a 1 in front, as a number in base 900.
fn numeric(b: &[u8]) -> Vec<u32> {
    let mut out = vec![902];
    for chunk in b.chunks(44) {
        // Base 900, the lowest first.
        let mut n: Vec<u32> = vec![1];
        for d in chunk {
            let mut carry = u32::from(d - b'0');
            for x in &mut n {
                let v = *x * 10 + carry;
                *x = v % 900;
                carry = v / 900;
            }
            if carry > 0 {
                n.push(carry);
            }
        }
        out.extend(n.iter().rev());
    }
    out
}

fn bytes(b: &[u8], out: &mut Vec<u32>) {
    let whole = b.len().is_multiple_of(6);
    out.push(if whole { 924 } else { 901 });
    let sixes = b.chunks_exact(6);
    let rest = sixes.remainder();
    for six in sixes {
        let mut v = six.iter().fold(0u64, |v, x| v << 8 | u64::from(*x));
        let mut five = [0u32; 5];
        for c in five.iter_mut().rev() {
            *c = (v % 900) as u32;
            v /= 900;
        }
        out.extend(five);
    }
    out.extend(rest.iter().map(|x| u32::from(*x)));
}

/// Two characters in a codeword, in four sets: capitals, small letters, digits with signs, and punctuation.
fn text(b: &[u8]) -> Option<Vec<u32>> {
    #[derive(Clone, Copy, PartialEq)]
    enum Set {
        Upper,
        Lower,
        Mixed,
    }
    use Set::*;
    let at = |list: &[u8], c: u8| list.iter().position(|x| *x == c).map(|i| i as u32);
    let mut half: Vec<u32> = Vec::new();
    let mut set = Upper;
    for (i, &c) in b.iter().enumerate() {
        let mixed = at(MIXED, c);
        let next_lower = b.get(i + 1).is_some_and(u8::is_ascii_lowercase);
        match (set, c) {
            (_, b' ') => half.push(26),
            (Upper, b'A'..=b'Z') => half.push(u32::from(c - b'A')),
            (Lower, b'a'..=b'z') => half.push(u32::from(c - b'a')),
            // One capital among small letters is a shift; more are a change of set, which goes through Mixed.
            (Lower, b'A'..=b'Z') if next_lower || i + 1 == b.len() => half.extend([27, u32::from(c - b'A')]),
            (Lower, b'A'..=b'Z') => {
                half.extend([28, 28, u32::from(c - b'A')]);
                set = Upper;
            }
            (Mixed, b'A'..=b'Z') => {
                half.extend([28, u32::from(c - b'A')]);
                set = Upper;
            }
            (Upper | Mixed, b'a'..=b'z') => {
                half.extend([27, u32::from(c - b'a')]);
                set = Lower;
            }
            (Mixed, _) if mixed.is_some() => half.extend(mixed),
            (_, b'0'..=b'9') => {
                half.push(28);
                half.extend(mixed);
                set = Mixed;
            }
            _ => match at(PUNCTUATION, c) {
                Some(p) => half.extend([29, p]),
                None => {
                    half.push(28);
                    half.push(mixed?);
                    set = Mixed;
                }
            },
        }
    }
    if half.len() % 2 == 1 {
        half.push(29);
    }
    Some(half.chunks(2).map(|p| p[0] * 30 + p[1]).collect())
}

/// The Reed–Solomon codewords over GF(929), whose generator has the roots 3, 3², 3³…
fn correction(data: &[u32], n: usize) -> Vec<u32> {
    let mut g = vec![1u32];
    let mut root = 1;
    for _ in 0..n {
        root = root * 3 % PRIME;
        let mut next = g.clone();
        next.push(0);
        for (i, c) in g.iter().enumerate() {
            next[i + 1] = (next[i + 1] + PRIME - c * root % PRIME) % PRIME;
        }
        g = next;
    }
    let mut rem = vec![0u32; n];
    for d in data {
        let f = (d + rem[0]) % PRIME;
        rem.rotate_left(1);
        rem[n - 1] = 0;
        rem.iter_mut().zip(&g[1..]).for_each(|(r, c)| *r = (*r + PRIME - f * c % PRIME) % PRIME);
    }
    rem.into_iter().map(|r| (PRIME - r) % PRIME).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Four bars and four spaces of 1 to 6 modules, a bar first and a space last, of the row's cluster (0, 3 or 6).
    #[test]
    fn every_pattern_has_the_shape_and_the_cluster_of_the_standard_and_is_used_once() {
        for (k, cluster) in PATTERNS.iter().enumerate() {
            assert_eq!(cluster.iter().collect::<BTreeSet<_>>().len(), 929);
            for (i, p) in cluster.iter().enumerate() {
                let bits: Vec<u32> = (0..17).rev().map(|b| p >> b & 1).collect();
                let runs: Vec<usize> = bits.chunk_by(|a, b| a == b).map(<[u32]>::len).collect();
                assert!(bits[0] == 1 && bits[16] == 0 && runs.len() == 8 && runs.iter().all(|r| *r <= 6), "{i} of cluster {k}: {runs:?}");
                assert_eq!((runs[0] + runs[4] + 9 - runs[2] + 9 - runs[6]) % 9, k * 3, "{i}");
            }
        }
    }
}
