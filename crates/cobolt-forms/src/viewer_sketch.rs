// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **An insight's page in the form designer** (spec 117 §11.2, BUG-052): the draft's cards where the page has them,
//! with their titles, in the insight's own colors. Each card holds a sketch of its kind of visual: the designer asks no
//! Backend, so no figure is shown and none is made up. A running form shows the page itself, drawn by the player.

use cobolt_insight::contrast::{self, Rgb};
use cobolt_insight::layout::{self, GAP, ROW};
use cobolt_insight::look;
use cobolt_insight::model::insight::Insight;
use cobolt_insight::model::{FormFactor, Gradient, GradientKind, StopColor, VisualKind};
use egui::{pos2, vec2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};

/// The width the page is laid out at; it is painted as wide as the view.
const WIDTH: f64 = 1200.0;
const MARGIN: f64 = 20.0;
/// The least the words above the cards are scaled down to, so a small Viewer's are read; a miniature's are not.
const READABLE: f32 = 0.8;
const MINIATURE: f32 = 200.0;
/// The page's background, as this many cells each way.
const CELLS: usize = 16;

#[derive(Debug, Clone, PartialEq)]
pub struct Sketch {
    name: String,
    /// The page's name, its number and that it is the draft.
    page: String,
    note: String,
    /// The note says why a running form would not show the insight.
    warns: bool,
    ink: Rgb,
    warn_ink: Rgb,
    /// `(CELLS + 1)²` colors, row by row.
    ground: Vec<Rgb>,
    /// Of the cards and the margin under them.
    height: f64,
    cards: Vec<Card>,
}

#[derive(Debug, Clone, PartialEq)]
struct Card {
    /// Left, top (under the words), width and height, at [`WIDTH`].
    at: [f64; 4],
    title: String,
    kind: VisualKind,
    face: Rgb,
    ink: Rgb,
    muted: Rgb,
    rule: Rgb,
    radius: f64,
    border: Option<(Rgb, f64)>,
    palette: Vec<Rgb>,
}

/// Page `index` of `insight` as the designer draws it, with `note` under its name.
pub fn sketch(insight: &Insight, index: usize, note: String, warns: bool) -> Option<Sketch> {
    let page = insight.pages.get(index)?;
    let col = (WIDTH - 2.0 * MARGIN - 11.0 * GAP) / 12.0;
    let theme = &insight.theme;
    let cards: Vec<Card> = layout::cards(page, FormFactor::Desktop)
        .into_iter()
        .map(|c| {
            let look = look::resolve(theme, c.visual.style.as_ref());
            let colors = contrast::look_colors(theme, &look);
            let at = match c.free {
                Some(f) => [MARGIN + f.x / 100.0 * (WIDTH - 2.0 * MARGIN), f.y, f.w / 100.0 * (WIDTH - 2.0 * MARGIN), f.h],
                None => {
                    let along = |n: u32, size: f64| f64::from(n) * (size + GAP);
                    [MARGIN + along(c.cell.x, col), along(c.cell.y, ROW), along(c.cell.w, col) - GAP, along(c.cell.h, ROW) - GAP]
                }
            };
            let palette: Vec<Rgb> = if look.colors.is_empty() { contrast::palette(c.visual.scheme) } else { look.colors.iter().map(|c| rgb(c.rgb())).collect() };
            Card {
                at,
                title: c.visual.title.clone(),
                kind: c.visual.kind,
                face: look::card_ground(theme, &look).color,
                ink: colors.ink,
                muted: colors.muted,
                rule: contrast::rule(&colors),
                radius: look.radius.unwrap_or(10.0),
                border: look.border.as_ref().filter(|b| b.width > 0.0).map(|b| (rgb(b.color.rgb()), b.width)),
                palette,
            }
        })
        .collect();
    let bottom = cards.iter().map(|c| c.at[1] + c.at[3]).fold(60.0, f64::max);
    let height = bottom + MARGIN;
    let canvas = look::canvas(theme);
    let (base, _) = look::page_colors(&canvas);
    let ground: Vec<Rgb> = (0..(CELLS + 1) * (CELLS + 1))
        .map(|i| {
            let (x, y) = ((i % (CELLS + 1)) as f64 / CELLS as f64, (i / (CELLS + 1)) as f64 / CELLS as f64);
            // The last layer is the lowest.
            canvas.layers.iter().rev().fold(base, |under, l| {
                let (c, alpha) = color_at(l, x * WIDTH, y * height, WIDTH, height, base);
                contrast::blend(c, under, alpha)
            })
        })
        .collect();
    // The words are at the top, so they are read on the first rows.
    let under = ground[CELLS / 4];
    let ink = contrast::auto_ink(under);
    Some(Sketch {
        name: insight.name.clone(),
        page: format!("{} · page {} of {} · draft", page.name, index + 1, insight.pages.len()),
        note,
        warns,
        ink,
        warn_ink: contrast::status_colors(under).1,
        ground,
        height,
        cards,
    })
}

fn rgb((r, g, b): (u8, u8, u8)) -> Rgb {
    [r, g, b]
}

/// The color of `g` at `x`, `y` of a box, and its opacity, as CSS places it.
fn color_at(g: &Gradient, x: f64, y: f64, w: f64, h: f64, series: Rgb) -> (Rgb, f64) {
    let (cx, cy) = (g.center[0] / 100.0 * w, g.center[1] / 100.0 * h);
    let t = match g.kind {
        GradientKind::Linear => {
            let (sin, cos) = g.angle.to_radians().sin_cos();
            let long = (w * sin).abs() + (h * cos).abs();
            0.5 + ((x - w / 2.0) * sin - (y - h / 2.0) * cos) / long.max(1.0)
        }
        // To the farthest corner.
        GradientKind::Radial => (x - cx).hypot(y - cy) / cx.max(w - cx).hypot(cy.max(h - cy)).max(1.0),
        GradientKind::Conic => ((x - cx).atan2(cy - y).to_degrees() - g.angle).rem_euclid(360.0) / 360.0,
    } * 100.0;
    let color = |s: &cobolt_insight::model::Stop| match &s.color {
        StopColor::Fixed(c) => rgb(c.rgb()),
        StopColor::Series => series,
    };
    let Some(after) = g.stops.iter().position(|s| s.at >= t) else {
        return g.stops.last().map_or((series, 0.0), |s| (color(s), s.alpha));
    };
    let b = &g.stops[after];
    let Some(a) = after.checked_sub(1).map(|i| &g.stops[i]) else { return (color(b), b.alpha) };
    let k = ((t - a.at) / (b.at - a.at).max(f64::EPSILON)).clamp(0.0, 1.0);
    (contrast::blend(color(b), color(a), k), a.alpha + (b.alpha - a.alpha) * k)
}

/// Paints the page as wide as `view` at 100 %, `scroll` points further down, and answers how tall it is.
pub fn paint(painter: &Painter, view: Rect, s: &Sketch, zoom: f32, scroll: f32, alpha: f32) -> f32 {
    let k = view.width() / WIDTH as f32 * zoom;
    let clip = painter.with_clip_rect(view.intersect(painter.clip_rect()));
    let tint = |c: Rgb| Color32::from_rgb(c[0], c[1], c[2]).gamma_multiply(alpha);
    let left = view.center().x - WIDTH as f32 * k / 2.0;
    let margin = MARGIN as f32 * k;

    // The words first: the cards start under them.
    let big = if view.width() < MINIATURE { k } else { k.max(READABLE) };
    let mut head = 14.0 * big;
    let note = if s.warns { s.warn_ink } else { s.ink };
    let mut lines = Vec::new();
    for (size, text, ink) in [(27.0, &s.name, s.ink), (15.0, &s.page, s.ink), (15.0, &s.note, note)] {
        let wide = WIDTH as f32 * k - 2.0 * margin;
        let galley = clip.layout(text.clone(), FontId::proportional((size * big).max(1.0)), tint(ink), wide.max(1.0));
        lines.push((head, galley.clone()));
        head += galley.size().y + 6.0 * big;
    }
    head += 8.0 * big;
    let origin = pos2(left, view.min.y - scroll);
    let size = vec2(WIDTH as f32 * k, head + s.height as f32 * k);
    let at = |x: f64, y: f64| pos2(origin.x + x as f32 * k, origin.y + head + y as f32 * k);

    // The page goes on to the end of the view.
    if size.y < view.height() {
        clip.rect_filled(view, CornerRadius::ZERO, tint(s.ground[(CELLS + 1) * CELLS + CELLS / 2]));
    }
    let mut mesh = egui::Mesh::default();
    let side = CELLS + 1;
    for (i, c) in s.ground.iter().enumerate() {
        let part = vec2((i % side) as f32, (i / side) as f32) / CELLS as f32;
        mesh.colored_vertex(origin + part * size, tint(*c));
    }
    for cell in 0..CELLS * CELLS {
        let v = (cell / CELLS * side + cell % CELLS) as u32;
        let down = v + side as u32;
        mesh.add_triangle(v, v + 1, down);
        mesh.add_triangle(v + 1, down + 1, down);
    }
    clip.add(Shape::mesh(mesh));

    let words = |x: f64, y: f64, size: f32, text: &str, color: Rgb, width: f64| {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), FontId::proportional((size * k).max(1.0)), tint(color));
        job.wrap = egui::text::TextWrapping::truncate_at_width(width as f32 * k);
        clip.galley(at(x, y), clip.layout_job(job), Color32::PLACEHOLDER);
    };
    for (y, galley) in lines {
        clip.galley(pos2(left + margin, origin.y + y), galley, Color32::PLACEHOLDER);
    }
    if s.cards.is_empty() {
        words(MARGIN, 0.0, 15.0, "This page has no visual yet.", s.ink, WIDTH - 2.0 * MARGIN);
    }
    for c in &s.cards {
        let [x, y, w, h] = c.at;
        let card = Rect::from_min_max(at(x, y), at(x + w, y + h));
        if !card.intersects(view) {
            continue;
        }
        let round = CornerRadius::same((c.radius as f32 * k).clamp(0.0, 60.0) as u8);
        clip.rect_filled(card, round, tint(c.face));
        let (edge, width) = c.border.unwrap_or((c.rule, 1.0));
        clip.rect_stroke(card, round, Stroke::new((width as f32 * k).max(0.75), tint(edge)), StrokeKind::Inside);
        words(x + 14.0, y + 10.0, 14.0, &c.title, c.ink, w - 28.0);
        let kind = serde_json::to_value(c.kind).ok().and_then(|k| k.as_str().map(str::to_owned)).unwrap_or_default();
        words(x + 14.0, y + 28.0, 11.0, &kind, c.muted, w - 28.0);
        let body = Rect::from_min_max(at(x + 14.0, y + 48.0), at(x + w - 14.0, y + h - 12.0));
        if body.is_positive() && body.height() > 4.0 {
            mark(&clip, body, c, k, &tint);
        }
    }
    size.y
}

/// The kind of visual, as a sketch in `r`. The shapes are the same for every insight: they stand for no figure.
fn mark(p: &Painter, r: Rect, c: &Card, k: f32, tint: &dyn Fn(Rgb) -> Color32) {
    const TALL: [f32; 8] = [0.55, 0.8, 0.45, 0.95, 0.7, 0.6, 0.85, 0.5];
    let hue = |i: usize| tint(c.palette.get(i % c.palette.len().max(1)).copied().unwrap_or(c.ink));
    let rule = Stroke::new(k.max(0.75), tint(c.rule));
    let square = CornerRadius::same((3.0 * k) as u8);
    let bar = |x: f32, y: f32, w: f32, h: f32, color: Color32| p.rect_filled(Rect::from_min_size(pos2(r.min.x + x * r.width(), r.min.y + y * r.height()), vec2(w * r.width(), h * r.height())), square, color);
    let point = |i: usize, tall: f32| pos2(r.min.x + r.width() * i as f32 / 7.0, r.max.y - r.height() * tall * 0.9);
    let arc = |center: Pos2, radius: f32, from: f32, to: f32, width: f32, color: Color32| {
        let turn = |i: usize| (from + (to - from) * i as f32 / 40.0).sin_cos();
        p.add(Shape::line((0..=40).map(|i| { let (s, c) = turn(i); center + vec2(c, s) * radius }).collect(), Stroke::new(width, color)));
    };
    match c.kind {
        VisualKind::Kpi => {
            bar(0.0, 0.1, 0.55, 0.5, hue(0));
            bar(0.0, 0.78, 0.8, 0.12, tint(c.rule));
        }
        VisualKind::Column | VisualKind::Bar3d => {
            p.line_segment([r.left_bottom(), r.right_bottom()], rule);
            (0..8).for_each(|i| { bar(i as f32 / 8.0 + 0.02, 1.0 - TALL[i], 0.085, TALL[i], hue(if c.kind == VisualKind::Bar3d { i } else { 0 })); });
        }
        VisualKind::Bar => {
            p.line_segment([r.left_top(), r.left_bottom()], rule);
            (0..5).for_each(|i| { bar(0.0, i as f32 / 5.0 + 0.03, 0.95 - 0.14 * i as f32, 0.13, hue(0)); });
        }
        VisualKind::Line | VisualKind::Area => {
            p.line_segment([r.left_bottom(), r.right_bottom()], rule);
            if c.kind == VisualKind::Area {
                for i in 0..7 {
                    let (a, b) = (point(i, TALL[i]), point(i + 1, TALL[i + 1]));
                    p.add(Shape::convex_polygon(vec![a, b, pos2(b.x, r.max.y), pos2(a.x, r.max.y)], hue(0).gamma_multiply(0.3), Stroke::NONE));
                }
            }
            p.add(Shape::line((0..8).map(|i| point(i, TALL[i])).collect(), Stroke::new((2.5 * k).max(1.0), hue(0))));
        }
        VisualKind::Donut => {
            let radius = r.width().min(r.height()) * 0.38;
            let mut from = -std::f32::consts::FRAC_PI_2;
            for (i, part) in [0.4, 0.27, 0.2, 0.13].into_iter().enumerate() {
                let to = from + part * std::f32::consts::TAU;
                arc(r.center(), radius, from, to, radius * 0.45, hue(i));
                from = to;
            }
        }
        VisualKind::Gauge => {
            let radius = (r.width() / 2.0).min(r.height()) * 0.8;
            let center = pos2(r.center().x, r.min.y + (r.height() + radius) / 2.0);
            use std::f32::consts::PI;
            arc(center, radius, PI, 2.0 * PI, radius * 0.25, tint(c.rule));
            arc(center, radius, PI, 1.65 * PI, radius * 0.25, hue(0));
        }
        VisualKind::Table | VisualKind::Pivot => {
            let rows = ((r.height() / (22.0 * k)) as usize).clamp(2, 12);
            for i in 0..rows {
                let y = (i as f32 + 0.3) / rows as f32;
                [0.0, 0.5, 0.8].into_iter().enumerate().for_each(|(j, x)| {
                    bar(x, y, if j == 0 { 0.36 } else { 0.16 }, 0.3 / rows as f32, if i == 0 { tint(c.muted) } else { tint(c.rule) });
                });
                let line = r.min.y + r.height() * (i + 1) as f32 / rows as f32;
                p.line_segment([pos2(r.min.x, line), pos2(r.max.x, line)], rule);
            }
        }
        VisualKind::Scatter => (0..16).for_each(|i| {
            let spot = pos2(r.min.x + r.width() * (0.05 + 0.06 * i as f32), r.max.y - r.height() * (0.1 + 0.6 * TALL[(i * 3) % 8]));
            p.circle_filled(spot, (4.0 + (i % 3) as f32 * 2.0) * k, hue(i % 3).gamma_multiply(0.8));
        }),
        VisualKind::Heatmap => (0..40).for_each(|i| {
            let shade = 0.2 + 0.8 * TALL[(i * 5 + i / 8) % 8];
            bar((i % 8) as f32 / 8.0, (i / 8) as f32 / 5.0, 0.117, 0.17, hue(0).gamma_multiply(shade));
        }),
        VisualKind::Treemap => [[0.0, 0.0, 0.48, 1.0], [0.5, 0.0, 0.5, 0.55], [0.5, 0.58, 0.28, 0.42], [0.8, 0.58, 0.2, 0.42]].into_iter().enumerate().for_each(|(i, b)| {
            bar(b[0], b[1], b[2], b[3], hue(i));
        }),
        VisualKind::Cloud => {
            let size = (r.height() * 0.24).min(r.width() * 0.13).max(1.0);
            for (i, (x, y, big)) in [(0.5, 0.48, 1.0), (0.26, 0.24, 0.6), (0.7, 0.2, 0.7), (0.2, 0.74, 0.65), (0.52, 0.82, 0.5), (0.8, 0.72, 0.6)].into_iter().enumerate() {
                p.text(pos2(r.min.x + x * r.width(), r.min.y + y * r.height()), egui::Align2::CENTER_CENTER, "word", FontId::proportional(size * big), hue(i));
            }
        }
        VisualKind::Narrative => {
            let rows = ((r.height() / (20.0 * k)) as usize).clamp(2, 8);
            (0..rows).for_each(|i| {
                bar(0.0, (i as f32 + 0.25) / rows as f32, if i + 1 == rows { 0.55 } else { 0.94 - 0.06 * (i % 3) as f32 }, 0.4 / rows as f32, tint(c.rule));
            });
        }
        // Regions side by side, each its own shade.
        VisualKind::Map => {
            let spot = |x: f32, y: f32| pos2(r.min.x + r.width() * x, r.min.y + r.height() * y);
            let shapes: [&[[f32; 2]]; 5] = [
                &[[0.12, 0.2], [0.36, 0.1], [0.4, 0.45], [0.16, 0.5]],
                &[[0.36, 0.1], [0.62, 0.14], [0.62, 0.42], [0.4, 0.45]],
                &[[0.62, 0.14], [0.86, 0.26], [0.8, 0.5], [0.62, 0.42]],
                &[[0.16, 0.5], [0.4, 0.45], [0.44, 0.84], [0.26, 0.78]],
                &[[0.4, 0.45], [0.62, 0.42], [0.8, 0.5], [0.66, 0.86], [0.44, 0.84]],
            ];
            for (i, s) in shapes.iter().enumerate() {
                p.add(Shape::convex_polygon(s.iter().map(|q| spot(q[0], q[1])).collect(), hue(0).gamma_multiply(0.35 + 0.65 * TALL[i]), Stroke::new((1.5 * k).max(1.0), tint(c.face))));
            }
        }
    }
}
