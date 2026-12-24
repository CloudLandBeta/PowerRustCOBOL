// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The 3D columns: a box for each Axis value (across) and Stack by value (in rows from the front to the back), its
//! height the Value, on a floor at zero before a wall with the value axis. The boxes are drawn from the back to the
//! front, each with its top lighter and its side darker. A box carries its value on its front where no other box
//! covers it; every box says its own under the pointer. Boxes rise from the floor on enter.

use std::fmt::Write as _;

use cobolt_insight::player::Answered;

use super::axes::{category_labels, entries};
use super::{contrast, esc, full, label, legend, num, rgb, rgb3, text_width, Cx, Grid, Scale};

const TICK: f64 = 11.0;
const VALUE: f64 = 10.0;
/// How much of its place a box takes, across and in depth.
const FILL: f64 = 0.62;

type At = (f64, f64);

fn poly(points: &[At]) -> String {
    points.iter().map(|(x, y)| format!("{},{}", num(*x), num(*y))).collect::<Vec<_>>().join(" ")
}

/// The box round `points`: `x0, y0, x1, y1`.
fn bounds(points: &[At]) -> (f64, f64, f64, f64) {
    points.iter().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |b, (x, y)| (b.0.min(*x), b.1.min(*y), b.2.max(*x), b.3.max(*y)))
}

pub(super) fn draw(cx: &Cx, a: &Answered) -> Result<String, String> {
    if cx.visual.dim2.is_none() {
        return Err("Choose the visual's Rows.".into());
    }
    let real = Grid::of(cx, a)?.in_order(cx, a)?;
    let shown = Grid::of(cx, a)?.in_order(cx, a)?.framed(cx);
    let (w, h, p) = (cx.w, cx.h, cx.paint);
    let (n, k) = (real.cats.len(), real.series.len());
    let scale = Scale::of(real.values.iter().flatten().filter_map(|v| *v), (h / 60.0).clamp(2.0, 5.0) as usize);

    let (legend_markup, legend_h) = legend(&entries(cx, &real), 8.0, 4.0, w - 16.0, p.ink);
    let top = 12.0 + legend_h;
    let tick_w = scale.ticks.iter().map(|t| text_width(&scale.short(*t), TICK)).fold(0.0, f64::max);
    let (x0, x1, y1) = (8.0 + tick_w + 6.0, w - 10.0, h - 8.0 - TICK - 6.0);
    // How far the back is from the front, on the picture.
    let dx = ((x1 - x0) * 0.24).min((y1 - top) * 0.55).min(k as f64 * 26.0).max(0.0);
    let dy = dx * 0.6;
    let (wide, high) = (x1 - x0 - dx, y1 - top - dy);
    // `x` pixels along the front, the value `v`, and `z` from the front (0) to the back (1).
    let at = |x: f64, v: f64, z: f64| -> At { (x0 + x + dx * z, y1 - scale.frac(v) * high - dy * z) };

    let mut out = cx.svg_open("bar3d");
    out.push_str(&cx.defs(k));
    out.push_str(&legend_markup);
    out.push_str("<g class=\"pr-iv-axis\">");
    let floor = contrast::blend(rgb3(p.ink), rgb3(p.card), 0.07);
    let _ = write!(out, "<polygon points=\"{}\" fill=\"{}\"/>", poly(&[at(0.0, 0.0, 0.0), at(wide, 0.0, 0.0), at(wide, 0.0, 1.0), at(0.0, 0.0, 1.0)]), contrast::hex(floor));
    for t in &scale.ticks {
        // Along the left wall, then across the back one.
        let zero = t.abs() < 1e-12;
        let _ = write!(out, "<polyline points=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"1\"/>", poly(&[at(0.0, *t, 0.0), at(0.0, *t, 1.0), at(wide, *t, 1.0)]), rgb(if zero { p.muted } else { p.rule }));
        let (x, y) = at(0.0, *t, 0.0);
        out.push_str(&label(x - 6.0, y + TICK * 0.35, "end", TICK, p.muted, &scale.short(*t), ""));
    }
    out.push_str("</g><g class=\"pr-iv-categories\">");
    out.push_str(&category_labels(cx, &real.cats, x0, x0 + wide, y1));
    out.push_str("</g>");

    // The boxes in the order they are drawn: the back row first, each row from the left.
    struct Solid {
        si: usize,
        ci: usize,
        value: f64,
        said: f64,
        outline: [At; 6],
        front: [At; 2],
        top: [At; 4],
        side: [At; 4],
    }
    let slot = wide / n.max(1) as f64;
    let bw = (slot * FILL).min(48.0);
    let mut solids = Vec::with_capacity(n * k);
    for si in (0..k).rev() {
        let (z0, z1) = ((si as f64 + (1.0 - FILL) / 2.0) / k as f64, (si as f64 + (1.0 + FILL) / 2.0) / k as f64);
        for ci in 0..n {
            let (Some(v), Some(value)) = (shown.values[si][ci], real.values[si][ci]) else { continue };
            let (lo, hi) = (v.min(0.0), v.max(0.0));
            let (l, r) = ((ci as f64 + 0.5) * slot - bw / 2.0, (ci as f64 + 0.5) * slot + bw / 2.0);
            solids.push(Solid {
                si,
                ci,
                value,
                said: shown.said[si][ci].unwrap_or(value),
                outline: [at(l, lo, z0), at(l, hi, z0), at(l, hi, z1), at(r, hi, z1), at(r, lo, z1), at(r, lo, z0)],
                front: [at(l, hi, z0), at(r, lo, z0)],
                top: [at(l, hi, z0), at(l, hi, z1), at(r, hi, z1), at(r, hi, z0)],
                side: [at(r, hi, z0), at(r, hi, z1), at(r, lo, z1), at(r, lo, z0)],
            });
        }
    }
    out.push_str(&cx.marks_open());
    let mut labels = String::new();
    for (i, s) in solids.iter().enumerate() {
        let cat = &real.cats[s.ci];
        // One outline answers the pointer; the two shades over it let the pointer through.
        let _ = write!(
            out,
            "<g data-key=\"{}\"{}><polygon points=\"{}\" fill=\"{}\"{}><title>{}</title></polygon><polygon points=\"{}\" fill=\"#ffffff\" fill-opacity=\"0.28\" pointer-events=\"none\"/><polygon points=\"{}\" fill=\"#000000\" fill-opacity=\"0.26\" pointer-events=\"none\"/></g>",
            esc(cat),
            cx.class("pr-iv-mark", cat),
            poly(&s.outline),
            p.fill(s.si),
            p.marks.fill_opacity(),
            esc(&format!("{cat} · {}: {}", real.series[s.si], full(s.value))),
            poly(&s.top),
            poly(&s.side)
        );
        if !cx.visual.labels {
            continue;
        }
        let ((fx, fy), (rx, by)) = (s.front[0], s.front[1]);
        let words = scale.value_label(s.said, VALUE, bw - 6.0);
        let half = text_width(&words, VALUE) / 2.0;
        let mid = (fx + rx) / 2.0;
        let room = (mid - half, fy + 2.0, mid + half, fy + 15.0);
        let covered = solids[i + 1..].iter().any(|o| {
            let b = bounds(&o.outline);
            room.0 < b.2 && b.0 < room.2 && room.1 < b.3 && b.1 < room.3
        });
        if by - fy >= 16.0 && half * 2.0 <= bw - 6.0 && !covered {
            let (ink, class) = cx.text_on("pr-iv-label pr-iv-on", cat, s.si);
            let to = if p.marks.effects() { &mut labels } else { &mut out };
            to.push_str(&label(mid, fy + 12.0, "middle", VALUE, ink, &words, &class));
        }
    }
    out.push_str("</g>");
    out.push_str(&labels);
    out.push_str("</svg>");
    Ok(out)
}
