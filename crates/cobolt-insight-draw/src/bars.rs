// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The column and bar charts: one bar per category, stacked by the Stack by values, the Reference as
//! a dashed rule across each slot, and the values over the bars when there is one series. Bars grow
//! from the baseline on enter. Each bar is placed by `cobolt_insight::shapes::bar_rect`, as a stack of the
//! player's own bar charts is.

use std::fmt::Write as _;

use cobolt_insight::shapes::bar_rect;
use cobolt_insight::player::Answered;

use super::axes::frame;
use super::{esc, full, label, num, rgb, text_width, Cx, Grid, Scale};

pub(super) fn draw(cx: &Cx, a: &Answered, horizontal: bool) -> Result<String, String> {
    let real = Grid::of(cx, a)?;
    let shown = Grid::of(cx, a)?.framed(cx);
    let stacked = real.series.len() > 1;
    let n = real.cats.len();
    let k = real.series.len();

    // The axis holds every stack's ends (from the real values, so it does not move while bars grow) and the Reference.
    let mut extent: Vec<f64> = Vec::new();
    for ci in 0..n {
        let (mut pos, mut neg) = (0.0, 0.0);
        for si in 0..k {
            let v = real.values[si][ci].unwrap_or(0.0);
            if stacked {
                if v >= 0.0 {
                    pos += v;
                } else {
                    neg += v;
                }
            } else {
                extent.push(v);
            }
        }
        extent.extend([pos, neg]);
        if let Some(r) = real.reference.as_ref().and_then(|r| r[ci]) {
            extent.push(r);
        }
    }
    let scale = Scale::of(extent, if horizontal { (cx.w / 90.0).clamp(2.0, 6.0) as usize } else { (cx.h / 50.0).clamp(2.0, 6.0) as usize }).signed(real.sign);
    let fr = frame(cx, &real, &scale, horizontal);
    let plot = fr.plot;
    let (x0, y0, x1, y1) = plot;
    let p = cx.paint;

    let mut out = cx.svg_open(if horizontal { "bar" } else { "column" });
    out.push_str(&cx.defs(k));
    out.push_str(&fr.markup);
    out.push_str(&cx.marks_open());
    // Labels follow their bars, or go over the whole group when it glows or throws a shadow.
    let mut labels = String::new();
    let zero = scale.frac(0.0);
    for ci in 0..n {
        let cat = &real.cats[ci];
        let (mut pos, mut neg) = (0.0, 0.0);
        for si in 0..k {
            let (Some(v), Some(real_v)) = (shown.values[si][ci], real.values[si][ci]) else { continue };
            let (base, top) = if stacked {
                let base = if v >= 0.0 { pos } else { neg };
                if v >= 0.0 {
                    pos += v;
                } else {
                    neg += v;
                }
                (scale.frac(base), scale.frac(base + v))
            } else {
                (zero, scale.frac(v))
            };
            // One bar to a category, of one series or of several stacked: in the middle of its slot, where its label is.
            let (x, y, bw, bh) = bar_rect(plot, horizontal, true, k, n, base, top, si, ci);
            let tip = if stacked { format!("{cat} · {}: {}{}", real.series[si], full(real_v), real.sign) } else { format!("{cat}: {}{}", full(real_v), real.sign) };
            let _ = write!(
                out,
                "<rect data-key=\"{}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"{}\"{}{}><title>{}</title></rect>",
                esc(cat),
                num(x),
                num(y),
                num(bw.max(0.0)),
                num(bh.max(0.0)),
                p.marks.corner(bw, bh),
                p.fill(si),
                p.marks.fill_opacity(),
                cx.class("pr-iv-mark", cat),
                esc(&tip)
            );
            // The value at the bar's end, when there is one series and room for it.
            let said = shown.said[si][ci].unwrap_or(real_v);
            if !stacked && cx.visual.labels && n <= 24 {
                let to = if p.marks.effects() { &mut labels } else { &mut out };
                if horizontal {
                    let (end, anchor) = if v >= 0.0 { (x + bw + 4.0, "start") } else { (x - 4.0, "end") };
                    let s = scale.value_label(said, 10.0, if v >= 0.0 { cx.w - 4.0 - end } else { end - x0 });
                    // A bar that leaves its number no room beside it, and has it inside, carries it at its end.
                    let whole = format!("{}{}", full(said), real.sign);
                    let wide = text_width(&whole, 10.0);
                    if bh >= 12.0 && v >= 0.0 && end + wide > cx.w - 4.0 && bw >= wide + 12.0 {
                        let (ink, class) = cx.text_on("pr-iv-label", cat, si);
                        to.push_str(&label(x + bw - 6.0, y + bh / 2.0 + 3.5, "end", 10.0, ink, &whole, &class));
                    } else if bh >= 10.0 && (v < 0.0 || end + text_width(&s, 10.0) <= cx.w - 4.0) {
                        let (ink, class) = cx.text("pr-iv-label", cat);
                        to.push_str(&label(end, y + bh / 2.0 + 3.5, anchor, 10.0, ink, &s, &class));
                    }
                } else if let Some(s) = Some(scale.value_label(said, 10.0, bw + 6.0)).filter(|s| text_width(s, 10.0) <= bw + 6.0) {
                    let ty = if v >= 0.0 { y - 4.0 } else { y + bh + 11.0 };
                    if ty > y0 - 5.0 && ty < y1 + 12.0 {
                        let (ink, class) = cx.text("pr-iv-label", cat);
                        to.push_str(&label(x + bw / 2.0, ty, "middle", 10.0, ink, &s, &class));
                    }
                }
            }
        }
        // The Reference across the category's slot.
        if let (Some(r), Some(rv)) = (shown.reference.as_ref().and_then(|r| r[ci]), real.reference.as_ref().and_then(|r| r[ci])) {
            let f = scale.frac(r);
            let tip = format!("{cat} · {}: {}{}", real.reference_label, full(rv), real.reference_sign);
            let (ax, ay, bx, by) = if horizontal {
                let slot = (y1 - y0) / n as f64;
                let x = x0 + f * (x1 - x0);
                (x, y0 + ci as f64 * slot + slot * 0.12, x, y0 + (ci + 1) as f64 * slot - slot * 0.12)
            } else {
                let slot = (x1 - x0) / n as f64;
                let y = y1 - f * (y1 - y0);
                (x0 + ci as f64 * slot + slot * 0.12, y, x0 + (ci + 1) as f64 * slot - slot * 0.12, y)
            };
            let _ = write!(
                out,
                "<line data-key=\"{}\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"2\" stroke-dasharray=\"4 3\"{}><title>{}</title></line>",
                esc(cat),
                num(ax),
                num(ay),
                num(bx),
                num(by),
                rgb(p.ink),
                cx.class("pr-iv-reference", cat),
                esc(&tip)
            );
        }
    }
    out.push_str("</g>");
    out.push_str(&labels);
    out.push_str("</svg>");
    Ok(out)
}
