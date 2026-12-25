// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The geometry of the charts drawn as SVG, in the desktop painter's numbers: the player's own charts
//! (`view/chart_paint.rs`, through `cobolt_forms::chart`, which gives these out again) and an insight's visuals
//! (`cobolt-insight-draw`, spec 117 T22). One copy, so a bar, a curve or a label is placed the same in all of them.

/// How wide `label` is in `font_px` type, as the desktop lays it out.
pub fn category_label_width(label: &str, font_px: f32) -> f32 {
    crate::textmetrics::text_width(label, font_px as f64) as f32
}

/// `label` as it fits in `max_w` px of `font_px` type: whole when it fits, otherwise cut and ended with an
/// ellipsis, and empty when not even one letter and the ellipsis fit.
pub fn fit_category_label(label: &str, font_px: f32, max_w: f32) -> String {
    if category_label_width(label, font_px) <= max_w {
        return label.to_owned();
    }
    let chars: Vec<char> = label.chars().collect();
    (1..chars.len())
        .rev()
        .map(|end| format!("{}…", chars[..end].iter().collect::<String>().trim_end()))
        .find(|s| category_label_width(s, font_px) <= max_w)
        .unwrap_or_default()
}

/// `paint::chart_bar_rect`: where bar `i` of series `si` (of `k`) is drawn in `plot` (`x0, y0, x1, y1`), as
/// `(x, y, w, h)`. `base` and `top` are the bar's ends as fractions of the value axis; `n` is the number of
/// categories.
#[allow(clippy::too_many_arguments)]
pub fn bar_rect(plot: (f64, f64, f64, f64), horizontal: bool, stacked: bool, k: usize, n: usize, base: f64, top: f64, si: usize, i: usize) -> (f64, f64, f64, f64) {
    let (lo, hi) = (base.min(top), base.max(top));
    let (pw, ph) = (plot.2 - plot.0, plot.3 - plot.1);
    let bar_total = pw / n as f64;
    let (bar_w, gap) = if k > 2 && !stacked { (bar_total * 0.76 / k as f64, bar_total * 0.10 / k as f64) } else { (bar_total * 0.38, bar_total * 0.05) };
    let slot_h = ph / n as f64;
    if stacked {
        if horizontal {
            let th = slot_h * 0.6;
            let y = plot.1 + i as f64 * slot_h + (slot_h - th) * 0.5;
            (plot.0 + lo * pw, y, (hi - lo) * pw, th)
        } else {
            let w = bar_total * 0.6;
            let x = plot.0 + i as f64 * bar_total + (bar_total - w) * 0.5;
            (x, plot.3 - hi * ph, w, (hi - lo) * ph)
        }
    } else if horizontal && k > 2 {
        let th = slot_h * 0.76 / k as f64;
        let g = slot_h * 0.10 / k as f64;
        let y = plot.1 + i as f64 * slot_h + g + si as f64 * (th + g);
        (plot.0 + lo * pw, y, (hi - lo) * pw, th)
    } else if horizontal {
        let y = plot.1 + (i as f64 + 0.5 + si as f64 * (0.5 + gap)) / n as f64 * ph - bar_w * 0.5;
        (plot.0 + lo * pw, y, (hi - lo) * pw, bar_w)
    } else {
        let x = plot.0 + (i as f64 * bar_total) + si as f64 * (bar_w + gap) + gap;
        (x, plot.3 - hi * ph, bar_w, (hi - lo) * ph)
    }
}

/// `paint::catmull_rom`: the polyline bent into a spline through its points, `seg` steps to a span.
pub fn catmull_rom(pts: &[(f64, f64)], seg: usize) -> Vec<(f64, f64)> {
    if pts.len() < 3 || seg < 2 {
        return pts.to_vec();
    }
    let n = pts.len();
    let mut out = Vec::with_capacity((n - 1) * seg + 1);
    for i in 0..n - 1 {
        let (p0, p1, p2, p3) = (pts[i.saturating_sub(1)], pts[i], pts[i + 1], pts[(i + 2).min(n - 1)]);
        for s in 0..seg {
            let t = s as f64 / seg as f64;
            let (t2, t3) = (t * t, t * t * t);
            let at = |a: f64, b: f64, c: f64, d: f64| 0.5 * ((2.0 * b) + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (-a + 3.0 * b - 3.0 * c + d) * t3);
            out.push((at(p0.0, p1.0, p2.0, p3.0), at(p0.1, p1.1, p2.1, p3.1)));
        }
    }
    out.push(pts[n - 1]);
    out
}

/// The points of an arc of radius `r` round `(cx, cy)`, from `start_deg` through `sweep_deg` (clockwise on
/// screen, 0° pointing right), one every 4° and never fewer than 48 spans.
pub fn arc_points(cx: f64, cy: f64, r: f64, start_deg: f64, sweep_deg: f64) -> Vec<(f64, f64)> {
    let segments = 48.max((sweep_deg.abs() / 4.0) as usize);
    (0..=segments)
        .map(|k| {
            let a = (start_deg + sweep_deg * (k as f64 / segments as f64)).to_radians();
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}
