// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Makes an [`Area`] from outlines in longitude and latitude: the product's own from Natural Earth's files
//! (`examples/build_boundaries.rs`), and a developer's from a GeoJSON file.
//!
//! The outlines are laid flat, and cut into lines where three regions meet. Each line is simplified once, so neighbors
//! still touch. Regions far from the rest, as Alaska and Hawaii are, are drawn smaller in a corner that is free.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::Value;

use super::{written, Area, Point, Region, GRID, MOST_REGIONS};

/// A closed outline: its last point is the first again.
pub type Ring = Vec<Point>;
/// An outline and its holes.
pub type Polygon = Vec<Ring>;

/// A region as it comes: what it is called, and its outlines in degrees, or already flat.
#[derive(Clone, Debug, Default)]
pub struct Shape {
    pub name: String,
    pub code: String,
    pub also: Vec<String>,
    pub polygons: Vec<Polygon>,
}

/// How an area is laid flat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Flat {
    /// North is up everywhere and shapes are kept, as in maps on the web: countries and smaller.
    Mercator,
    /// Sizes are kept: the world, about the longitude at its middle.
    World(f64),
    /// Sizes are kept, about a point: a continent.
    About(f64, f64),
}

/// How far a point may move when a line is simplified, on the grid: about half a pixel of a large card.
const MOVES: f64 = 3.5;
/// A region this far from the others is drawn in a corner, as a part of the side of a square as large as them all.
const FAR: f64 = 0.18;
/// The sides a corner's box may have, as a part of the area's, the first that finds a free corner; and its room.
const CORNER: [f64; 4] = [0.24, 0.2, 0.16, 0.13];
const ROOM: f64 = 0.015;
/// The most groups of regions that have a corner. An area with more is islands: it is drawn as it is.
const CORNERS: usize = 6;

/// A longitude within half a turn of `middle`.
fn turned(lon: f64, middle: f64) -> f64 {
    middle + (lon - middle + 180.0).rem_euclid(360.0) - 180.0
}

/// The longitude opposite the widest one with nothing in it.
fn middle(shapes: &[Shape]) -> f64 {
    let mut lons: Vec<f64> = shapes.iter().flat_map(|s| &s.polygons).flatten().flatten().map(|p| p.0.rem_euclid(360.0)).collect();
    lons.sort_by(f64::total_cmp);
    lons.dedup();
    let Some((first, last)) = lons.first().copied().zip(lons.last().copied()) else { return 0.0 };
    let mut widest = (first + 360.0 - last, last);
    for w in lons.windows(2) {
        if w[1] - w[0] > widest.0 {
            widest = (w[1] - w[0], w[0]);
        }
    }
    turned(widest.1 + widest.0 / 2.0 + 180.0, 0.0)
}

impl Flat {
    /// A point on the plane, up being less.
    fn put(self, p: Point, middle: f64) -> Point {
        let (lon, lat) = (p.0, p.1);
        match self {
            Flat::Mercator => {
                let lat = lat.clamp(-84.0, 84.0).to_radians();
                (turned(lon, middle).to_radians(), -((std::f64::consts::FRAC_PI_4 + lat / 2.0).tan().ln()))
            }
            Flat::World(at) => {
                // Equal Earth (Savric, Patterson and Jenny, 2018).
                let (a1, a2, a3, a4) = (1.340264, -0.081106, 0.000893, 0.003796);
                let t = (3f64.sqrt() / 2.0 * lat.to_radians().sin()).asin();
                let t2 = t * t;
                let t6 = t2 * t2 * t2;
                let down = 9.0 * a4 * t6 * t2 + 7.0 * a3 * t6 + 3.0 * a2 * t2 + a1;
                let x = 2.0 * 3f64.sqrt() * (turned(lon, at) - at).to_radians() * t.cos() / (3.0 * down);
                (x, -(t * (a4 * t6 * t2 + a3 * t6 + a2 * t2 + a1)))
            }
            Flat::About(at, lat0) => {
                // Lambert's azimuthal equal area.
                let (l, f, f0) = ((turned(lon, at) - at).to_radians(), lat.to_radians(), lat0.to_radians());
                let k = (2.0 / (1.0 + f0.sin() * f.sin() + f0.cos() * f.cos() * l.cos()).max(1e-6)).sqrt();
                (k * f.cos() * l.sin(), -(k * (f0.cos() * f.sin() - f0.sin() * f.cos() * l.cos())))
            }
        }
    }
}

/// `x0, y0, x1, y1`.
type Box4 = (f64, f64, f64, f64);

const NOWHERE: Box4 = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);

fn both(a: Box4, b: Box4) -> Box4 {
    (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
}

fn around<'a>(points: impl IntoIterator<Item = &'a Point>) -> Box4 {
    points.into_iter().fold(NOWHERE, |b, p| both(b, (p.0, p.1, p.0, p.1)))
}

/// How far apart two boxes are.
fn apart(a: Box4, b: Box4) -> f64 {
    let gap = |a0: f64, a1: f64, b0: f64, b1: f64| (b0 - a1).max(a0 - b1).max(0.0);
    gap(a.0, a.2, b.0, b.2).hypot(gap(a.1, a.3, b.1, b.3))
}

fn surface(ring: &[Point]) -> f64 {
    ring.windows(2).map(|w| w[0].0 * w[1].1 - w[1].0 * w[0].1).sum::<f64>().abs() / 2.0
}

/// What is not a region's shape: the codes that always have a corner (distance alone says for the others), and points in
/// degrees the area reaches and does not go past.
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame<'a> {
    pub far: &'a [&'a str],
    pub reaches: &'a [Point],
}

/// `shapes` in degrees as an area.
pub fn area(name: &str, shapes: &[Shape], flat: Flat, frame: Frame) -> Result<Area, String> {
    let at = middle(shapes);
    let edge = match flat {
        Flat::Mercator => at,
        Flat::World(at) | Flat::About(at, _) => at,
    } - 180.0;
    let reach = around(&frame.reaches.iter().map(|p| flat.put(*p, at)).collect::<Vec<_>>());
    let laid = |p: &Polygon| -> Vec<Polygon> {
        // One that goes around the back of the map is two, one at each side.
        let turn: Polygon = p.iter().map(|r| r.iter().map(|q| (turned(q.0, edge + 180.0), q.1)).collect()).collect();
        let torn = turn[0].windows(2).any(|w| (w[1].0 - w[0].0).abs() > 180.0);
        let parts = if torn {
            let whole: Polygon = p.iter().map(|r| r.iter().map(|q| (turned(q.0, edge), q.1)).collect()).collect();
            [(edge - 180.0, edge, 360.0 - 1e-9), (edge, edge + 180.0, 1e-9)].into_iter().filter_map(|(a, b, by)| within(&whole, (a, -90.0, b, 90.0)).map(|p| p.into_iter().map(|r| r.into_iter().map(|q| (q.0 + by, q.1)).collect()).collect())).collect()
        } else {
            vec![turn]
        };
        let put: Vec<Polygon> = parts.into_iter().map(|p: Polygon| p.into_iter().map(|r| r.into_iter().map(|q| flat.put(q, at)).collect()).collect()).collect();
        if frame.reaches.is_empty() { put } else { put.iter().filter_map(|p| within(p, reach)).collect() }
    };
    let up_close = flat == Flat::Mercator;
    let mut flat: Vec<Shape> = shapes.iter().map(|s| Shape { polygons: s.polygons.iter().flat_map(laid).collect(), ..s.clone() }).collect();
    flat.retain(|s| s.polygons.iter().any(|p| p.first().is_some_and(|r| r.len() > 3)));
    if flat.is_empty() {
        return Err("The file has no outlines of regions.".into());
    }
    // On a map of countries every one is where it is.
    if up_close {
        corners(&mut flat, frame.far);
    }
    cut(name, &flat)
}

/// Move the regions far from the others into a corner, and leave out the far parts of the others.
fn corners(shapes: &mut [Shape], far: &[&str]) {
    struct Part {
        shape: usize,
        polygon: usize,
        of: Box4,
        size: f64,
        group: usize,
    }
    let mut parts: Vec<Part> = Vec::new();
    for (si, s) in shapes.iter().enumerate() {
        for (pi, p) in s.polygons.iter().enumerate() {
            parts.push(Part { shape: si, polygon: pi, of: around(&p[0]), size: surface(&p[0]), group: 0 });
        }
    }
    let near = FAR * parts.iter().map(|p| p.size).sum::<f64>().sqrt();
    let always = |s: usize| far.contains(&shapes[s].code.as_str());
    // Groups of parts that are near one another; `far` ones keep to themselves.
    let mut groups = 0;
    let mut seen = vec![false; parts.len()];
    for i in 0..parts.len() {
        if seen[i] {
            continue;
        }
        seen[i] = true;
        let mut next = vec![i];
        while let Some(j) = next.pop() {
            parts[j].group = groups;
            for k in 0..parts.len() {
                let apart_by_name = (always(parts[j].shape) || always(parts[k].shape)) && parts[j].shape != parts[k].shape;
                if !seen[k] && !apart_by_name && apart(parts[j].of, parts[k].of) <= near {
                    seen[k] = true;
                    next.push(k);
                }
            }
        }
        groups += 1;
    }
    // The main one has the most regions, and then the most surface.
    let score = |g: usize| {
        let of: BTreeSet<usize> = parts.iter().filter(|p| p.group == g).map(|p| p.shape).collect();
        (of.len() as f64, parts.iter().filter(|p| p.group == g).map(|p| p.size).sum::<f64>())
    };
    let main = (0..groups).max_by(|a, b| score(*a).partial_cmp(&score(*b)).unwrap_or(std::cmp::Ordering::Equal)).unwrap_or(0);
    let home: BTreeSet<usize> = parts.iter().filter(|p| p.group == main).map(|p| p.shape).collect();
    // The other groups with regions that are nowhere else, the largest part of each region saying where it is.
    let mut away: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for s in (0..shapes.len()).filter(|s| !home.contains(s)) {
        if let Some(p) = parts.iter().filter(|p| p.shape == s).max_by(|a, b| a.size.total_cmp(&b.size)) {
            away.entry(p.group).or_default().insert(s);
        }
    }
    if home.len() * 2 < shapes.len() || away.len() > CORNERS {
        return;
    }
    let kept = |p: &Part| p.group == main || away.get(&p.group).is_some_and(|s| s.contains(&p.shape));
    let whole = parts.iter().filter(|p| p.group == main).fold(NOWHERE, |b, p| both(b, p.of));
    let wide = |x: &(usize, Box4, f64)| (x.1 .2 - x.1 .0) * x.2;
    let tall = |x: &(usize, Box4, f64)| (x.1 .3 - x.1 .1) * x.2;
    if !away.is_empty() {
        let (w, h) = (whole.2 - whole.0, whole.3 - whole.1);
        let room = ROOM * w.max(h);
        let land: Vec<Point> = parts.iter().filter(|p| p.group == main).flat_map(|p| shapes[p.shape].polygons[p.polygon][0].iter().copied()).collect();
        // Each group's own box and its size in the corner, how high the row of them is, and where it starts.
        let row = |part: f64| {
            let side = part * w.min(h).max(w.max(h) * 0.6);
            let boxes: Vec<(usize, Box4, f64)> = away
                .keys()
                .map(|g| {
                    let b = parts.iter().filter(|p| p.group == *g && kept(p)).fold(NOWHERE, |b, p| both(b, p.of));
                    let (bw, bh) = ((b.2 - b.0).max(1e-9), (b.3 - b.1).max(1e-9));
                    (*g, b, (side * 1.5 / bw).min(side / bh))
                })
                .collect();
            let long = boxes.iter().map(wide).sum::<f64>() + room * (boxes.len() - 1) as f64;
            let high = boxes.iter().map(tall).fold(0.0, f64::max);
            let free = |x: f64, y: f64| !land.iter().any(|p| p.0 > x - room && p.0 < x + long + room && p.1 > y - room && p.1 < y + high + room);
            // The corners of the area, the bottom left first.
            let spots = [(whole.0, whole.3 - high), (whole.2 - long, whole.3 - high), (whole.0, whole.1), (whole.2 - long, whole.1)];
            (boxes, high, spots.into_iter().find(|s| free(s.0, s.1)))
        };
        let (boxes, high, spot) = CORNER.into_iter().map(row).find(|r| r.2.is_some()).unwrap_or_else(|| row(CORNER[1]));
        // Where none is free, a row under it.
        let (mut x, y) = spot.unwrap_or((whole.0, whole.3 + 2.0 * room));
        for b in &boxes {
            let (g, of, k) = *b;
            let down = y + high - tall(b);
            for p in parts.iter().filter(|p| p.group == g && kept(p)) {
                for ring in &mut shapes[p.shape].polygons[p.polygon] {
                    for q in ring {
                        *q = (x + (q.0 - of.0) * k, down + (q.1 - of.1) * k);
                    }
                }
            }
            x += wide(b) + room;
        }
    }
    // From the last, so that the numbers of the others hold.
    for p in parts.iter().rev().filter(|p| !kept(p)) {
        shapes[p.shape].polygons.remove(p.polygon);
    }
}

/// A point's bits: neighbors share theirs exactly.
type Exact = (u64, u64);

fn exact(p: Point) -> Exact {
    // Zero has one spelling.
    ((p.0 + 0.0).to_bits(), (p.1 + 0.0).to_bits())
}

/// Flat shapes on the grid, cut into the lines they share.
fn cut(name: &str, shapes: &[Shape]) -> Result<Area, String> {
    if shapes.len() > MOST_REGIONS {
        return Err(format!("The file has {} regions. A map has at most {MOST_REGIONS}.", shapes.len()));
    }
    let of = around(shapes.iter().flat_map(|s| &s.polygons).flatten().flatten());
    let scale = GRID / (of.2 - of.0).max(of.3 - of.1).max(1e-12);
    let out = lined(name, shapes, of, scale, MOVES)?;
    out.problem().map_or(Ok(out), Err)
}

/// `shapes` where they are, not laid flat: a grid of the whole world, `per_degree` steps to a degree, from the longitude
/// -180 to the right and from the latitude 90 down. A line may move by `moves` steps.
pub fn in_degrees(shapes: &[Shape], per_degree: f64, moves: f64) -> Result<Area, String> {
    let down = |p: &Polygon| -> Polygon { p.iter().map(|r| r.iter().map(|q| (q.0, -q.1)).collect()).collect() };
    let shapes: Vec<Shape> = shapes.iter().map(|s| Shape { polygons: s.polygons.iter().map(down).collect(), ..s.clone() }).collect();
    lined("", &shapes, (-180.0, -90.0, 180.0, 90.0), per_degree, moves)
}

/// Shapes in the box `of`, `scale` steps of the grid for each of its units, cut into the lines they share.
fn lined(name: &str, shapes: &[Shape], of: Box4, scale: f64, may_move: f64) -> Result<Area, String> {
    // A point's place among all, and those beside it in any outline.
    let mut ids: HashMap<Exact, u32> = HashMap::new();
    let mut points: Vec<Point> = Vec::new();
    let mut rings: Vec<(usize, Vec<u32>)> = Vec::new();
    for (si, s) in shapes.iter().enumerate() {
        // Its largest outline is always drawn, and a speck of another is not.
        let largest = s.polygons.iter().map(|p| surface(&p[0])).fold(0.0, f64::max);
        for p in &s.polygons {
            for (ri, r) in p.iter().enumerate() {
                let b = around(r);
                let seen = (b.2 - b.0).max(b.3 - b.1) * scale > 2.0 * may_move;
                if r.len() < 4 || !(seen || (ri == 0 && surface(r) >= largest)) {
                    continue;
                }
                let mut ring: Vec<u32> = Vec::with_capacity(r.len());
                for q in r {
                    let id = *ids.entry(exact(*q)).or_insert_with(|| {
                        points.push(((q.0 - of.0) * scale, (q.1 - of.1) * scale));
                        points.len() as u32 - 1
                    });
                    if ring.last() != Some(&id) {
                        ring.push(id);
                    }
                }
                if ring.len() > 1 && ring.first() == ring.last() {
                    ring.pop();
                }
                if ring.len() > 2 {
                    rings.push((si, ring));
                }
            }
        }
    }
    // A line ends where a point has other than two beside it.
    let mut beside: Vec<Vec<u32>> = vec![Vec::new(); points.len()];
    for (_, r) in &rings {
        for i in 0..r.len() {
            let (a, b) = (r[i], r[(i + 1) % r.len()]);
            for (x, y) in [(a, b), (b, a)] {
                if !beside[x as usize].contains(&y) {
                    beside[x as usize].push(y);
                }
            }
        }
    }
    let ends = |p: u32| beside[p as usize].len() != 2;
    let mut lines: Vec<Vec<u32>> = Vec::new();
    let mut known: HashMap<Vec<u32>, i32> = HashMap::new();
    let mut add = |line: Vec<u32>| -> i32 {
        if let Some(n) = known.get(&line) {
            return *n;
        }
        let n = lines.len() as i32;
        let mut back = line.clone();
        back.reverse();
        known.insert(back, -n - 1);
        known.insert(line.clone(), n);
        lines.push(line);
        n
    };
    let mut outlines: Vec<Vec<Vec<i32>>> = vec![Vec::new(); shapes.len()];
    for (si, r) in &rings {
        let n = r.len();
        let mut parts = Vec::new();
        match r.iter().position(|p| ends(*p)) {
            None => {
                // Closed on itself: it starts at its least point, so that who shares it finds the same line.
                let s = (0..n).min_by_key(|i| r[*i]).unwrap_or(0);
                parts.push(add((0..=n).map(|i| r[(s + i) % n]).collect()));
            }
            Some(s) => {
                let mut line = vec![r[s]];
                for i in 1..=n {
                    let p = r[(s + i) % n];
                    line.push(p);
                    if ends(p) {
                        parts.push(add(std::mem::replace(&mut line, vec![p])));
                    }
                }
            }
        }
        outlines[*si].push(parts);
    }
    let mut outlines: Vec<Vec<Vec<i32>>> = outlines.into_iter().map(|r| joined(r, &lines)).collect();
    // How far the points of each line may move: less where a small region between others would be left with no room inside.
    let mut moves = vec![may_move; lines.len()];
    let line_of = |n: i32| if n < 0 { -n - 1 } else { n } as usize;
    let flat = |r: &[i32], moves: &[f64]| {
        let left: BTreeSet<(i32, i32)> = r.iter().flat_map(|n| rounded(&lines[line_of(*n)], &points, moves[line_of(*n)])).collect();
        left.len() < 3
    };
    for r in outlines.iter().flatten() {
        for _ in 0..5 {
            if !flat(r, &moves) {
                break;
            }
            r.iter().for_each(|n| moves[line_of(*n)] /= 2.0);
        }
    }
    // An outline with no room inside even so, as a sliver of shore between a border and a lake, is left out where the
    // region has another.
    for of in &mut outlines {
        let room: Vec<bool> = of.iter().map(|r| !flat(r, &moves)).collect();
        if room.contains(&true) {
            let mut room = room.into_iter();
            of.retain(|_| room.next().unwrap_or(true));
        }
    }
    // Only the lines still in an outline, each simplified.
    let mut place: HashMap<i32, i32> = HashMap::new();
    let mut texts: Vec<String> = Vec::new();
    let mut regions = Vec::with_capacity(shapes.len());
    for (s, rings) in shapes.iter().zip(outlines) {
        let rings: Vec<Vec<i32>> = rings
            .into_iter()
            .map(|r| {
                r.into_iter()
                    .map(|n| {
                        let line = if n < 0 { -n - 1 } else { n };
                        let at = *place.entry(line).or_insert_with(|| {
                            texts.push(written(&rounded(&lines[line as usize], &points, moves[line as usize])));
                            texts.len() as i32 - 1
                        });
                        if n < 0 { -at - 1 } else { at }
                    })
                    .collect()
            })
            .collect();
        if !rings.is_empty() {
            regions.push(Region { name: s.name.clone(), code: s.code.clone(), also: s.also.clone(), rings });
        }
    }
    let side = |a: f64, b: f64| (((b - a) * scale).round() as u32).max(1);
    Ok(Area { name: name.into(), size: (side(of.0, of.2), side(of.1, of.3)), lines: texts, regions })
}

/// A region's rings without the lines it has on both sides, as where a map's edge cuts it or its parts were joined.
fn joined(rings: Vec<Vec<i32>>, lines: &[Vec<u32>]) -> Vec<Vec<i32>> {
    let all: BTreeSet<i32> = rings.iter().flatten().copied().collect();
    let inner = |n: i32| all.contains(&(-n - 1));
    if !all.iter().any(|n| inner(*n)) {
        return rings;
    }
    let ends = |n: i32| {
        let l = &lines[if n < 0 { -n - 1 } else { n } as usize];
        let (a, b) = (l[0], l[l.len() - 1]);
        if n < 0 { (b, a) } else { (a, b) }
    };
    let mut left: Vec<i32> = rings.into_iter().flatten().filter(|n| !inner(*n)).collect();
    let mut out = Vec::new();
    while let Some(first) = left.pop() {
        let mut ring = vec![first];
        let (start, mut at) = ends(first);
        while at != start {
            // Outlines that were drawn in other directions meet here too.
            let Some(i) = left.iter().rposition(|n| ends(*n).0 == at || ends(*n).1 == at) else { break };
            let n = left.swap_remove(i);
            let n = if ends(n).0 == at { n } else { -n - 1 };
            at = ends(n).1;
            ring.push(n);
        }
        if at == start {
            out.push(ring);
        }
    }
    out
}

/// A line on the grid, without the points that say nothing at its size (Douglas and Peucker's).
fn rounded(line: &[u32], points: &[Point], moves: f64) -> Vec<(i32, i32)> {
    let at: Vec<Point> = line.iter().map(|p| points[*p as usize]).collect();
    let last = at.len() - 1;
    let mut keep = vec![false; at.len()];
    (keep[0], keep[last]) = (true, true);
    let mut todo = vec![(0, last)];
    let closed = line[0] == line[last];
    if closed {
        // Its furthest point and the one furthest from both: a ring is never less than a triangle.
        let far = (1..last).max_by(|a, b| gap(at[*a], at[0], at[0]).total_cmp(&gap(at[*b], at[0], at[0]))).unwrap_or(0);
        let third = (1..last).filter(|i| *i != far).max_by(|a, b| gap(at[*a], at[0], at[far]).total_cmp(&gap(at[*b], at[0], at[far]))).unwrap_or(far);
        let (a, b) = (far.min(third), far.max(third));
        (keep[a], keep[b]) = (true, true);
        todo = vec![(0, a), (a, b), (b, last)];
    }
    while let Some((a, b)) = todo.pop() {
        if b <= a + 1 {
            continue;
        }
        let (mut far, mut most) = (a, 0.0);
        for i in a + 1..b {
            let d = gap(at[i], at[a], at[b]);
            if d > most {
                (far, most) = (i, d);
            }
        }
        if most > moves {
            keep[far] = true;
            todo.extend([(a, far), (far, b)]);
        }
    }
    let mut out: Vec<(i32, i32)> = Vec::new();
    for (i, p) in at.iter().enumerate().filter(|(i, _)| keep[*i]) {
        let p = (p.0.round() as i32, p.1.round() as i32);
        // The ends stay, whatever is beside them: other lines meet there.
        if out.last() != Some(&p) || (i == last && out.len() == 1) {
            out.push(p);
        }
    }
    out
}

/// How far `p` is from the piece of line between `a` and `b`.
fn gap(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let long = dx * dx + dy * dy;
    let t = if long > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / long).clamp(0.0, 1.0) } else { 0.0 };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

/// The polygons of a GeoJSON geometry.
pub fn polygons(geometry: &Value) -> Vec<Polygon> {
    let ring = |r: &Value| -> Ring { r.as_array().into_iter().flatten().filter_map(|p| Some((p.get(0)?.as_f64()?, p.get(1)?.as_f64()?))).collect() };
    let polygon = |p: &Value| -> Option<Polygon> {
        let rings: Polygon = p.as_array()?.iter().map(ring).collect();
        rings.first().is_some_and(|r| r.len() > 3).then_some(rings)
    };
    match geometry["type"].as_str() {
        Some("Polygon") => polygon(&geometry["coordinates"]).into_iter().collect(),
        Some("MultiPolygon") => geometry["coordinates"].as_array().into_iter().flatten().filter_map(polygon).collect(),
        Some("GeometryCollection") => geometry["geometries"].as_array().into_iter().flatten().flat_map(polygons).collect(),
        _ => Vec::new(),
    }
}

/// The part of a polygon inside a box of degrees `west, south, east, north`.
pub fn within(polygon: &Polygon, frame: Box4) -> Option<Polygon> {
    let side = |ring: &Ring, inside: &dyn Fn(Point) -> bool, cross: &dyn Fn(Point, Point) -> Point| -> Ring {
        let mut out = Ring::new();
        for w in ring.windows(2) {
            match (inside(w[0]), inside(w[1])) {
                (true, true) => out.push(w[1]),
                (true, false) => out.push(cross(w[0], w[1])),
                (false, true) => out.extend([cross(w[0], w[1]), w[1]]),
                (false, false) => {}
            }
        }
        if let Some(first) = out.first().copied() {
            out.push(first);
        }
        out
    };
    let upright = |x: f64| move |a: Point, b: Point| (x, a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0));
    let level = |y: f64| move |a: Point, b: Point| (a.0 + (b.0 - a.0) * (y - a.1) / (b.1 - a.1), y);
    let rings: Polygon = polygon
        .iter()
        .map(|r| {
            let r = side(r, &|p| p.0 >= frame.0, &upright(frame.0));
            let r = side(&r, &|p| p.0 <= frame.2, &upright(frame.2));
            let r = side(&r, &|p| p.1 >= frame.1, &level(frame.1));
            side(&r, &|p| p.1 <= frame.3, &level(frame.3))
        })
        .collect();
    let rings: Polygon = rings.into_iter().enumerate().filter(|(i, r)| *i == 0 || r.len() > 3).map(|(_, r)| r).collect();
    rings.first().is_some_and(|r| r.len() > 3).then_some(rings)
}

/// The property names that say what a region is called, in the order they are looked for.
const NAMED: [&str; 24] = [
    "name", "nome", "nombre", "nom", "naam", "label", "title", "bairro", "barrio", "neighborhood", "neighbourhood", "nm_bairro", "nm_mun", "nm_municip", "municipio", "city", "town", "ward", "district", "distrito",
    "borough", "quartier", "zone", "name_en",
];
/// The most of a region's properties that find it, and the longest.
const PROPERTIES: usize = 8;
const LONG: usize = 80;

/// The area of a developer's GeoJSON file, called `name`: a region for each of its features. A region has the name its
/// file says, and is found by any other of its short properties too. Or why the file is no map.
pub fn from_geojson(name: &str, text: &str) -> Result<Area, String> {
    let file: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("The file is not GeoJSON: {e}"))?;
    let features = file["features"].as_array().ok_or("The file is not GeoJSON with a list of features.")?;
    if features.len() > 20 * MOST_REGIONS {
        return Err(format!("The file has {} regions. A map has at most {MOST_REGIONS}.", features.len()));
    }
    let said = |v: &Value| match v {
        Value::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty() && s.chars().count() <= LONG),
        Value::Number(n) if n.is_i64() || n.is_u64() => Some(n.to_string()),
        _ => None,
    };
    // The property with the regions' names: the first of those names there are, or the text that says the most.
    let mut texts: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (k, v) in features.iter().filter_map(|f| f["properties"].as_object()).flatten() {
        if let Some(s) = v.as_str().filter(|s| s.chars().any(char::is_alphabetic) && s.chars().count() <= LONG) {
            texts.entry(k).or_default().insert(s);
        }
    }
    let known = NAMED.iter().find_map(|n| texts.keys().find(|k| k.eq_ignore_ascii_case(n)).copied());
    let named = known.or_else(|| texts.iter().max_by_key(|(_, v)| v.len()).map(|(k, _)| *k));
    let mut shapes: Vec<Shape> = Vec::new();
    for (i, f) in features.iter().enumerate() {
        let polygons = polygons(&f["geometry"]);
        if polygons.is_empty() {
            continue;
        }
        if polygons.iter().flatten().flatten().any(|p| p.0.abs() > 360.0 || p.1.abs() > 90.0) {
            return Err("The file's points are not longitudes and latitudes in degrees (WGS 84). Save it in those and add it again.".into());
        }
        let name = named.and_then(|n| said(&f["properties"][n])).unwrap_or_else(|| said(&f["id"]).unwrap_or_else(|| (i + 1).to_string()));
        let mut also: Vec<String> = f["properties"].as_object().into_iter().flatten().filter(|(k, _)| Some(k.as_str()) != named).filter_map(|(_, v)| said(v)).collect();
        also.extend(said(&f["id"]));
        also.truncate(PROPERTIES);
        // One region of several features is one.
        match shapes.iter_mut().find(|s| s.name == name && s.also == also) {
            Some(s) => s.polygons.extend(polygons),
            None => shapes.push(Shape { name, code: String::new(), also, polygons }),
        }
    }
    area(name, &shapes, Flat::Mercator, Frame::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn square(name: &str, x: f64, y: f64, side: f64) -> Shape {
        // Its sides have points of their own, as real borders do.
        let mut ring: Ring = Vec::new();
        for (dx, dy) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)] {
            let from = ring.last().map_or((x, y), |p| (p.0 + dx * side / 10.0, p.1 + dy * side / 10.0));
            for i in 0..10 {
                ring.push((from.0 + dx * side * i as f64 / 10.0, from.1 + dy * side * i as f64 / 10.0));
            }
        }
        ring.push(ring[0]);
        Shape { name: name.into(), polygons: vec![vec![ring]], ..Shape::default() }
    }

    fn around_of(area: &Area, i: usize) -> Box4 {
        area.outlines().unwrap()[i].iter().flatten().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |b, q| (b.0.min(q.0), b.1.min(q.1), b.2.max(q.0), b.3.max(q.1)))
    }

    /// Neighbors have one line between them, so nothing opens between two regions however it is simplified.
    #[test]
    fn neighbors_share_their_line() {
        let a = area("Two", &[square("a", 0.0, 0.0, 1.0), square("b", 1.0, 0.0, 1.0)], Flat::Mercator, Frame::default()).unwrap();
        assert_eq!((a.lines.len(), a.regions.len(), a.problem()), (3, 2, None), "{a:?}");
        let used: Vec<i32> = a.regions.iter().flat_map(|r| &r.rings).flatten().map(|n| if *n < 0 { -n - 1 } else { *n }).collect();
        assert_eq!(used.len(), 4, "one of the three twice: {used:?}");
        assert_eq!((around_of(&a, 0).2, around_of(&a, 0).0), (around_of(&a, 1).0, 0.0));
    }

    /// A region far from the others is drawn smaller near them, unless every one is where it is.
    #[test]
    fn a_far_region_is_in_a_corner() {
        let shapes = [square("a", 0.0, 40.0, 5.0), square("b", 5.0, 40.0, 5.0), square("c", 80.0, 0.0, 20.0)];
        let near = area("Near", &shapes, Flat::Mercator, Frame::default()).unwrap();
        let (a, c) = (around_of(&near, 0), around_of(&near, 2));
        assert!(c.2 - c.0 < a.2 - a.0 && (a.2 - a.0) * 2.5 > f64::from(near.size.0), "{a:?} {c:?} {:?}", near.size);
        let there = area("There", &shapes, Flat::World(0.0), Frame::default()).unwrap();
        assert!(around_of(&there, 0).2 - around_of(&there, 0).0 < f64::from(there.size.0) / 5.0);
    }

    /// One that crosses the edge of the world is at both sides, and nothing runs across the map.
    #[test]
    fn the_edge_of_the_world_cuts() {
        let a = area("World", &[square("a", 0.0, 0.0, 10.0), square("b", 175.0, 0.0, 10.0)], Flat::World(0.0), Frame::default()).unwrap();
        let rings = &a.outlines().unwrap()[1];
        assert_eq!(rings.len(), 2, "{rings:?}");
        for r in rings {
            let (lo, hi) = r.iter().fold((f64::MAX, f64::MIN), |b, p| (b.0.min(p.0), b.1.max(p.0)));
            assert!(hi - lo < GRID / 20.0, "{lo} to {hi}");
        }
    }

    /// A developer's file: its names from the property that has them, found by its codes too; and why a file is no map.
    #[test]
    fn a_file_of_geojson_is_a_map() {
        let ring = |x: f64| json!([[[x, 10.0], [x + 1.0, 10.0], [x + 1.0, 11.0], [x, 11.0], [x, 10.0]]]);
        let f = |id: u32, name: &str, x: f64| json!({"type": "Feature", "properties": {"CD_BAIRRO": id, "NM_BAIRRO": name, "area": 1.5}, "geometry": {"type": "Polygon", "coordinates": ring(x)}});
        let text = json!({"type": "FeatureCollection", "features": [f(101, "Centro", 0.0), f(102, "Lapa", 1.0), {"type": "Feature", "properties": {}, "geometry": null}]}).to_string();
        let a = from_geojson("Bairros", &format!("\u{feff}{text}")).unwrap();
        assert_eq!(a.regions.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Centro", "Lapa"]);
        assert_eq!((a.finder().find("102"), a.finder().find("lapa")), (Some(1), Some(1)));
        // The same after the insight's file.
        assert_eq!(serde_json::from_str::<Area>(&serde_json::to_string(&a).unwrap()).unwrap(), a);
        for (bad, why) in [("x", "not GeoJSON"), ("{\"type\": \"Feature\"}", "list of features"), (&text.replace("10.0", "7500000.0"), "longitudes and latitudes"), ("{\"features\": []}", "")] {
            let said = from_geojson("x", bad).unwrap_err();
            assert!(said.contains(why) && !said.is_empty(), "{bad}: {said}");
        }
    }
}
