// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A theme's CSS (spec 125 R8, D2), read into a [`Look`] and written from one.
//!
//! ```css
//! :root { --accent: #4cc9f0; }
//! .canvas { background: linear-gradient(160deg, #0a0f1d, #16213e); --animation: aurora 30s 0.4; }
//! .visual {
//!   background: linear-gradient(135deg, rgba(76, 201, 240, .18), transparent), #131b2e;
//!   color: #f6f8fa;
//!   border: 1px solid rgba(148, 170, 210, .2);
//!   border-radius: 16px;
//!   box-shadow: 0 12px 32px rgba(0, 0, 0, .4), 0 0 24px var(--accent);   /* a shadow, and a glow */
//!   backdrop-filter: blur(12px);
//!   animation: rise 700ms ease-out, float infinite;                      /* how it enters, and idles */
//!   --series: #4cc9f0, #f72585;
//! }
//! .visual:hover { transform: translateY(-6px); }
//! .mark { fill: linear-gradient(180deg, currentColor, transparent); rx: 6px; filter: drop-shadow(0 0 8px currentColor); }
//! .mark:hover { transform: scale(1.05); }
//! ```
//!
//! It is a subset of CSS3 and refuses the rest, naming the line: a theme can't fetch a file, run anything or restyle
//! the Studio, and every host shows it alike. What CSS has no property for is a custom property (`--series`,
//! `--animation`, `--background-opacity`, `--stagger`).

use std::collections::BTreeMap;
use std::fmt;

use super::color::{self, num, number};
use super::Look;
use crate::model::insight::{Anim, Canvas, CanvasKind};
use crate::model::{Backdrop, Border, Color, Ease, Enter, Glow, Gradient, GradientKind, Hover, Idle, MarkHover, Shadow, Stop, StopColor, Style};

/// What the CSS says that a theme cannot, and its line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CssProblem {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for CssProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// The largest theme read, in bytes.
pub const MAX_CSS: usize = 32 * 1024;

const VISUAL: &str = "background, background-color, color, border, border-radius, box-shadow, backdrop-filter, animation, --series, --animation, --background-opacity, --stagger";
const MARK: &str = "fill, fill-opacity, opacity, rx, border-radius, filter";
const CANVAS: &str = "background, background-color, --animation";

#[derive(Clone, Copy, PartialEq)]
enum On {
    Root,
    Visual,
    VisualHover,
    Mark,
    MarkHover,
    Canvas,
}

/// Reads a theme, or everything in it that is not one.
pub fn read(text: &str) -> Result<Look, Vec<CssProblem>> {
    if text.len() > MAX_CSS {
        return Err(vec![CssProblem { line: 1, message: format!("the theme is over {} KB", MAX_CSS / 1024) }]);
    }
    let text = blank_comments(text);
    let line_at = |at: usize| text[..at].matches('\n').count() + 1;
    let mut problems = Vec::new();
    let mut rules: Vec<(Vec<On>, usize, &str)> = Vec::new();
    let mut at = 0;
    while let Some(open) = text[at..].find('{').map(|i| at + i) {
        let selector = text[at..open].trim();
        let line = line_at(at + (text[at..open].len() - text[at..open].trim_start().len()));
        let Some(close) = text[open..].find('}').map(|i| open + i) else {
            problems.push(CssProblem { line, message: format!("the block of \"{selector}\" is not closed with }}") });
            at = text.len();
            break;
        };
        let body = &text[open + 1..close];
        if body.contains('{') || selector.starts_with('@') || selector.contains(';') {
            let what = selector.split_whitespace().next().unwrap_or_default();
            problems.push(CssProblem { line, message: format!("a theme has no at-rules and no nested blocks ({what})") });
            // Past the whole nested block.
            let mut depth = 0i32;
            at = text[open..].char_indices().find_map(|(i, c)| {
                depth += match c { '{' => 1, '}' => -1, _ => 0 };
                (depth == 0).then_some(open + i + 1)
            }).unwrap_or(text.len());
            continue;
        }
        let mut on = Vec::new();
        for s in selector.split(',') {
            match s.trim() {
                ":root" => on.push(On::Root),
                ".visual" => on.push(On::Visual),
                ".visual:hover" => on.push(On::VisualHover),
                ".mark" => on.push(On::Mark),
                ".mark:hover" => on.push(On::MarkHover),
                ".canvas" => on.push(On::Canvas),
                other => problems.push(CssProblem { line, message: format!("\"{other}\" is not something a theme styles: .visual, .visual:hover, .mark, .mark:hover, .canvas, :root") }),
            }
        }
        rules.push((on, open + 1, body));
        at = close + 1;
    }
    if !text[at..].trim().is_empty() {
        let lead = text[at..].len() - text[at..].trim_start().len();
        problems.push(CssProblem { line: line_at(at + lead), message: format!("\"{}\" is not a rule", text[at..].trim().chars().take(40).collect::<String>()) });
    }

    // The declarations, with their lines; `:root`'s variables first, wherever it is.
    let mut vars: BTreeMap<String, String> = BTreeMap::new();
    let mut decls: Vec<(On, usize, String, String)> = Vec::new();
    for (on, from, body) in &rules {
        let mut pos = 0;
        for d in split_top(body, ';') {
            let lead = d.len() - d.trim_start().len();
            let line = line_at(from + pos + lead);
            pos += d.len() + 1;
            let d = d.trim();
            if d.is_empty() {
                continue;
            }
            let Some((name, value)) = d.split_once(':') else {
                problems.push(CssProblem { line, message: format!("\"{d}\" is not a property and a value") });
                continue;
            };
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim().trim_end_matches("!important").trim().to_string();
            for o in on {
                if *o == On::Root {
                    if name.starts_with("--") {
                        vars.insert(name.clone(), value.clone());
                    } else {
                        problems.push(CssProblem { line, message: format!(":root holds variables only (--name), not {name}") });
                    }
                } else {
                    decls.push((*o, line, name.clone(), value.clone()));
                }
            }
        }
    }

    let mut look = Look::default();
    for (on, line, name, value) in decls {
        let done = with_vars(&value, &vars, 0).and_then(|v| {
            if v.to_ascii_lowercase().contains("url(") {
                return Err("a theme fetches nothing: url() is not allowed".into());
            }
            set(&mut look, on, &name, &v)
        });
        if let Err(message) = done {
            problems.push(CssProblem { line, message });
        }
    }
    problems.sort_by_key(|p| p.line);
    if problems.is_empty() {
        Ok(look)
    } else {
        Err(problems)
    }
}

/// `text` with its comments as spaces, so lines keep their numbers.
fn blank_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("/*") {
        out.push_str(&rest[..i]);
        let end = rest[i + 2..].find("*/").map_or(rest.len(), |e| i + 2 + e + 2);
        out.extend(rest[i..end].chars().map(|c| if c == '\n' { '\n' } else { ' ' }));
        rest = &rest[end..];
    }
    out + rest
}

/// `s` cut at each `sep` outside parentheses.
fn split_top(s: &str, sep: char) -> Vec<&str> {
    let (mut out, mut depth, mut from) = (Vec::new(), 0i32, 0);
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if c == sep && depth <= 0 => {
                out.push(&s[from..i]);
                from = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&s[from..]);
    out
}

/// The words of `s`: cut at spaces outside parentheses.
fn words(s: &str) -> Vec<&str> {
    split_top(s, ' ').into_iter().flat_map(|w| if w.contains('(') { vec![w.trim()] } else { w.split_whitespace().collect() }).filter(|w| !w.is_empty()).collect()
}

fn with_vars(value: &str, vars: &BTreeMap<String, String>, depth: usize) -> Result<String, String> {
    let Some(at) = value.find("var(") else { return Ok(value.to_string()) };
    if depth > 8 {
        return Err("its variables refer to each other in a circle".into());
    }
    let inner = &value[at + 4..];
    let mut level = 1;
    let end = inner.char_indices().find_map(|(i, c)| {
        level += match c { '(' => 1, ')' => -1, _ => 0 };
        (level == 0).then_some(i)
    }).ok_or("var( is not closed")?;
    let (name, fallback) = inner[..end].split_once(',').map_or((inner[..end].trim(), None), |(n, f)| (n.trim(), Some(f.trim())));
    let v = vars.get(&name.to_ascii_lowercase()).map(String::as_str).or(fallback).ok_or_else(|| format!("{name} is not set in :root"))?;
    with_vars(&format!("{}{v}{}", &value[..at], &inner[end + 1..]), vars, depth + 1)
}

fn color_of(s: &str) -> Result<(Color, f64), String> {
    color::parse(s).ok_or_else(|| format!("\"{s}\" is not a color"))
}

/// A color where the series' own may be asked for.
fn stop_color(s: &str) -> Result<(StopColor, f64), String> {
    if s.eq_ignore_ascii_case("currentcolor") {
        return Ok((StopColor::Series, 1.0));
    }
    color_of(s).map(|(c, a)| (StopColor::Fixed(c), a))
}

fn px(s: &str) -> Result<f64, String> {
    let n = s.strip_suffix("px").unwrap_or(s);
    number(n).filter(|v| s.ends_with("px") || *v == 0.0).ok_or_else(|| format!("\"{s}\" is not a length in px"))
}

fn part(s: &str) -> Result<f64, String> {
    match s.strip_suffix('%') {
        Some(p) => number(p).map(|v| v / 100.0),
        None => number(s),
    }
    .filter(|v| (0.0..=1.0).contains(v))
    .ok_or_else(|| format!("\"{s}\" is not an opacity, 0 to 1"))
}

fn ms(s: &str) -> Option<f64> {
    s.strip_suffix("ms").and_then(number).or_else(|| s.strip_suffix('s').and_then(number).map(|v| v * 1000.0))
}

/// What is inside `name( … )`, when `s` is that call.
fn call<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    s.trim().strip_prefix(name)?.trim_start().strip_prefix('(')?.strip_suffix(')')
}

fn gradient(s: &str) -> Result<Gradient, String> {
    let (kind, inner) = [("linear-gradient", GradientKind::Linear), ("radial-gradient", GradientKind::Radial), ("conic-gradient", GradientKind::Conic)]
        .into_iter()
        .find_map(|(n, k)| call(s, n).map(|i| (k, i)))
        .ok_or_else(|| format!("\"{s}\" is not a color or a gradient (linear-gradient, radial-gradient, conic-gradient)"))?;
    let mut parts: Vec<&str> = split_top(inner, ',').into_iter().map(str::trim).collect();
    let mut g = Gradient { kind, angle: if kind == GradientKind::Conic { 0.0 } else { 180.0 }, center: [50.0, 50.0], stops: Vec::new() };
    // The first part may be the direction, the shape or the center.
    let head = words(parts.first().copied().unwrap_or_default());
    if head.first().is_some_and(|w| stop_color(w).is_err()) {
        parts.remove(0);
        let mut i = 0;
        while i < head.len() {
            let w = head[i];
            if let Some(a) = w.strip_suffix("deg").and_then(number) {
                g.angle = a;
            } else if let Some(a) = w.strip_suffix("turn").and_then(number) {
                g.angle = a * 360.0;
            } else if w == "to" && kind == GradientKind::Linear {
                let side: Vec<&str> = head[i + 1..].to_vec();
                g.angle = match (side.contains(&"top"), side.contains(&"right"), side.contains(&"bottom"), side.contains(&"left")) {
                    (true, false, false, false) => 0.0,
                    (true, true, ..) => 45.0,
                    (false, true, false, _) => 90.0,
                    (false, true, true, _) => 135.0,
                    (false, false, true, false) => 180.0,
                    (false, false, true, true) => 225.0,
                    (false, false, false, true) => 270.0,
                    (true, false, false, true) => 315.0,
                    _ => return Err(format!("\"{}\" is not a direction", head.join(" "))),
                };
                break;
            } else if w == "at" {
                let place = |w: Option<&&str>| -> Result<f64, String> {
                    match w.copied() {
                        None | Some("center") => Ok(50.0),
                        Some("left" | "top") => Ok(0.0),
                        Some("right" | "bottom") => Ok(100.0),
                        Some(p) => p.strip_suffix('%').and_then(number).ok_or_else(|| format!("\"{p}\" is not a place in %")),
                    }
                };
                let (mut a, mut b) = (head.get(i + 1), head.get(i + 2));
                // `at top right` and `at top` name the vertical one first.
                if matches!(a, Some(&"top" | &"bottom")) || matches!(b, Some(&"left" | &"right")) {
                    std::mem::swap(&mut a, &mut b);
                }
                g.center = [place(a)?, place(b)?];
                break;
            } else if !matches!(w, "from" | "circle" | "ellipse" | "farthest-corner") {
                return Err(format!("\"{w}\" is not understood in a gradient"));
            }
            i += 1;
        }
    }
    let mut at: Vec<Option<f64>> = Vec::new();
    for p in &parts {
        let w = words(p);
        let (color, alpha) = stop_color(w.first().copied().unwrap_or_default())?;
        // `red 0% 40%` is two stops of one color.
        let places = w[1..].iter().map(|x| x.strip_suffix('%').and_then(number).ok_or_else(|| format!("\"{x}\" is not a place in %"))).collect::<Result<Vec<_>, _>>()?;
        for place in if places.is_empty() { vec![None] } else { places.into_iter().map(Some).collect() } {
            g.stops.push(Stop { color: color.clone(), alpha, at: 0.0 });
            at.push(place);
        }
    }
    if g.stops.len() < 2 {
        return Err("a gradient needs two colors or more".into());
    }
    // Stops with no place are spread between their neighbors, as CSS does.
    let last = at.len() - 1;
    at[0].get_or_insert(0.0);
    at[last].get_or_insert(100.0);
    let mut i = 0;
    while i < last {
        let next = (i + 1..=last).find(|k| at[*k].is_some()).unwrap_or(last);
        let (a, b) = (at[i].unwrap_or(0.0), at[next].unwrap_or(100.0));
        for (step, k) in (i + 1..next).enumerate() {
            at[k] = Some(a + (b - a) * (step + 1) as f64 / (next - i) as f64);
        }
        i = next;
    }
    let mut floor = 0.0f64;
    for (s, a) in g.stops.iter_mut().zip(at) {
        floor = floor.max(a.unwrap_or(0.0)).clamp(0.0, 100.0);
        s.at = color::round(floor);
    }
    // `transparent` fades the color beside it, not to black (CSS mixes them premultiplied).
    for i in 0..g.stops.len() {
        if g.stops[i].alpha == 0.0 && g.stops[i].color.as_str() == "#000000" {
            let near = (0..g.stops.len()).filter(|k| g.stops[*k].alpha > 0.0).min_by_key(|k| k.abs_diff(i));
            if let Some(k) = near {
                g.stops[i].color = g.stops[k].color.clone();
            }
        }
    }
    Ok(g)
}

/// A `background`: gradients, then at most one color. `None` alpha when there is no color.
fn background(v: &str) -> Result<(Option<(Color, f64)>, Vec<Gradient>), String> {
    let parts: Vec<&str> = split_top(v, ',').into_iter().map(str::trim).collect();
    let (mut layers, mut base) = (Vec::new(), None);
    for (i, p) in parts.iter().enumerate() {
        if p.contains("gradient(") {
            layers.push(gradient(p)?);
        } else if i + 1 == parts.len() {
            base = Some(if *p == "none" { color_of("transparent")? } else { color_of(p)? });
        } else {
            return Err(format!("\"{p}\": a color goes last in a background"));
        }
    }
    Ok((base, layers))
}

/// `x y blur color` (a shadow), or a glow when it has no offset. `spread` is taken as part of the blur.
fn shadow(v: &str) -> Result<(Option<Shadow>, Option<Glow>), String> {
    let w = words(v);
    if w.contains(&"inset") {
        return Err("an inset shadow is not one a theme has".into());
    }
    let (mut lengths, mut color) = (Vec::new(), (StopColor::Fixed(color_of("#000000")?.0), 1.0));
    for x in w {
        match px(x) {
            Ok(p) => lengths.push(p),
            Err(_) => color = stop_color(x)?,
        }
    }
    if !(2..=4).contains(&lengths.len()) {
        return Err(format!("\"{v}\" is not a shadow (x y blur color)"));
    }
    let blur = lengths.get(2).copied().unwrap_or(0.0) + lengths.get(3).copied().unwrap_or(0.0).max(0.0);
    if lengths[0] == 0.0 && lengths[1] == 0.0 {
        return Ok((None, Some(Glow { color: color.0, size: blur, alpha: color.1 })));
    }
    match color.0 {
        StopColor::Fixed(c) => Ok((Some(Shadow { x: lengths[0], y: lengths[1], blur, color: c, alpha: color.1 }), None)),
        StopColor::Series => Err("currentColor is for a glow (0 0 8px currentColor), not for a drop shadow".into()),
    }
}

/// `name 30s 0.4 #color #color`: a background animation. `stars` also takes how many there are: `stars 24s 0.8 90`.
fn animation(v: &str) -> Result<Backdrop, String> {
    let w = words(v);
    let name = w.first().copied().unwrap_or_default();
    if name == "none" {
        return Ok(Backdrop { strength: 0.0, ..Backdrop::new(Anim::Aurora) });
    }
    let mut b = Backdrop::new(Anim::from_name(name).ok_or_else(|| format!("\"{name}\" is not a background animation: aurora, waves, constellation, drift, stars, none"))?);
    for x in &w[1..] {
        if let Some(t) = ms(x) {
            b.seconds = t / 1000.0;
        } else if let Ok(p) = part(x) {
            b.strength = p;
        } else if let (Anim::Stars, Ok(n)) = (b.anim, x.parse()) {
            b.stars = Some(n);
        } else {
            b.colors.push(color_of(x)?.0);
        }
    }
    Ok(b)
}

fn set(look: &mut Look, on: On, name: &str, v: &str) -> Result<(), String> {
    let s: &mut Style = &mut look.style;
    match (on, name) {
        (On::Visual, "background" | "background-color") => {
            let (base, layers) = background(v)?;
            if name == "background" {
                s.layers = layers;
                // As in CSS, a background with no color has none.
                let (c, a) = base.unwrap_or(color_of("transparent")?);
                s.bg_alpha = (a < 1.0).then_some(a);
                s.bg = Some(c);
            } else if let Some((c, a)) = base {
                s.bg_alpha = (a < 1.0).then_some(a);
                s.bg = Some(c);
            }
        }
        (On::Visual, "color") => s.ink = Some(color_of(v)?.0),
        (On::Visual, "--background-opacity") => s.opacity = Some(part(v)?),
        (On::Visual, "border") => {
            let none = || Border { color: Color::parse("#000000").expect("a color"), alpha: 1.0, width: 0.0 };
            let mut b = none();
            for w in words(v) {
                match w {
                    "none" => b = none(),
                    "solid" => {}
                    w => match px(w) {
                        Ok(p) => b.width = p,
                        Err(_) => (b.color, b.alpha) = color_of(w).map_err(|_| format!("\"{w}\" is not understood in a border (1px solid #color)"))?,
                    },
                }
            }
            s.border = Some(b);
        }
        (On::Visual, "border-radius") => s.radius = Some(px(v)?),
        (On::Visual, "box-shadow") => {
            let off = |c: &str| color_of(c).map(|(c, _)| c);
            s.shadow = Some(Shadow { x: 0.0, y: 0.0, blur: 0.0, color: off("#000000")?, alpha: 0.0 });
            s.glow = Some(Glow { color: StopColor::Series, size: 0.0, alpha: 0.0 });
            if v != "none" {
                for p in split_top(v, ',') {
                    match shadow(p)? {
                        (Some(x), _) => s.shadow = Some(x),
                        (_, g) => s.glow = g,
                    }
                }
            }
        }
        (On::Visual, "backdrop-filter" | "-webkit-backdrop-filter") => {
            s.blur = Some(if v == "none" { 0.0 } else { px(call(v, "blur").ok_or("backdrop-filter takes blur(…px)")?.trim())? });
        }
        (On::Visual, "animation") => {
            for p in split_top(v, ',') {
                let w = words(p);
                let first = w.first().copied().unwrap_or_default();
                if let Some(i) = Idle::from_name(first).filter(|i| *i != Idle::None) {
                    s.idle = Some(i);
                    continue;
                }
                s.enter = Some(Enter::from_name(first).ok_or_else(|| format!("\"{first}\" is not an animation: grow, fade, rise, slide, zoom, float, pulse, none"))?);
                for x in &w[1..] {
                    if let Some(t) = ms(x) {
                        s.enter_ms = Some(t);
                    } else {
                        s.ease = Some(Ease::from_name(x).ok_or_else(|| format!("\"{x}\" is not an easing: ease-out, ease-in-out, linear, spring"))?);
                    }
                }
            }
        }
        (On::Visual, "--series") => s.colors = split_top(v, ',').into_iter().map(|c| color_of(c.trim()).map(|(c, _)| c)).collect::<Result<_, _>>()?,
        (On::Visual, "--animation") => s.backdrop = Some(animation(v)?),
        (On::Visual, "--stagger") => {
            s.stagger = Some(match v {
                "on" => true,
                "off" => false,
                _ => return Err("--stagger is on or off".into()),
            })
        }
        (On::VisualHover, "transform") => {
            s.hover = Some(if v == "none" {
                Hover::None
            } else if v.contains("rotate") || v.contains("perspective") {
                Hover::Tilt
            } else if v.contains("scale") {
                Hover::Grow
            } else if v.contains("translate") {
                Hover::Lift
            } else {
                return Err(format!("\"{v}\" is not a movement: translateY(…) lifts, scale(…) grows, rotate3d(…) tilts, none"));
            })
        }
        (On::Mark, "fill") => {
            let (mut fills, mut colors) = (Vec::new(), Vec::new());
            for p in split_top(v, ',') {
                let p = p.trim();
                if p.contains("gradient(") {
                    let g = gradient(p)?;
                    if g.kind == GradientKind::Conic {
                        return Err("a mark's gradient is linear or radial".into());
                    }
                    fills.push(g);
                } else if !p.eq_ignore_ascii_case("currentcolor") {
                    colors.push(color_of(p)?.0);
                }
            }
            if !fills.is_empty() && !colors.is_empty() {
                return Err("a fill lists gradients or colors, not both".into());
            }
            s.fills = fills;
            if !colors.is_empty() {
                s.colors = colors;
            }
        }
        (On::Mark, "fill-opacity" | "opacity") => s.mark_opacity = Some(part(v)?),
        (On::Mark, "rx" | "border-radius") => s.mark_radius = Some(px(v)?),
        (On::Mark, "filter") => {
            s.mark_shadow = Some(Shadow { x: 0.0, y: 0.0, blur: 0.0, color: color_of("#000000")?.0, alpha: 0.0 });
            s.mark_glow = Some(Glow { color: StopColor::Series, size: 0.0, alpha: 0.0 });
            if v != "none" {
                for w in words(v) {
                    match shadow(call(w, "drop-shadow").ok_or("a mark's filter takes drop-shadow(x y blur color)")?.trim())? {
                        (Some(x), _) => s.mark_shadow = Some(x),
                        (_, g) => s.mark_glow = g,
                    }
                }
            }
        }
        (On::MarkHover, "transform") => {
            s.mark_hover = Some(if v == "none" {
                MarkHover::None
            } else if v.contains("scale") {
                MarkHover::Grow
            } else if v.contains("translate") {
                MarkHover::Lift
            } else {
                return Err(format!("\"{v}\" is not a mark's movement: translateY(…) lifts, scale(…) grows, none"));
            })
        }
        (On::MarkHover, "filter") if v.contains("brightness") => s.mark_hover = Some(MarkHover::Bright),
        (On::Canvas, "background" | "background-color") => {
            let (base, layers) = background(v)?;
            let c = &mut look.canvas;
            if name == "background" {
                c.layers = layers;
            }
            c.color = base.filter(|(_, a)| *a > 0.0).map(|(c, _)| c);
        }
        (On::Canvas, "--animation") => {
            let b = animation(v)?;
            let c = &mut look.canvas;
            c.kind = if b.strength > 0.0 { CanvasKind::Anim } else { CanvasKind::Color };
            (c.anim, c.colors, c.seconds, c.strength, c.stars) = (Some(b.anim), b.colors, Some(b.seconds), Some(b.strength), b.stars);
        }
        (On::Visual, _) => return Err(format!("{name} is not a property a theme gives .visual ({VISUAL})")),
        (On::Mark, _) => return Err(format!("{name} is not a property a theme gives .mark ({MARK})")),
        (On::Canvas, _) => return Err(format!("{name} is not a property a theme gives .canvas ({CANVAS})")),
        (On::VisualHover, _) => return Err(format!("{name} is not a property a theme gives .visual:hover (transform)")),
        (On::MarkHover, _) => return Err(format!("{name}: {v} is not something a theme gives .mark:hover (transform, or filter: brightness(…))")),
        (On::Root, _) => {}
    }
    Ok(())
}

// ── writing ─────────────────────────────────────────────────────────────────

fn stop_css(c: &StopColor, alpha: f64, series: Option<&Color>) -> String {
    match (c, series) {
        (StopColor::Fixed(c), _) => color::css(c, alpha),
        (StopColor::Series, Some(s)) => color::css(s, alpha),
        (StopColor::Series, None) if alpha == 0.0 => "transparent".into(),
        (StopColor::Series, None) => "currentColor".into(),
    }
}

/// A gradient as CSS. `opacity` thins every stop; `series` stands for the series' color.
pub fn gradient_css(g: &Gradient, opacity: f64, series: Option<&Color>) -> String {
    let stops: Vec<String> = g.stops.iter().map(|s| format!("{} {}%", stop_css(&s.color, s.alpha * opacity, series), num(s.at))).collect();
    let place = format!("{}% {}%", num(g.center[0]), num(g.center[1]));
    let head = match g.kind {
        GradientKind::Linear => format!("linear-gradient({}deg", num(g.angle)),
        GradientKind::Radial => format!("radial-gradient(circle at {place}"),
        GradientKind::Conic => format!("conic-gradient(from {}deg at {place}", num(g.angle)),
    };
    format!("{head}, {})", stops.join(", "))
}

fn animation_css(b: &Backdrop) -> String {
    if b.strength <= 0.0 {
        return "none".into();
    }
    let mut out = format!("{} {}s {}", b.anim.name(), num(b.seconds), num(b.strength));
    if let Some(n) = b.stars.filter(|_| b.anim == Anim::Stars) {
        out.push_str(&format!(" {n}"));
    }
    for c in &b.colors {
        out.push(' ');
        out.push_str(c.as_str());
    }
    out
}

fn shadow_css(x: &Shadow) -> String {
    format!("{}px {}px {}px {}", num(x.x), num(x.y), num(x.blur), color::css(&x.color, x.alpha))
}

fn glow_css(g: &Glow) -> String {
    format!("0 0 {}px {}", num(g.size), stop_css(&g.color, g.alpha, None))
}

/// `look` as a theme's CSS, which [`read`] reads back.
pub fn write(look: &Look) -> String {
    let mut out = String::new();
    let mut rule = |name: &str, lines: Vec<(&str, String)>| {
        if !lines.is_empty() {
            out.push_str(&format!("{name} {{\n{}}}\n", lines.iter().map(|(k, v)| format!("  {k}: {v};\n")).collect::<String>()));
        }
    };
    let back = |color: Option<String>, layers: &[Gradient]| -> String { layers.iter().map(|g| gradient_css(g, 1.0, None)).chain(color).collect::<Vec<_>>().join(", ") };

    let c: &Canvas = &look.canvas;
    let mut l = Vec::new();
    if c.color.is_some() || !c.layers.is_empty() {
        l.push(("background", back(c.color.as_ref().map(|c| c.as_str().to_string()), &c.layers)));
    }
    if let (CanvasKind::Anim, Some(b)) = (c.kind, super::canvas_backdrop(c)) {
        l.push(("--animation", animation_css(&b)));
    }
    rule(".canvas", l);

    let s = &look.style;
    let mut l = Vec::new();
    if s.bg.is_some() || !s.layers.is_empty() {
        l.push(("background", back(s.bg.as_ref().map(|c| color::css(c, s.bg_alpha.unwrap_or(1.0))), &s.layers)));
    }
    if let Some(o) = s.opacity {
        l.push(("--background-opacity", num(o)));
    }
    if let Some(i) = &s.ink {
        l.push(("color", i.to_string()));
    }
    if let Some(b) = &s.border {
        l.push(("border", if b.width > 0.0 { format!("{}px solid {}", num(b.width), color::css(&b.color, b.alpha)) } else { "none".into() }));
    }
    if let Some(r) = s.radius {
        l.push(("border-radius", format!("{}px", num(r))));
    }
    let effects = |shadow: &Option<Shadow>, glow: &Option<Glow>| -> Option<Vec<String>> {
        (shadow.is_some() || glow.is_some()).then(|| shadow.iter().filter(|x| x.alpha > 0.0).map(shadow_css).chain(glow.iter().filter(|g| g.alpha > 0.0).map(glow_css)).collect())
    };
    if let Some(e) = effects(&s.shadow, &s.glow) {
        l.push(("box-shadow", if e.is_empty() { "none".into() } else { e.join(", ") }));
    }
    if let Some(b) = s.blur {
        l.push(("backdrop-filter", if b > 0.0 { format!("blur({}px)", num(b)) } else { "none".into() }));
    }
    let mut anim = Vec::new();
    if s.enter.is_some() || s.enter_ms.is_some() || s.ease.is_some() {
        let mut a = s.enter.unwrap_or(Enter::Grow).name().to_string();
        if let Some(t) = s.enter_ms {
            a.push_str(&format!(" {}ms", num(t)));
        }
        if let Some(e) = s.ease {
            a.push_str(&format!(" {}", e.name()));
        }
        anim.push(a);
    }
    if let Some(i) = s.idle.filter(|i| *i != Idle::None) {
        anim.push(format!("{} infinite", i.name()));
    }
    if !anim.is_empty() {
        l.push(("animation", anim.join(", ")));
    }
    if let Some(x) = s.stagger {
        l.push(("--stagger", if x { "on".into() } else { "off".into() }));
    }
    if !s.colors.is_empty() {
        l.push(("--series", s.colors.iter().map(Color::as_str).collect::<Vec<_>>().join(", ")));
    }
    if let Some(b) = &s.backdrop {
        l.push(("--animation", animation_css(b)));
    }
    rule(".visual", l);
    let hover = |h: Hover| match h {
        Hover::None => "none",
        Hover::Lift => "translateY(-6px)",
        Hover::Grow => "scale(1.03)",
        Hover::Tilt => "perspective(900px) rotate3d(1, 1, 0, 6deg)",
    };
    rule(".visual:hover", s.hover.map(|h| ("transform", hover(h).to_string())).into_iter().collect());

    let mut l = Vec::new();
    if !s.fills.is_empty() {
        l.push(("fill", s.fills.iter().map(|g| gradient_css(g, 1.0, None)).collect::<Vec<_>>().join(", ")));
    }
    if let Some(o) = s.mark_opacity {
        l.push(("fill-opacity", num(o)));
    }
    if let Some(r) = s.mark_radius {
        l.push(("rx", format!("{}px", num(r))));
    }
    if let Some(e) = effects(&s.mark_shadow, &s.mark_glow) {
        l.push(("filter", if e.is_empty() { "none".into() } else { e.iter().map(|x| format!("drop-shadow({x})")).collect::<Vec<_>>().join(" ") }));
    }
    rule(".mark", l);
    rule(
        ".mark:hover",
        s.mark_hover
            .map(|h| match h {
                MarkHover::None => ("transform", "none".to_string()),
                MarkHover::Lift => ("transform", "translateY(-4px)".into()),
                MarkHover::Grow => ("transform", "scale(1.06)".into()),
                MarkHover::Bright => ("filter", "brightness(1.25)".into()),
            })
            .into_iter()
            .collect(),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::{css_problems, BUILT_IN};

    #[test]
    fn a_theme_is_read_as_css_says_it() {
        let l = read(
            ":root { --accent: #4cc9f0; --soft: rgba(76, 201, 240, .5) }\n\
             .visual { background: linear-gradient(to right, var(--soft), transparent 80%), radial-gradient(circle at top right, red, blue), #131b2e80;\n\
               box-shadow: 0 12px 32px rgba(0,0,0,.4), 0 0 24px 4px var(--accent); border: 2px solid gold; animation: rise .7s spring, float 6s infinite; --series: #111, #222222 }\n\
             .visual:hover { transform: translateY(-6px) }\n\
             .mark { fill: linear-gradient(currentColor, transparent), linear-gradient(90deg, #000, #fff); filter: drop-shadow(0 0 8px currentColor) }\n\
             .canvas { --animation: waves 30s 40% #fff; background: #000 }",
        )
        .unwrap();
        let s = &l.style;
        assert_eq!((s.layers.len(), s.bg.as_ref().unwrap().as_str(), s.bg_alpha), (2, "#131b2e", Some(0.5)));
        let g = &s.layers[0];
        assert_eq!((g.angle, g.stops[0].alpha, g.stops[1].at, g.stops[1].alpha), (90.0, 0.5, 80.0, 0.0));
        assert_eq!(g.stops[1].color.as_str(), "#4cc9f0", "transparent fades the color beside it");
        assert_eq!((s.layers[1].kind, s.layers[1].center), (GradientKind::Radial, [100.0, 0.0]));
        assert_eq!((s.shadow.as_ref().unwrap().y, s.glow.as_ref().unwrap().size), (12.0, 28.0));
        assert_eq!((s.enter, s.enter_ms, s.ease, s.idle, s.hover), (Some(Enter::Rise), Some(700.0), Some(Ease::Spring), Some(Idle::Float), Some(Hover::Lift)));
        assert_eq!((s.fills.len(), s.fills[0].stops[0].color.clone(), s.mark_glow.as_ref().unwrap().color.clone()), (2, StopColor::Series, StopColor::Series));
        assert_eq!((l.canvas.kind, l.canvas.anim, l.canvas.strength), (CanvasKind::Anim, Some(Anim::Waves), Some(0.4)));
    }

    #[test]
    fn what_a_theme_cannot_say_is_refused_with_its_line() {
        let says = |css: &str| read(css).unwrap_err().iter().map(ToString::to_string).collect::<Vec<_>>().join("\n");
        for (css, want) in [
            (".visual {\n  color: red;\n  position: fixed;\n}", "line 3: position is not a property a theme gives .visual"),
            ("/* a\n b */ body { color: red }", "line 2: \"body\" is not something a theme styles"),
            ("@import url(https://x.test/a.css);", "line 1: \"@import"),
            ("@media print { .visual { color: red } }\n.visual { color: nocolor }", "line 1: a theme has no at-rules"),
            (".visual { background: url(https://x.test/a.png) }", "a theme fetches nothing"),
            (":root { --u: url(//x.test) } .visual { background: var(--u) }", "a theme fetches nothing"),
            (".visual { color: var(--no) }", "--no is not set in :root"),
            (":root { --a: var(--b); --b: var(--a) } .visual { color: var(--a) }", "in a circle"),
            (".visual { color: red", "is not closed"),
            (".mark { fill: conic-gradient(red, blue) }", "linear or radial"),
            (".visual { background: linear-gradient(red) }", "two colors or more"),
        ] {
            let got = says(css);
            assert!(got.contains(want), "{css}\n → {got}");
        }
        assert!(says(".visual { color: nocolor }\n.visual { border-radius: 1em }").contains("line 2: \"1em\" is not a length in px"));
        assert!(says(&" ".repeat(MAX_CSS + 1)).contains("over 32 KB"));
        assert_eq!(css_problems(".visual { border-radius: 900px }"), ["radius: 900 is not between 0 and 80."]);
    }

    #[test]
    fn what_is_written_reads_back_the_same() {
        for (name, css) in BUILT_IN {
            assert_eq!(css_problems(css), Vec::<String>::new(), "{name}");
            let look = read(css).unwrap();
            let text = write(&look);
            assert_eq!(read(&text).unwrap_or_else(|e| panic!("{name}: {e:?}\n{text}")), look, "{name}\n{text}");
        }
    }
}
