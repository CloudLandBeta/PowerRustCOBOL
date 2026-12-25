// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A sheet drawn as SVG, as the marks of a PDF (spec 117 §12): what a dashboard page prints on screen and in a browser is
//! what a desktop form saves, for both come from the one drawing.
//!
//! It reads the markup [`cobolt_insight_draw`] writes and nothing more. An element it does not know is an error and
//! never skipped, so a new kind of mark cannot go missing from a PDF without a word.

use cobolt_insight::contrast::Rgb;
use cobolt_insight::paper::metrics::width;
use cobolt_insight::paper::pdf::{Mark, Segment, Stroke};
use roxmltree::{Document, Node};

/// Where an element is drawn, and what it takes from the ones around it.
#[derive(Clone, Copy)]
struct At {
    x: f64,
    y: f64,
    scale: f64,
    opacity: f64,
}

impl At {
    fn point(&self, x: f64, y: f64) -> (f64, f64) {
        (self.x + x * self.scale, self.y + y * self.scale)
    }
}

/// The marks of the sheet `svg`, in px from its top left corner.
pub fn marks(svg: &str) -> Result<Vec<Mark>, String> {
    let doc = Document::parse(svg).map_err(|e| format!("The sheet cannot be read: {e}"))?;
    let mut out = Vec::new();
    children(doc.root_element(), At { x: 0.0, y: 0.0, scale: 1.0, opacity: 1.0 }, &mut out)?;
    Ok(out)
}

fn children(of: Node, at: At, out: &mut Vec<Mark>) -> Result<(), String> {
    of.children().filter(Node::is_element).try_for_each(|n| element(n, at, out))
}

fn element(n: Node, at: At, out: &mut Vec<Mark>) -> Result<(), String> {
    let mut at = at;
    at.opacity *= number(n, "opacity", 1.0)?;
    let get = |name: &str| number(n, name, 0.0);
    match n.tag_name().name() {
        "title" => {}
        "g" => children(n, at, out)?,
        "svg" => {
            let (x, y) = at.point(get("x")?, get("y")?);
            let numbers: Vec<f64> = n.attribute("viewBox").unwrap_or_default().split_whitespace().filter_map(|v| v.parse().ok()).collect();
            let &[left, top, w, h] = numbers.as_slice() else { return Err("A drawing in the sheet has no size.".into()) };
            let (over, down) = (number(n, "width", w)?, number(n, "height", h)?);
            let fit = (over / w).min(down / h);
            let inside = At { x: x + ((over - w * fit) / 2.0 - left * fit) * at.scale, y: y + ((down - h * fit) / 2.0 - top * fit) * at.scale, scale: at.scale * fit, ..at };
            children(n, inside, out)?;
        }
        "rect" => {
            let (x, y, w, h) = (get("x")?, get("y")?, get("width")?, get("height")?);
            if w > 0.0 && h > 0.0 {
                let r = number(n, "rx", 0.0)?.min(w / 2.0).min(h / 2.0);
                shape(n, at, round_rect(x, y, w, h, r), out)?;
            }
        }
        "circle" => {
            let (x, y, r) = (get("cx")?, get("cy")?, get("r")?);
            if r > 0.0 {
                shape(n, at, round_rect(x - r, y - r, 2.0 * r, 2.0 * r, r), out)?;
            }
        }
        "line" => shape(n, at, vec![Segment::Move(get("x1")?, get("y1")?), Segment::Line(get("x2")?, get("y2")?)], out)?,
        tag @ ("polygon" | "polyline") => {
            let mut outline = straight(n.attribute("points").unwrap_or_default())?;
            if tag == "polygon" {
                outline.push(Segment::Close);
            }
            shape(n, at, outline, out)?;
        }
        "path" => shape(n, at, path(n.attribute("d").unwrap_or_default())?, out)?,
        "text" => text(n, at, out)?,
        other => return Err(format!("The sheet has a <{other}>, which a PDF is not written with.")),
    }
    Ok(())
}

fn number(n: Node, name: &str, without: f64) -> Result<f64, String> {
    n.attribute(name).map_or(Ok(without), |v| v.trim().parse().map_err(|_| format!("{name}=\"{v}\" is not a number.")))
}

/// Points as lines, from the first to the last.
fn straight(points: &str) -> Result<Vec<Segment>, String> {
    let numbers = points.split([' ', ',']).filter(|t| !t.is_empty()).map(|t| t.parse::<f64>().map_err(|_| format!("{t} is not a number."))).collect::<Result<Vec<_>, _>>()?;
    Ok(numbers.chunks_exact(2).enumerate().map(|(i, p)| if i == 0 { Segment::Move(p[0], p[1]) } else { Segment::Line(p[0], p[1]) }).collect())
}

/// `M`, `L` and `Z`, in absolute coordinates.
fn path(d: &str) -> Result<Vec<Segment>, String> {
    let mut out = Vec::new();
    for part in d.split_inclusive(|c: char| c.is_ascii_alphabetic()).scan(' ', |command, t| {
        // Each part ends with the letter of the next one.
        let (numbers, next) = t.char_indices().next_back().filter(|(_, c)| c.is_ascii_alphabetic()).map_or((t, ' '), |(i, c)| (&t[..i], c));
        Some((std::mem::replace(command, next), numbers))
    }).chain(d.trim_end().ends_with(['Z', 'z']).then_some(('Z', ""))) {
        match part {
            (' ', t) if t.trim().is_empty() => {}
            ('M', t) => out.extend(straight(t)?),
            ('L', t) => out.extend(straight(t)?.into_iter().map(|s| if let Segment::Move(x, y) = s { Segment::Line(x, y) } else { s })),
            ('Z' | 'z', t) if t.trim().is_empty() => out.push(Segment::Close),
            (c, _) => return Err(format!("The sheet has a path with {c}, which a PDF is not written with.")),
        }
    }
    Ok(out)
}

/// A rectangle with corners of radius `r`: a circle, when that is half of both sides.
fn round_rect(x: f64, y: f64, w: f64, h: f64, r: f64) -> Vec<Segment> {
    let (right, bottom) = (x + w, y + h);
    if r <= 0.0 {
        return vec![Segment::Move(x, y), Segment::Line(right, y), Segment::Line(right, bottom), Segment::Line(x, bottom), Segment::Close];
    }
    // A quarter of a circle as one cubic curve.
    let k = r * (1.0 - 0.552_284_75);
    vec![
        Segment::Move(x + r, y),
        Segment::Line(right - r, y),
        Segment::Curve([right - k, y, right, y + k, right, y + r]),
        Segment::Line(right, bottom - r),
        Segment::Curve([right, bottom - k, right - k, bottom, right - r, bottom]),
        Segment::Line(x + r, bottom),
        Segment::Curve([x + k, bottom, x, bottom - k, x, bottom - r]),
        Segment::Line(x, y + r),
        Segment::Curve([x, y + k, x + k, y, x + r, y]),
        Segment::Close,
    ]
}

fn shape(n: Node, at: At, outline: Vec<Segment>, out: &mut Vec<Mark>) -> Result<(), String> {
    let open = n.has_tag_name((n.tag_name().namespace().unwrap_or_default(), "line"));
    let fill = if open { None } else { color(n.attribute("fill").unwrap_or("#000000"))? };
    let stroke = color(n.attribute("stroke").unwrap_or("none"))?;
    let seen = |c: Option<(Rgb, f64)>, name: &str| -> Result<Option<(Rgb, f64)>, String> {
        let alpha = number(n, name, 1.0)? * at.opacity;
        Ok(c.map(|(rgb, a)| (rgb, a * alpha)).filter(|(_, a)| *a > 0.0))
    };
    let dash = n.attribute("stroke-dasharray").unwrap_or_default().split([' ', ',']).filter_map(|v| v.parse::<f64>().ok()).map(|v| v * at.scale).collect();
    let weight = number(n, "stroke-width", 1.0)? * at.scale;
    let stroke = seen(stroke, "stroke-opacity")?.map(|(color, alpha)| Stroke { weight, color, alpha, round: n.attribute("stroke-linecap") == Some("round"), dash });
    let fill = seen(fill, "fill-opacity")?;
    let p = |x: f64, y: f64| at.point(x, y);
    let outline = outline
        .into_iter()
        .map(|s| match s {
            Segment::Move(x, y) => { let (x, y) = p(x, y); Segment::Move(x, y) }
            Segment::Line(x, y) => { let (x, y) = p(x, y); Segment::Line(x, y) }
            Segment::Curve([a, b, c, d, e, f]) => { let ((a, b), (c, d), (e, f)) = (p(a, b), p(c, d), p(e, f)); Segment::Curve([a, b, c, d, e, f]) }
            Segment::Close => Segment::Close,
        })
        .collect();
    if fill.is_some() || stroke.is_some() {
        out.push(Mark::Shape { outline, fill, stroke });
    }
    Ok(())
}

/// A line of text: its own, and that of each `<tspan>`, one after the other.
fn text(n: Node, at: At, out: &mut Vec<Mark>) -> Result<(), String> {
    let size = number(n, "font-size", 16.0)?;
    let mut runs: Vec<(String, f64, bool, Rgb)> = Vec::new();
    for part in n.children() {
        let own = if part.is_element() { part } else { n };
        if part.is_element() && !part.has_tag_name((part.tag_name().namespace().unwrap_or_default(), "tspan")) {
            continue; // a <title>
        }
        let said = part.text().unwrap_or_default();
        let of = |name: &str| own.attribute(name).or_else(|| n.attribute(name));
        let bold = of("font-weight").is_some_and(|w| w == "bold" || w.parse::<u32>().is_ok_and(|w| w >= 600));
        if let Some((rgb, _)) = color(of("fill").unwrap_or("#000000"))? {
            runs.push((said.to_owned(), number(own, "font-size", size)?, bold, rgb));
        }
    }
    let widths: Vec<f64> = runs.iter().map(|(t, s, b, _)| width(t, *s, *b)).collect();
    let all: f64 = widths.iter().sum();
    let mut x = number(n, "x", 0.0)?
        - match n.attribute("text-anchor") {
            Some("middle") => all / 2.0,
            Some("end") => all,
            _ => 0.0,
        };
    let y = number(n, "y", 0.0)?;
    for ((text, size, bold, color), w) in runs.into_iter().zip(widths) {
        let (px, py) = at.point(x, y);
        out.push(Mark::Text { x: px, y: py, size: size * at.scale, bold, color, text });
        x += w;
    }
    Ok(())
}

/// `none`, `#rrggbb` or `rgba(r,g,b,a)`.
fn color(said: &str) -> Result<Option<(Rgb, f64)>, String> {
    let bad = || format!("The sheet has the color {said}, which a PDF is not written with.");
    if said == "none" {
        return Ok(None);
    }
    if let Some(hex) = said.strip_prefix('#').filter(|h| h.len() == 6) {
        let v = u32::from_str_radix(hex, 16).map_err(|_| bad())?;
        return Ok(Some(([(v >> 16) as u8, (v >> 8) as u8, v as u8], 1.0)));
    }
    let inner = said.strip_prefix("rgba(").and_then(|s| s.strip_suffix(')')).ok_or_else(bad)?;
    let v: Vec<f64> = inner.split(',').filter_map(|t| t.trim().parse().ok()).collect();
    let &[r, g, b, a] = v.as_slice() else { return Err(bad()) };
    Ok(Some(([r as u8, g as u8, b as u8], a)))
}
