// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The donut: a slice per category (the Stack by values added up), its share on the slice when it is
//! wide enough, the total in the middle, and a legend beside it on a wide card or below it on a narrow
//! one. The ring sweeps round on enter; on an update each slice's share moves to its new one.

use std::fmt::Write as _;

use cobolt_insight::shapes::arc_points;
use cobolt_insight::player::Answered;

use super::{compact, esc, full, label, legend, num, rgb, Cx, Grid, Rgba};

/// Each category's total, positive values only (a slice cannot be negative).
fn totals(g: &Grid) -> Vec<f64> {
    (0..g.cats.len()).map(|ci| g.values.iter().filter_map(|s| s[ci]).filter(|v| *v > 0.0).sum()).collect()
}

/// The annular sector from `a0` through `sweep` degrees, as a polygon's points.
fn sector(cx0: f64, cy0: f64, r_out: f64, r_in: f64, a0: f64, sweep: f64) -> String {
    let outer = arc_points(cx0, cy0, r_out, a0, sweep);
    let inner = arc_points(cx0, cy0, r_in, a0, sweep);
    outer.iter().chain(inner.iter().rev()).map(|(x, y)| format!("{},{}", num(*x), num(*y))).collect::<Vec<_>>().join(" ")
}

pub(super) fn draw(cx: &Cx, a: &Answered) -> Result<String, String> {
    let g = Grid::of(cx, a)?;
    let now = totals(&g);
    let sum: f64 = now.iter().sum();
    // The share each slice shows in this frame: grown from nothing on enter, moved from the old share on an update.
    let before: Option<(Vec<String>, Vec<f64>, f64)> = cx.motion.previous.and_then(|p| Grid::of(cx, p).ok()).map(|b| {
        let t = totals(&b);
        let s: f64 = t.iter().sum();
        (b.cats, t, s)
    });
    let shares: Vec<f64> = g
        .cats
        .iter()
        .enumerate()
        .map(|(ci, c)| {
            let share = if sum > 0.0 { now[ci] / sum } else { 0.0 };
            match &before {
                Some((cats, t, s)) => {
                    let was = cats.iter().position(|x| x == c).map_or(0.0, |i| if *s > 0.0 { t[i] / s } else { 0.0 });
                    cx.tween_at(Some(was), share, ci, g.cats.len()).max(0.0)
                }
                None => share * cx.eased(ci, g.cats.len()).min(1.0),
            }
        })
        .collect();

    let (w, h, p) = (cx.w, cx.h, cx.paint);
    let entries: Vec<(String, Rgba, bool)> = g
        .cats
        .iter()
        .enumerate()
        .map(|(ci, c)| (format!("{c} · {}%", full(if sum > 0.0 { (now[ci] / sum * 1000.0).round() / 10.0 } else { 0.0 })), p.known_by(ci), false))
        .collect();
    // A wide card puts the legend in a column on the right; a narrow one, below the ring.
    let beside = w >= h * 1.3;
    let (centre, room, legend_box) = if beside {
        let lw = (w * 0.42).min(220.0);
        (((w - lw) / 2.0, h / 2.0), ((w - lw) - 16.0).min(h - 16.0), (w - lw, 8.0, lw - 8.0))
    } else {
        let (_, lh) = legend(&entries, 8.0, 0.0, w - 16.0, p.ink);
        let room = (w - 16.0).min(h - lh - 22.0);
        ((w / 2.0, 8.0 + room / 2.0), room, (8.0, 8.0 + room + 6.0, w - 16.0))
    };
    let r_out = (room / 2.0).max(10.0);
    let r_in = r_out * 0.62;

    let mut out = cx.svg_open("donut");
    out.push_str(&cx.defs(g.cats.len()));
    out.push_str(&cx.marks_open());
    let mut labels = String::new();
    if sum <= 0.0 {
        let _ = write!(out, "<polygon points=\"{}\" fill=\"{}\"/>", sector(centre.0, centre.1, r_out, r_in, -90.0, 360.0), rgb(p.rule));
    }
    let mut a0 = -90.0;
    for (ci, c) in g.cats.iter().enumerate() {
        let sweep = 360.0 * shares[ci];
        if sweep <= 0.01 {
            continue;
        }
        let _ = write!(
            out,
            "<polygon data-key=\"{}\" points=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.5\"{}{}><title>{}</title></polygon>",
            esc(c),
            sector(centre.0, centre.1, r_out, r_in, a0, sweep),
            p.fill(ci),
            rgb(p.card),
            p.marks.fill_opacity(),
            cx.class("pr-iv-mark", c),
            esc(&format!("{c}: {} ({}%)", full(now[ci]), full((now[ci] / sum * 1000.0).round() / 10.0)))
        );
        // The share on the slice, in the ink that reads on it.
        if cx.visual.labels && sweep >= 20.0 && r_out - r_in >= 14.0 {
            let mid = (a0 + sweep / 2.0).to_radians();
            let rm = (r_out + r_in) / 2.0;
            let pct = format!("{}%", (shares[ci] * 100.0).round());
            let (ink, class) = cx.text_on("pr-iv-label", c, ci);
            let to = if p.marks.effects() { &mut labels } else { &mut out };
            to.push_str(&label(centre.0 + rm * mid.cos(), centre.1 + rm * mid.sin() + 3.5, "middle", 10.0, ink, &pct, &class));
        }
        a0 += sweep;
    }
    out.push_str("</g>");
    out.push_str(&labels);
    let size = (r_in * 0.42).clamp(11.0, 28.0);
    out.push_str(&label(centre.0, centre.1 + size * 0.2, "middle", size, p.ink, &compact(sum * if before.is_some() { 1.0 } else { cx.eased(0, 1).min(1.0) }), " font-weight=\"600\" class=\"pr-iv-value\""));
    out.push_str(&label(centre.0, centre.1 + size * 0.2 + 13.0, "middle", 10.0, p.muted, &super::fit(&g.measure, 10.0, r_in * 1.6), ""));
    out.push_str(&legend(&entries, legend_box.0, legend_box.1, legend_box.2, p.ink).0);
    out.push_str("</svg>");
    Ok(out)
}
