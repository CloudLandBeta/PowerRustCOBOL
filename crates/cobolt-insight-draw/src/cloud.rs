// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The word cloud: a dimension's values, each written as large as its measure (the size goes with the square root, so
//! that the room a word takes goes with its value), the largest in the middle and the others around it where they fit.
//! With a Color by, a word has the color of the series it has the most of; else one color, softer in the small ones.
//!
//! With *Each word of the text* the values are read as text: a word counts what the values that have it add up to, and
//! the words that only join others are left out.
//!
//! The place of every word is worked out from the words alone, so the same answer is always the same picture.

use std::fmt::Write as _;

use cobolt_insight::fields::FieldKind;
use cobolt_insight::cross::WORDS_SHOWN;
use cobolt_insight::model::semantic::Aggregation;
use cobolt_insight::player::Answered;
use serde_json::Value;

use super::{column, contrast, esc, fit, full, label, legend, measured, num, number, rgb, rgb3, rgba, text, text_width, Cx, Rgba};

/// The least a word is written at, and the least contrast of one with its card.
const LEAST: f64 = 10.0;
const READS: f64 = 4.5;
/// The most words drawn when the visual asks for no fewer.
const MOST: usize = WORDS_SHOWN as usize;
/// The room between two words, and between two turns of the way out from the middle.
const GAP: f64 = 2.0;
const TURN: f64 = 5.0;
/// Bold text is a little wider than [`text_width`] says.
const BOLD: f64 = 1.07;

/// A word, what it is worth, and the rows of the answer that make it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Word {
    pub name: String,
    pub value: f64,
    /// The series it has the most of.
    pub series: usize,
    pub rows: Vec<usize>,
}

/// How two values of one word make one: as the measure adds up.
fn joined(how: Aggregation, values: &[f64]) -> f64 {
    match how {
        Aggregation::Max => values.iter().copied().fold(f64::MIN, f64::max),
        Aggregation::Min => values.iter().copied().fold(f64::MAX, f64::min),
        Aggregation::Avg => values.iter().sum::<f64>() / values.len().max(1) as f64,
        Aggregation::Sum | Aggregation::Count => values.iter().sum(),
    }
}

/// The words of `a`, the largest first, those above zero; and the series.
pub(super) fn words(cx: &Cx, a: &Answered) -> Result<(Vec<Word>, Vec<String>), String> {
    let v = cx.visual;
    let d = column(a, v.dim.as_deref().ok_or("Choose the visual's Words.")?)?;
    let measure = v.measure.as_deref().ok_or("Choose the visual's Size.")?;
    let m = measured(v, a, measure)?;
    let d2 = v.dim2.as_deref().map(|n| column(a, n)).transpose()?;
    let own = cx.fields.iter().find(|f| f.name.eq_ignore_ascii_case(measure)).and_then(|f| if let FieldKind::Measure(agg) = f.kind { Some(agg) } else { None });
    let how = v.agg.get("measure").copied().or(own).unwrap_or(Aggregation::Sum);

    struct Found {
        key: String,
        name: String,
        values: Vec<(usize, f64)>,
        rows: Vec<usize>,
    }
    let mut series: Vec<String> = Vec::new();
    let mut found: Vec<Found> = Vec::new();
    let mut at: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (ri, row) in a.rows.iter().enumerate() {
        let s = d2.map(|i| text(&row[i])).unwrap_or_default();
        let si = series.iter().position(|x| *x == s).unwrap_or_else(|| {
            series.push(s);
            series.len() - 1
        });
        let Some(value) = number(&row[m]) else { continue };
        let names = if !v.split {
            vec![text(&row[d])]
        } else if row[d] == Value::Null {
            Vec::new()
        } else {
            words_of(&text(&row[d]))
        };
        for name in names {
            let key = if v.split { name.to_lowercase() } else { name.clone() };
            let i = *at.entry(key.clone()).or_insert_with(|| {
                found.push(Found { key, name: name.clone(), values: Vec::new(), rows: Vec::new() });
                found.len() - 1
            });
            // A word met in small letters is not a name: that is how it is written.
            if name == found[i].key {
                found[i].name = name;
            }
            found[i].values.push((si, value));
            found[i].rows.push(ri);
        }
    }
    let mut out: Vec<Word> = found
        .into_iter()
        .map(|f| {
            let all: Vec<f64> = f.values.iter().map(|(_, v)| *v).collect();
            let of = |s: usize| joined(how, &f.values.iter().filter(|(i, _)| *i == s).map(|(_, v)| *v).collect::<Vec<_>>());
            let mut mine: Vec<usize> = f.values.iter().map(|(s, _)| *s).collect();
            mine.sort_unstable();
            mine.dedup();
            let most = mine.iter().copied().reduce(|best, s| if of(s) > of(best) { s } else { best }).unwrap_or(0);
            Word { name: f.name, value: joined(how, &all), series: most, rows: f.rows }
        })
        .filter(|w| w.value > 0.0)
        .collect();
    out.sort_by(|a, b| b.value.total_cmp(&a.value).then_with(|| a.name.cmp(&b.name)));
    if v.limit > 0 {
        out.truncate(v.limit as usize);
    }
    Ok((out, series))
}

/// The words of a text that say something: no number alone, no single letter, and none of [`JOINING`]. Each once.
fn words_of(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in s.split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '’' || c == '-')) {
        let w = w.trim_matches(|c| c == '\'' || c == '’' || c == '-');
        let low = w.to_lowercase();
        // One letter says nothing in an alphabet; one character is a word where words have no spaces.
        let short = w.chars().count() < 2 && w.is_ascii();
        if short || !w.chars().any(char::is_alphabetic) || JOINING.contains(&low.as_str()) || out.iter().any(|o| o.to_lowercase() == low) {
            continue;
        }
        out.push(w.to_string());
    }
    out
}

/// The words that only join others, in the languages of the product that part their words with spaces. A word that is
/// also a noun or a name in another of them is not here.
const JOINING: &[&str] = &[
    // English
    "the", "and", "of", "to", "in", "is", "it", "for", "on", "with", "as", "at", "by", "an", "be", "this", "that", "are", "was", "were", "or", "from", "but", "not", "have",
    "has", "had", "its", "they", "them", "their", "he", "she", "his", "her", "we", "you", "your", "our", "my", "if", "so", "than", "then", "there", "these", "those", "which",
    "who", "what", "when", "will", "would", "can", "could", "been", "being", "do", "does", "did", "into", "about", "also", "very", "just", "it's", "don't", "i'm",
    // Spanish
    "el", "la", "los", "las", "de", "del", "que", "en", "un", "una", "unos", "unas", "por", "con", "para", "se", "es", "lo", "su", "sus", "al", "como", "más", "pero", "muy", "sin", "ya",
    "también", "fue", "esta", "este", "esto", "hay",
    // Portuguese
    "os", "da", "das", "dos", "um", "uma", "uns", "umas", "em", "na", "nas", "nos", "não", "ao", "aos", "mais", "mas", "pelo", "pela", "foi", "seu", "sua", "isso", "está", "são", "muito",
    "já", "também", "com", "sem",
    // French
    "le", "les", "des", "du", "une", "et", "est", "dans", "pour", "pas", "sur", "ne", "au", "aux", "avec", "ce", "cette", "ces", "il", "elle", "nous", "vous", "ils", "elles", "mais", "ou",
    "où", "qui", "été", "très", "leur", "leurs",
];

/// Where a word is: its middle, the line it stands on, and its size.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    x: f64,
    y: f64,
    size: f64,
}

/// `x0, y0, x1, y1`.
type Box4 = (f64, f64, f64, f64);

fn meet(a: Box4, b: Box4) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

/// The room a word takes with its middle at `x` and `y`.
fn around(x: f64, y: f64, wide: f64, size: f64) -> Box4 {
    (x - wide / 2.0 - GAP, y - size / 2.0, x + wide / 2.0 + GAP, y + size / 2.0)
}

/// Each word's place in `room`, when it has one: all of them if any size lets them, else those that fit at the least one.
fn places(words: &[Word], names: &[String], room: Box4) -> Vec<Option<Spot>> {
    let (w, h) = (room.2 - room.0, room.3 - room.1);
    let Some(top) = words.first().map(|x| x.value) else { return Vec::new() };
    let wides: Vec<f64> = names.iter().map(|n| text_width(n, 100.0) * BOLD / 100.0).collect();
    let share: Vec<f64> = words.iter().map(|x| (x.value / top).sqrt()).collect();
    let size = |i: usize, most: f64| (most * share[i]).max(LEAST);
    // A first size from the room the words take, then smaller until they all fit.
    let area: f64 = (0..words.len()).map(|i| wides[i] * share[i] * share[i]).sum();
    let mut most = (0.7 * w * h / area.max(1e-9)).sqrt().min(h * 0.45).min(w * 0.92 / wides[0].max(1e-9)).max(LEAST);
    loop {
        let out = spiral(&wides, |i| size(i, most), room);
        if most <= LEAST || out.iter().all(Option::is_some) {
            return out;
        }
        most = (most * 0.9).max(LEAST);
    }
}

/// Each word at the first free place on the way out from the middle, turn by turn.
fn spiral(wides: &[f64], size: impl Fn(usize) -> f64, room: Box4) -> Vec<Option<Spot>> {
    let (w, h) = (room.2 - room.0, room.3 - room.1);
    let (cx, cy) = ((room.0 + room.2) / 2.0, (room.1 + room.3) / 2.0);
    // Turns as wide as the room is, for its height.
    let flat = (w / h.max(1.0)).clamp(0.4, 3.0);
    let end = (h / 2.0).max(w / 2.0 / flat) * 1.45;
    let mut taken: Vec<Box4> = Vec::new();
    (0..wides.len())
        .map(|i| {
            let size = size(i);
            let wide = wides[i] * size;
            if wide + 2.0 * GAP > w || size > h {
                return None;
            }
            let (mut angle, mut last) = (0.0f64, 0usize);
            loop {
                let far = TURN * angle / std::f64::consts::TAU;
                if far > end {
                    return None;
                }
                let (x, y) = (cx + far * flat * angle.cos(), cy + far * angle.sin());
                let b = around(x, y, wide, size);
                let inside = b.0 >= room.0 && b.2 <= room.2 && b.1 >= room.1 && b.3 <= room.3;
                // What was in the way a step ago most likely still is.
                if inside && !taken.get(last).is_some_and(|t| meet(*t, b)) {
                    match taken.iter().position(|t| meet(*t, b)) {
                        Some(j) => last = j,
                        None => {
                            taken.push(b);
                            return Some(Spot { x, y: y + size * 0.35, size });
                        }
                    }
                }
                angle += TURN / far.max(TURN);
            }
        })
        .collect()
}

pub(super) fn draw(cx: &Cx, a: &Answered) -> Result<String, String> {
    let (all, series) = words(cx, a)?;
    let (w, h, p) = (cx.w, cx.h, cx.paint);
    let by = cx.visual.dim2.is_some();
    let entries: Vec<_> = if by { series.iter().enumerate().map(|(i, s)| (s.clone(), p.known_by(i), false)).collect() } else { Vec::new() };
    let (legend_markup, legend_h) = legend(&entries, 8.0, 4.0, w - 16.0, p.ink);
    let room = (4.0, 4.0 + legend_h, w - 4.0, h - 4.0);
    let cut = |words: &[Word]| -> Vec<String> { words.iter().map(|x| fit(&x.name, LEAST, (w - 16.0) / BOLD)).collect() };
    let now = &all[..all.len().min(MOST)];
    let names = cut(now);
    let spots = places(now, &names, room);
    // Where each word was, for the update.
    let before: Option<Vec<(Word, Option<Spot>)>> = cx.motion.previous.and_then(|b| words(cx, b).ok()).map(|(mut b, _)| {
        b.truncate(MOST);
        let at = places(&b, &cut(&b), room);
        b.into_iter().zip(at).collect()
    });

    let mut out = cx.svg_open("cloud");
    out.push_str(&cx.defs(0));
    out.push_str(&legend_markup);
    out.push_str(&cx.marks_open());
    let measure = cx.named(cx.visual.measure.as_deref().unwrap_or_default());
    let top = now.first().map_or(1.0, |x| x.value);
    let one = |c: Rgba| rgba(contrast::mark_on(rgb3(c), rgb3(p.card), READS));
    for (i, (word, spot)) in now.iter().zip(&spots).enumerate() {
        let Some(to) = spot else { continue };
        let along = cx.eased(i, now.len());
        let was = before.as_ref().and_then(|b| b.iter().find(|(x, _)| x.name == word.name).and_then(|(_, s)| *s));
        let from = was.unwrap_or(Spot { size: 0.0, y: to.y - to.size * 0.35, ..*to });
        let mix = |a: f64, b: f64| a + (b - a) * along;
        let color = if by {
            one(p.known_by(word.series))
        } else {
            // The large ones in the series' color, the small ones toward the muted ink.
            one(blend(p.muted, p.known_by(0), 0.35 + 0.65 * (word.value / top).sqrt()))
        };
        // The words are the marks, and text: one that is not selected takes the muted tone, which still reads.
        let (dim, class) = cx.text("pr-iv-mark pr-iv-word", &word.name);
        let mut tip = word.name.clone();
        if by && !series[word.series].is_empty() {
            let _ = write!(tip, " · {}", series[word.series]);
        }
        let _ = write!(tip, ": {measure} {}", full(word.value));
        // A word of a text is no value of the field: there is nothing to select with it.
        let key = if cx.visual.split { String::new() } else { format!("data-key=\"{}\" ", esc(&word.name)) };
        let _ = write!(
            out,
            "<text {key}x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-size=\"{}\" font-weight=\"600\" fill=\"{}\"{class}>{}<title>{}</title></text>",
            num(mix(from.x, to.x)),
            num(mix(from.y, to.y)),
            num(mix(from.size, to.size).max(0.0)),
            rgb(if cx.dimmed(&word.name) { dim } else { color }),
            esc(&names[i]),
            esc(&tip)
        );
    }
    out.push_str("</g>");
    // What found no room is said, with its names when pointed at.
    let left: Vec<&str> = now.iter().zip(&spots).filter(|(_, s)| s.is_none()).map(|(x, _)| x.name.as_str()).chain(all[now.len()..].iter().map(|x| x.name.as_str())).collect();
    if !left.is_empty() {
        let said = left.iter().take(40).copied().collect::<Vec<_>>().join(", ") + if left.len() > 40 { "…" } else { "" };
        let _ = write!(out, "<g><title>{}</title>{}</g>", esc(&said), label(w - 4.0, h - 4.0, "end", LEAST, p.muted, &format!("+{}", left.len()), " class=\"pr-iv-label\""));
    }
    out.push_str("</svg>");
    Ok(out)
}

/// `share` of `b` over `a`.
fn blend(a: Rgba, b: Rgba, share: f64) -> Rgba {
    let mix = |i: usize| (f64::from(a[i]) + (f64::from(b[i]) - f64::from(a[i])) * share.clamp(0.0, 1.0)).round() as u8;
    [mix(0), mix(1), mix(2), 255]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some(n: usize) -> Vec<Word> {
        (0..n).map(|i| Word { name: ["Payroll", "Tax", "Logistics", "Insurance", "Rent"][i % 5].to_string() + &"x".repeat(i / 5), value: 1000.0 / (i + 1) as f64, series: 0, rows: vec![i] }).collect()
    }

    #[test]
    fn words_never_overlap_nor_leave_the_room() {
        for (n, w, h) in [(1, 300.0, 200.0), (12, 600.0, 300.0), (60, 900.0, 420.0), (150, 480.0, 300.0)] {
            let words = some(n);
            let names: Vec<String> = words.iter().map(|x| x.name.clone()).collect();
            let spots = places(&words, &names, (4.0, 20.0, w, h));
            let boxes: Vec<Box4> = spots.iter().zip(&names).filter_map(|(s, n)| s.map(|s| around(s.x, s.y - s.size * 0.35, text_width(n, s.size) * BOLD, s.size))).collect();
            assert!(boxes.len() * 10 >= n * 6, "{n} words in {w}×{h}: {} placed", boxes.len());
            for (i, a) in boxes.iter().enumerate() {
                assert!(a.0 >= 4.0 - 0.5 && a.1 >= 20.0 - 0.5 && a.2 <= w + 0.5 && a.3 <= h + 0.5, "word {i} of {n} is inside: {a:?}");
                assert!(!boxes[i + 1..].iter().any(|b| meet((a.0 + 0.5, a.1 + 0.5, a.2 - 0.5, a.3 - 0.5), *b)), "word {i} of {n} is covered");
            }
            let sizes: Vec<f64> = spots.iter().flatten().map(|s| s.size).collect();
            assert!(sizes.windows(2).all(|p| p[0] >= p[1]), "a larger value is never smaller");
            assert_eq!(spots, places(&words, &names, (4.0, 20.0, w, h)), "the same words are the same picture");
        }
    }

    #[test]
    fn the_words_of_a_text_are_the_ones_that_say_something() {
        assert_eq!(words_of("The delivery was late, and the box (n. 42) was LATE again."), ["delivery", "late", "box", "again"]);
        assert_eq!(words_of("A entrega não chegou; o e-mail também."), ["entrega", "chegou", "e-mail"]);
        assert_eq!(words_of("L'écran — cassé"), ["L'écran", "cassé"]);
        assert_eq!(words_of("配送 遅れ"), ["配送", "遅れ"]);
        assert!(words_of("12 3.5 - ' a").is_empty());
    }
}
