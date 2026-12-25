// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! How wide text is on paper.
//!
//! The sheets of a page must break at the same words in the preview, the PDF and a batch run (§12.6, rule 6), on
//! computers with different fonts. So the engine never asks a host: it measures with the widths of Helvetica, which
//! Arial and Liberation Sans share and every PDF reader has, and the hosts draw each line at the width it was given.

/// The widths of the characters of Windows-1252 from the space on, in thousandths of the size: regular, then bold.
#[rustfmt::skip]
const WIDTHS: [[u16; 224]; 2] = [
    [
        278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278,
        584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944,
        667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500,
        278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584, 0, 556, 0, 222, 556, 333, 1000, 556, 556, 333, 1000, 667, 333, 1000, 0, 611, 0,
        0, 222, 222, 333, 333, 350, 556, 1000, 333, 1000, 500, 333, 944, 0, 500, 667, 278, 333, 556, 556, 556, 556, 260, 556, 333, 737, 370, 556,
        584, 333, 737, 333, 400, 549, 333, 333, 333, 576, 537, 278, 333, 333, 365, 556, 834, 834, 834, 611, 667, 667, 667, 667, 667, 667, 1000, 722,
        667, 667, 667, 667, 278, 278, 278, 278, 722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611, 556, 556, 556, 556,
        556, 556, 889, 500, 556, 556, 556, 556, 278, 278, 278, 278, 556, 556, 556, 556, 556, 556, 556, 549, 611, 556, 556, 556, 556, 500, 556, 500,
    ],
    [
        278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 333, 333,
        584, 584, 584, 611, 975, 722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944,
        667, 667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611, 611, 611, 389, 556,
        333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584, 0, 556, 0, 278, 556, 500, 1000, 556, 556, 333, 1000, 667, 333, 1000, 0, 611, 0,
        0, 278, 278, 500, 500, 350, 556, 1000, 333, 1000, 556, 333, 944, 0, 500, 667, 278, 333, 556, 556, 556, 556, 280, 556, 333, 737, 370, 556,
        584, 333, 737, 333, 400, 549, 333, 333, 333, 576, 556, 278, 333, 333, 365, 556, 834, 834, 834, 611, 722, 722, 722, 722, 722, 722, 1000, 722,
        667, 667, 667, 667, 278, 278, 278, 278, 722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611, 556, 556, 556, 556,
        556, 556, 889, 556, 556, 556, 556, 556, 278, 278, 278, 278, 611, 611, 611, 611, 611, 611, 611, 549, 611, 611, 611, 611, 611, 556, 611, 556,
    ],
];

/// The characters of Windows-1252 from 0x80 to 0x9F; a space where the code page has none.
const HIGH: [char; 32] = [
    '€', ' ', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', ' ', 'Ž', ' ', ' ', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', ' ',
    'ž', 'Ÿ',
];

/// The character's code in Windows-1252, which the PDF's own fonts are written in; `None` when it has none.
pub fn code(c: char) -> Option<u8> {
    match u32::from(c) {
        n @ (0x20..=0x7e | 0xa0..=0xff) => Some(n as u8),
        _ => HIGH.iter().position(|h| *h == c && c != ' ').map(|i| 0x80 + i as u8),
    }
}

/// Whether the character is as wide as it is high: Chinese, Japanese, Korean, full-width forms and emoji.
fn full_width(c: char) -> bool {
    matches!(u32::from(c), 0x1100..=0x115f | 0x2e80..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe6f | 0xff00..=0xff60 | 0xffe0..=0xffe6 | 0x1f000..=0x1faff | 0x20000..=0x3fffd)
}

fn thousandths(c: char, bold: bool) -> u32 {
    match code(c) {
        Some(b) => u32::from(WIDTHS[usize::from(bold)][usize::from(b) - 32]),
        None if full_width(c) => 1000,
        None if c.is_control() || matches!(u32::from(c), 0x300..=0x36f | 0x200b..=0x200f | 0xfe00..=0xfe0f) => 0,
        // Greek, Cyrillic and the rest: the width of a digit, with a little to spare.
        None => 600,
    }
}

/// The width of a line of text of this size.
pub fn width(text: &str, size: f64, bold: bool) -> f64 {
    f64::from(text.chars().map(|c| thousandths(c, bold)).sum::<u32>()) * size / 1000.0
}

/// `text` as lines no wider than `room`. A line ends at a line break of the text, between words, between two
/// full-width characters, or, for a word longer than a line, inside it.
pub fn wrap(text: &str, room: f64, size: f64, bold: bool) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.replace("\r\n", "\n").split('\n') {
        let chars: Vec<char> = paragraph.chars().collect();
        let mut start = 0;
        while start < chars.len() || (start == 0 && chars.is_empty()) {
            let (mut used, mut end, mut stop) = (0.0, start, None);
            while end < chars.len() {
                let w = f64::from(thousandths(chars[end], bold)) * size / 1000.0;
                // A space may hang over the edge: it is not drawn.
                if used + w > room + 1e-6 && chars[end] != ' ' && end > start {
                    break;
                }
                used += w;
                end += 1;
                if end < chars.len() && (chars[end - 1] == ' ' || chars[end - 1] == '-' || (full_width(chars[end - 1]) && !closes(chars[end])) || (full_width(chars[end]) && !closes(chars[end]))) {
                    stop = Some(end);
                }
            }
            let cut = if end == chars.len() { end } else { stop.unwrap_or(end) };
            lines.push(chars[start..cut].iter().collect::<String>().trim_end().to_owned());
            if chars.is_empty() {
                break;
            }
            start = cut;
            while start < chars.len() && chars[start] == ' ' {
                start += 1;
            }
        }
    }
    lines
}

/// Marks that do not start a line in Japanese and Chinese.
fn closes(c: char) -> bool {
    "、。，．・：；？！）」』】〕〉》％ー…".contains(c)
}

/// `text` cut to `room` with an ellipsis, when it is wider.
pub fn cut(text: &str, room: f64, size: f64, bold: bool) -> String {
    if width(text, size, bold) <= room + 1e-6 {
        return text.to_owned();
    }
    let left = room - width("…", size, bold);
    let mut used = 0.0;
    let mut out: String = text
        .chars()
        .take_while(|c| {
            used += f64::from(thousandths(*c, bold)) * size / 1000.0;
            used <= left
        })
        .collect();
    out.truncate(out.trim_end().len());
    out.push('…');
    out
}
