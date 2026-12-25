// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The marks' look (spec 125 R1, R3, R4): gradients, opacity, round corners, shadow and glow, as SVG.
//!
//! Gradients and the filter are `<defs>` of the visual's own `<svg>`, named by the visual's id, so two visuals on a
//! page never share one. A visual that asks for none has no `<defs>` and is drawn as before.

use std::fmt::Write as _;

use cobolt_insight::look::color::num;
use cobolt_insight::model::{Color, Glow, GradientKind, Shadow, StopColor, Style};

use super::{rgb, rgb3, Rgba};

/// What the marks of one visual are drawn with.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Marks {
    /// The start of every name in the visual's `<defs>`.
    id: String,
    fills: Vec<cobolt_insight::model::Gradient>,
    /// 0 to 1; 1 is written nowhere.
    pub opacity: f64,
    /// The corners of a bar, when the look says.
    radius: Option<f64>,
    shadow: Option<Shadow>,
    glow: Option<Glow>,
}

fn fixed(c: &Color) -> Rgba {
    let (r, g, b) = c.rgb();
    [r, g, b, 255]
}

impl Marks {
    pub fn of(id: &str, look: &Style) -> Marks {
        let id: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
        Marks {
            id: format!("pr-{id}"),
            fills: look.fills.iter().filter(|g| g.kind != GradientKind::Conic).cloned().collect(),
            opacity: look.mark_opacity.unwrap_or(1.0).clamp(0.0, 1.0),
            radius: look.mark_radius,
            shadow: look.mark_shadow.clone().filter(|s| s.alpha > 0.0),
            glow: look.mark_glow.clone().filter(|g| g.alpha > 0.0),
        }
    }

    /// The marks throw a shadow or glow: they are drawn in a group of their own, so their labels do not.
    pub fn effects(&self) -> bool {
        self.shadow.is_some() || self.glow.is_some()
    }

    fn fill_of(&self, i: usize) -> Option<&cobolt_insight::model::Gradient> {
        (!self.fills.is_empty()).then(|| &self.fills[i % self.fills.len()])
    }

    /// The paint of series `i`, whose color is `color`: a gradient, or the color.
    pub fn paint(&self, i: usize, color: Rgba) -> String {
        match self.fill_of(i) {
            Some(_) => format!("url(#{}-f{i})", self.id),
            None => rgb(color),
        }
    }

    /// The colors series `i` shows, each with its opacity over the card: for the ink of a label on a mark.
    pub fn shown(&self, i: usize, color: Rgba) -> Vec<(Rgba, f64)> {
        match self.fill_of(i) {
            Some(g) => g.stops.iter().map(|s| (match &s.color { StopColor::Series => color, StopColor::Fixed(c) => fixed(c) }, s.alpha * self.opacity)).collect(),
            None => vec![(color, self.opacity)],
        }
    }

    /// The color series `i` is known by, in the legend and on a line: its own, or its gradient's first fixed one when
    /// the gradient never uses its own.
    pub fn known_by(&self, i: usize, color: Rgba) -> Rgba {
        match self.fill_of(i) {
            Some(g) if g.stops.iter().all(|s| s.color != StopColor::Series) => g.stops.iter().find_map(|s| match &s.color { StopColor::Fixed(c) => Some(fixed(c)), _ => None }).unwrap_or(color),
            _ => color,
        }
    }

    /// ` fill-opacity="…"` when the marks are not opaque.
    pub fn fill_opacity(&self) -> String {
        if self.opacity < 1.0 { format!(" fill-opacity=\"{}\"", num(self.opacity)) } else { String::new() }
    }

    /// The same for a stroke.
    pub fn stroke_opacity(&self) -> String {
        if self.opacity < 1.0 { format!(" stroke-opacity=\"{}\"", num(self.opacity)) } else { String::new() }
    }

    /// The corner radius of a bar `w` × `h`: at most half its short side.
    pub fn corner(&self, w: f64, h: f64) -> String {
        match self.radius {
            Some(r) => num(r.min(w / 2.0).min(h / 2.0).max(0.0)),
            None => "2".into(),
        }
    }

    /// ` filter="…"` for the group of marks.
    pub fn filter(&self) -> String {
        if self.effects() { format!(" filter=\"url(#{}-fx)\"", self.id) } else { String::new() }
    }

    /// The `<defs>` for `series` series of colors `color(i)`, on a picture `w` × `h`.
    pub fn defs(&self, series: usize, color: impl Fn(usize) -> Rgba, w: f64, h: f64) -> String {
        if self.fills.is_empty() && !self.effects() {
            return String::new();
        }
        let mut out = String::from("<defs>");
        for i in 0..if self.fills.is_empty() { 0 } else { series.max(1) } {
            let Some(g) = self.fill_of(i) else { continue };
            let id = format!("{}-f{i}", self.id);
            let tag = if g.kind == GradientKind::Radial {
                let _ = write!(out, "<radialGradient id=\"{id}\" cx=\"{}%\" cy=\"{}%\" r=\"75%\">", num(g.center[0]), num(g.center[1]));
                "radialGradient"
            } else {
                // CSS's angle on the mark's own box: 0 up, clockwise.
                let a = g.angle.to_radians();
                let (dx, dy) = (a.sin() / 2.0, -a.cos() / 2.0);
                let _ = write!(out, "<linearGradient id=\"{id}\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\">", num(0.5 - dx), num(0.5 - dy), num(0.5 + dx), num(0.5 + dy));
                "linearGradient"
            };
            for s in &g.stops {
                let c = match &s.color { StopColor::Series => color(i), StopColor::Fixed(c) => fixed(c) };
                let _ = write!(out, "<stop offset=\"{}%\" stop-color=\"{}\"{}/>", num(s.at), rgb(c), if s.alpha < 1.0 { format!(" stop-opacity=\"{}\"", num(s.alpha)) } else { String::new() });
            }
            let _ = write!(out, "</{tag}>");
        }
        if self.effects() {
            // One pass over the whole picture: cheaper than a filter on every mark, and never cut at a thin bar's box.
            let _ = write!(out, "<filter id=\"{}-fx\" filterUnits=\"userSpaceOnUse\" x=\"0\" y=\"0\" width=\"{}\" height=\"{}\" color-interpolation-filters=\"sRGB\">", self.id, num(w), num(h));
            let mut under = Vec::new();
            if let Some(g) = &self.glow {
                let _ = write!(out, "<feGaussianBlur in=\"SourceGraphic\" stdDeviation=\"{}\" result=\"g0\"/>", num(g.size / 2.0));
                // Twice: a glow is brighter at its source than one blur leaves it.
                match &g.color {
                    StopColor::Series => {
                        let _ = write!(out, "<feComponentTransfer in=\"g0\" result=\"glow\"><feFuncA type=\"linear\" slope=\"{}\"/></feComponentTransfer>", num(g.alpha * 1.6));
                    }
                    StopColor::Fixed(c) => {
                        let _ = write!(out, "<feFlood flood-color=\"{}\" flood-opacity=\"{}\"/><feComposite in2=\"g0\" operator=\"in\" result=\"glow\"/>", c, num(g.alpha));
                    }
                }
                under.push("glow");
            }
            if let Some(s) = &self.shadow {
                let _ = write!(
                    out,
                    "<feGaussianBlur in=\"SourceAlpha\" stdDeviation=\"{}\"/><feOffset dx=\"{}\" dy=\"{}\" result=\"s0\"/><feFlood flood-color=\"{}\" flood-opacity=\"{}\"/><feComposite in2=\"s0\" operator=\"in\" result=\"shadow\"/>",
                    num(s.blur / 2.0), num(s.x), num(s.y), s.color, num(s.alpha)
                );
                under.push("shadow");
            }
            out.push_str("<feMerge>");
            for u in under {
                let _ = write!(out, "<feMergeNode in=\"{u}\"/>");
            }
            out.push_str("<feMergeNode in=\"SourceGraphic\"/></feMerge></filter>");
        }
        out.push_str("</defs>");
        out
    }
}

/// The colors `shown` leaves over `card`.
pub(super) fn over(shown: &[(Rgba, f64)], card: Rgba, dim: f64) -> Vec<super::contrast::Rgb> {
    shown.iter().map(|(c, a)| super::contrast::blend(rgb3(*c), rgb3(card), a * dim)).collect()
}
