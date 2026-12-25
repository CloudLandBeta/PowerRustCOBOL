// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Data Matrix, ECC 200 (ISO/IEC 16022): the square sizes from 10 × 10 to 132 × 132.

use super::{BarcodeType, Refusal};

/// A size: the symbol's side, its data regions on a side, its data and error codewords, and the blocks they are in.
const SIZES: [(usize, usize, usize, usize, usize); 23] = [
    (10, 1, 3, 5, 1),
    (12, 1, 5, 7, 1),
    (14, 1, 8, 10, 1),
    (16, 1, 12, 12, 1),
    (18, 1, 18, 14, 1),
    (20, 1, 22, 18, 1),
    (22, 1, 30, 20, 1),
    (24, 1, 36, 24, 1),
    (26, 1, 44, 28, 1),
    (32, 2, 62, 36, 1),
    (36, 2, 86, 42, 1),
    (40, 2, 114, 48, 1),
    (44, 2, 144, 56, 1),
    (48, 2, 174, 68, 1),
    (52, 2, 204, 84, 2),
    (64, 4, 280, 112, 2),
    (72, 4, 368, 144, 4),
    (80, 4, 456, 192, 4),
    (88, 4, 576, 224, 4),
    (96, 4, 696, 272, 4),
    (104, 4, 816, 336, 6),
    (120, 6, 1050, 408, 6),
    (132, 6, 1304, 496, 8),
];

pub(super) fn encode(value: &str) -> Result<Vec<Vec<bool>>, Refusal> {
    let data = codewords(value);
    let &(side, regions, room, ec, blocks) = SIZES.iter().find(|s| s.2 >= data.len()).ok_or(Refusal::TooLong(BarcodeType::DataMatrix))?;
    let all = with_correction(pad(data, room), ec, blocks);
    let inner = side - 2 * regions;
    let bits = place(&all, inner);
    // Each region has a solid border on its left and bottom and an alternating one on its top and right.
    let n = inner / regions;
    let mut out = vec![vec![false; side]; side];
    for (y, line) in out.iter_mut().enumerate() {
        for (x, m) in line.iter_mut().enumerate() {
            let (ry, rx) = (y % (n + 2), x % (n + 2));
            *m = if rx == 0 || ry == n + 1 {
                true
            } else if ry == 0 {
                rx % 2 == 0
            } else if rx == n + 1 {
                ry % 2 == 1
            } else {
                bits[(y / (n + 2) * n + ry - 1) * inner + x / (n + 2) * n + rx - 1]
            };
        }
    }
    Ok(out)
}

/// The value in the shorter of two encodings: ASCII, where two digits are one codeword, or bytes (base 256).
fn codewords(value: &str) -> Vec<u8> {
    let b = value.as_bytes();
    // Text beyond ASCII is marked as UTF-8 (ECI 26).
    let mark: &[u8] = if value.is_ascii() { &[] } else { &[241, 27] };
    let mut ascii = mark.to_vec();
    let mut i = 0;
    while i < b.len() {
        if i + 1 < b.len() && b[i].is_ascii_digit() && b[i + 1].is_ascii_digit() {
            ascii.push((b[i] - b'0') * 10 + b[i + 1] - b'0' + 130);
            i += 1;
        } else if b[i] < 128 {
            ascii.push(b[i] + 1);
        } else {
            ascii.extend([235, b[i] - 127]);
        }
        i += 1;
    }
    let mut bytes = mark.to_vec();
    bytes.push(231);
    let long = b.len() > 249;
    if long {
        bytes.push((b.len() / 250 + 249).min(255) as u8);
    }
    bytes.push(if long { (b.len() % 250) as u8 } else { b.len() as u8 });
    bytes.extend(b);
    let first = mark.len() + 1;
    for (i, c) in bytes.iter_mut().enumerate().skip(first) {
        *c = ((usize::from(*c) + 149 * (i + 1) % 255 + 1) % 256) as u8;
    }
    if ascii.len() <= bytes.len() { ascii } else { bytes }
}

fn pad(mut data: Vec<u8>, room: usize) -> Vec<u8> {
    if data.len() < room {
        data.push(129);
    }
    while data.len() < room {
        let v = 129 + 149 * (data.len() + 1) % 253 + 1;
        data.push(if v > 254 { v - 254 } else { v } as u8);
    }
    data
}

/// The data followed by the Reed–Solomon codewords of its interleaved blocks, over GF(256) with x⁸+x⁵+x³+x²+1.
fn with_correction(data: Vec<u8>, ec: usize, blocks: usize) -> Vec<u8> {
    let mut exp = [0u8; 510];
    let mut log = [0usize; 256];
    let mut x = 1u32;
    for i in 0..255 {
        exp[i] = x as u8;
        exp[i + 255] = x as u8;
        log[x as usize] = i;
        x <<= 1;
        if x > 255 {
            x ^= 0x12d;
        }
    }
    let mul = |a: u8, b: u8| if a == 0 || b == 0 { 0 } else { exp[log[usize::from(a)] + log[usize::from(b)]] };
    let n = ec / blocks;
    // The generator, its leading 1 left out.
    let mut g = vec![0u8; n];
    g[n - 1] = 1;
    let mut poly = vec![1u8];
    for r in exp.iter().skip(1).take(n) {
        let mut next = poly.clone();
        next.push(0);
        for (i, c) in poly.iter().enumerate() {
            next[i + 1] ^= mul(*c, *r);
        }
        poly = next;
    }
    g.copy_from_slice(&poly[1..]);
    let mut all = data.clone();
    all.resize(data.len() + ec, 0);
    for b in 0..blocks {
        let mut rem = vec![0u8; n];
        for d in data.iter().skip(b).step_by(blocks) {
            let f = d ^ rem[0];
            rem.rotate_left(1);
            rem[n - 1] = 0;
            rem.iter_mut().zip(&g).for_each(|(r, c)| *r ^= mul(f, *c));
        }
        for (i, r) in rem.into_iter().enumerate() {
            all[data.len() + i * blocks + b] = r;
        }
    }
    all
}

/// The codewords' bits in the mapping matrix of `n` × `n`, as Annex F of the standard places them.
fn place(all: &[u8], n: usize) -> Vec<bool> {
    let size = n as i32;
    let mut cells: Vec<Option<bool>> = vec![None; n * n];
    let mut module = |mut r: i32, mut c: i32, byte: u8, bit: u8, cells: &mut Vec<Option<bool>>| {
        if r < 0 {
            r += size;
            c += 4 - (size + 4) % 8;
        }
        if c < 0 {
            c += size;
            r += 4 - (size + 4) % 8;
        }
        cells[(r * size + c) as usize] = Some(byte >> (8 - bit) & 1 == 1);
    };
    let corner = |at: [(i32, i32); 8], byte: u8, cells: &mut Vec<Option<bool>>, module: &mut dyn FnMut(i32, i32, u8, u8, &mut Vec<Option<bool>>)| {
        at.iter().enumerate().for_each(|(i, (r, c))| module(*r, *c, byte, i as u8 + 1, cells));
    };
    let shape = |r: i32, c: i32| [(r - 2, c - 2), (r - 2, c - 1), (r - 1, c - 2), (r - 1, c - 1), (r - 1, c), (r, c - 2), (r, c - 1), (r, c)];
    let s = size;
    let mut next = all.iter().copied();
    let (mut r, mut c) = (4, 0);
    while r < s || c < s {
        let special = if r == s && c == 0 {
            Some([(s - 1, 0), (s - 1, 1), (s - 1, 2), (0, s - 2), (0, s - 1), (1, s - 1), (2, s - 1), (3, s - 1)])
        } else if r == s - 2 && c == 0 && s % 4 != 0 {
            Some([(s - 3, 0), (s - 2, 0), (s - 1, 0), (0, s - 4), (0, s - 3), (0, s - 2), (0, s - 1), (1, s - 1)])
        } else if r == s - 2 && c == 0 && s % 8 == 4 {
            Some([(s - 3, 0), (s - 2, 0), (s - 1, 0), (0, s - 2), (0, s - 1), (1, s - 1), (2, s - 1), (3, s - 1)])
        } else if r == s + 4 && c == 2 && s % 8 == 0 {
            Some([(s - 1, 0), (s - 1, s - 1), (0, s - 3), (0, s - 2), (0, s - 1), (1, s - 3), (1, s - 2), (1, s - 1)])
        } else {
            None
        };
        if let Some(at) = special {
            corner(at, next.next().unwrap_or(0), &mut cells, &mut module);
        }
        // Up and to the right, then down and to the left.
        loop {
            if r < s && c >= 0 && cells[(r * s + c) as usize].is_none() {
                corner(shape(r, c), next.next().unwrap_or(0), &mut cells, &mut module);
            }
            r -= 2;
            c += 2;
            if r < 0 || c >= s {
                break;
            }
        }
        r += 1;
        c += 3;
        loop {
            if r >= 0 && c < s && cells[(r * s + c) as usize].is_none() {
                corner(shape(r, c), next.next().unwrap_or(0), &mut cells, &mut module);
            }
            r += 2;
            c -= 2;
            if r >= s || c < 0 {
                break;
            }
        }
        r += 3;
        c += 1;
    }
    // The corner that some sizes leave empty has a fixed pattern.
    if cells[n * n - 1].is_none() {
        cells[n * n - 1] = Some(true);
        cells[n * n - n - 2] = Some(true);
    }
    cells.into_iter().map(|c| c.unwrap_or(false)).collect()
}
