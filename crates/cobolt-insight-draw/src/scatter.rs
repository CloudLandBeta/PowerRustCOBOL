// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The scatter: a dot per Axis value (and Stack by value, which gives the colors), its Value across and its Reference
//! up; with a Size measure, a bubble whose area is the Size. The axes hold the values, not zero, and carry the two
//! measures' names. A dot is named beside it, or in it, where nothing else is. Dots grow in their place on enter; on an
//! update each moves from its old place and size to its new ones.

use std::fmt::Write as _;

use cobolt_insight::player::Answered;

use super::{column, esc, fit, full, label, legend, measured, num, number, rgb, text, text_width, Cx, Scale};

const SIZE: f64 = 11.0;
const NAME: f64 = 10.0;
/// A dot's radius without a Size, and the smallest bubble's.
const DOT: f64 = 6.0;
const SMALLEST: f64 = 5.0;

#[derive(Clone)]
struct Point {
    cat: String,
    series: usize,
    x: f64,
    y: f64,
    size: Option<f64>,
}

/// The points of `a` whose Value and Reference are both there, and the series.
fn points(cx: &Cx, a: &Answered) -> Result<(Vec<Point>, Vec<String>), String> {
    let v = cx.visual;
    let d = column(a, v.dim.as_deref().ok_or("Choose the visual's Axis.")?)?;
    let mx = measured(v, a, v.measure.as_deref().ok_or("Choose the visual's Value across.")?)?;
    let my = measured(v, a, v.measure2.as_deref().ok_or("Choose the visual's Value up.")?)?;
    let d2 = v.dim2.as_deref().map(|n| column(a, n)).transpose()?;
    let ms = v.measure3.as_deref().map(|n| measured(v, a, n)).transpose()?;
    let mut series: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for row in &a.rows {
        let name = d2.map(|i| text(&row[i])).unwrap_or_default();
        let si = series.iter().position(|s| *s == name).unwrap_or_else(|| {
            series.push(name);
            series.len() - 1
        });
        if let (Some(x), Some(y)) = (number(&row[mx]), number(&row[my])) {
            out.push(Point { cat: text(&row[d]), series: si, x, y, size: ms.and_then(|i| number(&row[i])) });
        }
    }
    Ok((out, series))
}

/// Two boxes (`x0, y0, x1, y1`) share some room.
fn meet(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

pub(super) fn draw(cx: &Cx, a: &Answered) -> Result<String, String> {
    let (real, series) = points(cx, a)?;
    let before = cx.motion.previous.and_then(|p| points(cx, p).ok());
    let v = cx.visual;
    let named = |slot: &Option<String>| slot.as_deref().map(|n| cx.named(n)).unwrap_or_default();
    let (xn, yn, sn) = (named(&v.measure), named(&v.measure2), named(&v.measure3));
    let (w, h, p) = (cx.w, cx.h, cx.paint);

    let entries: Vec<_> = if v.dim2.is_some() { series.iter().enumerate().map(|(i, s)| (s.clone(), p.known_by(i), false)).collect() } else { Vec::new() };
    let (legend_markup, legend_h) = legend(&entries, 8.0, 4.0, w - 16.0, p.ink);
    // The vertical measure's name over its axis, the horizontal one's under its own.
    let (top, bottom) = (8.0 + legend_h + SIZE + 12.0, h - 8.0 - 2.0 * SIZE - 12.0);
    let largest = real.iter().filter_map(|q| q.size).fold(0.0, f64::max);
    let widest = if largest > 0.0 { ((w.min(bottom - top)) * 0.12).clamp(SMALLEST, 34.0) } else { DOT };
    let radius = |s: Option<f64>| match s {
        _ if largest <= 0.0 => DOT,
        Some(s) if s > 0.0 => (widest * (s / largest).sqrt()).max(SMALLEST),
        _ => SMALLEST,
    };
    let ys = Scale::around(real.iter().map(|q| q.y), 1.3 * widest / (bottom - top).max(1.0), (h / 50.0).clamp(2.0, 6.0) as usize);
    let tick_w = ys.ticks.iter().map(|t| text_width(&ys.tick(*t), SIZE)).fold(0.0, f64::max);
    let x0 = 8.0 + tick_w + 6.0;
    let xs = Scale::around(real.iter().map(|q| q.x), 1.3 * widest / (w - x0 - 14.0).max(1.0), (w / 90.0).clamp(2.0, 6.0) as usize);
    // The last number is centred on the end of the axis: half of it is past it.
    let x1 = w - 6.0 - xs.ticks.last().map_or(0.0, |t| text_width(&xs.tick(*t), SIZE)) / 2.0;
    let x_of = |v: f64| x0 + xs.frac(v) * (x1 - x0);
    let y_of = |v: f64| bottom - ys.frac(v) * (bottom - top);

    let mut out = cx.svg_open("scatter");
    out.push_str(&cx.defs(series.len()));
    out.push_str(&legend_markup);
    out.push_str("<g class=\"pr-iv-axis\">");
    let line = |out: &mut String, a: (f64, f64), b: (f64, f64), strong: bool| {
        let _ = write!(out, "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>", num(a.0), num(a.1), num(b.0), num(b.1), rgb(if strong { p.muted } else { p.rule }));
    };
    for t in &ys.ticks {
        let y = y_of(*t);
        line(&mut out, (x0, y), (x1, y), t.abs() < 1e-12);
        out.push_str(&label(x0 - 6.0, y + SIZE * 0.35, "end", SIZE, p.muted, &ys.tick(*t), ""));
    }
    for t in &xs.ticks {
        let x = x_of(*t);
        line(&mut out, (x, top), (x, bottom), t.abs() < 1e-12);
        out.push_str(&label(x, bottom + SIZE + 6.0, "middle", SIZE, p.muted, &xs.tick(*t), ""));
    }
    out.push_str(&label(8.0, top - 11.0, "start", SIZE, p.ink, &fit(&yn, SIZE, w - 16.0), ""));
    out.push_str(&label((x0 + x1) / 2.0, h - 6.0, "middle", SIZE, p.ink, &fit(&xn, SIZE, x1 - x0), ""));
    out.push_str("</g>");

    // Where each dot is in this frame, the largest first, so that no dot hides a smaller one.
    let n = real.len();
    let mut dots: Vec<(usize, f64, f64, f64)> = real
        .iter()
        .enumerate()
        .map(|(i, q)| {
            let along = cx.eased(i, n);
            let was = before.as_ref().and_then(|(b, s)| b.iter().find(|b| b.cat == q.cat && s[b.series] == series[q.series]));
            let to = (x_of(q.x), y_of(q.y), radius(q.size));
            let from = was.map_or((to.0, to.1, 0.0), |b| (x_of(b.x), y_of(b.y), radius(b.size)));
            let mix = |a: f64, b: f64| a + (b - a) * along;
            (i, mix(from.0, to.0), mix(from.1, to.1), mix(from.2, to.2).max(0.0))
        })
        .collect();
    dots.sort_by(|a, b| b.3.total_cmp(&a.3).then(a.0.cmp(&b.0)));
    out.push_str(&cx.marks_open());
    for (i, x, y, r) in &dots {
        let q = &real[*i];
        let mut tip = q.cat.clone();
        if v.dim2.is_some() {
            let _ = write!(tip, " · {}", series[q.series]);
        }
        let _ = write!(tip, ": {xn} {}, {yn} {}", full(q.x), full(q.y));
        if let Some(s) = q.size {
            let _ = write!(tip, ", {sn} {}", full(s));
        }
        // The ring in the card's color parts dots that overlap.
        let _ = write!(
            out,
            "<circle data-key=\"{}\" cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.5\"{}{}><title>{}</title></circle>",
            esc(&q.cat),
            num(*x),
            num(*y),
            num(*r),
            p.fill(q.series),
            rgb(p.card),
            p.marks.fill_opacity(),
            cx.class("pr-iv-mark", &q.cat),
            esc(&tip)
        );
    }
    out.push_str("</g>");

    // The names: in the bubble that holds its own, else beside the dot; none where it would cover another dot or name.
    if v.labels && n <= 40 {
        let mut taken: Vec<(f64, f64, f64, f64)> = Vec::new();
        for (i, x, y, r) in &dots {
            let q = &real[*i];
            let tw = text_width(&q.cat, NAME);
            let free = |b: (f64, f64, f64, f64)| b.0 >= x0 && b.2 <= w - 2.0 && b.1 >= top - 4.0 && b.3 <= bottom && !taken.iter().any(|t| meet(*t, b)) && !dots.iter().any(|(j, ox, oy, or)| j != i && meet((ox - or, oy - or, ox + or, oy + or), b));
            let inside = (x - tw / 2.0, y - 6.0, x + tw / 2.0, y + 6.0);
            if tw + 8.0 <= 2.0 * r && *r >= 9.0 && free(inside) {
                let (ink, class) = cx.text_on("pr-iv-label pr-iv-on", &q.cat, q.series);
                out.push_str(&label(*x, y + 3.5, "middle", NAME, ink, &q.cat, &class));
                taken.push(inside);
                continue;
            }
            let spots = [("start", x + r + 4.0, y + 3.5), ("end", x - r - 4.0, y + 3.5), ("middle", *x, y - r - 4.0), ("middle", *x, y + r + 11.0)];
            for (anchor, tx, ty) in spots {
                let left = match anchor {
                    "start" => tx,
                    "end" => tx - tw,
                    _ => tx - tw / 2.0,
                };
                let b = (left, ty - 9.0, left + tw, ty + 3.0);
                if free(b) {
                    let (ink, class) = cx.text("pr-iv-label", &q.cat);
                    out.push_str(&label(tx, ty, anchor, NAME, ink, &q.cat, &class));
                    taken.push(b);
                    break;
                }
            }
        }
    }
    out.push_str("</svg>");
    Ok(out)
}
