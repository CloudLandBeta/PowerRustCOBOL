// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The heatmap: a cell for each Axis value (across) and Stack by value (down), its color the Value's place between the
//! lowest and the highest: one hue, from close to the card to the series' own color. Values on both sides of zero take
//! two hues that meet at zero. A cell with no value is left empty. The scale is above the cells. Cells open from their
//! centre on enter; on an update each moves from its old color to its new one.

use std::fmt::Write as _;

use cobolt_insight::player::Answered;

use super::axes::{category_labels, row_labels};
use super::{compact, contrast, esc, fit, full, label, num, rgb, rgb3, rgba, text_width, Cx, Grid, Rgba};

const SIZE: f64 = 11.0;
pub(super) const VALUE: f64 = 10.0;
/// How much of the hue the lowest value shows: enough to tell it from no value.
const FAINT: f64 = 0.14;
/// The steps of the scale's bar.
const STEPS: usize = 12;

/// The colors of the cells' values.
pub(super) struct Heat {
    pub lo: f64,
    pub hi: f64,
    card: Rgba,
    /// The highest value's color.
    high: Rgba,
    /// The lowest one's, when the values are on both sides of zero.
    low: Option<Rgba>,
}

impl Heat {
    fn of(cx: &Cx, g: &Grid) -> Heat {
        Heat::over(cx, g.values.iter().flatten().flatten().copied())
    }

    pub fn over(cx: &Cx, values: impl Iterator<Item = f64>) -> Heat {
        let (mut lo, mut hi) = (f64::MAX, f64::MIN);
        for v in values.filter(|v| v.is_finite()) {
            lo = lo.min(v);
            hi = hi.max(v);
        }
        if lo > hi {
            (lo, hi) = (0.0, 0.0);
        }
        let p = cx.paint;
        let high = p.known_by(0);
        let mut low = None;
        if lo < 0.0 && hi > 0.0 {
            // The palette's color furthest from the first, and a scale as long on both sides of zero.
            let far = |c: &Rgba| (0..3).map(|i| (c[i] as f64 - high[i] as f64).powi(2)).sum::<f64>();
            low = p.palette.iter().max_by(|a, b| far(a).total_cmp(&far(b))).copied();
            hi = hi.max(-lo);
            lo = -hi;
        }
        Heat { lo, hi, card: p.card, high, low }
    }

    pub fn at(&self, v: f64) -> Rgba {
        let (hue, strength) = match self.low {
            Some(low) => (if v < 0.0 { low } else { self.high }, v.abs() / self.hi),
            None if self.hi > self.lo => (self.high, (v - self.lo) / (self.hi - self.lo)),
            None => (self.high, 1.0),
        };
        rgba(contrast::blend(rgb3(hue), rgb3(self.card), FAINT + (1.0 - FAINT) * strength.clamp(0.0, 1.0)))
    }
}

/// The scale above the picture: the measure, the lowest value, its colors, the highest.
pub(super) fn scale(cx: &Cx, heat: &Heat, measure: &str, sign: &str) -> String {
    let (w, p) = (cx.w, cx.paint);
    let (lo, hi) = (format!("{}{sign}", compact(heat.lo)), format!("{}{sign}", compact(heat.hi)));
    let name = fit(measure, SIZE, (w - 16.0 - 90.0 - text_width(&lo, SIZE) - text_width(&hi, SIZE)).max(0.0));
    let mut out = String::from("<g class=\"pr-iv-legend\">");
    let mut x = 8.0;
    if name.chars().count() > 1 {
        out.push_str(&label(x, 16.0, "start", SIZE, p.ink, &name, ""));
        x += text_width(&name, SIZE) + 10.0;
    }
    out.push_str(&label(x, 16.0, "start", SIZE, p.muted, &lo, ""));
    x += text_width(&lo, SIZE) + 5.0;
    if heat.hi > heat.lo {
        for i in 0..STEPS {
            let v = heat.lo + (heat.hi - heat.lo) * i as f64 / (STEPS - 1) as f64;
            let _ = write!(out, "<rect x=\"{}\" y=\"7\" width=\"5.5\" height=\"10\" fill=\"{}\"/>", num(x + i as f64 * 5.0), rgb(heat.at(v)));
        }
        out.push_str(&label(x + STEPS as f64 * 5.0 + 5.5, 16.0, "start", SIZE, p.muted, &hi, ""));
    }
    out.push_str("</g>");
    out
}

/// `v` in full when that fits `room`, else short, else nothing.
pub(super) fn said(v: f64, sign: &str, room: f64) -> Option<String> {
    [full(v), compact(v)].into_iter().map(|s| s + sign).find(|s| text_width(s, VALUE) <= room)
}

pub(super) fn draw(cx: &Cx, a: &Answered) -> Result<String, String> {
    if cx.visual.dim2.is_none() {
        return Err("Choose the visual's Rows.".into());
    }
    let g = Grid::of(cx, a)?.in_order(cx, a)?;
    let before = cx.motion.previous.and_then(|p| Grid::of(cx, p).ok());
    let heat = Heat::of(cx, &g);
    let (w, h, p) = (cx.w, cx.h, cx.paint);
    let (n, k) = (g.cats.len(), g.series.len());

    let mut out = cx.svg_open("heatmap");
    // Its cells' colors are their values: a look's gradients are not drawn on them, its shadow and glow are.
    out.push_str(&cx.defs(0));

    out.push_str(&scale(cx, &heat, &g.measure, g.sign));

    let side = g.series.iter().map(|s| text_width(s, SIZE)).fold(0.0, f64::max).min(w * 0.3);
    let plot = (8.0 + side + 6.0, 26.0, w - 8.0, h - 8.0 - SIZE - 6.0);
    let (x0, y0, x1, y1) = plot;
    let (cw, ch) = ((x1 - x0) / n.max(1) as f64, (y1 - y0) / k.max(1) as f64);
    out.push_str("<g class=\"pr-iv-categories\">");
    out.push_str(&category_labels(cx, &g.cats, x0, x1, y1));
    out.push_str(&row_labels(cx, &g.series, x0, y0, y1));
    out.push_str("</g>");

    out.push_str(&cx.marks_open());
    let mut labels = String::new();
    for ci in 0..n {
        let cat = &g.cats[ci];
        let along = cx.eased(ci, n).clamp(0.0, 1.0);
        for si in 0..k {
            let Some(v) = g.values[si][ci] else { continue };
            let was = before.as_ref().and_then(|b| b.get(&g.series[si], cat));
            // A new cell opens; one that was there changes color.
            let open = if was.is_some() { 1.0 } else { along };
            let color = heat.at(was.map_or(v, |b| b + (v - b) * along));
            let (rw, rh) = ((cw - 2.0).max(0.5) * open, (ch - 2.0).max(0.5) * open);
            let (mx, my) = (x0 + (ci as f64 + 0.5) * cw, y0 + (si as f64 + 0.5) * ch);
            let _ = write!(
                out,
                "<rect data-key=\"{}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"{}\"{}{}><title>{}</title></rect>",
                esc(cat),
                num(mx - rw / 2.0),
                num(my - rh / 2.0),
                num(rw),
                num(rh),
                p.marks.corner(rw, rh),
                rgb(color),
                p.marks.fill_opacity(),
                cx.class("pr-iv-mark", cat),
                esc(&format!("{cat} · {}: {}{}", g.series[si], full(v), g.sign))
            );
            if cx.visual.labels && rh >= VALUE + 4.0 {
                if let Some(s) = said(cx.count_at(was, v, ci, n), g.sign, rw - 6.0) {
                    let (ink, class) = cx.text_over("pr-iv-label pr-iv-on", cat, &[(color, p.marks.opacity)]);
                    let to = if p.marks.effects() { &mut labels } else { &mut out };
                    to.push_str(&label(mx, my + 3.5, "middle", VALUE, ink, &s, &class));
                }
            }
        }
    }
    out.push_str("</g>");
    out.push_str(&labels);
    out.push_str("</svg>");
    Ok(out)
}
