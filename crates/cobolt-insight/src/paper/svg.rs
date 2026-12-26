// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A sheet as SVG, for the preview and the browser's print.

use std::fmt::Write;

use super::{Document, Item};
use crate::contrast::hex;

/// Two decimals are a hundredth of a px; whole numbers have none.
fn n(v: f64) -> String {
    let t = format!("{v:.2}");
    t.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Text and attribute values.
pub(crate) fn escape(s: &str) -> String {
    s.chars().fold(String::with_capacity(s.len()), |mut o, c| {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            // XML has no way to write the other control characters.
            c if c.is_control() => o.push(' '),
            c => o.push(c),
        }
        o
    })
}

/// The sheet at `sheet` as an SVG of its true size. `image` answers a picture's address by its project path; a picture
/// it does not know leaves its frame empty.
pub fn svg(doc: &Document, sheet: usize, image: &dyn Fn(&str) -> Option<String>) -> String {
    let (w, h) = (n(doc.width), n(doc.height));
    let mut o = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\" font-family=\"Helvetica, Arial, 'Liberation Sans', sans-serif\"><rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>"
    );
    draw(doc.sheets.get(sheet).map_or(&[], Vec::as_slice), image, &mut o);
    o.push_str("</svg>");
    o
}

/// `items` as SVG elements, added to `o`.
pub fn draw(items: &[Item], image: &dyn Fn(&str) -> Option<String>, o: &mut String) {
    for item in items {
        // Writing to a String does not fail.
        let _ = match item {
            Item::Text { x, y, w, size, bold, color, text } => {
                // The line takes the width it was measured with, whatever font the host has.
                let fixed = if text.chars().count() > 1 { format!(" textLength=\"{}\"", n(*w)) } else { String::new() };
                let weight = if *bold { " font-weight=\"700\"" } else { "" };
                write!(o, "<text x=\"{}\" y=\"{}\" font-size=\"{}\"{weight} fill=\"{}\"{fixed} xml:space=\"preserve\">{}</text>", n(*x), n(*y), n(*size), hex(*color), escape(text))
            }
            Item::Rect { x, y, w, h, fill, stroke } => {
                let fill = fill.map_or("none".to_owned(), hex);
                let stroke = stroke.map_or(String::new(), |(t, c)| format!(" stroke=\"{}\" stroke-width=\"{}\"", hex(c), n(t)));
                write!(o, "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{fill}\"{stroke}/>", n(*x), n(*y), n(*w), n(*h))
            }
            Item::Line { x1, y1, x2, y2, weight, color } => {
                write!(o, "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"{}\"/>", n(*x1), n(*y1), n(*x2), n(*y2), hex(*color), n(*weight))
            }
            Item::Path { points, fill, stroke } => {
                let d = points.iter().enumerate().fold(String::new(), |mut d, (i, (x, y))| {
                    let _ = write!(d, "{}{} {}", if i == 0 { 'M' } else { 'L' }, n(*x), n(*y));
                    d
                });
                let close = if fill.is_some() { "z" } else { "" };
                let fill = fill.map_or("none".to_owned(), hex);
                let stroke = stroke.map_or(String::new(), |(t, c)| format!(" stroke=\"{}\" stroke-width=\"{}\" stroke-linejoin=\"round\"", hex(c), n(t)));
                write!(o, "<path d=\"{d}{close}\" fill=\"{fill}\"{stroke}/>")
            }
            Item::Image { x, y, w, h, asset } => match image(asset) {
                Some(href) => write!(o, "<image x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" href=\"{}\"/>", n(*x), n(*y), n(*w), n(*h), escape(&href)),
                None => Ok(()),
            },
            Item::Barcode { x, y, w, h, light, dark, bars } => {
                // One path, whose edges are not smoothed: a gray edge between two modules reads as neither.
                let d = bars.iter().fold(String::new(), |mut d, b| {
                    let _ = write!(d, "M{:.3} {:.3}h{:.3}v{:.3}h-{:.3}z", x + b.x, y + b.y, b.w, b.h, b.w);
                    d
                });
                write!(
                    o,
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/><path d=\"{d}\" fill=\"{}\" shape-rendering=\"crispEdges\"/>",
                    n(*x),
                    n(*y),
                    n(*w),
                    n(*h),
                    hex(*light),
                    hex(*dark)
                )
            }
        };
    }
}
