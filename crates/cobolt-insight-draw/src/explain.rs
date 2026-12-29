// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Explain** (spec 117 §13): what a visual shows, said in sentences, each with the rows it was worked out from.
//!
//! Everything is worked out here from the rows the visual was drawn from, so a sentence cannot say what the data does
//! not, and nobody else is told the data. Only a measure that adds up (`SUM`, `COUNT`) has totals and shares: an average
//! of averages is no average.

use cobolt_insight::calendar;
use cobolt_insight::fields::{FieldKind, Slot};
use cobolt_insight::model::{Aggregation, Visual, VisualKind};
use cobolt_insight::pivot::rows_of;
use cobolt_insight::player::Answered;
use serde_json::Value;

use super::{column, full, measured, number, text, Cx, Motion, Paint};

/// A sentence, and the rows of the answer it was worked out from.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Fact {
    pub text: String,
    pub rows: Vec<usize>,
}

/// What [`explain`] answers: the sentences, and the answer's rows as people read them, for the ones a sentence cites.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Explained {
    pub facts: Vec<Fact>,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

/// What `visual` shows of `answer`.
pub fn explain(visual: &Visual, fields: &[super::PageField], answer: &Answered) -> Result<Explained, String> {
    let visual = &*Slot::only_drawn(visual);
    let paint = Paint::for_scheme(visual.scheme);
    let cx = Cx { visual, fields, w: 0.0, h: 0.0, paint: &paint, motion: Motion::still() };
    if visual.kind == VisualKind::Narrative {
        return super::narrative::explained(&cx, answer);
    }
    let mut facts = Facts { a: answer, out: Vec::new(), sign: visual.measure.as_deref().map(|n| cx.sign(n)).unwrap_or_default() };
    match (visual.kind, &visual.dim) {
        (VisualKind::Scatter, _) => scatter(&cx, &mut facts)?,
        (VisualKind::Cloud, Some(dim)) if visual.split => of_text(&cx, dim, &mut facts)?,
        (_, None) | (VisualKind::Kpi | VisualKind::Gauge, _) => single(&cx, &mut facts)?,
        (_, Some(dim)) if visual.measure.is_some() => by_category(&cx, dim, &mut facts)?,
        _ => facts.all(format!("{} rows.", full(answer.rows.len() as f64))),
    }
    if answer.truncated {
        facts.all("The Backend left rows out: this is about the ones it sent.".into());
    }
    // The field each column adds up, when it is a measure slot's.
    let slots = [&visual.measure, &visual.measure2, &visual.measure3];
    let measures: Vec<Option<&str>> = (0..answer.columns.len()).map(|i| slots.into_iter().flatten().map(String::as_str).find(|n| measured(visual, answer, n) == Ok(i))).collect();
    let cell = |(v, m): (&Value, &Option<&str>)| m.map_or_else(|| text(v), |n| number(v).map_or_else(|| "—".into(), |v| full(v) + cx.sign(n)));
    Ok(Explained { facts: facts.out, columns: answer.columns.iter().zip(&measures).map(|(c, m)| m.map_or_else(|| cx.label(c), |n| cx.named(n))).collect(), rows: answer.rows.iter().map(|r| r.iter().zip(&measures).map(cell).collect()).collect() })
}

struct Facts<'a> {
    a: &'a Answered,
    out: Vec<Fact>,
    /// What follows the values told of ([`Cx::sign`]).
    sign: &'static str,
}

impl Facts<'_> {
    /// A value of the measure, as people read it.
    fn of(&self, v: f64) -> String {
        full(v) + self.sign
    }

    fn say(&mut self, text: String, rows: impl IntoIterator<Item = usize>) {
        let mut rows: Vec<usize> = rows.into_iter().collect();
        rows.sort_unstable();
        rows.dedup();
        self.out.push(Fact { text, rows });
    }

    fn all(&mut self, text: String) {
        self.say(text, 0..self.a.rows.len());
    }
}

/// A value with a name, and the rows that make it.
struct Item {
    name: String,
    value: f64,
    rows: Vec<usize>,
}

/// The measure `m` by what `name` reads in a row, in the rows' order, and the rows without a value.
fn items(a: &Answered, m: usize, name: impl Fn(&[Value]) -> String) -> (Vec<Item>, Vec<usize>) {
    let (mut out, mut blank): (Vec<Item>, Vec<usize>) = (Vec::new(), Vec::new());
    for (i, row) in a.rows.iter().enumerate() {
        let Some(value) = number(&row[m]) else {
            blank.push(i);
            continue;
        };
        let name = name(row);
        match out.iter_mut().find(|x| x.name == name) {
            Some(x) => {
                x.value += value;
                x.rows.push(i);
            }
            None => out.push(Item { name, value, rows: vec![i] }),
        }
    }
    (out, blank)
}

/// The measure of the slot `key` adds up. What is calculated from totals does not: two shares do, but the whole says it.
fn adds(cx: &Cx, key: &str, name: &str) -> bool {
    if Slot::from_key(key).is_some_and(|s| s.calculation(cx.visual).is_some()) {
        return false;
    }
    let own = || cx.fields.iter().find(|f| f.name.eq_ignore_ascii_case(name)).and_then(|f| if let FieldKind::Measure(agg) = f.kind { Some(agg) } else { None });
    matches!(cx.visual.agg.get(key).copied().or_else(own), Some(Aggregation::Sum | Aggregation::Count))
}

/// A part of a whole, as a percentage: `12.5%`.
pub(super) fn percent(part: f64) -> String {
    let p = (part.abs() * 1000.0).round() / 10.0;
    if p == 0.0 && part != 0.0 { "less than 0.1%".into() } else { format!("{}%", full(p)) }
}

/// Whether two values read the same.
fn same(a: f64, b: f64) -> bool {
    full(a) == full(b)
}

/// One number: a KPI, a gauge, a visual of a measure alone.
fn single(cx: &Cx, facts: &mut Facts) -> Result<(), String> {
    let v = cx.visual;
    let a = facts.a;
    let measure = v.measure.as_deref().ok_or("Choose the visual's Value.")?;
    // As it is drawn: the rows added up.
    let sum = |name: &str| measured(v, a, name).map(|i| a.rows.iter().filter_map(|r| number(&r[i])).reduce(|x, y| x + y));
    let name = cx.named(measure);
    let Some(value) = sum(measure)? else {
        facts.all(format!("{name} has no value."));
        return Ok(());
    };
    facts.all(format!("{name} is {}.", full(value)));
    if let Some(other) = v.measure2.as_deref() {
        let label = cx.named(other);
        if let Some(target) = sum(other)? {
            facts.all(against(&name, value, &label, target, cx.better(measure).is_up()));
        }
    }
    Ok(())
}

fn against(name: &str, value: f64, label: &str, target: f64, up: bool) -> String {
    if same(value, target) {
        return format!("It is the same as {label}.");
    }
    let side = if value > target { "above" } else { "below" };
    let far = if target == 0.0 { full((value - target).abs()) } else { percent((value - target) / target) };
    let lower = if up { "" } else { ", and lower is better here" };
    format!("{name} is {far} {side} {label} ({}){lower}.", full(target))
}

fn by_category(cx: &Cx, dim: &str, facts: &mut Facts) -> Result<(), String> {
    let v = cx.visual;
    let a = facts.a;
    let measure = v.measure.as_deref().unwrap_or_default();
    let (d, m) = (column(a, dim)?, measured(v, a, measure)?);
    let d2 = v.dim2.as_deref().map(|n| column(a, n).map(|i| (n, i))).transpose()?;
    let (name, adds) = (cx.named(measure), adds(cx, "measure", measure));
    // A pivot table's rows are under one another.
    let pivot = v.kind == VisualKind::Pivot;
    let within = rows_of(v).skip(1).filter(|_| pivot).map(|n| column(a, n)).collect::<Result<Vec<_>, _>>()?;
    let cell = |r: &[Value]| std::iter::once(d).chain(within.iter().copied()).chain(d2.map(|(_, i)| i)).map(|i| text(&r[i])).collect::<Vec<_>>().join(" · ");
    // What does not add up is compared cell by cell.
    let whole = d2.is_none() && within.is_empty() || adds;
    let (found, blank) = items(a, m, |r| if whole { text(&r[d]) } else { cell(r) });
    if found.is_empty() {
        facts.all(format!("{name} has no value here."));
        return Ok(());
    }
    let names: Vec<&str> = found.iter().map(|x| x.name.as_str()).collect();
    let calendar = if whole && found.len() > 2 { calendar::places(&names) } else { None };
    let total = found.iter().map(|x| x.value).sum::<f64>();
    // A share is of a whole: nothing below zero in it.
    let shares = adds && total > 0.0 && found.iter().all(|x| x.value >= 0.0);
    if adds && found.len() > 1 {
        facts.all(format!("{name} adds up to {} over the {} values of {} shown.", full(total), found.len(), cx.label(dim)));
    }
    match calendar {
        Some(places) => {
            let mut order: Vec<usize> = (0..found.len()).collect();
            order.sort_by_key(|i| places[*i]);
            over_time(&name, &order.iter().map(|i| &found[*i]).collect::<Vec<_>>(), facts);
            ends(&name, &found, None, facts);
        }
        None => {
            ends(&name, &found, shares.then_some(total), facts);
            if shares {
                few(&name, &found, total, facts);
            }
        }
    }
    if let Some((n2, i)) = d2.filter(|_| adds) {
        let (series, _) = items(a, m, |r| text(&r[i]));
        if series.len() > 1 {
            let top = highest(&series);
            let of = if shares { format!(", {} of the total", percent(series[top].value / total)) } else { String::new() };
            facts.say(format!("By {}, {} has the most: {}{of}.", cx.label(n2), series[top].name, full(series[top].value)), series[top].rows.iter().copied());
        }
        let (cells, _) = items(a, m, cell);
        let top = highest(&cells);
        facts.say(format!("The highest single value is {}: {}.", cells[top].name, full(cells[top].value)), cells[top].rows.iter().copied());
    }
    if let (Some(other), None, false) = (v.measure2.as_deref(), d2, pivot) {
        reference(cx, &name, other, d, &found, facts)?;
    }
    if !blank.is_empty() {
        let n = blank.len();
        facts.say(format!("{n} {} no value, and {} left out of this.", if n == 1 { "row has" } else { "rows have" }, if n == 1 { "is" } else { "are" }), blank);
    }
    Ok(())
}

/// The words of a text, as the word cloud counts them.
fn of_text(cx: &Cx, dim: &str, facts: &mut Facts) -> Result<(), String> {
    let (words, _) = super::cloud::words(cx, facts.a)?;
    let found: Vec<Item> = words.into_iter().map(|w| Item { name: w.name, value: w.value, rows: w.rows }).collect();
    let label = cx.label(dim);
    if found.is_empty() {
        facts.all(format!("{label} has no words here."));
        return Ok(());
    }
    facts.all(format!("{} different words of {label} are shown.", full(found.len() as f64)));
    ends(&cx.named(cx.visual.measure.as_deref().unwrap_or_default()), &found, None, facts);
    Ok(())
}

fn highest(items: &[Item]) -> usize {
    (0..items.len()).reduce(|best, i| if items[i].value > items[best].value { i } else { best }).unwrap_or(0)
}

/// The highest and the lowest. The ones that read the same share the place.
fn ends(name: &str, found: &[Item], total: Option<f64>, facts: &mut Facts) {
    if found.len() < 2 {
        facts.all(format!("{name} is {} for {}.", facts.of(found[0].value), found[0].name));
        return;
    }
    let max = found[highest(found)].value;
    let min = found.iter().map(|x| x.value).fold(f64::INFINITY, f64::min);
    if same(max, min) {
        facts.all(format!("{name} is the same for all of them: {}.", facts.of(max)));
        return;
    }
    for (value, word) in [(max, "highest"), (min, "lowest")] {
        let at: Vec<&Item> = found.iter().filter(|x| same(x.value, value)).collect();
        let who = match at[..] {
            [one] => one.name.clone(),
            [a, b] => format!("{} and {}", a.name, b.name),
            _ => format!("{} of them", at.len()),
        };
        let share = total.map(|t| format!(", {} of the total{}", percent(value / t), if at.len() > 1 { " each" } else { "" })).unwrap_or_default();
        let is = if at.len() > 1 { "share" } else { "has" };
        facts.say(format!("{who} {is} the {word} {name}: {}{share}.", facts.of(value)), at.iter().flat_map(|x| x.rows.iter().copied()));
    }
}

/// When a few make half of the whole.
fn few(name: &str, found: &[Item], total: f64, facts: &mut Facts) {
    let mut by_size: Vec<&Item> = found.iter().collect();
    by_size.sort_by(|a, b| b.value.total_cmp(&a.value));
    let mut sum = 0.0;
    let Some(k) = by_size.iter().position(|x| {
        sum += x.value;
        sum >= total / 2.0
    }) else {
        return;
    };
    if k >= 1 && (k + 1) * 3 <= found.len() {
        let top = &by_size[..=k];
        facts.say(format!("The {} highest of the {} make {} of all {name}.", k + 1, found.len(), percent(sum / total)), top.iter().flat_map(|x| x.rows.iter().copied()));
    }
}

/// From the first period to the last, and the largest step between two that follow each other.
fn over_time(name: &str, found: &[&Item], facts: &mut Facts) {
    let sign = facts.sign;
    let went = |from: f64, to: f64| {
        let by = to - from;
        // A percentage of what is zero or below says nothing, and one of a percentage is misread.
        let part = if !sign.is_empty() { " points".to_string() } else if from > 0.0 { format!(" ({})", percent(by / from)) } else { String::new() };
        format!("{} by {}{part}", if by > 0.0 { "rose" } else { "fell" }, full(by.abs()))
    };
    let both = |a: &Item, b: &Item| a.rows.iter().chain(&b.rows).copied().collect::<Vec<_>>();
    let (first, last) = (found[0], found[found.len() - 1]);
    let change = if same(first.value, last.value) { "ended where it started".to_string() } else { went(first.value, last.value) };
    facts.say(format!("From {} to {}, {name} {change}: {} to {}.", first.name, last.name, facts.of(first.value), facts.of(last.value)), both(first, last));
    let step = found.windows(2).reduce(|best, w| if (w[1].value - w[0].value).abs() > (best[1].value - best[0].value).abs() { w } else { best });
    if let Some([a, b]) = step.filter(|w| !same(w[0].value, w[1].value)) {
        facts.say(format!("The largest step was from {} to {}: it {}.", a.name, b.name, went(a.value, b.value)), both(a, b));
    }
}

/// Each category beside the Reference.
fn reference(cx: &Cx, name: &str, other: &str, d: usize, found: &[Item], facts: &mut Facts) -> Result<(), String> {
    let a = facts.a;
    let r = measured(cx.visual, a, other)?;
    let label = cx.named(other);
    // As it is drawn: the first value each category has.
    let of = |x: &Item| a.rows.iter().filter(|row| text(&row[d]) == x.name).find_map(|row| number(&row[r]));
    let pairs: Vec<(&Item, f64)> = found.iter().filter_map(|x| of(x).map(|t| (x, t))).collect();
    if pairs.is_empty() {
        return Ok(());
    }
    let above = pairs.iter().filter(|(x, t)| x.value > *t && !same(x.value, *t)).count();
    let below = pairs.iter().filter(|(x, t)| x.value < *t && !same(x.value, *t)).count();
    let rows = |x: &Item| x.rows.clone();
    facts.say(format!("Of the {} with a {label}, {above} {} above it and {below} below.", pairs.len(), if above == 1 { "is" } else { "are" }), pairs.iter().flat_map(|(x, _)| rows(x)));
    let widest = pairs.iter().reduce(|best, p| if (p.0.value - p.1).abs() > (best.0.value - best.1).abs() { p } else { best });
    if let Some((x, t)) = widest.filter(|(x, t)| pairs.len() > 1 && !same(x.value, *t)) {
        let side = if x.value > *t { "above" } else { "below" };
        facts.say(format!("The widest gap is {}: {name} is {}, {} {side} its {label}.", x.name, facts.of(x.value), full((x.value - t).abs())), rows(x));
    }
    Ok(())
}

/// Two measures of each point: whether they go together, and the farthest points.
fn scatter(cx: &Cx, facts: &mut Facts) -> Result<(), String> {
    let v = cx.visual;
    let a = facts.a;
    let d = column(a, v.dim.as_deref().ok_or("Choose the visual's Axis.")?)?;
    let (x, y) = (v.measure.as_deref().ok_or("Choose the visual's Value across.")?, v.measure2.as_deref().ok_or("Choose the visual's Value up.")?);
    let (mx, my) = (measured(v, a, x)?, measured(v, a, y)?);
    let (nx, ny) = (cx.named(x), cx.named(y));
    let points: Vec<(usize, f64, f64)> = a.rows.iter().enumerate().filter_map(|(i, r)| Some((i, number(&r[mx])?, number(&r[my])?))).collect();
    let used = || points.iter().map(|p| p.0).collect::<Vec<_>>();
    if points.is_empty() {
        facts.all(format!("No point has both {nx} and {ny}."));
        return Ok(());
    }
    // Fewer points than these go together by chance.
    match correlation(&points).filter(|_| points.len() >= 8) {
        Some(r) => {
            let said = match (r.abs(), r > 0.0) {
                (s, true) if s >= 0.7 => format!("Where {nx} is higher, {ny} is nearly always higher too"),
                (s, false) if s >= 0.7 => format!("Where {nx} is higher, {ny} is nearly always lower"),
                (s, true) if s >= 0.4 => format!("Where {nx} is higher, {ny} tends to be higher too"),
                (s, false) if s >= 0.4 => format!("Where {nx} is higher, {ny} tends to be lower"),
                _ => format!("{nx} and {ny} do not go up or down together"),
            };
            facts.say(format!("{said} (correlation {}, {} points). It does not say that one causes the other.", full(r), points.len()), used());
        }
        None => facts.say(format!("{} {}: too few to say whether {nx} and {ny} go together.", points.len(), if points.len() == 1 { "point" } else { "points" }), used()),
    }
    for (name, of) in [(&nx, (|p| p.1) as fn(&(usize, f64, f64)) -> f64), (&ny, |p| p.2)] {
        if let Some(top) = points.iter().reduce(|best, p| if of(p) > of(best) { p } else { best }).filter(|_| points.len() > 1) {
            facts.say(format!("{} has the highest {name}: {}.", text(&a.rows[top.0][d]), full(of(top))), [top.0]);
        }
    }
    Ok(())
}

/// Pearson's, or none when one of the two never changes.
fn correlation(points: &[(usize, f64, f64)]) -> Option<f64> {
    let n = points.len() as f64;
    let (ax, ay) = (points.iter().map(|p| p.1).sum::<f64>() / n, points.iter().map(|p| p.2).sum::<f64>() / n);
    let (mut xy, mut xx, mut yy) = (0.0, 0.0, 0.0);
    for (_, x, y) in points {
        xy += (x - ax) * (y - ay);
        xx += (x - ax).powi(2);
        yy += (y - ay).powi(2);
    }
    let r = xy / (xx * yy).sqrt();
    r.is_finite().then_some(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn said(visual: Value, columns: &[&str], rows: Value) -> Vec<(String, Vec<usize>)> {
        let mut whole = json!({ "id": "v", "type": "column", "title": "V", "query": "q", "layout": { "desktop": { "x": 0, "y": 0, "w": 4, "h": 4 } } });
        whole.as_object_mut().unwrap().extend(visual.as_object().unwrap().clone());
        let visual: Visual = serde_json::from_value(whole).unwrap();
        let field = |name: &str, label: &str, kind: Value| json!({ "name": name, "label": label, "kind": kind, "ty": if kind == "dimension" { "text" } else { "decimal" } });
        let fields: Vec<super::super::PageField> = serde_json::from_value(json!([
            field("region", "Region", json!("dimension")),
            field("month", "Month", json!("dimension")),
            field("channel", "Channel", json!("dimension")),
            field("revenue", "Revenue", json!({ "measure": "sum" })),
            field("target", "Target", json!({ "measure": "sum" })),
            field("price", "Price", json!({ "measure": "avg" })),
        ]))
        .unwrap();
        let answer = Answered { status: "00".into(), columns: columns.iter().map(|c| c.to_string()).collect(), rows: serde_json::from_value(rows).unwrap(), ..Default::default() };
        let out = explain(&visual, &fields, &answer).unwrap();
        assert_eq!(out.rows.len(), answer.rows.len());
        out.facts.into_iter().map(|f| (f.text, f.rows)).collect()
    }

    fn is(got: &[(String, Vec<usize>)], want: &[(&str, &[usize])]) {
        assert_eq!(got, want.iter().map(|(t, r)| (t.to_string(), r.to_vec())).collect::<Vec<_>>().as_slice());
    }

    /// A share and a difference in percent are told and drawn with their sign, and nothing is said of their sum.
    #[test]
    fn a_calculated_percentage_has_its_sign_wherever_it_is_written() {
        let got = said(json!({ "dim": "region", "measure": "revenue", "calc": { "measure": "share" } }), &["region", "revenue"], json!([["North", 60], ["South", 30], ["East", 10]]));
        is(&got, &[("North has the highest Revenue (% of total): 60%.", &[0]), ("East has the lowest Revenue (% of total): 10%.", &[2])]);
        let got = said(json!({ "type": "line", "dim": "month", "measure": "revenue", "calc": { "measure": "growth" } }), &["month", "revenue"], json!([["Jan", null], ["Feb", 5], ["Mar", 12.5], ["Apr", 2]]));
        assert_eq!(got[0].0, "From Feb to Apr, % change in Revenue fell by 3 points: 5% to 2%.");

        for kind in ["column", "bar", "line", "area", "table", "heatmap", "bar3d", "treemap"] {
            let two = matches!(kind, "heatmap" | "bar3d");
            let mut v = json!({ "id": "v", "type": kind, "title": "V", "query": "q", "dim": "region", "measure": "revenue", "calc": { "measure": "share" }, "layout": {} });
            let (mut columns, mut rows) = (vec!["region".to_string(), "revenue".into()], json!([["North", 62.5], ["South", 37.5]]));
            if two {
                v["dim2"] = json!("channel");
                (columns, rows) = (vec!["region".into(), "channel".into(), "revenue".into()], json!([["North", "Web", 62.5], ["South", "Web", 37.5]]));
            }
            let visual: Visual = serde_json::from_value(v).unwrap();
            let answer = Answered { status: "00".into(), columns, rows: serde_json::from_value(rows).unwrap(), ..Default::default() };
            let drawn = super::super::draw(&visual, &[], &answer, 500.0, 300.0, &Paint::for_scheme(cobolt_insight::model::insight::Scheme::default()), &Motion::still()).unwrap().markup;
            assert!(drawn.contains("62.5%"), "{kind}: {drawn}");
            assert!(!drawn.contains("62.5<"), "{kind}: {drawn}");
        }
    }

    #[test]
    fn a_measure_that_adds_up_has_a_total_and_shares() {
        let got = said(json!({ "dim": "region", "measure": "revenue" }), &["region", "revenue"], json!([["North", 600], ["South", "300"], ["East", 100], ["West", null]]));
        is(&got, &[
            ("Revenue adds up to 1,000 over the 3 values of Region shown.", &[0, 1, 2, 3]),
            ("North has the highest Revenue: 600, 60% of the total.", &[0]),
            ("East has the lowest Revenue: 100, 10% of the total.", &[2]),
            ("1 row has no value, and is left out of this.", &[3]),
        ]);
    }

    #[test]
    fn an_average_has_neither() {
        let got = said(json!({ "dim": "region", "dim2": "channel", "measure": "price" }), &["region", "channel", "price"], json!([["North", "Web", 6], ["North", "Store", 9], ["East", "Web", 9]]));
        is(&got, &[("North · Store and East · Web share the highest Price: 9.", &[1, 2]), ("North · Web has the lowest Price: 6.", &[0])]);
        // A sum the visual shows as an average is one too.
        let got = said(json!({ "dim": "region", "measure": "revenue", "agg": { "measure": "avg" } }), &["region", "revenue"], json!([["North", 6], ["East", 9]]));
        assert!(got.iter().all(|(t, _)| !t.contains("total") && !t.contains("adds up")) && got[0].0.starts_with("East has the highest Average of Revenue"), "{got:?}");
    }

    /// The rows of a pivot table's levels add up to those above them only when the measure does.
    #[test]
    fn a_pivot_table_is_told_by_its_top_rows_or_cell_by_cell() {
        let rows = json!([["North", "Oslo", 6, 1], ["North", "Bergen", 4, 1], ["East", "Kyiv", 9, 1]]);
        let pivot = |agg: Value| json!({ "type": "pivot", "dim": "region", "drill": ["city"], "measure": "revenue", "measure2": "price", "agg": agg });
        let got = said(pivot(json!({})), &["region", "city", "revenue", "price"], rows.clone());
        assert_eq!(got[0].0, "Revenue adds up to 19 over the 2 values of Region shown.");
        assert_eq!(got[1], ("North has the highest Revenue: 10, 52.6% of the total.".to_string(), vec![0, 1]));
        assert!(got.iter().all(|(t, _)| !t.contains("Price")), "a second value is no reference: {got:?}");
        let got = said(pivot(json!({ "measure": "avg" })), &["region", "city", "revenue", "price"], rows);
        is(&got, &[("East · Kyiv has the highest Average of Revenue: 9.", &[2]), ("North · Bergen has the lowest Average of Revenue: 4.", &[1])]);
    }

    #[test]
    fn months_are_read_in_their_order() {
        let got = said(json!({ "type": "line", "dim": "month", "measure": "revenue" }), &["month", "revenue"], json!([["Mar", 90], ["Jan", 100], ["Feb", 60]]));
        is(&got, &[
            ("Revenue adds up to 250 over the 3 values of Month shown.", &[0, 1, 2]),
            ("From Jan to Mar, Revenue fell by 10 (10%): 100 to 90.", &[0, 1]),
            ("The largest step was from Jan to Feb: it fell by 40 (40%).", &[1, 2]),
            ("Jan has the highest Revenue: 100.", &[1]),
            ("Feb has the lowest Revenue: 60.", &[2]),
        ]);
    }

    #[test]
    fn series_a_few_that_make_half_and_a_reference() {
        let got = said(json!({ "dim": "region", "dim2": "channel", "measure": "revenue" }), &["region", "channel", "revenue"], json!([["North", "Web", 10], ["North", "Store", 40], ["East", "Web", 50]]));
        assert!(got.contains(&("North and East share the highest Revenue: 50, 50% of the total each.".into(), vec![0, 1, 2])) || got.contains(&("Revenue is the same for all of them: 50.".into(), vec![0, 1, 2])), "{got:?}");
        assert!(got.contains(&("By Channel, Web has the most: 60, 60% of the total.".into(), vec![0, 2])), "{got:?}");
        assert!(got.contains(&("The highest single value is East · Web: 50.".into(), vec![2])), "{got:?}");

        let rows: Vec<Value> = [30, 25, 9, 9, 9, 9, 9].iter().enumerate().map(|(i, n)| json!([format!("R{i}"), n, 20])).collect();
        let got = said(json!({ "dim": "region", "measure": "revenue", "measure2": "target" }), &["region", "revenue", "target"], json!(rows));
        assert!(got.contains(&("The 2 highest of the 7 make 55% of all Revenue.".into(), vec![0, 1])), "{got:?}");
        assert!(got.contains(&("5 of them share the lowest Revenue: 9, 9% of the total each.".into(), vec![2, 3, 4, 5, 6])), "{got:?}");
        assert!(got.contains(&("Of the 7 with a Target, 2 are above it and 5 below.".into(), (0..7).collect())), "{got:?}");
        assert!(got.contains(&("The widest gap is R2: Revenue is 9, 11 below its Target.".into(), vec![2])), "{got:?}");
    }

    #[test]
    fn a_single_number_and_a_loss() {
        let got = said(json!({ "type": "kpi", "measure": "revenue", "measure2": "target" }), &["revenue", "target"], json!([[90, 120]]));
        is(&got, &[("Revenue is 90.", &[0]), ("Revenue is 25% below Target (120).", &[0])]);
        // Nothing is a share of a whole with a loss in it.
        let got = said(json!({ "dim": "region", "measure": "revenue" }), &["region", "revenue"], json!([["North", 600], ["South", -300]]));
        assert!(got.iter().all(|(t, _)| !t.contains('%')), "{got:?}");
    }

    #[test]
    fn two_measures_go_together_or_do_not() {
        let scatter = json!({ "type": "scatter", "dim": "region", "measure": "revenue", "measure2": "target" });
        let rows = |f: fn(i32) -> i32, n: i32| json!((0..n).map(|i| json!([format!("R{i}"), i, f(i)])).collect::<Vec<_>>());
        let got = said(scatter.clone(), &["region", "revenue", "target"], rows(|i| 20 - 2 * i, 9));
        assert_eq!(got[0].0, "Where Revenue is higher, Target is nearly always lower (correlation -1, 9 points). It does not say that one causes the other.");
        assert_eq!((got[1].0.as_str(), got[2].0.as_str()), ("R8 has the highest Revenue: 8.", "R0 has the highest Target: 20."));
        assert!(said(scatter.clone(), &["region", "revenue", "target"], rows(|i| i, 5))[0].0.contains("too few"), "five points");
        assert!(said(scatter, &["region", "revenue", "target"], rows(|_| 3, 9))[0].0.contains("too few"), "one of them never changes");
    }
}
