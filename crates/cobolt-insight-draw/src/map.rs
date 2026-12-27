// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The map: an area alone, fitted to the card and cut into its regions by thin lines, each region as dark as its
//! measure, on the heatmap's scale. A region with no value is close to the card. A region too small to be seen is a dot
//! when it has a value. Values that are no region of the area are counted in the corner.
//!
//! On enter the regions darken from the card's color; on an update each goes from its old color to its new one.

use std::fmt::Write as _;

use cobolt_insight::maps::{key_of, Point};
use cobolt_insight::player::Answered;

use super::heatmap::{said, scale, Heat, VALUE};
use super::{contrast, esc, fit, full, label, num, rgb, rgb3, rgba, text_width, Cx, Grid};

const NAME: f64 = 10.0;
/// How much of the ink a region with no value shows, and the lines between regions.
const EMPTY: f64 = 0.04;
const LINE: f64 = 0.6;
/// Points nearer than this say nothing on the screen; a region smaller than `SEEN` is a dot of `DOT`.
const NEAR: f64 = 0.35;
const SEEN: f64 = 5.0;
const DOT: f64 = 2.6;

/// What the data has for a region: the names it gave it, and their values added up.
#[derive(Clone, Default)]
struct Found {
    names: Vec<String>,
    value: Option<f64>,
}

/// Each region's data, and the names that are no region.
fn placed(g: &Grid, finder: &cobolt_insight::maps::Finder, regions: usize) -> (Vec<Found>, Vec<String>) {
    let (mut out, mut none) = (vec![Found::default(); regions], Vec::new());
    for (ci, cat) in g.cats.iter().enumerate() {
        let Some(value) = g.values.iter().filter_map(|s| s[ci]).reduce(|a, b| a + b) else { continue };
        match finder.find(cat) {
            Some(i) => {
                out[i].names.push(cat.clone());
                out[i].value = Some(out[i].value.unwrap_or(0.0) + value);
            }
            None => none.push(cat.clone()),
        }
    }
    (out, none)
}

/// The widest run inside `rings` along the level `y`: where a name has the most room.
fn widest(rings: &[Vec<Point>], y: f64) -> Option<(f64, f64)> {
    let mut at: Vec<f64> = rings.iter().flat_map(|r| r.windows(2)).filter(|w| (w[0].1 > y) != (w[1].1 > y)).map(|w| w[0].0 + (w[1].0 - w[0].0) * (y - w[0].1) / (w[1].1 - w[0].1)).collect();
    at.sort_by(f64::total_cmp);
    at.chunks_exact(2).map(|c| (c[0], c[1])).max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))
}

pub(super) fn draw(cx: &Cx, a: &Answered) -> Result<String, String> {
    let v = cx.visual;
    if v.dim.is_none() {
        return Err("Choose the visual's Place.".into());
    }
    let area = v.drawn_on.as_ref().ok_or_else(|| format!("The map {} is not in this insight. Choose another Map, or publish the insight again.", key_of(v)))?;
    let g = Grid::of(cx, a)?;
    let finder = area.finder();
    let (now, none) = placed(&g, &finder, area.regions.len());
    if !g.cats.is_empty() && none.len() == g.cats.len() {
        return Err(format!("None of the {} values of {} is a region of the map {}. Choose another Map.", none.len(), cx.label(v.dim.as_deref().unwrap_or_default()), area.name));
    }
    let before = cx.motion.previous.and_then(|b| Grid::of(cx, b).ok()).map(|b| placed(&b, &finder, area.regions.len()).0);
    let heat = Heat::over(cx, now.iter().filter_map(|f| f.value));
    let (w, h, p) = (cx.w, cx.h, cx.paint);

    let mut out = cx.svg_open("map");
    out.push_str(&cx.defs(0));
    out.push_str(&scale(cx, &heat, &g.measure));

    // As large as the card lets it be, in its middle.
    let (wide, high) = (f64::from(area.size.0), f64::from(area.size.1));
    let (x0, y0, rw, rh) = (8.0, 26.0, (w - 16.0).max(1.0), (h - 34.0).max(1.0));
    let k = (rw / wide).min(rh / high);
    let (dx, dy) = (x0 + (rw - wide * k) / 2.0, y0 + (rh - high * k) / 2.0);
    let empty = rgba(contrast::blend(rgb3(p.ink), rgb3(p.card), EMPTY));
    let line = rgb(rgba(contrast::blend(rgb3(p.ink), rgb3(p.card), LINE)));

    let _ = write!(out, "<g class=\"pr-iv-marks\"{} stroke=\"{line}\" stroke-width=\"0.6\" stroke-linejoin=\"round\" fill-rule=\"evenodd\">", p.marks.filter());
    let (mut dots, mut labels) = (String::new(), String::new());
    let known = now.iter().filter(|f| f.value.is_some()).count();
    let mut nth = 0;
    for (i, (region, rings)) in area.regions.iter().zip(area.outlines()?).enumerate() {
        let rings: Vec<Vec<Point>> = rings.into_iter().map(|r| r.into_iter().map(|q| (dx + q.0 * k, dy + q.1 * k)).collect()).collect();
        let of = rings.iter().flatten().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |b, q| (b.0.min(q.0), b.1.min(q.1), b.2.max(q.0), b.3.max(q.1)));
        let mut path = String::new();
        for r in &rings {
            let mut last: Option<Point> = None;
            for (j, q) in r.iter().enumerate() {
                if j + 1 == r.len() || last.is_some_and(|l| (q.0 - l.0).abs().max((q.1 - l.1).abs()) < NEAR) {
                    continue;
                }
                let _ = write!(path, "{}{} {}", if last.is_none() { 'M' } else { 'L' }, num(q.0), num(q.1));
                last = Some(*q);
            }
            path.push('Z');
        }
        let found = &now[i];
        let Some(value) = found.value else {
            let _ = write!(out, "<path d=\"{path}\" fill=\"{}\"><title>{}</title></path>", rgb(empty), esc(&region.name));
            continue;
        };
        let along = cx.eased(nth, known).clamp(0.0, 1.0);
        let was = before.as_ref().and_then(|b| b[i].value);
        nth += 1;
        let color = match was {
            Some(b) => heat.at(b + (value - b) * along),
            None => rgba(contrast::blend(rgb3(heat.at(value)), rgb3(empty), along)),
        };
        let name = &found.names[0];
        let tip = format!("{}: {}", found.names.join(" + "), full(value));
        let small = of.2 - of.0 < SEEN && of.3 - of.1 < SEEN;
        let shape = if small { format!("<circle cx=\"{}\" cy=\"{}\" r=\"{DOT}\"", num((of.0 + of.2) / 2.0), num((of.1 + of.3) / 2.0)) } else { format!("<path d=\"{path}\"") };
        let mark = format!("{shape} data-key=\"{}\" fill=\"{}\"{}{}><title>{}</title></{}>", esc(name), rgb(color), p.marks.fill_opacity(), cx.class("pr-iv-mark", name), esc(&tip), if small { "circle" } else { "path" });
        // Dots over the regions they are among.
        if small { &mut dots } else { &mut out }.push_str(&mark);
        if !v.labels || small {
            continue;
        }
        // Its name and its value where the region is widest near its middle, when they have room.
        let Some((y, (left, right))) = [0.5, 0.4, 0.6, 0.3, 0.7].iter().map(|t| of.1 + (of.3 - of.1) * t).filter_map(|y| widest(&rings, y).map(|r| (y, r))).max_by(|a, b| (a.1 .1 - a.1 .0).total_cmp(&(b.1 .1 - b.1 .0))) else { continue };
        let room = right - left - 6.0;
        let short = region.code.split_once('-').map_or(region.code.as_str(), |c| c.1);
        let title = [name.as_str(), short].into_iter().find(|s| !s.is_empty() && text_width(s, NAME) <= room).map(str::to_string).or_else(|| Some(fit(name, NAME, room)).filter(|s| s.chars().count() > 5));
        let Some(title) = title.filter(|_| of.3 - of.1 > NAME + 4.0) else { continue };
        let (ink, class) = cx.text_over("pr-iv-label pr-iv-on", name, &[(color, p.marks.opacity)]);
        let mid = (left + right) / 2.0;
        let number = said(cx.count_at(was, value, nth - 1, known), room).filter(|_| of.3 - of.1 > 2.0 * NAME + 8.0);
        labels.push_str(&label(mid, y + if number.is_some() { -1.5 } else { 3.5 }, "middle", NAME, ink, &title, &class));
        if let Some(n) = number {
            labels.push_str(&label(mid, y + VALUE, "middle", VALUE, ink, &n, &class));
        }
    }
    out.push_str(&dots);
    out.push_str("</g>");
    out.push_str(&labels);
    if !none.is_empty() {
        let said = none.iter().take(40).cloned().collect::<Vec<_>>().join(", ") + if none.len() > 40 { "…" } else { "" };
        let _ = write!(out, "<g><title>{}</title>{}</g>", esc(&said), label(w - 4.0, h - 4.0, "end", VALUE, p.muted, &format!("+{}", none.len()), " class=\"pr-iv-label\""));
    }
    out.push_str("</svg>");
    Ok(out)
}
