// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The vector image behind the page (spec 117 §4.4, R15): SVG only, cleaned before it is stored.
//!
//! [`clean`] writes the picture again from a list of what may stay, so what it does not know is left out: scripts, event
//! handlers, `foreignObject`, bitmaps, links, animations, and everything that would be read from somewhere else. A cleaned
//! picture cleans to itself. [`paint`] draws it as a CSS background, where a browser runs no script and fetches nothing.

use std::collections::HashMap;

use crate::contrast::Rgb;
use crate::model::insight::{CanvasImage, Fit};

/// The largest picture, before and after it is cleaned.
pub const MAX_BYTES: usize = 512 * 1024;
/// The deepest nesting; a drawing program's groups stay far from it.
const MAX_DEPTH: usize = 256;
const SVG_NS: &str = "http://www.w3.org/2000/svg";

/// A cleaned picture, and how many parts were taken out of it. An editor's own notes (its metadata) are not counted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cleaned {
    pub svg: String,
    pub removed: usize,
}

const KEPT: &[&str] = &[
    "svg", "g", "defs", "symbol", "use", "path", "rect", "circle", "ellipse", "line", "polyline", "polygon", "text", "tspan", "textPath", "title", "desc", "style",
    "linearGradient", "radialGradient", "stop", "pattern", "clipPath", "mask", "marker", "filter", "feBlend", "feColorMatrix", "feComponentTransfer", "feComposite",
    "feConvolveMatrix", "feDiffuseLighting", "feDisplacementMap", "feDistantLight", "feDropShadow", "feFlood", "feFuncA", "feFuncB", "feFuncG", "feFuncR", "feGaussianBlur",
    "feMerge", "feMergeNode", "feMorphology", "feOffset", "fePointLight", "feSpecularLighting", "feSpotLight", "feTile", "feTurbulence",
];
/// What only holds others: its content stays.
const OPENED: &[&str] = &["a", "switch"];
/// What draws nothing.
const NOTES: &[&str] = &["metadata"];
/// Whose text is part of the picture.
const WORDED: &[&str] = &["text", "tspan", "textPath", "title", "desc", "style"];

enum Kind {
    /// Written, by this name.
    Kept(&'static str),
    /// Only its content is.
    Opened,
    /// Neither.
    Left,
}

/// The parser: where it is in the text.
struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    /// What is before `end`, past which it goes.
    fn until(&mut self, end: &str) -> Result<&'a str, String> {
        let rest = self.rest();
        let i = rest.find(end).ok_or("it ends in the middle of a tag")?;
        self.at += i + end.len();
        Ok(&rest[..i])
    }

    fn space(&mut self) {
        self.at += self.rest().len() - self.rest().trim_start().len();
    }

    fn name(&mut self) -> Result<&'a str, String> {
        let rest = self.rest();
        let n = rest.find(|c: char| !(c.is_alphanumeric() || "_-.:".contains(c))).unwrap_or(rest.len());
        if n == 0 {
            return Err("a tag has no name".into());
        }
        self.at += n;
        Ok(&rest[..n])
    }

    /// A tag's attributes, and whether it closes itself.
    fn attributes(&mut self) -> Result<(Vec<(&'a str, String)>, bool), String> {
        let mut out: Vec<(&str, String)> = Vec::new();
        loop {
            self.space();
            let rest = self.rest();
            if rest.starts_with("/>") {
                self.at += 2;
                return Ok((out, true));
            }
            if rest.starts_with('>') {
                self.at += 1;
                return Ok((out, false));
            }
            let name = self.name()?;
            self.space();
            if !self.rest().starts_with('=') {
                return Err(format!("the attribute {name} has no value"));
            }
            self.at += 1;
            self.space();
            let quote = self.rest().chars().next().filter(|c| "\"'".contains(*c)).ok_or_else(|| format!("the value of {name} has no quotes"))?;
            self.at += 1;
            let value = decoded(self.until(&quote.to_string())?)?;
            if !out.iter().any(|(n, _)| *n == name) {
                out.push((name, value));
            }
        }
    }

    /// Past `<!DOCTYPE …>`, whose own definitions may hold `>`.
    fn doctype(&mut self) -> Result<(), String> {
        let (mut depth, mut quote) = (0usize, None);
        for (i, c) in self.rest().char_indices() {
            match (quote, c) {
                (Some(q), c) if c == q => quote = None,
                (Some(_), _) => {}
                (None, '"' | '\'') => quote = Some(c),
                (None, '[') => depth += 1,
                (None, ']') => depth = depth.saturating_sub(1),
                (None, '>') if depth == 0 => {
                    self.at += i + 1;
                    return Ok(());
                }
                _ => {}
            }
        }
        Err("it ends in the middle of a tag".into())
    }
}

/// `text` with XML's own entities read. One the file defines is refused: it could hold anything.
fn decoded(text: &str) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let end = rest[i..].find(';').ok_or("a & stands alone")? + i;
        let name = &rest[i + 1..end];
        let code = match name.strip_prefix('#') {
            Some(n) => n.strip_prefix(['x', 'X']).map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32),
            None => [("amp", '&'), ("lt", '<'), ("gt", '>'), ("quot", '"'), ("apos", '\'')].iter().find(|(n, _)| *n == name).map(|(_, c)| *c),
        };
        out.push(code.ok_or_else(|| format!("it uses the entity &{name}; of its own: save it as plain SVG"))?);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    // XML has no other control character.
    out.retain(|c| !c.is_control() || "\t\n\r".contains(c));
    Ok(out)
}

fn escaped(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

/// CSS that reads nothing from elsewhere, and how many parts of it were taken out. An escape or a function that could hide
/// an address leaves none of it.
fn clean_css(text: &str) -> (String, usize) {
    let mut css = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("/*") {
        css.push_str(&rest[..i]);
        css.push(' ');
        rest = rest[i + 2..].find("*/").map_or("", |e| &rest[i + 2 + e + 2..]);
    }
    css.push_str(rest);
    let low = css.to_ascii_lowercase();
    if css.contains('\\') || ["image-set(", "src(", "image(", "element(", "expression(", "javascript:", "-moz-binding", "behavior"].iter().any(|w| low.contains(w)) {
        return (String::new(), 1);
    }
    let (mut out, mut removed) = (String::with_capacity(css.len()), 0);
    let mut rest = css.as_str();
    // `@import`, `@font-face`, `@keyframes`…: up to its semicolon, or its whole block.
    while let Some(i) = rest.find('@') {
        out.push_str(&rest[..i]);
        removed += 1;
        let (mut depth, mut end) = (0usize, rest.len());
        for (k, c) in rest[i..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' if depth <= 1 => {
                    // One that closes the block around it is not the rule's own.
                    end = i + k + depth;
                    break;
                }
                '}' => depth -= 1,
                ';' if depth == 0 => {
                    end = i + k + 1;
                    break;
                }
                _ => {}
            }
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    let (out, n) = local_urls(&out);
    (out.trim().to_string(), removed + n)
}

/// `text` with every `url(…)` that does not name a part of the picture (`#name`) turned into `none`.
fn local_urls(text: &str) -> (String, usize) {
    let low = text.to_ascii_lowercase();
    let (mut out, mut removed, mut at) = (String::with_capacity(text.len()), 0, 0);
    while let Some(i) = low[at..].find("url(").map(|i| i + at) {
        out.push_str(&text[at..i]);
        let end = text[i..].find(')').map_or(text.len(), |e| i + e + 1);
        let name = text[i + 4..end].trim_end_matches(')').trim().trim_matches(['"', '\'']).trim();
        match name.strip_prefix('#').filter(|n| !n.is_empty() && !n.contains(['"', '\'', '(', '<', '#']) && !n.contains(char::is_whitespace)) {
            Some(id) => out.push_str(&format!("url(#{id})")),
            None => {
                out.push_str("none");
                removed += 1;
            }
        }
        at = end;
    }
    out.push_str(&text[at..]);
    (out, removed)
}

/// A length of the root in its own units: a number, then none or an absolute unit.
fn length(v: &str) -> Option<f64> {
    let v = v.trim();
    let unit = ["px", "pt", "pc", "mm", "cm", "in"].iter().find(|u| v.ends_with(*u)).map_or("", |u| *u);
    v[..v.len() - unit.len()].trim().parse::<f64>().ok().filter(|n| n.is_finite() && *n > 0.0)
}

/// The picture with only what draws it. `Err` says why it is not one.
pub fn clean(text: &str) -> Result<Cleaned, String> {
    if text.len() > MAX_BYTES {
        return Err(format!("the picture has {} KB; at most {} KB are kept", text.len().div_ceil(1024), MAX_BYTES / 1024));
    }
    let not_one = |why: String| format!("this is not an SVG picture: {why}");
    let cleaned = rewrite(text.trim_start_matches('\u{feff}')).map_err(not_one)?;
    // Its characters may take more room escaped than they did.
    if cleaned.svg.len() > MAX_BYTES {
        return Err(format!("the picture has more than {} KB once it is cleaned", MAX_BYTES / 1024));
    }
    Ok(cleaned)
}

fn rewrite(text: &str) -> Result<Cleaned, String> {
    let mut r = Reader { text, at: 0 };
    let (mut out, mut removed) = (String::with_capacity(text.len()), 0);
    let mut open: Vec<(&str, Kind)> = Vec::new();
    // The names of the namespaces: a prefix for SVG's own is dropped, another's elements are an editor's notes.
    let mut spaces: HashMap<&str, String> = HashMap::new();
    let mut started = false;
    loop {
        let before = match r.rest().find('<') {
            Some(i) => &r.rest()[..i],
            None => r.rest(),
        };
        r.at += before.len();
        let mut said = decoded(before)?;
        if r.rest().starts_with("<![CDATA[") {
            r.at += 9;
            said = r.until("]]>")?.to_string();
        }
        // CDATA is text too; what is not a word of the picture is the space between its tags.
        if let Some((_, Kind::Kept(name))) = open.last().filter(|_| !open.iter().any(|(_, k)| matches!(k, Kind::Left))) {
            if *name == "style" {
                let (css, n) = clean_css(&said);
                escaped(&mut out, &css);
                removed += n;
            } else if WORDED.contains(name) {
                escaped(&mut out, &said);
            }
        } else if open.is_empty() && !said.trim().is_empty() {
            return Err("there is text outside the picture".into());
        }
        let rest = r.rest();
        if rest.is_empty() {
            break;
        }
        if !rest.starts_with('<') {
            continue; // after CDATA
        }
        if rest.starts_with("<!--") {
            r.until("-->")?;
        } else if rest.starts_with("<?") {
            r.until("?>")?;
        } else if rest.starts_with("<!") {
            r.doctype()?;
        } else if rest.starts_with("</") {
            r.at += 2;
            let name = r.name()?;
            r.space();
            if !r.rest().starts_with('>') {
                return Err(format!("</{name} does not end"));
            }
            r.at += 1;
            match open.pop() {
                Some((n, kind)) if n == name => {
                    if let Kind::Kept(name) = kind {
                        out.push_str(&format!("</{name}>"));
                    }
                }
                _ => return Err(format!("</{name}> closes nothing")),
            }
        } else {
            r.at += 1;
            let tag = r.name()?;
            let (attributes, closed) = r.attributes()?;
            if started && open.is_empty() {
                return Err("there is more than one picture".into());
            }
            for (n, v) in &attributes {
                if let Some(prefix) = n.strip_prefix("xmlns:") {
                    spaces.insert(prefix, v.clone());
                }
            }
            let (prefix, local) = tag.split_once(':').unwrap_or(("", tag));
            let own = if prefix.is_empty() { attributes.iter().find(|(n, _)| *n == "xmlns").is_none_or(|(_, v)| v == SVG_NS) } else { spaces.get(prefix).is_some_and(|v| v == SVG_NS) };
            if !started && !(own && local == "svg") {
                return Err(format!("it begins with <{tag}>"));
            }
            let left = open.iter().any(|(_, k)| matches!(k, Kind::Left));
            let kind = match KEPT.iter().find(|k| **k == local) {
                _ if left || !own || NOTES.contains(&local) => Kind::Left,
                Some(k) => Kind::Kept(k),
                None if OPENED.contains(&local) => {
                    removed += usize::from(local == "a");
                    Kind::Opened
                }
                None => {
                    removed += 1;
                    Kind::Left
                }
            };
            if let Kind::Kept(name) = kind {
                out.push('<');
                out.push_str(name);
                if !started {
                    out.push_str(&format!(" xmlns=\"{SVG_NS}\""));
                }
                let kept = attributes_of(&attributes, &mut removed);
                for (n, v) in if started { kept } else { sized(kept)? } {
                    out.push_str(&format!(" {n}=\""));
                    escaped(&mut out, &v);
                    out.push('"');
                }
                out.push_str(if closed && started { "/>" } else { ">" });
                if closed && !started {
                    out.push_str("</svg>");
                }
            }
            started = true;
            if !closed {
                open.push((tag, kind));
                if open.len() > MAX_DEPTH {
                    return Err("its groups are nested too deep".into());
                }
            }
        }
    }
    match open.last() {
        Some((name, _)) => Err(format!("<{name}> is not closed")),
        None if !started => Err("it is empty".into()),
        None => Ok(Cleaned { svg: out, removed }),
    }
}

/// The attributes that stay, with `xlink:href` as `href`.
fn attributes_of(all: &[(&str, String)], removed: &mut usize) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (name, value) in all {
        let low = name.to_ascii_lowercase();
        let local = low.rsplit(':').next().unwrap_or_default();
        if low.starts_with("xmlns") {
            continue;
        }
        if local.starts_with("on") || local == "src" || low == "xml:base" {
            *removed += 1;
            continue;
        }
        if local == "href" {
            if !(value.trim().starts_with('#') && value.trim().len() > 1) {
                *removed += 1;
            } else if !out.iter().any(|(n, _)| n == "href") {
                out.push(("href".into(), value.trim().into()));
            }
            continue;
        }
        // Another program's attribute, or one no SVG has.
        if (name.contains(':') && low != "xml:space") || !name.chars().all(|c| c.is_ascii_alphanumeric() || "-:".contains(c)) {
            continue;
        }
        let value = if low == "style" {
            let (css, n) = clean_css(value);
            *removed += n;
            css
        } else if value.contains('\\') {
            *removed += 1;
            String::new()
        } else {
            let (v, n) = local_urls(value);
            *removed += n;
            v
        };
        if !(value.is_empty() && (low == "style" || all.iter().any(|(n, v)| n == name && !v.is_empty()))) {
            out.push(((*name).to_string(), value));
        }
    }
    out
}

/// The root's attributes with its size said both ways: what a background is fitted and repeated by.
fn sized(mut kept: Vec<(String, String)>) -> Result<Vec<(String, String)>, String> {
    let get = |k: &[(String, String)], n: &str| k.iter().find(|(a, _)| a == n).map(|(_, v)| v.clone());
    let (w, h) = (get(&kept, "width"), get(&kept, "height"));
    let (w, h) = (w.filter(|v| length(v).is_some()), h.filter(|v| length(v).is_some()));
    let view = get(&kept, "viewBox").and_then(|v| {
        let n: Vec<f64> = v.split([' ', ',', '\t', '\n', '\r']).filter(|p| !p.is_empty()).map(str::parse).collect::<Result<_, _>>().ok()?;
        (n.len() == 4 && n.iter().all(|x| x.is_finite()) && n[2] > 0.0 && n[3] > 0.0).then_some(n)
    });
    kept.retain(|(n, _)| !["width", "height", "viewBox", "x", "y"].contains(&n.as_str()));
    let num = super::color::num;
    let (w, h, view) = match (w, h, view) {
        (Some(w), Some(h), Some(v)) => (w, h, v),
        (Some(w), Some(h), None) => {
            let v = vec![0.0, 0.0, length(&w).unwrap_or(1.0), length(&h).unwrap_or(1.0)];
            (w, h, v)
        }
        (_, _, Some(v)) => (num(v[2]), num(v[3]), v),
        _ => return Err("it says neither its viewBox nor its width and height".into()),
    };
    let view: Vec<String> = view.iter().map(|n| n.to_string()).collect();
    kept.splice(0..0, [("width".to_string(), w), ("height".to_string(), h), ("viewBox".to_string(), view.join(" "))]);
    Ok(kept)
}

/// The CSS background layer that draws `image`, or nothing when it is no picture. It is cleaned here too, so a file no
/// check has read draws nothing it should not.
pub fn paint(image: &CanvasImage) -> Option<String> {
    let opacity = image.opacity.clamp(0.0, 1.0);
    let svg = clean(&image.svg).ok().filter(|_| opacity > 0.0)?.svg;
    // A background has no opacity of its own; its content has. The root's tag is the first, and holds no `>`.
    let (root, inside) = svg.split_at(svg.find('>')? + 1);
    let inside = inside.strip_suffix("</svg>")?;
    let mut url = String::with_capacity(svg.len() * 5 / 4);
    for b in format!("{root}<g opacity=\"{}\">{inside}</g></svg>", super::color::num(opacity)).bytes() {
        match b {
            b'"' | b'%' | b'#' | b'\\' | b'<' | b'>' | 0..=0x1f | 0x7f.. => url.push_str(&format!("%{b:02X}")),
            _ => url.push(char::from(b)),
        }
    }
    let place = match image.fit {
        Fit::Cover => "center / cover no-repeat",
        Fit::Contain => "center / contain no-repeat",
        Fit::Tile => "0 0 / auto repeat",
    };
    Some(format!("url(\"data:image/svg+xml;charset=utf-8,{url}\") {place}"))
}

/// The colors `image` is drawn in, for the contrast of text over it: the ones it writes as `#rrggbb` or `#rgb`, and black
/// and white by name.
pub fn colors(image: &CanvasImage) -> Vec<Rgb> {
    let mut out: Vec<Rgb> = Vec::new();
    let mut add = |c: Rgb| {
        if !out.contains(&c) && out.len() < 64 {
            out.push(c);
        }
    };
    let svg = image.svg.as_str();
    for (i, _) in svg.match_indices('#') {
        // `url(#name)` and `href="#name"` name a part.
        if svg[..i].ends_with("url(") || svg[..i].ends_with("href=\"") {
            continue;
        }
        let hex: String = svg[i + 1..].chars().take_while(char::is_ascii_hexdigit).collect();
        let full = if hex.len() == 3 { hex.chars().flat_map(|c| [c, c]).collect() } else { hex };
        if let Some(n) = Some(full).filter(|h| h.len() == 6).and_then(|h| u32::from_str_radix(&h, 16).ok()) {
            add([(n >> 16) as u8, (n >> 8) as u8, n as u8]);
        }
    }
    for (name, c) in [("black", [0; 3]), ("white", [255; 3])] {
        if [":", "\"", ": "].iter().any(|p| svg.contains(&format!("{p}{name}"))) {
            add(c);
        }
    }
    out
}

/// What is wrong with an image in the file: the setting's path in it, and why.
pub fn problems(image: &CanvasImage) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if image.name.trim().is_empty() || image.name.chars().count() > 120 {
        out.push(("name", "The picture's name has 1 to 120 characters.".to_string()));
    }
    if !(0.0..=1.0).contains(&image.opacity) {
        out.push(("opacity", format!("{} is not between 0 and 1.", super::color::num(image.opacity))));
    }
    match clean(&image.svg) {
        Err(e) => out.push(("svg", e)),
        Ok(c) if c.removed > 0 => out.push(("svg", format!("{} parts of the picture may not be in it: scripts, links, bitmaps, animations or what is read from elsewhere. The Studio takes them out when the picture is chosen again.", c.removed))),
        Ok(_) => {}
    }
    out
}

// ── the Studio's own ────────────────────────────────────────────────────────

/// The patterns the Studio offers, in its order.
pub const PATTERNS: [&str; 3] = ["contours", "blueprint", "isometric"];

/// The pattern `name`, as an image of its own: lines of a middle tone, which show on a dark page and on a light one.
pub fn pattern(name: &str) -> Option<CanvasImage> {
    let (size, lines, fit) = match name {
        "contours" => ([1200, 800], contours(), Fit::Cover),
        "blueprint" => ([120, 120], "<path d=\"M24 0V120M48 0V120M72 0V120M96 0V120M0 24H120M0 48H120M0 72H120M0 96H120\" stroke-opacity=\"0.45\"/><path d=\"M0 0H120M0 0V120\" stroke-width=\"2\"/>".to_string(), Fit::Tile),
        "isometric" => ([104, 60], "<path d=\"M0 0V60M52 0V60M0 0L104 60M0 60L104 0\"/>".to_string(), Fit::Tile),
        _ => return None,
    };
    let [w, h] = size;
    let svg = format!("<svg xmlns=\"{SVG_NS}\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\"><g fill=\"none\" stroke=\"#7f95bf\">{lines}</g></svg>");
    Some(CanvasImage { name: format!("{name}.svg"), svg, fit, opacity: 0.35 })
}

/// The pattern `image` is, if it is one.
pub fn pattern_of(image: &CanvasImage) -> Option<&'static str> {
    PATTERNS.into_iter().find(|p| pattern(p).is_some_and(|i| i.svg == image.svg))
}

/// The height lines of three hills: rings around each, bent the same way so they never cross.
fn contours() -> String {
    let mut d = String::new();
    for (x, y, rings, phase) in [(260.0, 230.0, 9, 0.4), (900.0, 560.0, 11, 1.9), (640.0, 90.0, 5, 3.1)] {
        for ring in 1..=rings {
            let r = 34.0 * f64::from(ring);
            for k in 0..=48 {
                let t = f64::from(k) * std::f64::consts::TAU / 48.0;
                let bent = r * (1.0 + 0.16 * (2.0 * t + phase).sin() + 0.09 * (3.0 * t - phase).sin());
                d.push_str(&format!("{}{} {}", if k == 0 { "M" } else { "L" }, (x + 1.25 * bent * t.cos()).round(), (y + bent * t.sin()).round()));
            }
            d.push('Z');
        }
    }
    format!("<path d=\"{d}\"/>")
}
