// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The background animations (spec 117 §4.4, spec 125 R7): aurora, waves, constellation, drift and stars, behind the
//! page or behind one card.
//!
//! Each is a small inline SVG, or an element for each star, that `insight.css` moves with transforms and opacity only, which a browser composites
//! without drawing the page again. The host sets the turn's length as `--pr-turn`; the movement stops when the
//! viewer's system asks to reduce motion, and the picture stays. No randomness: the same insight is the same picture.

use std::fmt::Write as _;

use cobolt_insight::look::{backdrop_colors, color::num};
use cobolt_insight::model::{Anim, Backdrop, Color};
use serde_json::{json, Value};

/// The animation's markup and how long a turn takes, or nothing. `id` names its gradients on the page.
pub fn draw(b: Option<&Backdrop>, series: &[Color], id: &str) -> Value {
    let Some(b) = b.filter(|b| b.strength > 0.0) else { return Value::Null };
    let colors = backdrop_colors(b, series);
    let id: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    let picture = match b.anim {
        Anim::Aurora => blobs(&colors, &id, &[(20.0, 25.0, 46.0), (75.0, 20.0, 42.0), (50.0, 85.0, 50.0), (90.0, 75.0, 36.0)]),
        Anim::Drift => blobs(&colors, &id, &[(0.0, 50.0, 80.0), (100.0, 50.0, 80.0), (50.0, 0.0, 60.0)]),
        Anim::Waves => waves(&colors),
        Anim::Constellation => constellation(&colors, &id),
        Anim::Stars => stars(&colors, b.stars.unwrap_or(Backdrop::STARS)),
    };
    let html = format!("<div class=\"pr-iv-backdrop pr-bd-{}\" aria-hidden=\"true\">{picture}</div>", b.anim.name());
    json!({ "html": html, "seconds": b.seconds, "strength": b.strength })
}

/// Soft lights: a radial gradient each, in a 100 × 100 picture stretched over its place.
fn blobs(colors: &[Color], id: &str, at: &[(f64, f64, f64)]) -> String {
    let mut out = String::new();
    for (i, (x, y, r)) in at.iter().enumerate() {
        let c = &colors[i % colors.len()];
        let g = format!("pr-{id}-bd{i}");
        let _ = write!(
            out,
            "<svg class=\"pr-bd-{}\" viewBox=\"0 0 100 100\" preserveAspectRatio=\"none\"><defs><radialGradient id=\"{g}\"><stop offset=\"0%\" stop-color=\"{c}\"/><stop offset=\"100%\" stop-color=\"{c}\" stop-opacity=\"0\"/></radialGradient></defs><ellipse cx=\"{x}\" cy=\"{y}\" rx=\"{r}\" ry=\"{r}\" fill=\"url(#{g})\"/></svg>",
            i + 1
        );
    }
    out
}

/// Three waves, two periods wide, that slide by one.
fn waves(colors: &[Color]) -> String {
    let mut out = String::new();
    for i in 0..3 {
        let (y, amp) = (52.0 + 14.0 * f64::from(i), 9.0 - 2.0 * f64::from(i));
        let mut d = format!("M0 {}", num(y));
        for k in 0..4 {
            let up = if k % 2 == 0 { -amp } else { amp };
            let x = 50.0 * f64::from(k);
            let _ = write!(d, " C{} {} {} {} {} {}", num(x + 18.0), num(y + up), num(x + 32.0), num(y + up), num(x + 50.0), num(y));
        }
        let c = &colors[i as usize % colors.len()];
        let _ = write!(out, "<svg class=\"pr-bd-{}\" viewBox=\"0 0 200 100\" preserveAspectRatio=\"none\"><path d=\"{d} L200 100 L0 100 Z\" fill=\"{c}\" fill-opacity=\"0.55\"/></svg>", i + 1);
    }
    out
}

/// Stars that pass from left to right, each at its own speed, and two comets that cross now and then. Each is an element
/// as wide as its place, so that a move by its own width is one across; `data-fly` is what the host sets on it (no style
/// attribute: the page's CSP): how far down in %, its size, how many turns it takes to cross, how much of the way it has
/// done when the page opens, and its color. The biggest star is four times the smallest, which is a dot; the bigger, the
/// nearer, and so the faster.
fn stars(colors: &[Color], n: u32) -> String {
    let mut out = String::new();
    for i in 0..n {
        let k = f64::from(i);
        let near = ((k * 0.445_042 + 0.07) % 1.0).powi(3);
        let turns = 1.55 - 0.65 * near - 0.5 * ((k * 0.618_034) % 1.0);
        let _ = write!(
            out,
            "<i{} data-fly=\"{} {} {turns:.5} {} {}\"></i>",
            if i % 5 == 2 { " class=\"pr-bd-glow\"" } else { "" },
            num(((k * 0.754_878 + 0.13) % 1.0) * 100.0),
            num(1.0 + 3.0 * near),
            num((k * 0.569_84 + 0.21) % 1.0),
            colors[i as usize % colors.len()]
        );
    }
    for (class, y, turns, from, c) in [("pr-bd-down", 12, 1.7, 0.88, 0), ("pr-bd-up", 78, 2.9, 0.42, 1)] {
        let _ = write!(out, "<b class=\"{class}\" data-fly=\"{y} 1 {turns} {from} {}\"></b>", colors[c % colors.len()]);
    }
    out
}

/// Stars and the lines between near ones: a tile of 960 × 600 pixels, repeated. Stretched over a tall page, its lines
/// would be as thick as bars. The lines are one picture and the stars three, one for each beat they twinkle to: a star
/// that dims by itself has the browser draw the whole picture again on every frame.
fn constellation(colors: &[Color], id: &str) -> String {
    const N: usize = 46;
    // The golden ratio spreads them evenly with no pattern the eye finds.
    let stars: Vec<(f64, f64)> = (0..N).map(|i| (((i as f64 * 0.618_034) % 1.0) * 160.0, ((i as f64 * 0.754_878 + 0.13) % 1.0) * 100.0)).collect();
    let picture = |n: usize, inside: &str| {
        format!("<svg class=\"pr-bd-{n}\"><defs><pattern id=\"pr-{id}-sky{n}\" width=\"160\" height=\"100\" patternUnits=\"userSpaceOnUse\" patternTransform=\"scale(6)\">{inside}</pattern></defs><rect width=\"100%\" height=\"100%\" fill=\"url(#pr-{id}-sky{n})\"/></svg>")
    };
    let mut lines = String::from("<g stroke-width=\"0.18\">");
    for (i, a) in stars.iter().enumerate() {
        for b in stars.iter().skip(i + 1).filter(|b| (a.0 - b.0).hypot(a.1 - b.1) < 17.0) {
            let _ = write!(lines, "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-opacity=\"0.45\"/>", num(a.0), num(a.1), num(b.0), num(b.1), colors[i % colors.len()]);
        }
    }
    lines.push_str("</g>");
    let mut beats = [String::new(), String::new(), String::new()];
    for (i, (x, y)) in stars.iter().enumerate() {
        let _ = write!(beats[i % 3], "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\"/>", num(*x), num(*y), num(0.22 + 0.14 * (i % 3) as f64), colors[i % colors.len()]);
    }
    std::iter::once(picture(1, &lines)).chain(beats.iter().enumerate().map(|(i, b)| picture(i + 2, b))).collect()
}
