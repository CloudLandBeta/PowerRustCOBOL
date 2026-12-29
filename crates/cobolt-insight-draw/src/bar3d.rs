// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The 3D columns: a box for each Axis value (across) and Stack by value (in rows, the first at the front), its height
//! the Value, on a floor at zero before the two walls that are behind it, with the value axis. They are seen from where
//! the visual's [`View3d`] says, in perspective, and may be turned all the way round: the walls, the axis's numbers and
//! the names of the Axis values go to the sides where they can be read. The chart keeps its size while it turns.
//!
//! The boxes are drawn from the farthest to the nearest, each with its top lighter and its sides darker. A box carries
//! its value on its face where no other box covers it; every box says its own under the pointer. Boxes rise from the
//! floor on enter.

use std::fmt::Write as _;

use cobolt_insight::player::Answered;

use super::axes::entries;
use super::{contrast, esc, fit, full, label, legend, num, rgb, rgb3, text_width, Cx, Grid, Scale};

const TICK: f64 = 11.0;
const VALUE: f64 = 10.0;
/// How much of its place a box takes, across and in depth.
const FILL: f64 = 0.62;
/// How far the eye is, in times the half diagonal of the floor: near enough for depth, far enough to compare heights.
const EYE: f64 = 7.0;

type At = (f64, f64);

fn poly(points: &[At]) -> String {
    points.iter().map(|(x, y)| format!("{},{}", num(*x), num(*y))).collect::<Vec<_>>().join(" ")
}

/// The outline of `points`: their convex hull.
fn hull(points: &[At]) -> Vec<At> {
    let mut p = points.to_vec();
    p.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let turn = |o: At, a: At, b: At| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
    let half = |points: &mut dyn Iterator<Item = At>| {
        let mut side: Vec<At> = Vec::new();
        for p in points {
            while side.len() >= 2 && turn(side[side.len() - 2], side[side.len() - 1], p) <= 0.0 {
                side.pop();
            }
            side.push(p);
        }
        side.pop();
        side
    };
    let mut out = half(&mut p.iter().copied());
    out.extend(half(&mut p.iter().rev().copied()));
    out
}

/// `p` is inside the convex `shape`, whichever way round it is given.
fn inside(p: At, shape: &[At]) -> bool {
    let side = |i: usize| {
        let (a, b) = (shape[i], shape[(i + 1) % shape.len()]);
        (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
    };
    let sides = || (0..shape.len()).map(side);
    shape.len() > 2 && (sides().all(|s| s >= 0.0) || sides().all(|s| s <= 0.0))
}

/// The place text takes: `x0, y0, x1, y1`.
type Room = (f64, f64, f64, f64);

fn meets(a: Room, b: Room) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

/// The scene and the eye. `x` goes across the Axis values, `y` up and `z` from the first row to the last, all from the
/// middle of the floor.
struct Scene {
    turn: (f64, f64),
    tilt: (f64, f64),
    /// The height of the walls.
    high: f64,
    far: f64,
    scale: f64,
    middle: At,
}

impl Scene {
    fn at(&self, x: f64, y: f64, z: f64) -> At {
        let ((st, ct), (sp, cp)) = (self.turn, self.tilt);
        let y = y - self.high / 2.0;
        let (across, away) = (x * ct - z * st, x * st + z * ct);
        let near = self.far / (self.far + away * cp - y * sp) * self.scale;
        (self.middle.0 + across * near, self.middle.1 - (y * cp + away * sp) * near)
    }

    /// Where the eye is.
    fn eye(&self) -> (f64, f64, f64) {
        let ((st, ct), (sp, cp)) = (self.turn, self.tilt);
        (-self.far * cp * st, self.high / 2.0 + self.far * sp, -self.far * cp * ct)
    }
}

pub(super) fn draw(cx: &Cx, a: &Answered) -> Result<String, String> {
    if cx.visual.dim2.is_none() {
        return Err("Choose the visual's Rows.".into());
    }
    let real = Grid::of(cx, a)?.in_order(cx, a)?;
    let shown = Grid::of(cx, a)?.in_order(cx, a)?.framed(cx);
    let (w, h, p) = (cx.w, cx.h, cx.paint);
    let (n, k) = (real.cats.len(), real.series.len());
    let axis = Scale::of(real.values.iter().flatten().filter_map(|v| *v), (h / 60.0).clamp(2.0, 5.0) as usize).signed(real.sign);

    let (legend_markup, legend_h) = legend(&entries(cx, &real), 8.0, 4.0, w - 16.0, p.ink);
    let tick_w = axis.ticks.iter().map(|t| text_width(&axis.tick(*t), TICK)).fold(0.0, f64::max);
    let (x0, y0, x1, y1) = (8.0 + tick_w + 6.0, 10.0 + legend_h, w - 14.0, h - 8.0 - TICK * 1.6);
    let (wide, tall) = ((x1 - x0).max(20.0), (y1 - y0).max(20.0));

    // Each Axis value is 1 across. Few rows of many values are set deeper, or the floor would be a strip.
    let deep = (0.5 * n as f64 / k.max(1) as f64).clamp(1.0, 2.0);
    let (hx, hz) = (n.max(1) as f64 / 2.0, k.max(1) as f64 * deep / 2.0);
    let round = hx.hypot(hz);
    // The walls are as high as fills the card from the angle a chart starts at, whatever angle it is seen from now.
    let view = cx.visual.seen_from();
    let start = cobolt_insight::model::View3d::START.tilt.to_radians().sin_cos();
    let high = (2.0 * round * (tall / wide - start.0) / start.1).clamp(0.7 * round, 1.8 * round);
    let mut scene = Scene { turn: view.turn.to_radians().sin_cos(), tilt: view.tilt.to_radians().sin_cos(), high, far: EYE * round, scale: 1.0, middle: (0.0, 0.0) };
    // The room the walls and the floor take: left, top, right and bottom.
    let extent = |s: &Scene| {
        let corners = [-hx, hx].into_iter().flat_map(|x| [-hz, hz].into_iter().flat_map(move |z| [0.0, high].map(|y| s.at(x, y, z))));
        corners.fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |b, (x, y)| (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y)))
    };
    // The size at which it fits however it is turned, so it does not swell and shrink on the way.
    let most = (0..72).map(|i| extent(&Scene { turn: (i as f64 * 5.0).to_radians().sin_cos(), ..scene })).fold((0.0, 0.0), |m: At, b| (m.0.max(b.2 - b.0), m.1.max(b.3 - b.1)));
    scene.scale = (wide / most.0).min(tall / most.1);
    let b = extent(&scene);
    scene.middle = ((x0 + x1) / 2.0 - (b.0 + b.2) / 2.0, (y0 + y1) / 2.0 - (b.1 + b.3) / 2.0);

    let eye = scene.eye();
    let up = |v: f64| axis.frac(v) * high;
    // The sides of the floor nearest the eye; the walls stand on the other two.
    let (near_x, near_z) = (if eye.0 < 0.0 { -hx } else { hx }, if eye.2 < 0.0 { -hz } else { hz });

    let mut out = cx.svg_open("bar3d");
    out.push_str(&cx.defs(k));
    out.push_str(&legend_markup);
    out.push_str("<g class=\"pr-iv-axis\">");
    let floor = contrast::blend(rgb3(p.ink), rgb3(p.card), 0.07);
    let zero = up(0.0);
    let ground = [(-hx, -hz), (hx, -hz), (hx, hz), (-hx, hz)].map(|(x, z)| scene.at(x, zero, z));
    let _ = write!(out, "<polygon points=\"{}\" fill=\"{}\"/>", poly(&ground), contrast::hex(floor));
    let mut taken: Vec<Room> = Vec::new();
    // Written where no other text is: turned to look along a side, its names come together.
    let mut write = |out: &mut String, x: f64, y: f64, anchor: &str, said: &str| {
        let wide = text_width(said, TICK);
        let left = match anchor {
            "end" => x - wide,
            "middle" => x - wide / 2.0,
            _ => x,
        };
        let moved = left.clamp(2.0, (w - 2.0 - wide).max(2.0)) - left;
        let room = (left + moved - 3.0, y - TICK * 0.85, left + moved + wide + 3.0, y + TICK * 0.25);
        if taken.iter().any(|t| meets(*t, room)) {
            return;
        }
        taken.push(room);
        out.push_str(&label(x + moved, y, anchor, TICK, p.muted, said, ""));
    };
    for t in &axis.ticks {
        // Along one wall and then the other; its number is at the end that is on the left.
        let line = [(near_x, -near_z), (-near_x, -near_z), (-near_x, near_z)].map(|(x, z)| scene.at(x, up(*t), z));
        let _ = write!(out, "<polyline points=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"1\"/>", poly(&line), rgb(if t.abs() < 1e-12 { p.muted } else { p.rule }));
        let (x, y) = if line[0].0 < line[2].0 { line[0] } else { line[2] };
        write(&mut out, x - 6.0, y + TICK * 0.35, "end", &axis.tick(*t));
    }
    out.push_str("</g><g class=\"pr-iv-categories\">");
    for (i, cat) in real.cats.iter().enumerate() {
        // Before the near side of the floor, away from it.
        let x = i as f64 + 0.5 - hx;
        let (from, to) = (scene.at(x, 0.0, near_z), scene.at(x, 0.0, near_z * (1.0 + 0.1 / hz)));
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let far = dx.hypot(dy).max(1e-9);
        let (dx, dy) = (dx / far, dy / far);
        let anchor = if dx > 0.5 { "start" } else if dx < -0.5 { "end" } else { "middle" };
        write(&mut out, from.0 + dx * 10.0, from.1 + dy * 10.0 + TICK * 0.35 + 2.0, anchor, &fit(cat, TICK, (w * 0.3).min(110.0)));
    }
    out.push_str("</g>");

    struct Solid {
        si: usize,
        ci: usize,
        value: f64,
        said: f64,
        /// How far it is from the eye, across and in depth: a box never hides one that is nearer in both.
        away: (f64, f64),
        outline: Vec<At>,
        /// The face towards the front or the back, which carries the value: its corners from the top left, round.
        face: Option<[At; 4]>,
        top: Option<[At; 4]>,
        side: Option<[At; 4]>,
    }
    let mut solids = Vec::with_capacity(n * k);
    for si in 0..k {
        for ci in 0..n {
            let (Some(v), Some(value)) = (shown.values[si][ci], real.values[si][ci]) else { continue };
            let (mx, mz) = (ci as f64 + 0.5 - hx, (si as f64 + 0.5) * deep - hz);
            let (bx, bz) = (FILL / 2.0, FILL / 2.0 * deep);
            let (lo, hi) = (up(v.min(0.0)), up(v.max(0.0)));
            let at = |x: f64, y: f64, z: f64| scene.at(mx + x * bx, y, mz + z * bz);
            let corners: Vec<At> = [-1.0, 1.0].into_iter().flat_map(|x| [-1.0, 1.0].into_iter().flat_map(move |z| [(x, lo, z), (x, hi, z)])).map(|(x, y, z)| at(x, y, z)).collect();
            // A face is seen when the eye is on its side of the box.
            let seen = |d: f64, half: f64| if d.abs() > half { Some(d.signum()) } else { None };
            solids.push(Solid {
                si,
                ci,
                value,
                said: shown.said[si][ci].unwrap_or(value),
                away: ((mx - eye.0).abs(), (mz - eye.2).abs()),
                outline: hull(&corners),
                face: seen(eye.2 - mz, bz).map(|z| {
                    let [a, b] = if at(-1.0, hi, z).0 < at(1.0, hi, z).0 { [-1.0, 1.0] } else { [1.0, -1.0] };
                    [at(a, hi, z), at(b, hi, z), at(b, lo, z), at(a, lo, z)]
                }),
                top: (eye.1 > hi).then(|| [at(-1.0, hi, -1.0), at(1.0, hi, -1.0), at(1.0, hi, 1.0), at(-1.0, hi, 1.0)]),
                side: seen(eye.0 - mx, bx).map(|x| [at(x, hi, -1.0), at(x, hi, 1.0), at(x, lo, 1.0), at(x, lo, -1.0)]),
            });
        }
    }
    solids.sort_by(|a, b| b.away.0.total_cmp(&a.away.0).then(b.away.1.total_cmp(&a.away.1)));

    out.push_str(&cx.marks_open());
    let mut labels = String::new();
    for (i, s) in solids.iter().enumerate() {
        let cat = &real.cats[s.ci];
        // One outline answers the pointer; the two shades over it let the pointer through.
        let _ = write!(
            out,
            "<g data-key=\"{}\"{}><polygon points=\"{}\" fill=\"{}\"{}><title>{}</title></polygon>",
            esc(cat),
            cx.class("pr-iv-mark", cat),
            poly(&s.outline),
            p.fill(s.si),
            p.marks.fill_opacity(),
            esc(&format!("{cat} · {}: {}{}", real.series[s.si], full(s.value), real.sign)),
        );
        for (shape, shade) in [(&s.top, "fill=\"#ffffff\" fill-opacity=\"0.28\""), (&s.side, "fill=\"#000000\" fill-opacity=\"0.26\"")] {
            if let Some(shape) = shape {
                let _ = write!(out, "<polygon points=\"{}\" {shade} pointer-events=\"none\"/>", poly(shape));
            }
        }
        out.push_str("</g>");
        let Some(face) = s.face.filter(|_| cx.visual.labels) else { continue };
        let left = face[0].0.max(face[3].0);
        let right = face[1].0.min(face[2].0);
        let words = axis.value_label(s.said, VALUE, right - left - 6.0);
        let half = text_width(&words, VALUE) / 2.0;
        let mid = (left + right) / 2.0;
        // Under the lower end of the top edge, as far as the words reach.
        let top = face[0].1.max(face[1].1).min((face[0].1 + face[1].1) / 2.0 + (face[1].1 - face[0].1).abs() / (face[1].0 - face[0].0).max(1e-9) * (half + 2.0));
        let room = (mid - half, top + 2.0, mid + half, top + 15.0);
        let fits = [(room.0 - 2.0, room.1), (room.2 + 2.0, room.1), (room.2 + 2.0, room.3), (room.0 - 2.0, room.3)].into_iter().all(|c| inside(c, &face));
        let spots = || (0..=6).flat_map(|i| (0..=2).map(move |j| (room.0 + (room.2 - room.0) * i as f64 / 6.0, room.1 + (room.3 - room.1) * j as f64 / 2.0)));
        if fits && !solids[i + 1..].iter().any(|o| spots().any(|c| inside(c, &o.outline))) {
            let (ink, class) = cx.text_on("pr-iv-label pr-iv-on", cat, s.si);
            let to = if p.marks.effects() { &mut labels } else { &mut out };
            to.push_str(&label(mid, top + 12.0, "middle", VALUE, ink, &words, &class));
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
    use crate::{draw as draw_visual, Motion, Paint};
    use cobolt_insight::model::{Theme, View3d, Visual};
    use serde_json::{json, Value};

    fn seen(turn: f64, tilt: f64, rows: Value) -> String {
        let mut v: Visual = serde_json::from_value(json!({ "id": "b", "type": "bar3d", "query": "q", "title": "", "dim": "R", "dim2": "S", "measure": "V", "layout": {} })).unwrap();
        v.view = Some(View3d { turn, tilt });
        let a: Answered = serde_json::from_value(json!({ "status": "00", "message": "", "truncated": false, "columns": ["R", "S", "V"], "rows": rows })).unwrap();
        draw_visual(&v, &[], &a, 520.0, 320.0, &Paint::of(&Theme::default(), &v), &Motion::still()).unwrap().markup
    }

    /// Each box's Axis value and outline, in the order they are drawn.
    fn boxes(markup: &str) -> Vec<(String, Vec<At>)> {
        let of = |t: &str| t.split(' ').map(|p| p.split_once(',').unwrap()).map(|(x, y)| (x.parse().unwrap(), y.parse().unwrap())).collect();
        let one = |g: &str| (g.split('"').next().unwrap().to_string(), of(g.split("points=\"").nth(1).unwrap().split('"').next().unwrap()));
        markup.split("<g data-key=\"").skip(1).map(one).collect()
    }

    fn rows() -> Value {
        let cell = |r: usize, s: usize| json!([format!("Region {r}"), format!("S{s}"), 100 + 37 * ((r * 3 + s * 5) % 7)]);
        Value::Array((0..5).flat_map(|r| (0..3).map(move |s| cell(r, s))).collect())
    }

    #[test]
    fn it_is_drawn_whole_from_every_side() {
        for turn in (-180..180).step_by(15) {
            for tilt in [View3d::TILTS.0, 28.0, 60.0, View3d::TILTS.1] {
                let m = seen(turn as f64, tilt, rows());
                let all = boxes(&m);
                assert_eq!(all.len(), 15, "{turn} {tilt}");
                for (x, y) in all.iter().flat_map(|(_, o)| o) {
                    assert!((0.0..=520.0).contains(x) && (0.0..=320.0).contains(y), "at {turn} {tilt}: {x},{y}");
                }
            }
        }
    }

    #[test]
    fn turned_half_way_the_first_value_is_on_the_right() {
        let left = |turn: f64| {
            let all = boxes(&seen(turn, 28.0, rows()));
            let mean = |who: &str| all.iter().filter(|(k, _)| k == who).flat_map(|(_, o)| o).map(|p| p.0).sum::<f64>();
            mean("Region 0") < mean("Region 4")
        };
        assert!(left(0.0) && left(-35.0) && !left(180.0) && !left(145.0));
    }

    #[test]
    fn the_nearest_box_is_drawn_last() {
        // From the front, from the right, from behind and from the left; two rows of two values.
        let rows = json!([["A", "1", 5], ["A", "2", 5], ["B", "1", 5], ["B", "2", 5]]);
        for (turn, last) in [(-45.0, "B"), (-135.0, "B"), (135.0, "A"), (45.0, "A")] {
            let all = boxes(&seen(turn, 28.0, rows.clone()));
            assert_eq!(all[3].0, last, "at {turn}");
            let low = |o: &[At]| o.iter().map(|p| p.1).fold(f64::MIN, f64::max);
            assert!(all[..3].iter().all(|(_, o)| low(o) < low(&all[3].1)), "the one nearest the reader is the lowest, at {turn}");
        }
    }

    #[test]
    fn a_value_below_zero_hangs_under_the_floor() {
        let all = boxes(&seen(-35.0, 28.0, json!([["A", "1", 50], ["B", "1", -50]])));
        let top = |who: &str| all.iter().find(|(k, _)| k == who).unwrap().1.iter().map(|p| p.1).fold(f64::MAX, f64::min);
        assert!(top("A") < top("B"));
    }
}
