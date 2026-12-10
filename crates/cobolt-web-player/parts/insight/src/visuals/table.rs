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

use cobolt_insight::player::Answered;

use super::{column, esc, full, number, rgb, text, Cx};

pub(super) fn draw(cx: &Cx, a: &Answered) -> Result<String, String> {
    let v = cx.visual;
    let slots: Vec<(&str, bool)> = [(v.dim.as_deref(), false), (v.dim2.as_deref(), false), (v.measure.as_deref(), true), (v.measure2.as_deref(), true), (v.measure3.as_deref(), true)]
        .into_iter()
        .filter_map(|(name, measure)| name.map(|n| (n, measure)))
        .collect();
    if slots.is_empty() {
        return Err("Choose the table's columns.".into());
    }
    let cols: Vec<(usize, String, bool)> = slots.iter().map(|(n, m)| Ok((column(a, n)?, cx.label(n), *m))).collect::<Result<_, String>>()?;
    let p = cx.paint;
    let key = v.dim.as_deref().map(|n| column(a, n)).transpose()?;

    let mut out = format!(
        "<table class=\"pr-iv pr-iv-table\" aria-label=\"{}\" style=\"color:{};border-collapse:collapse;width:100%;font-size:12px\"><thead><tr>",
        esc(&v.title),
        rgb(p.ink)
    );
    for (_, name, measure) in &cols {
        let _ = write!(
            out,
            "<th scope=\"col\" style=\"color:{};text-align:{};font-weight:600;padding:4px 8px;border-bottom:1px solid {}\">{}</th>",
            rgb(p.muted),
            if *measure { "right" } else { "left" },
            rgb(p.rule),
            esc(name)
        );
    }
    out.push_str("</tr></thead><tbody>");
    for row in &a.rows {
        let k = key.map(|i| text(&row[i])).unwrap_or_default();
        // A dimmed row keeps its text readable: the muted tone, not a fade.
        let (class, style) = if key.is_some() && cx.dimmed(&k) { ("pr-iv-mark pr-iv-dim", format!(" style=\"color:{}\"", rgb(p.muted))) } else { ("pr-iv-mark", String::new()) };
        let _ = write!(out, "<tr class=\"{class}\" data-key=\"{}\"{style}>", esc(&k));
        for (i, _, measure) in &cols {
            let cell = &row[*i];
            let shown = if *measure { number(cell).map_or_else(|| "—".to_string(), full) } else { text(cell) };
            let _ = write!(
                out,
                "<td style=\"text-align:{};padding:4px 8px;border-bottom:1px solid {}{}\">{}</td>",
                if *measure { "right" } else { "left" },
                rgb(p.rule),
                if *measure { ";font-variant-numeric:tabular-nums" } else { "" },
                esc(&shown)
            );
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table>");
    Ok(out)
}
