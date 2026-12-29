// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The treemap: a tile per category, its area the category's share of the whole (the Stack by values added up), the
//! largest first, squarified so that tiles stay close to squares. Each tile carries its name, and its value when the
//! visual shows labels, in the ink that reads on it. Tiles open from their centre on enter; on an update each moves
//! from its old place to its new one.

use std::fmt::Write as _;

use cobolt_insight::player::Answered;

use super::{compact, esc, fit, full, label, num, rgb, text_width, Cx, Grid};

/// `x, y, width, height`.
type Rect = (f64, f64, f64, f64);

/// Half the gap between two tiles.
const GAP: f64 = 1.0;
const NAME: f64 = 11.0;
const VALUE: f64 = 10.0;

/// Lay `areas` (largest first, all above zero) out in `room`, row by row along its shorter side: a tile joins the row
/// while that keeps the row's tiles closer to squares.
fn squarify(areas: &[f64], room: Rect) -> Vec<Rect> {
    let total: f64 = areas.iter().sum();
    let (mut x, mut y, mut w, mut h) = room;
    let scale = w * h / total;
    let areas: Vec<f64> = areas.iter().map(|a| a * scale).collect();
    let worst = |row: &[f64], side: f64| {
        let sum: f64 = row.iter().sum();
        let thick = sum / side;
        row.iter().map(|a| (a / thick / thick).max(thick * thick / a)).fold(0.0, f64::max)
    };
    let mut out = Vec::with_capacity(areas.len());
    let mut from = 0;
    while from < areas.len() {
        let side = w.min(h).max(1e-9);
        let mut to = from + 1;
        while to < areas.len() && worst(&areas[from..=to], side) <= worst(&areas[from..to], side) {
            to += 1;
        }
        let thick = areas[from..to].iter().sum::<f64>() / side;
        let mut along = 0.0;
        for a in &areas[from..to] {
            let long = a / thick;
            out.push(if w >= h { (x, y + along, thick, long) } else { (x + along, y, long, thick) });
            along += long;
        }
        if w >= h {
            x += thick;
            w = (w - thick).max(0.0);
        } else {
            y += thick;
            h = (h - thick).max(0.0);
        }
        from = to;
    }
    out
}

/// Each category's total and tile, for those above zero: a tile cannot be negative.
fn tiles(g: &Grid, room: Rect) -> Vec<(usize, f64, Rect)> {
    let mut all: Vec<(usize, f64)> = (0..g.cats.len()).map(|ci| (ci, g.values.iter().filter_map(|s| s[ci]).sum())).filter(|(_, v)| *v > 0.0).collect();
    all.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let areas: Vec<f64> = all.iter().map(|(_, v)| *v).collect();
    all.into_iter().zip(squarify(&areas, room)).map(|((ci, v), r)| (ci, v, r)).collect()
}

pub(super) fn draw(cx: &Cx, a: &Answered) -> Result<String, String> {
    let g = Grid::of(cx, a)?;
    let room = (4.0, 4.0, cx.w - 8.0, cx.h - 8.0);
    let now = tiles(&g, room);
    let sum: f64 = now.iter().map(|(_, v, _)| v).sum();
    let before: Option<Vec<(String, f64, Rect)>> = cx.motion.previous.and_then(|p| Grid::of(cx, p).ok()).map(|b| tiles(&b, room).into_iter().map(|(ci, v, r)| (b.cats[ci].clone(), v, r)).collect());

    let p = cx.paint;
    let mut out = cx.svg_open("treemap");
    out.push_str(&cx.defs(g.cats.len()));
    out.push_str(&cx.marks_open());
    let mut labels = String::new();
    if now.is_empty() {
        let _ = write!(out, "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"2\" fill=\"{}\"/>", num(room.0), num(room.1), num(room.2), num(room.3), rgb(p.rule));
    }
    for (rank, (ci, v, to)) in now.iter().enumerate() {
        let cat = &g.cats[*ci];
        let along = cx.eased(rank, now.len()).clamp(0.0, 1.0);
        let was = before.as_ref().and_then(|b| b.iter().find(|(c, _, _)| c == cat));
        let from = was.map_or((to.0 + to.2 / 2.0, to.1 + to.3 / 2.0, 0.0, 0.0), |(_, _, r)| *r);
        let mix = |a: f64, b: f64| a + (b - a) * along;
        let (x, y, w, h) = (mix(from.0, to.0) + GAP, mix(from.1, to.1) + GAP, (mix(from.2, to.2) - 2.0 * GAP).max(0.0), (mix(from.3, to.3) - 2.0 * GAP).max(0.0));
        let _ = write!(
            out,
            "<rect data-key=\"{}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"{}\"{}{}><title>{}</title></rect>",
            esc(cat),
            num(x),
            num(y),
            num(w),
            num(h),
            p.marks.corner(w, h),
            p.fill(*ci),
            p.marks.fill_opacity(),
            cx.class("pr-iv-mark", cat),
            esc(&if g.sign.is_empty() { format!("{cat}: {} ({}%)", full(*v), full((v / sum * 1000.0).round() / 10.0)) } else { format!("{cat}: {}{}", full(*v), g.sign) })
        );
        // The name, and the value under it, where the tile has the room.
        let name = fit(cat, NAME, w - 12.0);
        if w < 30.0 || h < NAME + 8.0 || name.chars().count() < 2 && name != *cat {
            continue;
        }
        let to = if p.marks.effects() { &mut labels } else { &mut out };
        let (ink, class) = cx.text_on("pr-iv-label pr-iv-on", cat, *ci);
        to.push_str(&label(x + 6.0, y + NAME + 4.0, "start", NAME, ink, &name, &format!(" font-weight=\"600\"{class}")));
        if cx.visual.labels && h >= NAME + VALUE + 14.0 {
            let said = cx.count_at(was.map(|(_, v, _)| *v), *v, rank, now.len());
            let whole = full(said) + g.sign;
            let said = if text_width(&whole, VALUE) <= w - 12.0 { whole } else { compact(said) + g.sign };
            if text_width(&said, VALUE) <= w - 12.0 {
                to.push_str(&label(x + 6.0, y + NAME + VALUE + 8.0, "start", VALUE, ink, &said, &class));
            }
        }
    }
    out.push_str("</g>");
    out.push_str(&labels);
    out.push_str("</svg>");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cobolt_insight::model::Visual;
    use cobolt_insight::player::Answered;

    #[test]
    fn a_field_kept_from_another_kind_is_not_looked_for_in_the_answer() {
        use serde_json::json;
        let answer = Answered { status: "00".into(), columns: vec!["region".into(), "revenue".into()], rows: vec![vec![json!("North"), json!(6)], vec![json!("South"), json!(4)]], ..Default::default() };
        for kind in ["treemap", "donut", "kpi", "gauge"] {
            // What changing a column with a Stack by into this kind leaves in the insight file.
            let visual: Visual = serde_json::from_value(json!({ "id": "v", "type": kind, "query": "q", "title": "", "dim": "region", "dim2": "channel", "measure": "revenue", "measure3": "cost", "layout": {} })).unwrap();
            let paint = crate::Paint::for_scheme(visual.scheme);
            let drawn = crate::draw(&visual, &[], &answer, 400.0, 300.0, &paint, &crate::Motion::still());
            assert!(drawn.is_ok(), "{kind}: {:?}", drawn.err());
            assert!(crate::explain::explain(&visual, &[], &answer).is_ok(), "{kind} explained");
        }
    }

    #[test]
    fn tiles_fill_the_room_by_area_and_never_overlap() {
        let areas = [6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0];
        let room = (10.0, 20.0, 600.0, 400.0);
        let tiles = squarify(&areas, room);
        assert_eq!(tiles.len(), areas.len());
        for (i, (x, y, w, h)) in tiles.iter().enumerate() {
            assert!((w * h - areas[i] / 24.0 * 240_000.0).abs() < 1e-6, "tile {i} has its share of the area");
            assert!(*x >= 10.0 - 1e-9 && *y >= 20.0 - 1e-9 && x + w <= 610.0 + 1e-6 && y + h <= 420.0 + 1e-6, "tile {i} is inside");
            assert!((w / h).max(h / w) < 3.0, "tile {i} is close to a square: {w}×{h}");
            for (j, (a, b, c, d)) in tiles.iter().enumerate().skip(i + 1) {
                assert!(x + w <= a + 1e-6 || a + c <= x + 1e-6 || y + h <= b + 1e-6 || b + d <= y + 1e-6, "{i} and {j} overlap");
            }
        }
        // One long thin room, and one tile alone.
        assert_eq!(squarify(&[5.0], (0.0, 0.0, 100.0, 10.0)), [(0.0, 0.0, 100.0, 10.0)]);
    }
}
