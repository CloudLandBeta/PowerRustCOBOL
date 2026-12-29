// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The line and area charts: one curve per series through the categories in order, bent with
//! `cobolt_insight::shapes::catmull_rom` as the player's own line charts are; the area filled down to the
//! zero line; a marker on each point; the Reference as a dashed line. A missing value breaks the
//! curve. Curves rise from the zero line on enter.

use std::fmt::Write as _;

use cobolt_insight::shapes::catmull_rom;
use cobolt_insight::player::Answered;

use super::axes::frame;
use super::{esc, full, label, num, rgb, Cx, Grid, Scale};

/// The runs of consecutive points with a value: a missing value ends a run.
fn runs(points: &[Option<(f64, f64)>]) -> Vec<Vec<(f64, f64)>> {
    let mut out: Vec<Vec<(f64, f64)>> = vec![Vec::new()];
    for p in points {
        match p {
            Some(pt) => out.last_mut().unwrap().push(*pt),
            None if !out.last().unwrap().is_empty() => out.push(Vec::new()),
            None => {}
        }
    }
    out.retain(|r| !r.is_empty());
    out
}

fn path(pts: &[(f64, f64)]) -> String {
    let mut d = String::new();
    for (i, (x, y)) in pts.iter().enumerate() {
        let _ = write!(d, "{}{} {}", if i == 0 { "M" } else { " L" }, num(*x), num(*y));
    }
    d
}

pub(super) fn draw(cx: &Cx, a: &Answered, area: bool) -> Result<String, String> {
    let real = Grid::of(cx, a)?;
    let shown = Grid::of(cx, a)?.framed(cx);
    let n = real.cats.len();
    let extent = real.values.iter().flatten().chain(real.reference.iter().flatten()).filter_map(|v| *v).collect::<Vec<_>>();
    let scale = Scale::of(extent, (cx.h / 50.0).clamp(2.0, 6.0) as usize).signed(real.sign);
    let fr = frame(cx, &real, &scale, false);
    let (x0, y0, x1, y1) = fr.plot;
    let p = cx.paint;
    let x_of = |i: usize| x0 + (i as f64 + 0.5) * (x1 - x0) / n.max(1) as f64;
    let y_of = |v: f64| y1 - scale.frac(v) * (y1 - y0);
    let zero_y = y_of(0.0);

    let mut out = cx.svg_open(if area { "area" } else { "line" });
    out.push_str(&cx.defs(real.series.len()));
    out.push_str(&fr.markup);
    // A brushed period: a band behind the marks, from the first selected category to the last.
    if cx.motion.band {
        let picked: Vec<usize> = (0..n).filter(|&i| cx.motion.highlight.iter().any(|h| *h == real.cats[i])).collect();
        if let (Some(&a), Some(&b)) = (picked.first(), picked.last()) {
            let half = (x1 - x0) / n.max(1) as f64 / 2.0;
            let shade = super::contrast::blend(super::rgb3(p.ink), super::rgb3(p.card), 0.08);
            let _ = write!(
                out,
                "<rect class=\"pr-iv-band\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/>",
                num(x_of(a) - half),
                num(y0),
                num(x_of(b) - x_of(a) + 2.0 * half),
                num(y1 - y0),
                super::contrast::hex(shade)
            );
        }
    }
    out.push_str(&cx.marks_open());
    let mut labels = String::new();
    for (si, name) in real.series.iter().enumerate() {
        let color = rgb(p.known_by(si));
        // An area takes its gradient whole; its plain color is thinned.
        let fill = p.fill(si);
        let thin = if fill.starts_with("url(") { p.marks.fill_opacity() } else { format!(" fill-opacity=\"{}\"", num(0.18 * p.marks.opacity)) };
        let points: Vec<Option<(f64, f64)>> = (0..n).map(|ci| shown.values[si][ci].map(|v| (x_of(ci), y_of(v)))).collect();
        for run in runs(&points) {
            let curve = catmull_rom(&run, 14);
            if area {
                let (first, last) = (curve[0], curve[curve.len() - 1]);
                let _ = write!(
                    out,
                    "<path class=\"pr-iv-fill\" d=\"{} L{} {} L{} {} Z\" fill=\"{fill}\"{thin} stroke=\"none\"/>",
                    path(&curve),
                    num(last.0),
                    num(zero_y),
                    num(first.0),
                    num(zero_y)
                );
            }
            let _ = write!(out, "<path class=\"pr-iv-line\" d=\"{}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"2\" stroke-linejoin=\"round\" stroke-linecap=\"round\"{}><title>{}</title></path>", path(&curve), p.marks.stroke_opacity(), esc(name));
        }
        // A marker at each point, and its value above it when there is one series and few points.
        if n <= 60 {
            for (ci, point) in points.iter().enumerate() {
                let (Some((x, y)), Some(v)) = (*point, real.values[si][ci]) else { continue };
                let cat = &real.cats[ci];
                let tip = if real.series.len() > 1 { format!("{cat} · {name}: {}{}", full(v), real.sign) } else { format!("{cat}: {}{}", full(v), real.sign) };
                let _ = write!(
                    out,
                    "<circle data-key=\"{}\" cx=\"{}\" cy=\"{}\" r=\"3.5\" fill=\"{}\" stroke=\"{color}\" stroke-width=\"2\"{}><title>{}</title></circle>",
                    esc(cat),
                    num(x),
                    num(y),
                    rgb(p.card),
                    cx.class("pr-iv-mark", cat),
                    esc(&tip)
                );
                if cx.visual.labels && real.series.len() == 1 && n <= 12 && y - 8.0 > y0 {
                    let (ink, class) = cx.text("pr-iv-label", cat);
                    let to = if p.marks.effects() { &mut labels } else { &mut out };
                    to.push_str(&label(x, y - 8.0, "middle", 10.0, ink, &scale.value_label(shown.said[si][ci].unwrap_or(v), 10.0, (x1 - x0) / n as f64 - 6.0), &class));
                }
            }
        }
    }
    // The Reference: a dashed line through its values.
    if let Some(r) = &shown.reference {
        let points: Vec<Option<(f64, f64)>> = r.iter().enumerate().map(|(ci, v)| v.map(|v| (x_of(ci), y_of(v)))).collect();
        for run in runs(&points) {
            let _ = write!(
                out,
                "<path class=\"pr-iv-reference\" d=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"2\" stroke-dasharray=\"5 4\"><title>{}</title></path>",
                path(&run),
                rgb(p.ink),
                esc(&real.reference_label)
            );
        }
    }
    out.push_str("</g>");
    out.push_str(&labels);
    out.push_str("</svg>");
    Ok(out)
}
