// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! An element as the band designer shows it: what the sheet prints, with a field's name where its value goes.

use super::lay_out::{color, line_of, CODE_TEXT, LEADING};
use super::tokens::{parse, Part};
use super::{chart, metrics, Item};
use crate::barcode::{encode, BarcodeType, Options};
use crate::contrast::{BLACK, NEAR_BLACK, WHITE};
use crate::model::{Element, Font, PaperFormat, What};

/// The element, from its frame's top left corner.
pub fn sketch(e: &Element) -> Vec<Item> {
    let line = |text: &str, font: &Font| {
        let text = if font.upper { text.to_uppercase() } else { text.to_owned() };
        let shown = metrics::cut(&text, e.w, font.size, font.bold);
        if shown.is_empty() { Vec::new() } else { vec![line_of(shown, font, 0.0, 0.0, e.w, e.h)] }
    };
    match &e.what {
        What::Text(t) => line(&t.text, &t.font),
        What::Field(f) => line(&format!("{{{}}}", f.field), &f.font),
        What::Summary(s) => {
            let times = s.times.as_ref().map_or(String::new(), |t| format!(" × {t}"));
            line(&format!("{}({}){times}", s.agg.sql(), s.field), &s.font)
        }
        What::Paragraph(t) => lines(&t.text, &t.font, e),
        What::Line(s) => {
            let (x2, y2) = if e.w >= e.h { (e.w, 0.0) } else { (0.0, e.h) };
            vec![Item::Line { x1: 0.0, y1: 0.0, x2, y2, weight: s.weight, color: color(s.color.as_ref(), NEAR_BLACK) }]
        }
        What::Box(b) => {
            let stroke = b.stroke.as_ref().map(|s| (s.weight, color(s.color.as_ref(), NEAR_BLACK)));
            vec![Item::Rect { x: 0.0, y: 0.0, w: e.w, h: e.h, fill: b.fill.as_ref().map(|c| color(Some(c), WHITE)), stroke }]
        }
        What::Image(i) => vec![Item::Image { x: 0.0, y: 0.0, w: e.w, h: e.h, asset: i.asset.clone() }],
        What::Chart(c) => {
            let marks: Vec<chart::Mark> = [60.0, 100.0, 40.0, 80.0]
                .iter()
                .enumerate()
                .map(|(i, v)| chart::Mark { name: format!("{} {}", c.by, i + 1), value: *v, text: format!("{v}") })
                .collect();
            chart::draw(c, &marks, true, PaperFormat::Dec, &|v| v.to_string(), (0.0, 0.0, e.w, e.h))
                .unwrap_or_else(|reason| lines(&reason, &Font { size: 9.0, ..Font::default() }, e))
        }
        What::Barcode(b) => {
            let constant = matches!(parse(&b.value).as_deref(), Ok([Part::Text(_)]));
            let value = if constant { b.value.as_str() } else { sample(b.kind) };
            let options = Options { qr: b.qr.unwrap_or_default(), pdf417: b.pdf417 };
            let placed = encode(b.kind, value, options).map_err(|r| r.to_string()).and_then(|s| {
                let p = s.fit(e.w, e.h, if b.readable { CODE_TEXT.1 } else { 0.0 }).ok_or("Too small for this barcode.")?;
                Ok((s, p))
            });
            match placed {
                Ok((s, p)) => {
                    let (dark, light) = (color(b.dark.as_ref(), BLACK), color(b.light.as_ref(), WHITE));
                    let mut out = vec![Item::Barcode { x: 0.0, y: 0.0, w: e.w, h: e.h, light, dark, bars: p.bars }];
                    if let (Some(t), Some((middle, top))) = (s.text, p.text) {
                        let t = metrics::cut(if constant { &t } else { &b.value }, e.w, CODE_TEXT.0, false);
                        let w = metrics::width(&t, CODE_TEXT.0, false);
                        out.push(Item::Text { x: middle - w / 2.0, y: top + CODE_TEXT.0, w, size: CODE_TEXT.0, bold: false, color: dark, text: t });
                    }
                    out
                }
                Err(reason) => lines(&reason, &Font { size: 9.0, ..Font::default() }, e),
            }
        }
    }
}

/// The lines of a text that its frame shows.
fn lines(text: &str, font: &Font, e: &Element) -> Vec<Item> {
    let text = if font.upper { text.to_uppercase() } else { text.to_owned() };
    let leading = font.size * LEADING;
    metrics::wrap(&text, e.w, font.size, font.bold)
        .into_iter()
        .enumerate()
        .take((e.h / leading).max(1.0) as usize)
        .filter(|(_, l)| !l.is_empty())
        .map(|(n, l)| line_of(l, font, 0.0, n as f64 * leading, e.w, leading))
        .collect()
}

/// A value of the barcode's type, for one whose value the rows give.
fn sample(kind: BarcodeType) -> &'static str {
    match kind {
        BarcodeType::Ean13 => "590123412345",
        BarcodeType::Ean8 => "9638507",
        BarcodeType::UpcA => "03600029145",
        BarcodeType::Itf => "12345678",
        _ => "1234567890",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_element_is_shown_with_its_fields_names() {
        let e = |what: serde_json::Value| -> Element { serde_json::from_value(serde_json::json!({ "id": "e", "x": 5.0, "y": 5.0, "w": 200.0, "h": 60.0, "what": what })).unwrap() };
        let texts = |what: serde_json::Value| -> Vec<String> { sketch(&e(what)).into_iter().filter_map(|i| if let Item::Text { text, .. } = i { Some(text) } else { None }).collect() };
        assert_eq!(texts(serde_json::json!({ "field": { "field": "no" } })), ["{no}"]);
        assert_eq!(texts(serde_json::json!({ "summary": { "field": "amount", "agg": "sum", "times": "0.1" } })), ["SUM(amount) × 0.1"]);
        assert_eq!(texts(serde_json::json!({ "paragraph": { "text": "One\nTwo\nThree\nFour\nFive" } })), ["One", "Two", "Three"]);
        for kind in ["code128", "code39", "ean13", "ean8", "upca", "itf", "qr", "datamatrix", "pdf417"] {
            let shown = sketch(&e(serde_json::json!({ "barcode": { "value": "{no}", "type": kind } })));
            assert!(matches!(shown[0], Item::Barcode { .. }), "{kind}: {shown:?}");
        }
        assert_eq!(texts(serde_json::json!({ "barcode": { "value": "12A", "type": "ean13" } })).len(), 1, "the reason stands in its place");
    }
}
