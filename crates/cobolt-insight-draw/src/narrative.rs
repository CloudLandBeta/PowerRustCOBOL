// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The narrative: a text that says what the data says, from a template with its fields in it
//! ([`cobolt_insight::narrative`]). On a page it is HTML, as the table is, for its text to be selected and read aloud; on
//! paper it is SVG.
//!
//! The answer has a row for each combination of the dimensions the text names, so a whole is worked out from its parts:
//! sums and counts add up, the least and the most are kept, and an average weighs each part by how many it is of.
//!
//! A line that starts with `# ` is a heading, one with `- ` an item of a list, an empty one ends a paragraph, and
//! `**words**` are bold. A value is never read as any of these.

use std::fmt::Write as _;

use cobolt_insight::calendar;
use cobolt_insight::fields::{FieldKind, PageField};
use cobolt_insight::model::{Aggregation, Visual, VisualKind};
use cobolt_insight::narrative::{answer_name, asked, meant, parts, text_of, How, Part};
use cobolt_insight::paper::metrics::width;
use cobolt_insight::player::Answered;
use serde_json::Value;

use super::explain::{explain, percent, Explained};
use super::{column, esc, full, num, number, rgb, text, Cx};

/// Words, and whether they are bold.
type Run = (String, bool);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Shape {
    Heading,
    Item,
    Paragraph,
}

struct Block {
    shape: Shape,
    runs: Vec<Run>,
}

/// One of the answer's groups of rows: the value of the dimension they share, and what a measure comes to over them.
struct Group {
    name: String,
    value: Option<f64>,
}

struct Told<'a> {
    cx: &'a Cx<'a>,
    a: &'a Answered,
    dims: Vec<&'a PageField>,
    measures: Vec<(&'a PageField, Aggregation)>,
}

impl<'a> Told<'a> {
    fn new(cx: &'a Cx<'a>, a: &'a Answered) -> Result<Told<'a>, String> {
        let (dims, measures) = asked(cx.visual, cx.fields)?;
        Ok(Told { cx, a, dims, measures })
    }

    /// A measure over `rows`; nothing when none of them has a value.
    fn over<'r>(&self, m: (&PageField, Aggregation), rows: impl Iterator<Item = &'r Vec<Value>>) -> Result<Option<f64>, String> {
        let at = column(self.a, &answer_name(&m.0.name, Some(m.1)))?;
        let of = if m.1 == Aggregation::Avg { Some(column(self.a, &answer_name(&m.0.name, Some(Aggregation::Count)))?) } else { None };
        let (mut out, mut weight): (Option<f64>, f64) = (None, 0.0);
        for row in rows {
            let Some(v) = number(&row[at]) else { continue };
            let w = of.map_or(1.0, |i| number(&row[i]).unwrap_or(1.0));
            weight += w;
            out = Some(match (out, m.1) {
                (None, Aggregation::Avg) => v * w,
                (None, _) => v,
                (Some(x), Aggregation::Avg) => x + v * w,
                (Some(x), Aggregation::Min) => x.min(v),
                (Some(x), Aggregation::Max) => x.max(v),
                (Some(x), Aggregation::Sum | Aggregation::Count) => x + v,
            });
        }
        Ok(if m.1 == Aggregation::Avg { out.filter(|_| weight > 0.0).map(|x| x / weight) } else { out })
    }

    /// The values of `dim` in the answer's order, each with what `m` comes to for it.
    fn groups(&self, dim: &PageField, m: Option<(&PageField, Aggregation)>) -> Result<Vec<Group>, String> {
        let at = column(self.a, &dim.name)?;
        let mut names: Vec<(String, Vec<&Vec<Value>>)> = Vec::new();
        for row in &self.a.rows {
            let name = text(&row[at]);
            match names.iter_mut().find(|(n, _)| *n == name) {
                Some((_, rows)) => rows.push(row),
                None => names.push((name, vec![row])),
            }
        }
        names.into_iter().map(|(name, rows)| Ok(Group { value: m.map_or(Ok(None), |m| self.over(m, rows.into_iter()))?, name })).collect()
    }

    /// What `[name:rest]` says.
    fn said(&self, name: &str, rest: Option<&str>) -> Result<String, String> {
        let (field, agg) = meant(name, self.cx.visual, self.cx.fields)?;
        let (how, by) = How::read(rest, agg.is_some())?;
        let by = by.map(|b| meant(&b, self.cx.visual, self.cx.fields)).transpose()?;
        if how == How::Name {
            return Ok(if agg.is_some() { self.cx.named(&field.name) } else { field.label.clone() });
        }
        match agg {
            Some(agg) => self.of_measure((field, agg), &how, by.map(|b| b.0)),
            None => self.of_dimension(field, &how, by.and_then(|(f, agg)| Some((f, agg?)))),
        }
    }

    fn of_measure(&self, m: (&PageField, Aggregation), how: &How, by: Option<&PageField>) -> Result<String, String> {
        let total = || self.over(m, self.a.rows.iter());
        let written = |v: Option<f64>| v.map_or_else(|| "—".to_string(), full);
        match how {
            How::Total => return Ok(written(total()?)),
            How::Against(other, words) => {
                let (f, agg) = meant(other, self.cx.visual, self.cx.fields)?;
                let other = agg.map(|agg| self.over((f, agg), self.a.rows.iter())).transpose()?.flatten();
                return Ok(match (total()?, other) {
                    (Some(a), Some(b)) if !words.is_empty() => word(a - b, words),
                    (Some(a), Some(b)) => part(a - b, b),
                    _ => "—".into(),
                });
            }
            _ => {}
        }
        // The rest is by a dimension.
        let Some(dim) = by.or(self.dims.first().copied()) else { return Ok("—".into()) };
        let groups = in_time(self.groups(dim, Some(m))?.into_iter().filter(|g| g.value.is_some()).collect());
        let values: Vec<f64> = groups.iter().filter_map(|g| g.value).collect();
        let (Some(first), Some(last)) = (values.first().copied(), values.last().copied()) else { return Ok("—".into()) };
        let highest = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let lowest = values.iter().copied().fold(f64::INFINITY, f64::min);
        // A share is of what adds up, with nothing below zero in it.
        let share = |v: f64| if matches!(m.1, Aggregation::Sum | Aggregation::Count) && lowest >= 0.0 { part(v, values.iter().sum()) } else { "—".into() };
        Ok(match how {
            How::Average => full(values.iter().sum::<f64>() / values.len() as f64),
            How::Highest => full(highest),
            How::Lowest => full(lowest),
            How::First => full(first),
            How::Last => full(last),
            How::HighestShare => share(highest),
            How::LowestShare => share(lowest),
            How::Change => full((last - first).abs()),
            How::ChangeShare => part(last - first, first),
            How::Trend(words) => word(last - first, words),
            _ => "—".into(),
        })
    }

    fn of_dimension(&self, dim: &PageField, how: &How, by: Option<(&PageField, Aggregation)>) -> Result<String, String> {
        let m = by.or(self.measures.first().copied());
        let groups = self.groups(dim, m)?;
        if *how == How::Count {
            return Ok(full(groups.len() as f64));
        }
        let end = |most: bool| {
            let best = groups.iter().filter_map(|g| g.value).reduce(|a, b| if (b > a) == most { b } else { a });
            // The ones that read the same share the place.
            let names: Vec<&str> = groups.iter().filter(|g| g.value.zip(best).is_some_and(|(v, b)| full(v) == full(b))).map(|g| g.name.as_str()).collect();
            listed(&names, 3)
        };
        Ok(match how {
            How::Highest => end(true),
            How::Lowest => end(false),
            How::First | How::Last => {
                let groups = in_time(groups);
                if *how == How::First { groups.first() } else { groups.last() }.map_or_else(|| "—".into(), |g| g.name.clone())
            }
            How::List(most) => {
                let mut groups = groups;
                if m.is_some() {
                    groups.sort_by(|a, b| b.value.unwrap_or(f64::NEG_INFINITY).total_cmp(&a.value.unwrap_or(f64::NEG_INFINITY)));
                }
                listed(&groups.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), *most)
            }
            _ => "—".into(),
        })
    }

    /// The text, its fields written in.
    fn blocks(&self) -> Result<Vec<Block>, String> {
        let mut out: Vec<Block> = Vec::new();
        let mut open = false;
        for line in text_of(self.cx.visual).lines() {
            let line = line.trim();
            if line.is_empty() {
                open = false;
                continue;
            }
            // On a line of its own, the analysis is a list.
            if line.trim_start_matches("- ").eq_ignore_ascii_case("[analysis]") {
                out.extend(self.analysis()?.into_iter().map(|t| Block { shape: Shape::Item, runs: vec![(t, false)] }));
                open = false;
                continue;
            }
            let (shape, line) = match (line.strip_prefix("# "), line.strip_prefix("- ")) {
                (Some(l), _) => (Shape::Heading, l),
                (_, Some(l)) => (Shape::Item, l),
                _ => (Shape::Paragraph, line),
            };
            let runs = self.runs(line)?;
            // Lines that follow each other are one paragraph, each on a line of its own.
            match out.last_mut() {
                Some(last) if open && shape == Shape::Paragraph => {
                    last.runs.push(("\n".into(), false));
                    last.runs.extend(runs);
                }
                _ => out.push(Block { shape, runs }),
            }
            open = shape == Shape::Paragraph;
        }
        if self.a.truncated {
            out.push(Block { shape: Shape::Paragraph, runs: vec![("The Backend left rows out: this is about the ones it sent.".into(), false)] });
        }
        Ok(out)
    }

    fn runs(&self, line: &str) -> Result<Vec<Run>, String> {
        let mut bold = false;
        let mut out: Vec<Run> = Vec::new();
        for part in parts(line) {
            match part {
                Part::Text(t) => {
                    for (i, piece) in t.split("**").enumerate() {
                        bold ^= i > 0;
                        if !piece.is_empty() {
                            out.push((piece.to_string(), bold));
                        }
                    }
                }
                Part::Token { name, .. } if name.eq_ignore_ascii_case("analysis") => out.push((self.analysis()?.join(" "), bold)),
                // The host has written them in; one it did not know is not known here either.
                Part::Token { name, .. } if name.eq_ignore_ascii_case("param") => out.push(("—".into(), bold)),
                Part::Token { name, rest } => out.push((self.said(&name, rest.as_deref())?, bold)),
            }
        }
        Ok(out)
    }

    fn analysis(&self) -> Result<Vec<String>, String> {
        Ok(self.explained()?.facts.into_iter().map(|f| f.text).collect())
    }

    /// What *Explain* says of the first measure by the first dimension: the text's own, or the slots'.
    fn explained(&self) -> Result<Explained, String> {
        let (dim, m) = (self.dims.first(), self.measures.first());
        let v = self.cx.visual;
        let Some(m) = m else {
            return Ok(Explained { facts: Vec::new(), columns: Vec::new(), rows: Vec::new() });
        };
        // Its measure is a field of its own here, already added up.
        let (name, own) = (answer_name(&m.0.name, Some(m.1)), PageField { name: answer_name(&m.0.name, Some(m.1)), label: self.cx.named(&m.0.name), kind: FieldKind::Measure(m.1), ..m.0.clone() });
        let mut fields = vec![own];
        fields.extend(dim.map(|d| (*d).clone()));
        let rows = match dim {
            Some(d) => self.groups(d, Some(*m))?.into_iter().map(|g| vec![Value::String(g.name), g.value.map_or(Value::Null, Value::from)]).collect(),
            None => vec![vec![self.over(*m, self.a.rows.iter())?.map_or(Value::Null, Value::from)]],
        };
        let columns = dim.iter().map(|d| d.name.clone()).chain([name.clone()]).collect();
        let chart = Visual { kind: VisualKind::Column, dim: dim.map(|d| d.name.clone()), dim2: None, measure: Some(name), measure2: None, measure3: None, agg: Default::default(), captions: Default::default(), ..v.clone() };
        explain(&chart, &fields, &Answered { columns, rows, truncated: false, ..self.a.clone() })
    }
}

/// The groups by the calendar, when their names are its days, months, quarters or years.
fn in_time(groups: Vec<Group>) -> Vec<Group> {
    let Some(places) = calendar::places(&groups.iter().map(|g| g.name.as_str()).collect::<Vec<_>>()) else { return groups };
    let mut placed: Vec<(i64, Group)> = places.into_iter().zip(groups).collect();
    placed.sort_by_key(|(at, _)| *at);
    placed.into_iter().map(|(_, g)| g).collect()
}

/// `v` as a part of `whole`, without a sign; a part of zero or less says nothing.
fn part(v: f64, whole: f64) -> String {
    if whole > 0.0 { percent(v / whole) } else { "—".into() }
}

/// The word for more, less or the same.
fn word(by: f64, words: &[String]) -> String {
    let at = if full(by) == "0" || by == 0.0 { 2 } else { usize::from(by < 0.0) };
    if words.is_empty() { ["▲", "▼", "="][at].into() } else { words.get(at).cloned().unwrap_or_default() }
}

/// The first `most` names, and how many more there are.
fn listed(names: &[&str], most: usize) -> String {
    if names.is_empty() {
        return "—".into();
    }
    let shown = names[..names.len().min(most)].join(", ");
    if names.len() > most { format!("{shown} +{}", names.len() - most) } else { shown }
}

/// What *Explain* says of a narrative.
pub(super) fn explained(cx: &Cx, a: &Answered) -> Result<Explained, String> {
    Told::new(cx, a)?.explained()
}

/// The text as HTML: no style attribute, which the host's strict CSP would drop.
pub(super) fn draw(cx: &Cx, a: &Answered) -> Result<String, String> {
    let mut o = String::from("<div class=\"pr-iv-text\">");
    let mut list = false;
    for b in Told::new(cx, a)?.blocks()? {
        if (b.shape == Shape::Item) != list {
            list = !list;
            o.push_str(if list { "<ul>" } else { "</ul>" });
        }
        let tag = match b.shape {
            Shape::Heading => "h4",
            Shape::Item => "li",
            Shape::Paragraph => "p",
        };
        let _ = write!(o, "<{tag}>");
        for (t, bold) in &b.runs {
            let t = esc(t).replace('\n', "<br/>");
            let _ = if *bold { write!(o, "<strong>{t}</strong>") } else { write!(o, "{t}") };
        }
        let _ = write!(o, "</{tag}>");
    }
    o.push_str(if list { "</ul></div>" } else { "</div>" });
    Ok(o)
}

/// The text as SVG: the lines that fit, the last one ending in … when there are more.
pub(super) fn printed(cx: &Cx, a: &Answered) -> Result<String, String> {
    let mut o = format!("<svg class=\"pr-iv\" xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">", w = num(cx.w), h = num(cx.h));
    let ink = rgb(cx.paint.ink);
    let mut y = 0.0;
    'all: for b in Told::new(cx, a)?.blocks()? {
        let (size, indent) = match b.shape {
            Shape::Heading => (15.0, 0.0),
            Shape::Item => (12.0, 14.0),
            Shape::Paragraph => (12.0, 0.0),
        };
        let step = size * 1.45;
        for (n, line) in lines(&b.runs, cx.w - indent - 8.0, size, b.shape == Shape::Heading).into_iter().enumerate() {
            if y + step > cx.h {
                let _ = write!(o, "<text x=\"4\" y=\"{}\" font-size=\"12\" fill=\"{}\">…</text>", num((y + 8.0).min(cx.h - 2.0)), rgb(cx.paint.muted));
                break 'all;
            }
            y += step;
            if n == 0 && b.shape == Shape::Item {
                let _ = write!(o, "<circle cx=\"8\" cy=\"{}\" r=\"1.8\" fill=\"{ink}\"/>", num(y - size * 0.6));
            }
            let mut x = 4.0 + indent;
            for (t, bold) in line {
                let _ = write!(o, "<text x=\"{}\" y=\"{}\" font-size=\"{size}\" fill=\"{ink}\"{}>{}</text>", num(x), num(y - size * 0.3), if bold { " font-weight=\"600\"" } else { "" }, esc(&t));
                x += width(&t, size, bold);
            }
        }
        y += if b.shape == Shape::Item { 3.0 } else { 7.0 };
    }
    o.push_str("</svg>");
    Ok(o)
}

/// `runs` on lines no wider than `room`. A word breaks nowhere but where a script writes none apart.
fn lines(runs: &[Run], room: f64, size: f64, heavy: bool) -> Vec<Vec<Run>> {
    let mut out: Vec<Vec<Run>> = vec![Vec::new()];
    let mut x = 0.0;
    for (t, bold) in runs {
        let bold = *bold || heavy;
        for word in words(t) {
            if word == "\n" {
                out.push(Vec::new());
                x = 0.0;
                continue;
            }
            let w = width(word.trim_end(), size, bold);
            if x > 0.0 && x + w > room {
                out.push(Vec::new());
                x = 0.0;
            }
            if x == 0.0 && word.trim().is_empty() {
                continue;
            }
            x += width(word, size, bold);
            let line = out.last_mut().expect("there is a line");
            match line.last_mut() {
                Some((last, b)) if *b == bold => last.push_str(word),
                _ => line.push((word.to_string(), bold)),
            }
        }
    }
    out
}

/// `text` in pieces a line may end after: a word with the spaces after it, or a letter of a script without spaces.
fn words(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut from = 0;
    let mut spaced = false;
    for (i, c) in text.char_indices() {
        let wide = ('\u{2e80}'..='\u{9fff}').contains(&c) || ('\u{f900}'..='\u{ffef}').contains(&c);
        if i > from && ((spaced && !c.is_whitespace()) || wide || c == '\n') {
            out.push(&text[from..i]);
            from = i;
        }
        spaced = c.is_whitespace();
    }
    if from < text.len() {
        out.push(&text[from..]);
    }
    out
}
