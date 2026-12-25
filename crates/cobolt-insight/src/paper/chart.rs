// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A chart on a sheet (spec 117 §12.3), in the printed page's own pieces, so the preview, the browser's print and the
//! PDF have the same one.
//!
//! A printed chart cannot be hovered or scrolled: one whose categories do not fit is refused with its reason, never
//! drawn without some of them.

use super::lay_out::color;
use super::{metrics, Item};
use crate::contrast::{blend, ink_on_mark, palette, Rgb, NEAR_BLACK, WHITE};
use crate::decimal::Dec;
use crate::model::{ChartElement, ChartKind, PaperFormat, Scheme};

/// The least frame a chart has.
pub(super) const LEAST: (f64, f64) = (80.0, 60.0);
pub(super) const TOO_SMALL: &str = "Too small for a chart: it takes 80 × 60 px.";
const GRID: Rgb = [0xe3, 0xe6, 0xeb];
/// Between a text and what stands beside it.
const GAP: f64 = 4.0;
/// The least width of a column with the space around it, and between a line's points.
const LEAST_SLOT: f64 = 4.0;

/// A category, its value, and the value as the sheet writes it.
pub(super) struct Mark {
    pub name: String,
    pub value: f64,
    pub text: String,
}

type Frame = (f64, f64, f64, f64);

/// The chart in its frame, or why it cannot be printed there. `write` writes a value of the axis as the sheet does;
/// `steps` says that the categories follow one another, as months do, so a name left out is known by its neighbors.
pub(super) fn draw(c: &ChartElement, marks: &[Mark], steps: bool, format: PaperFormat, write: &dyn Fn(Dec) -> String, frame: Frame) -> Result<Vec<Item>, String> {
    if frame.2 < LEAST.0 || frame.3 < LEAST.1 {
        return Err(TOO_SMALL.into());
    }
    let mut p = Pen { size: c.font.size, bold: c.font.bold, ink: color(c.font.color.as_ref(), NEAR_BLACK), items: Vec::new() };
    let fill = c.color.as_ref().map_or_else(|| palette(Scheme::Spectrum)[0], |c| c.rgb().into());
    match c.kind {
        ChartKind::Donut => p.donut(marks, c.labels, frame)?,
        ChartKind::Bar => p.bars(marks, c.labels, fill, &Axis::of(marks, format, write), frame)?,
        kind => p.upright(kind, marks, steps || kind != ChartKind::Column, c.labels, fill, &Axis::of(marks, format, write), frame)?,
    }
    Ok(p.items)
}

fn room_for(what: &str, marks: usize, room: f64) -> String {
    format!("The chart has {marks} {what} and room for {}. Make it larger, or print a list.", room.max(0.0) as usize)
}

/// Round values from the least to the greatest, zero among them.
struct Axis {
    ticks: Vec<(f64, String)>,
}

impl Axis {
    fn of(marks: &[Mark], format: PaperFormat, write: &dyn Fn(Dec) -> String) -> Axis {
        let lo = marks.iter().fold(0.0, |a: f64, m| a.min(m.value));
        let hi = marks.iter().fold(0.0, |a: f64, m| a.max(m.value));
        // A step below what the format writes would give two ticks one text.
        let least: f64 = match format {
            PaperFormat::Money | PaperFormat::Int => 1.0,
            PaperFormat::Cents => 0.01,
            PaperFormat::Percent => 0.001,
            _ => 0.0,
        };
        let raw = (if hi > lo { (hi - lo) / 4.0 } else { 1.0 }).max(least);
        let power = raw.log10().floor();
        // 2.5 has one digit more than the others, which the format may not write.
        let halves = raw >= least * 10.0 || least == 0.0;
        let step = [1.0, 2.0, 2.5, 5.0, 10.0].iter().filter(|m| **m != 2.5 || halves).map(|m| m * 10f64.powf(power)).find(|s| *s >= raw * 0.999_999).unwrap_or(raw);
        let places = (1.0 - power).clamp(0.0, 12.0) as usize;
        let (first, last) = ((lo / step).floor() as i64, (hi / step).ceil().max((lo / step).floor() + 1.0) as i64);
        let ticks = (first..=last)
            .map(|i| {
                let v = i as f64 * step;
                let exact = Dec::parse(&format!("{v:.places$}")).map(trimmed);
                (v, exact.map_or_else(|| format!("{v}"), write))
            })
            .collect();
        Axis { ticks }
    }

    /// Where a value stands between the ends, 0 to 1.
    fn at(&self, v: f64) -> f64 {
        let (lo, hi) = (self.ticks[0].0, self.ticks[self.ticks.len() - 1].0);
        (v - lo) / (hi - lo)
    }
}

/// The number without zeros at the end of its decimals.
fn trimmed(n: Dec) -> Dec {
    (0..=n.scale()).filter_map(|p| n.round(p as i32)).find(|r| *r == n).unwrap_or(n)
}

struct Pen {
    size: f64,
    bold: bool,
    ink: Rgb,
    items: Vec<Item>,
}

impl Pen {
    fn width(&self, text: &str) -> f64 {
        metrics::width(text, self.size, self.bold)
    }

    fn widest<'t>(&self, texts: impl Iterator<Item = &'t str>) -> f64 {
        texts.map(|t| self.width(t)).fold(0.0, f64::max)
    }

    /// A line of text from `x`, `to` of its width to the left of it, with its middle at `y`.
    fn text(&mut self, text: &str, x: f64, to: f64, y: f64, ink: Rgb) {
        let w = self.width(text);
        if w > 0.0 {
            self.items.push(Item::Text { x: x - w * to, y: y + self.size * 0.35, w, size: self.size, bold: self.bold, color: ink, text: text.to_owned() });
        }
    }

    fn cut(&self, text: &str, room: f64) -> String {
        metrics::cut(text, room, self.size, self.bold)
    }

    fn line(&mut self, (x1, y1): (f64, f64), (x2, y2): (f64, f64), color: Rgb) {
        self.items.push(Item::Line { x1, y1, x2, y2, weight: 1.0, color });
    }

    /// Columns, a line or an area.
    #[allow(clippy::too_many_arguments)]
    fn upright(&mut self, kind: ChartKind, marks: &[Mark], steps: bool, labels: bool, fill: Rgb, axis: &Axis, (x, y, w, h): Frame) -> Result<(), String> {
        let left = x + self.widest(axis.ticks.iter().map(|t| t.1.as_str())) + GAP;
        let (top, bottom) = (y + self.size * if labels { 1.6 } else { 0.6 }, y + h - self.size * 1.9);
        let room = x + w - left;
        let slot = room / marks.len() as f64;
        if slot < LEAST_SLOT || bottom - top < self.size * 2.0 {
            return Err(if slot < LEAST_SLOT { room_for("values", marks.len(), room / LEAST_SLOT) } else { TOO_SMALL.into() });
        }
        let names = self.widest(marks.iter().map(|m| m.name.as_str())) + GAP;
        // A name with less room than this is cut to nothing one can read.
        if !steps && slot < names.min(self.size * 3.0) {
            return Err(room_for("names", marks.len(), room / names.min(self.size * 3.0)));
        }
        let up = |v: f64| bottom - axis.at(v) * (bottom - top);
        // As many ticks as have room for their texts.
        let every = (self.size * 1.4 * (axis.ticks.len() - 1) as f64 / (bottom - top)).ceil().max(1.0) as usize;
        for (v, text) in &axis.ticks {
            if (v / (axis.ticks[1].0 - axis.ticks[0].0)).round() as i64 % every as i64 == 0 {
                self.line((left, up(*v)), (x + w, up(*v)), GRID);
                self.text(text, left - GAP, 1.0, up(*v), self.ink);
            }
        }
        let middle = |i: usize| left + slot * (i as f64 + 0.5);
        let zero = up(0.0);
        if kind == ChartKind::Column {
            let wide = (slot * 0.7).min(48.0);
            for (i, m) in marks.iter().enumerate() {
                let (a, b) = (up(m.value).min(zero), up(m.value).max(zero));
                self.items.push(Item::Rect { x: middle(i) - wide / 2.0, y: a, w: wide, h: b - a, fill: Some(fill), stroke: None });
            }
        } else {
            let points: Vec<(f64, f64)> = marks.iter().enumerate().map(|(i, m)| (middle(i), up(m.value))).collect();
            if kind == ChartKind::Area {
                let mut around = points.clone();
                around.extend([(middle(marks.len() - 1), zero), (middle(0), zero)]);
                self.items.push(Item::Path { points: around, fill: Some(blend(fill, WHITE, 0.25)), stroke: None });
            }
            // A line of one point is a dot, and few points are told apart by theirs.
            if slot >= 12.0 {
                for (px, py) in &points {
                    self.items.push(Item::Path { points: arc((*px, *py), 2.5, 0.0, 360.0), fill: Some(fill), stroke: None });
                }
            }
            self.items.push(Item::Path { points, fill: None, stroke: Some((2.0, fill)) });
        }
        self.line((left, zero), (x + w, zero), self.ink);
        if labels && marks.iter().all(|m| self.width(&m.text) <= slot - 2.0) {
            for (i, m) in marks.iter().enumerate() {
                // Away from the line: under a point lower than the ones beside it, else above.
                let near: Vec<f64> = [i.checked_sub(1), Some(i + 1)].into_iter().flatten().filter_map(|n| marks.get(n)).map(|n| n.value).collect();
                let under = if kind == ChartKind::Column { m.value < 0.0 } else { near.iter().sum::<f64>() > m.value * near.len() as f64 };
                self.text(&m.text, middle(i), 0.5, up(m.value) + if under { self.size } else { -0.9 * self.size }, self.ink);
            }
        }
        let every = if steps { (names.min(self.size * 7.0) / slot).ceil().max(1.0) as usize } else { 1 };
        for (i, m) in marks.iter().enumerate().step_by(every) {
            let name = self.cut(&m.name, slot * every as f64 - 2.0);
            // The first and last ones stay in the frame.
            let half = self.width(&name) / 2.0;
            let at = middle(i).min(x + w - half).max(x + half);
            self.text(&name, at, 0.5, y + h - self.size * 0.6, self.ink);
        }
        Ok(())
    }

    /// A row for each category, from the top.
    fn bars(&mut self, marks: &[Mark], labels: bool, fill: Rgb, axis: &Axis, (x, y, w, h): Frame) -> Result<(), String> {
        let slot = h / marks.len() as f64;
        if slot < self.size * 1.15 {
            return Err(room_for("values", marks.len(), h / (self.size * 1.15)));
        }
        let names = self.widest(marks.iter().map(|m| m.name.as_str())).min(w * 0.35);
        let values = if labels { self.widest(marks.iter().map(|m| m.text.as_str())) + GAP } else { 0.0 };
        let below = if marks.iter().any(|m| m.value < 0.0) { values } else { 0.0 };
        let (left, right) = (x + names + GAP + below, x + w - values);
        if right - left < 20.0 {
            return Err(TOO_SMALL.into());
        }
        // The longest bar takes the whole width: its own value is written, so it needs no axis.
        let (lo, hi) = marks.iter().fold((0.0, 0.0), |(a, b): (f64, f64), m| (a.min(m.value), b.max(m.value)));
        let (lo, hi) = if labels && hi > lo { (lo, hi) } else { (axis.ticks[0].0, axis.ticks[axis.ticks.len() - 1].0) };
        let across = |v: f64| left + (v - lo) / (hi - lo) * (right - left);
        let zero = across(0.0);
        let thick = (slot * 0.7).min(28.0);
        for (i, m) in marks.iter().enumerate() {
            let middle = y + slot * (i as f64 + 0.5);
            let (a, b) = (across(m.value).min(zero), across(m.value).max(zero));
            self.items.push(Item::Rect { x: a, y: middle - thick / 2.0, w: b - a, h: thick, fill: Some(fill), stroke: None });
            let name = self.cut(&m.name, names);
            self.text(&name, x + names, 1.0, middle, self.ink);
            if labels {
                let (at, to) = if m.value < 0.0 { (a - GAP, 1.0) } else { (b + GAP, 0.0) };
                self.text(&m.text, at, to, middle, self.ink);
            }
        }
        self.line((zero, y), (zero, y + h), self.ink);
        Ok(())
    }

    /// The parts of a whole, with a legend beside the ring or, in a tall frame, under it.
    fn donut(&mut self, marks: &[Mark], labels: bool, (x, y, w, h): Frame) -> Result<(), String> {
        let colors = palette(Scheme::Spectrum);
        if marks.len() > colors.len() {
            return Err(format!("A donut shows {} values at most, and this one has {}. Use bars.", colors.len(), marks.len()));
        }
        if marks.iter().any(|m| m.value < 0.0) {
            return Err("A donut cannot show a value below zero. Use bars.".into());
        }
        let sum: f64 = marks.iter().map(|m| m.value).sum();
        if sum <= 0.0 {
            return Err("The values of the donut add up to zero.".into());
        }
        let leading = self.size * 1.6;
        let legend = leading * marks.len() as f64;
        let beside = w >= h;
        let across = if beside { h.min(w * 0.5) } else { (h - legend - GAP * 2.0).min(w) };
        if across < 40.0 || (beside && legend > h) {
            return Err(room_for("values", marks.len(), if beside { h } else { h - 40.0 } / leading));
        }
        let (centre, out) = ((if beside { x + across / 2.0 } else { x + w / 2.0 }, y + if beside { h / 2.0 } else { across / 2.0 }), across / 2.0);
        // A ring wide enough for its shares, as far as it stays a ring.
        let within = (out * 0.6).min(out - self.width("100%") - GAP).max(out * 0.3);
        let mut from = -90.0;
        for (m, fill) in marks.iter().zip(&colors) {
            let sweep = m.value / sum * 360.0;
            if sweep > 0.0 {
                let mut points = arc(centre, out, from, sweep);
                points.extend(arc(centre, within, from, sweep).into_iter().rev());
                self.items.push(Item::Path { points, fill: Some(*fill), stroke: Some((1.5, WHITE)) });
                let share = format!("{:.0}%", sweep / 3.6);
                let (half, r): (f64, f64) = ((from + sweep / 2.0).to_radians(), (out + within) / 2.0);
                if labels && self.width(&share) <= out - within - 2.0 && sweep.to_radians() * r >= self.size * 1.6 {
                    self.text(&share, centre.0 + r * half.cos(), 0.5, centre.1 + r * half.sin(), ink_on_mark(*fill, 1.0, WHITE));
                }
                from += sweep;
            }
        }
        let (left, top) = if beside { (x + across + GAP * 3.0, y + (h - legend) / 2.0) } else { (x, y + across + GAP * 2.0) };
        for (i, (m, fill)) in marks.iter().zip(&colors).enumerate() {
            let middle = top + leading * (i as f64 + 0.5);
            let swatch = self.size * 0.8;
            self.items.push(Item::Rect { x: left, y: middle - swatch / 2.0, w: swatch, h: swatch, fill: Some(*fill), stroke: None });
            self.text(&m.text, x + w, 1.0, middle, self.ink);
            let name = self.cut(&m.name, x + w - left - swatch - GAP * 2.0 - self.width(&m.text));
            self.text(&name, left + swatch + GAP, 0.0, middle, self.ink);
        }
        Ok(())
    }
}

/// The points of an arc, close enough to print round: an angle of 4° at most between two.
fn arc((cx, cy): (f64, f64), r: f64, from: f64, sweep: f64) -> Vec<(f64, f64)> {
    let parts = (sweep / 4.0).ceil().max(1.0) as usize;
    (0..=parts)
        .map(|i| {
            let a = (from + sweep * i as f64 / parts as f64).to_radians();
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}
