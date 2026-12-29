// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The table: an HTML table, not a picture, so its text can be selected, copied and read aloud. Its
//! columns are the slots in order (Axis, Stack by, then the measures), headed by the fields' labels;
//! numbers are right-aligned in full. A value the caller may not see (a column policy's `NULL`) or that
//! is missing shows as "—". Rows are not tweened: a table that counts is noise.

use std::fmt::Write as _;

use cobolt_insight::paper::metrics::{cut, width};
use cobolt_insight::player::Answered;

use super::{column, esc, full, measured, num, number, rgb, text, Cx};

/// The table's columns: where each is in the answer, its heading, and whether it holds a measure.
/// The columns: their place in the answer, their name, and for a measure what follows its values.
fn columns(cx: &Cx, a: &Answered) -> Result<Vec<(usize, String, Option<&'static str>)>, String> {
    let v = cx.visual;
    let slots: Vec<(&str, bool)> = [(v.dim.as_deref(), false), (v.dim2.as_deref(), false), (v.measure.as_deref(), true), (v.measure2.as_deref(), true), (v.measure3.as_deref(), true)]
        .into_iter()
        .filter_map(|(name, measure)| name.map(|n| (n, measure)))
        .collect();
    if slots.is_empty() {
        return Err("Choose the table's columns.".into());
    }
    slots.iter().map(|(n, m)| Ok(if *m { (measured(v, a, n)?, cx.named(n), Some(cx.sign(n))) } else { (column(a, n)?, cx.label(n), None) })).collect()
}

fn shown(cell: &serde_json::Value, measure: Option<&str>) -> String {
    let Some(sign) = measure else { return text(cell) };
    number(cell).map_or_else(|| "—".to_string(), |v| full(v) + sign)
}

pub(super) fn draw(cx: &Cx, a: &Answered) -> Result<String, String> {
    let v = cx.visual;
    let cols = columns(cx, a)?;
    let key = v.dim.as_deref().map(|n| column(a, n)).transpose()?;

    // No style attribute: the host's strict CSP (`style-src 'self'`) would drop it. `insight.css` styles the
    // classes with the card's colors, which the host sets as `--pr-iv-ink`, `--pr-iv-muted` and `--pr-iv-rule`.
    let mut out = format!("<table class=\"pr-iv pr-iv-table\" aria-label=\"{}\"><thead><tr>", esc(&v.title));
    for (_, name, measure) in &cols {
        let _ = write!(out, "<th scope=\"col\"{}>{}</th>", if measure.is_some() { " class=\"pr-iv-num\"" } else { "" }, esc(name));
    }
    out.push_str("</tr></thead><tbody>");
    for row in &a.rows {
        let k = key.map(|i| text(&row[i])).unwrap_or_default();
        // A dimmed row keeps its text readable: the muted tone, not a fade.
        let class = if key.is_some() && cx.dimmed(&k) { "pr-iv-mark pr-iv-dim" } else { "pr-iv-mark" };
        let _ = write!(out, "<tr class=\"{class}\" data-key=\"{}\">", esc(&k));
        for (i, _, measure) in &cols {
            let cell = &row[*i];
            let _ = write!(out, "<td{}>{}</td>", if measure.is_some() { " class=\"pr-iv-num\"" } else { "" }, esc(&shown(cell, *measure)));
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table>");
    Ok(out)
}

/// A row's height, its text's size, and the space at each side of a cell.
const LINE: f64 = 22.0;
const SIZE: f64 = 12.0;
const PAD: f64 = 8.0;

/// The table on paper, as SVG: the rows that fit, and in the last line how many there are besides.
pub(super) fn printed(cx: &Cx, a: &Answered) -> Result<String, String> {
    let cols = columns(cx, a)?;
    let key = cx.visual.dim.as_deref().map(|n| column(a, n)).transpose()?;
    let room = ((cx.h - LINE) / LINE).floor().max(0.0) as usize;
    let rows = if a.rows.len() <= room { a.rows.len() } else { room.saturating_sub(1) };

    // Each column gets the width its longest text wants, all of them stretched or squeezed to the table's.
    let wants: Vec<f64> = cols
        .iter()
        .map(|(i, name, measure)| a.rows[..rows].iter().map(|r| width(&shown(&r[*i], *measure), SIZE, false)).fold(width(name, SIZE, true), f64::max) + 2.0 * PAD)
        .collect();
    let stretch = cx.w / wants.iter().sum::<f64>();

    let mut out = cx.svg_open("table");
    let line = |out: &mut String, row: usize, cells: &dyn Fn(usize) -> String, bold: bool, color: super::Rgba| {
        let below = LINE * (row + 1) as f64;
        let mut x = 0.0;
        for (n, (_, _, measure)) in cols.iter().enumerate() {
            let w = wants[n] * stretch;
            let said = cut(&cells(n), w - 2.0 * PAD, SIZE, bold);
            let (at, anchor) = if measure.is_some() { (x + w - PAD, " text-anchor=\"end\"") } else { (x + PAD, "") };
            let _ = write!(out, "<text x=\"{}\" y=\"{}\"{anchor} font-size=\"{SIZE}\"{} fill=\"{}\">{}</text>", num(at), num(below - 7.0), if bold { " font-weight=\"600\"" } else { "" }, rgb(color), esc(&said));
            x += w;
        }
        let _ = write!(out, "<line x1=\"0\" y1=\"{0}\" x2=\"{1}\" y2=\"{0}\" stroke=\"{2}\"/>", num(below - 0.5), num(cx.w), rgb(cx.paint.rule));
    };
    line(&mut out, 0, &|n| cols[n].1.clone(), true, cx.paint.muted);
    for (n, row) in a.rows[..rows].iter().enumerate() {
        let dim = key.is_some_and(|i| cx.dimmed(&text(&row[i])));
        line(&mut out, n + 1, &|c| shown(&row[cols[c].0], cols[c].2), false, if dim { cx.paint.muted } else { cx.paint.ink });
    }
    if rows < a.rows.len() {
        let _ = write!(out, "<text x=\"{PAD}\" y=\"{}\" font-size=\"{SIZE}\" fill=\"{}\">… +{}</text>", num(LINE * (rows + 2) as f64 - 7.0), rgb(cx.paint.muted), a.rows.len() - rows);
    }
    out.push_str("</svg>");
    Ok(out)
}
