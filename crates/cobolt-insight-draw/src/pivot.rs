// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The pivot table ([`cobolt_insight::pivot`]): an HTML table as [`super::table`] is, its rows under one another with a
//! button that folds them, the values of a dimension across, and the totals the Backend worked out. Nothing is added up
//! here: a total the answer does not have is not shown.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use cobolt_insight::paper::metrics::{cut, width};
use cobolt_insight::pivot::{place, rows_of};
use cobolt_insight::player::Answered;
use serde_json::Value;

use super::{column, esc, full, measured, num, number, rgb, text, Cx};

/// What a pivot table shows.
struct Shape {
    /// What its rows are: *Region › Country*.
    corner: String,
    /// The values across, each with its text; none without a dimension there.
    across: Option<Vec<String>>,
    /// The values across end in a total.
    total: bool,
    /// Each measure's name.
    measures: Vec<String>,
    lines: Vec<Line>,
}

struct Line {
    /// Its value at each level, from the top; empty for the whole table's.
    path: Vec<String>,
    /// It has rows under it, and shows them.
    open: Option<bool>,
    /// For each value across (and the total), each measure; `None` in a row whose subtotals are off.
    cells: Option<Vec<String>>,
}

impl Shape {
    fn of(cx: &Cx, a: &Answered) -> Result<Shape, String> {
        let v = cx.visual;
        let names: Vec<&str> = rows_of(v).collect();
        if names.is_empty() {
            return Err("Choose the table's rows.".into());
        }
        let levels = names.iter().map(|n| column(a, n)).collect::<Result<Vec<_>, _>>()?;
        let side = v.dim2.as_deref().map(|n| column(a, n)).transpose()?;
        let measures: Vec<(usize, String, &str)> =
            [&v.measure, &v.measure2, &v.measure3].into_iter().flatten().map(|n| Ok((measured(v, a, n)?, cx.named(n), cx.sign(n)))).collect::<Result<_, String>>()?;

        // Every value the answer has, by its row's path and its place across.
        let whole: Vec<usize> = levels.iter().copied().chain(side).collect();
        let sets = || std::iter::once((&whole, &a.rows)).chain(a.totals.iter().map(|t| (&t.by, &t.rows)));
        let path = |row: &[Value], by: &[usize]| -> Vec<String> { levels.iter().filter(|l| by.contains(l)).map(|l| text(&row[*l])).collect() };
        let mut cells: HashMap<(Vec<String>, Option<String>), &Vec<Value>> = HashMap::new();
        for (by, rows) in sets() {
            for row in rows {
                cells.insert((path(row, by), side.filter(|s| by.contains(s)).map(|s| text(&row[s]))), row);
            }
        }
        // The values a dimension's totals name, in their order, of those with a cell: rows left out for their number have none.
        let distinct = |rows: &[Vec<Value>], of: &dyn Fn(&[Value]) -> Vec<String>, has: &dyn Fn(&[String]) -> bool| -> Vec<Vec<String>> {
            let mut seen = HashSet::new();
            rows.iter().map(|r| of(r)).filter(|p| has(p) && seen.insert(p.clone())).collect()
        };
        let across: Option<Vec<String>> = side.map(|s| {
            let rows = a.totals.iter().find(|t| t.by == [s]).map_or(&a.rows, |t| &t.rows);
            distinct(rows, &|r| vec![text(&r[s])], &|_| true).into_iter().flatten().collect()
        });
        let full_paths: Vec<Vec<String>> = distinct(&a.rows, &|r| path(r, &levels), &|_| true);
        let known: HashSet<&[String]> = full_paths.iter().flat_map(|p| (1..=p.len()).map(move |n| &p[..n])).collect();
        // Each row's own rows, in order.
        let mut under: HashMap<Vec<String>, Vec<Vec<String>>> = HashMap::new();
        for n in 1..=levels.len() {
            let by = &levels[..n];
            let rows = a.totals.iter().find(|t| t.by == by).map_or(&a.rows, |t| &t.rows);
            for p in distinct(rows, &|r| path(r, by), &|p| known.contains(p)) {
                under.entry(p[..n - 1].to_vec()).or_default().push(p);
            }
        }

        let total = v.totals && side.is_some() && cells.contains_key(&(Vec::new(), None));
        let places: Vec<Option<&String>> = across.iter().flatten().map(Some).chain((side.is_none() || total).then_some(None)).collect();
        let said = |path: &[String]| -> Vec<String> {
            let row = |at: &Option<&String>| cells.get(&(path.to_vec(), at.cloned()));
            places.iter().flat_map(|at| { let row = row(at); measures.iter().map(move |(i, _, sign)| row.and_then(|r| number(&r[*i])).map_or_else(String::new, |v| full(v) + sign)) }).collect()
        };
        let mut lines = Vec::new();
        let mut left: Vec<&Vec<String>> = under.get(&Vec::new()).into_iter().flatten().rev().collect();
        while let Some(path) = left.pop() {
            let below = under.get(path);
            let open = below.map(|_| !v.seen.folded.contains(&place(path)));
            if open == Some(true) {
                left.extend(below.into_iter().flatten().rev());
            }
            let cells = (v.totals || open != Some(true)).then(|| said(path));
            lines.push(Line { path: path.clone(), open, cells });
        }
        if v.totals && !lines.is_empty() && cells.contains_key(&(Vec::new(), None)) {
            lines.push(Line { path: Vec::new(), open: None, cells: Some(said(&[])) });
        }
        let corner = names.iter().map(|n| cx.label(n)).collect::<Vec<_>>().join(" › ");
        Ok(Shape { corner, across, total, measures: measures.into_iter().map(|(_, name, _)| name).collect(), lines })
    }

    /// What heads its columns: the values across, and the total.
    fn heads(&self, cx: &Cx) -> Vec<String> {
        self.across.iter().flatten().cloned().chain(self.total.then(|| word(cx))).collect()
    }
}

/// *Total*, as the visual's captions say it.
fn word(cx: &Cx) -> String {
    cx.visual.captions.get("total").cloned().unwrap_or_else(|| "Total".into())
}

/// The visual has a selection, and `line` is not of it.
fn dimmed(cx: &Cx, line: &Line) -> bool {
    !cx.motion.highlight.is_empty() && !line.path.is_empty() && line.path.get(cx.visual.seen.level).is_none_or(|v| cx.dimmed(v))
}

pub(super) fn draw(cx: &Cx, a: &Answered) -> Result<String, String> {
    let s = Shape::of(cx, a)?;
    let heads = s.heads(cx);
    let two = s.across.is_some() && s.measures.len() > 1;
    let mut out = format!("<table class=\"pr-iv pr-iv-table pr-iv-pivot\" aria-label=\"{}\"><thead><tr><th scope=\"col\"{}>{}</th>", esc(&cx.visual.title), if two { " rowspan=\"2\"" } else { "" }, esc(&s.corner));
    let last = |i: usize| if s.total && i + 1 == heads.len() { " pr-iv-total" } else { "" };
    for (i, head) in heads.iter().enumerate() {
        let span = if two { format!(" colspan=\"{}\" scope=\"colgroup\"", s.measures.len()) } else { " scope=\"col\"".into() };
        let _ = write!(out, "<th class=\"pr-iv-num{}\"{span}>{}</th>", last(i), esc(head));
    }
    let names = |out: &mut String, class: &str| {
        for name in &s.measures {
            let _ = write!(out, "<th class=\"pr-iv-num{class}\" scope=\"col\">{}</th>", esc(name));
        }
    };
    if two {
        out.push_str("</tr><tr>");
        (0..heads.len()).for_each(|i| names(&mut out, last(i)));
    } else if s.across.is_none() {
        names(&mut out, "");
    }
    out.push_str("</tr></thead><tbody>");
    let columns = if s.across.is_some() { heads.len() } else { 1 } * s.measures.len();
    for line in &s.lines {
        let mut class = String::new();
        if line.path.is_empty() {
            class.push_str("pr-iv-total");
        } else {
            let _ = write!(class, "pr-iv-mark pr-iv-in{}{}{}", (line.path.len() - 1).min(5), if line.open.is_some() { " pr-iv-group" } else { "" }, if dimmed(cx, line) { " pr-iv-dim" } else { "" });
        }
        let _ = write!(out, "<tr class=\"{class}\"");
        let name = match line.path.last() {
            Some(value) => {
                let _ = write!(out, " data-key=\"{}\" data-level=\"{}\"", esc(value), line.path.len() - 1);
                value.clone()
            }
            None => word(cx),
        };
        out.push_str("><th scope=\"row\">");
        if let Some(open) = line.open {
            let _ = write!(out, "<button type=\"button\" class=\"pr-iv-fold\" data-fold=\"{}\" aria-expanded=\"{open}\" aria-label=\"{}\"></button>", esc(&place(&line.path)), esc(&name));
        }
        let _ = write!(out, "{}</th>", esc(&name));
        for i in 0..columns {
            let total = if s.total && i + s.measures.len() >= columns { " pr-iv-total" } else { "" };
            let _ = write!(out, "<td class=\"pr-iv-num{total}\">{}</td>", line.cells.as_ref().map_or("", |c| c[i].as_str()));
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table>");
    Ok(out)
}

/// A row's height, its text's size, the space at each side of a cell, and how far in a row stands for each level.
const LINE: f64 = 22.0;
const SIZE: f64 = 12.0;
const PAD: f64 = 8.0;
const IN: f64 = 14.0;

/// The table on paper, as SVG: the rows and the values across that fit, the totals always, and in the last line how many
/// rows (↓) and values (→) there are besides.
pub(super) fn printed(cx: &Cx, a: &Answered) -> Result<String, String> {
    let s = Shape::of(cx, a)?;
    let heads = s.heads(cx);
    let each = s.measures.len();
    let two = s.across.is_some() && each > 1;
    let above = if two { 2 } else { 1 };
    let whole = s.lines.last().filter(|l| l.path.is_empty());
    let rows = &s.lines[..s.lines.len() - usize::from(whole.is_some())];

    // The rows that fit, with a line kept for the total and one for what is left out.
    let room = ((cx.h / LINE).floor().max(0.0) as usize).saturating_sub(above + usize::from(whole.is_some()));
    // As wide as their longest text; what does not fit across is left out from the last, before the total.
    let wide = |cells: &mut dyn Iterator<Item = (&str, bool)>| cells.map(|(t, bold)| width(t, SIZE, bold)).fold(0.0, f64::max) + 2.0 * PAD;
    let first = {
        let named = rows.iter().map(|l| width(&l.path[l.path.len() - 1], SIZE, l.open.is_some()) + IN * (l.path.len() - 1) as f64).fold(0.0, f64::max) + 2.0 * PAD;
        named.max(wide(&mut [(s.corner.as_str(), true)].into_iter())).min(cx.w * 0.45)
    };
    let groups = if s.across.is_some() { heads.len() } else { 1 };
    let cell = |line: &'_ Line, at: usize| line.cells.as_ref().map(|c| c[at].clone()).unwrap_or_default();
    let widths: Vec<Vec<f64>> = (0..groups)
        .map(|g| {
            let mut own: Vec<f64> = (0..each)
                .map(|m| {
                    let texts: Vec<(String, bool)> = s.lines.iter().map(|l| (cell(l, g * each + m), l.path.is_empty() || l.open.is_some())).chain((two || s.across.is_none()).then(|| (s.measures[m].clone(), true))).collect();
                    wide(&mut texts.iter().map(|(t, b)| (t.as_str(), *b)))
                })
                .collect();
            // A long value across widens its columns.
            let head = heads.get(g).map_or(0.0, |h| width(h, SIZE, true) + 2.0 * PAD);
            let short = (head - own.iter().sum::<f64>()).max(0.0) / each as f64;
            own.iter_mut().for_each(|w| *w += short);
            own
        })
        .collect();
    let sum = |g: &usize| widths[*g].iter().sum::<f64>();
    let mut shown: Vec<usize> = (0..groups).collect();
    let keep = usize::from(s.total);
    while shown.len() > 1 + keep && first + shown.iter().map(sum).sum::<f64>() > cx.w {
        shown.remove(shown.len() - 1 - keep);
    }
    let cut_off = groups - shown.len();
    let note = rows.len() > room || cut_off > 0;
    let fit = if note { rows.len().min(room.saturating_sub(1)) } else { rows.len() };
    let taken = first + shown.iter().map(sum).sum::<f64>();
    let stretch = cx.w / taken;

    let mut out = cx.svg_open("table");
    let mut write = |x: f64, row: usize, right: bool, bold: bool, room: f64, color: super::Rgba, said: &str| {
        let said = cut(said, room - 2.0 * PAD, SIZE, bold);
        let (at, anchor) = if right { (x + room - PAD, " text-anchor=\"end\"") } else { (x + PAD, "") };
        let _ = write!(out, "<text x=\"{}\" y=\"{}\"{anchor} font-size=\"{SIZE}\"{} fill=\"{}\">{}</text>", num(at), num(LINE * (row + 1) as f64 - 7.0), if bold { " font-weight=\"600\"" } else { "" }, rgb(color), esc(&said));
    };
    let side = first * stretch;
    write(0.0, above - 1, false, true, side, cx.paint.muted, &s.corner);
    let mut x = side;
    for g in &shown {
        if s.across.is_some() {
            write(x, 0, true, true, sum(g) * stretch, cx.paint.muted, &heads[*g]);
        }
        for (m, w) in widths[*g].iter().enumerate() {
            if two || s.across.is_none() {
                write(x, above - 1, true, true, w * stretch, cx.paint.muted, &s.measures[m]);
            }
            x += w * stretch;
        }
    }
    for (n, line) in rows[..fit].iter().chain(whole).enumerate() {
        let ink = if dimmed(cx, line) { cx.paint.muted } else { cx.paint.ink };
        let bold = line.path.is_empty() || line.open.is_some();
        let inward = IN * line.path.len().saturating_sub(1) as f64;
        let name = line.path.last().cloned().unwrap_or_else(|| word(cx));
        write(inward, above + n, false, bold, side - inward, ink, &name);
        let mut x = side;
        for g in &shown {
            for (m, w) in widths[*g].iter().enumerate() {
                write(x, above + n, true, bold, w * stretch, ink, &cell(line, g * each + m));
                x += w * stretch;
            }
        }
    }
    let lines = above + fit + usize::from(whole.is_some());
    if note {
        let more = [(rows.len() - fit, "↓"), (cut_off, "→")].iter().filter(|(n, _)| *n > 0).map(|(n, way)| format!("+{n} {way}")).collect::<Vec<_>>().join("  ");
        write(0.0, lines, false, false, cx.w, cx.paint.muted, &format!("… {more}"));
    }
    for n in above..=lines {
        let _ = write!(out, "<line x1=\"0\" y1=\"{0}\" x2=\"{1}\" y2=\"{0}\" stroke=\"{2}\"/>", num(LINE * n as f64 - 0.5), num(cx.w), rgb(cx.paint.rule));
    }
    out.push_str("</svg>");
    Ok(out)
}
