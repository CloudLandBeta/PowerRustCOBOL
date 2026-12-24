// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The frame of the column, bar, line and area charts: the legend above the plot, the value axis with
//! its grid, the zero line, and the category labels.

use std::fmt::Write as _;

use super::{fit, label, legend, num, rgb, text_width, Cx, Grid, Scale};

const TICK: f64 = 11.0;
const CAT: f64 = 11.0;

/// A chart's plot and what was drawn round it.
pub(crate) struct Framed {
    /// `x0, y0, x1, y1`.
    pub plot: (f64, f64, f64, f64),
    pub markup: String,
}

/// The legend entries of `g`: each series when there are several, and the Reference, dashed.
pub(crate) fn entries(cx: &Cx, g: &Grid) -> Vec<(String, super::Rgba, bool)> {
    let mut out: Vec<(String, super::Rgba, bool)> = Vec::new();
    if g.series.len() > 1 {
        out.extend(g.series.iter().enumerate().map(|(i, s)| (s.clone(), cx.paint.known_by(i), false)));
    }
    if g.reference.is_some() {
        if out.is_empty() {
            out.push((g.measure.clone(), cx.paint.known_by(0), false));
        }
        out.push((g.reference_label.clone(), cx.paint.ink, true));
    }
    out
}

/// Lay out the frame for `g` on `scale`; `horizontal` puts the categories down the side (the bar chart).
pub(crate) fn frame(cx: &Cx, g: &Grid, scale: &Scale, horizontal: bool) -> Framed {
    let (w, h, p) = (cx.w, cx.h, cx.paint);
    let mut out = String::new();
    let (legend_markup, legend_h) = legend(&entries(cx, g), 8.0, 4.0, w - 16.0, p.ink);
    out.push_str(&legend_markup);
    let top = 8.0 + legend_h;
    let tick_w = scale.ticks.iter().map(|t| text_width(&scale.short(*t), TICK)).fold(0.0, f64::max);
    let plot = if horizontal {
        let cat_w = g.cats.iter().map(|c| text_width(c, CAT)).fold(0.0, f64::max).min(w * 0.35);
        (8.0 + cat_w + 6.0, top, w - 10.0 - tick_w / 2.0, h - 8.0 - TICK - 4.0)
    } else {
        (8.0 + tick_w + 6.0, top + 4.0, w - 10.0, h - 8.0 - CAT - 6.0)
    };
    let (x0, y0, x1, y1) = plot;

    // The value axis: a grid line and a label at each tick, and the zero line darker.
    out.push_str("<g class=\"pr-iv-axis\">");
    for t in &scale.ticks {
        let f = scale.frac(*t);
        let zero = t.abs() < 1e-12;
        let stroke = if zero { p.muted } else { p.rule };
        if horizontal {
            let x = x0 + f * (x1 - x0);
            let _ = write!(out, "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>", num(x), num(y0), num(x), num(y1), rgb(stroke));
            out.push_str(&label(x, y1 + TICK + 3.0, "middle", TICK, p.muted, &scale.short(*t), ""));
        } else {
            let y = y1 - f * (y1 - y0);
            let _ = write!(out, "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>", num(x0), num(y), num(x1), num(y), rgb(stroke));
            out.push_str(&label(x0 - 6.0, y + TICK * 0.35, "end", TICK, p.muted, &scale.short(*t), ""));
        }
    }
    out.push_str("</g>");

    // The categories: under each slot, or beside it; a slot too narrow for its label shows every n-th.
    out.push_str("<g class=\"pr-iv-categories\">");
    if horizontal {
        out.push_str(&row_labels(cx, &g.cats, x0, y0, y1));
    } else {
        out.push_str(&category_labels(cx, &g.cats, x0, x1, y1));
    }
    out.push_str("</g>");
    Framed { plot, markup: out }
}

/// The names `cats` beside their slots, down from `y0` to `y1`, ending at `x0`.
pub(crate) fn row_labels(cx: &Cx, cats: &[String], x0: f64, y0: f64, y1: f64) -> String {
    let slot = (y1 - y0) / cats.len().max(1) as f64;
    let every = (CAT * 1.2 / slot).ceil().max(1.0) as usize;
    let named = cats.iter().enumerate().filter(|(i, _)| i % every == 0);
    named.map(|(i, c)| label(x0 - 6.0, y0 + (i as f64 + 0.5) * slot + CAT * 0.35, "end", CAT, cx.paint.muted, &fit(c, CAT, x0 - 14.0), "")).collect()
}

/// The names `cats` under their slots, from `x0` to `x1`, below `y1`.
pub(crate) fn category_labels(cx: &Cx, cats: &[String], x0: f64, x1: f64, y1: f64) -> String {
    let slot = (x1 - x0) / cats.len().max(1) as f64;
    let widest = cats.iter().map(|c| text_width(c, CAT)).fold(0.0, f64::max);
    let every = ((widest.min(80.0) + 6.0) / slot).ceil().max(1.0) as usize;
    let named = cats.iter().enumerate().filter(|(i, _)| i % every == 0);
    named.map(|(i, c)| label(x0 + (i as f64 + 0.5) * slot, y1 + CAT + 4.0, "middle", CAT, cx.paint.muted, &fit(c, CAT, slot * every as f64 - 4.0), "")).collect()
}
