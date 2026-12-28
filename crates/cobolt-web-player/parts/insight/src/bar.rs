// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The insight's own filters, as controls the reader sets (spec 124 T7, R12, R16): in a bar above the page, or in a panel
//! at its left that folds to a strip (`FiltersAt`).
//!
//! A filter is a slicer of the session ([`crate::cross`]) that the insight's author chose: it starts with its default,
//! it is on every page, and it stays set when the reader changes page. Its control is one of:
//! - a **list of values**, opened to tick some. The values are asked of the Backend when the list is opened
//!   ([`offer`]), through each query that has the field and under the reader's policies, and kept once answered
//!   ([`offered`]). The page never lists them from the rows it has drawn;
//! - a **range** of numbers or a **period** of days, with two ends, either of which may be left open. A range has a track
//!   with a knob for each end once the Backend has said the lowest and the highest number. A period has a list of those the
//!   calendar gives ([`Span`]), worked out from the reader's clock.
//!
//! The part writes the markup; the host puts it in the page and turns its events into `slice` and `clear`:
//!
//! | In the markup | The host does |
//! |---|---|
//! | `[data-filter][data-field][data-kind]` | the box of one filter |
//! | `details > summary` clicked while closed | sends the frames of `offer {filter}`, then `offered {filter, answers}` |
//! | `input[type=checkbox]` changed | `slice {field, values}` with every ticked value |
//! | `button[data-only]` clicked | `slice {field, values}` with that value alone |
//! | `small[data-n]` | how many rows have the value under the reader's other filters, to write as the reader does |
//! | `again` of [`shown_as`] lists an open filter | sends the frame of `offer {filter, counts: true}`, then `offered {…, counts: true}` |
//! | `input[data-end]` changed | `slice {field, from, to}` |
//! | `select[data-during]` changed | puts the chosen option's `data-from` and `data-to` in the `data-end` boxes, and slices |
//! | `input[data-knob]` moved | shows where it is in its `data-end` box, and slices once it is let go |
//! | `button[data-clear]` clicked | `clear {what: field}` |
//! | `input[data-find]` typed in | hides the values that do not have the text |
//! | `button[data-go]` of the rail clicked | opens the panel on that filter |
//! | `[data-at]` | the same control's name in the next markup, to give the keyboard back to it |

use std::collections::BTreeMap;

use cobolt_insight::cross::{Slicer, SlicerValues};
use cobolt_insight::exec::Bars;
use cobolt_insight::model::insight::{FiltersAt, Span};
use cobolt_insight::model::{ColumnType, FilterKind, InsightFilter, Page};
use cobolt_insight::player::{call_frame, Answered, PlayerDoc};
use cobolt_insight::sql::Literal;
use serde::Serialize;
use serde_json::{json, Value};

use crate::cross::{shown, Session};
use crate::escape;

/// The bar's words. A host in another language sends its own; what it leaves out is in English.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Words {
    /// A filter that keeps every row.
    pub all: String,
    pub from: String,
    pub to: String,
    /// `Clear {}`: `{}` is the filter's label.
    pub clear: String,
    /// The list is being asked.
    pub asking: String,
    /// The list came back empty.
    pub no_values: String,
    /// The list was cut at the Backend's limit.
    pub more: String,
    /// No visual of the page has the field.
    pub nowhere: String,
    /// The panel's title.
    pub title: String,
    /// Its button, open and folded.
    pub fold: String,
    pub unfold: String,
    pub clear_all: String,
    /// `{} chosen`: how many values a list keeps, when they are too many to say.
    pub chosen: String,
    /// The box that finds a value in a long list, and what it says when none is like it.
    pub find: String,
    pub none_like: String,
    /// The button that keeps one value of a list, and what it is for a value `{}`.
    pub only: String,
    pub only_this: String,
    /// The days the reader wrote, which are no period of the calendar's list.
    pub dates: String,
    /// The periods of the calendar, by the name the file has ([`Span::name`]).
    pub during: BTreeMap<String, String>,
}

impl Words {
    fn span(&self, s: Span) -> &str {
        self.during.get(s.name()).map_or_else(|| english(s), String::as_str)
    }
}

fn english(s: Span) -> &'static str {
    match s {
        Span::Today => "Today",
        Span::Yesterday => "Yesterday",
        Span::Last7Days => "Last 7 days",
        Span::Last30Days => "Last 30 days",
        Span::Last90Days => "Last 90 days",
        Span::CurrentMonth => "This month",
        Span::LastMonth => "Last month",
        Span::CurrentQuarter => "This quarter",
        Span::LastQuarter => "Last quarter",
        Span::CurrentYear => "This year",
        Span::LastYear => "Last year",
    }
}

impl Default for Words {
    fn default() -> Self {
        Words {
            all: "All".into(),
            from: "From".into(),
            to: "To".into(),
            clear: "Clear {}".into(),
            asking: "Reading the values…".into(),
            no_values: "No values.".into(),
            more: "The list is longer than what is shown.".into(),
            nowhere: "No visual on this page has this field.".into(),
            title: "Filters".into(),
            fold: "Hide the filters".into(),
            unfold: "Show the filters".into(),
            clear_all: "Clear all".into(),
            chosen: "{} chosen".into(),
            find: "Find a value".into(),
            none_like: "No value like that.".into(),
            only: "Only".into(),
            only_this: "Only {}".into(),
            dates: "Other dates".into(),
            during: BTreeMap::new(),
        }
    }
}

/// The values a filter's queries answered.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Offered {
    /// Each value once; for a range, the lowest and the highest.
    pub values: Vec<String>,
    /// Some rows were left out.
    pub cut: bool,
    /// Why a query answered none, as the Backend said it.
    pub problem: Option<String>,
    /// How many rows have each value with no other filter, when the Backend counts them.
    #[serde(skip)]
    rows: Option<Counts>,
    /// How many have it, or are in each bar of a range (`0`, `1`, …), under the other filters `.0`; `None` where the
    /// Backend did not say.
    #[serde(skip)]
    under: Option<(Others, Option<Counts>)>,
}

/// Rows by value.
type Counts = BTreeMap<String, u64>;
/// The other filters a list was counted under.
pub type Others = Vec<SlicerValues>;

/// The reader's filters beside `filter`, as they are asked with.
fn others(session: &Session, filter: &InsightFilter) -> Vec<Slicer> {
    session.slicers.iter().filter(|s| s.field != filter.field).cloned().collect()
}

impl Offered {
    /// The rows of each value of a list under `others`: the last ones counted while the Backend is asked again, and none
    /// when it does not count.
    fn counts(&self, others: &[SlicerValues]) -> Option<&Counts> {
        match &self.under {
            Some((_, kept)) if !others.is_empty() => kept.as_ref(),
            _ => self.rows.as_ref(),
        }
    }
}

/// How many bars a range has over its track.
const BARS: u8 = 24;

/// The lists whose rows are to be counted again, and the ranges whose bars are: the reader changed another filter since,
/// or the bars were never asked.
pub fn stale(doc: &PlayerDoc, session: &Session, offers: &BTreeMap<String, Offered>) -> Vec<String> {
    let changed = |f: &&InsightFilter| {
        let now = as_asked(&others(session, f));
        let Some(o) = offers.get(&f.id).filter(|_| doc.queries_with(f).len() == 1) else { return false };
        let counts = match f.kind {
            FilterKind::Values => o.rows.is_some() && !now.is_empty(),
            FilterKind::Range => track(doc, f, o).is_some(),
            FilterKind::Period => false,
        };
        counts && o.under.as_ref().is_none_or(|(then, _)| *then != now)
    };
    doc.insight.filters.iter().filter(changed).map(|f| f.id.clone()).collect()
}

/// The track of the range `f`, once its ends are known.
fn track(doc: &PlayerDoc, f: &InsightFilter, o: &Offered) -> Option<Track> {
    (f.kind == FilterKind::Range).then(|| Track::of(o, whole(doc, f))).flatten()
}

fn whole(doc: &PlayerDoc, f: &InsightFilter) -> bool {
    doc.field_named(&f.field).is_some_and(|x| x.ty == ColumnType::Integer)
}

fn as_asked(slicers: &[Slicer]) -> Others {
    slicers.iter().map(SlicerValues::of).collect()
}

/// The frames that ask what `filter` offers, one for each query with its field; then the one that asks the rows of each
/// value under the reader's other filters, when there are any ([`PlayerDoc::counts_record`]). With `counts`, that one alone,
/// or the one that asks the bars of a range. Also the filters it is asked under.
pub fn offer(doc: &PlayerDoc, session: &Session, offers: &BTreeMap<String, Offered>, filter: &str, version: &str, counts: bool) -> Result<(Vec<String>, Others), String> {
    let f = named(doc, filter)?;
    let others = others(session, f);
    let mut asks = if counts { Vec::new() } else { doc.values_records(f, version) };
    let bars = offers.get(filter).filter(|_| counts).and_then(|o| track(doc, f, o)).map(|t| t.bars(whole(doc, f)));
    asks.extend(doc.counts_record(f, &others, bars, version));
    Ok((asks.iter().map(call_frame).collect(), as_asked(&others)))
}

/// The rows of each value in an answer of the Backend; `None` from one that refused or does not count.
fn rows_of(a: &Answered) -> Option<Counts> {
    if a.status == "90" || (a.columns.len() < 2 && !a.rows.is_empty()) {
        return None;
    }
    let number = |v: &Value| v.as_u64().or_else(|| v.as_f64().map(|n| n as u64)).or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()));
    Some(a.rows.iter().filter_map(|r| Some((text(r.first()?)?, number(r.get(1)?)?))).collect())
}

/// Keep in `kept` the answer to a list's count alone, asked under `others`.
pub fn recounted(kept: &mut Offered, others: Others, answers: &[Answered]) {
    kept.under = Some((others, answers.first().and_then(rows_of)));
}

/// A value of an answer as the list has it; `None` for an empty one.
fn text(value: &Value) -> Option<String> {
    let text = match value {
        Value::String(s) => s.trim().to_string(),
        Value::Null => return None,
        other => other.to_string(),
    };
    (!text.is_empty()).then_some(text)
}

/// What `filter` offers, from the answers to [`offer`]'s frames, asked under `others`: each value once, numbers by value
/// and the rest by text.
pub fn offered(doc: &PlayerDoc, filter: &str, others: Others, answers: &[Answered]) -> Result<Offered, String> {
    let filter = named(doc, filter)?;
    let queries = doc.queries_with(filter).len();
    let (answers, counted) = answers.split_at(answers.len().min(queries));
    let numeric = doc.field_named(&filter.field).is_some_and(|f| matches!(f.ty, ColumnType::Integer | ColumnType::Decimal));
    let mut out = Offered::default();
    for a in answers {
        if a.status == "90" {
            out.problem.get_or_insert_with(|| a.message.clone());
            continue;
        }
        out.cut |= a.truncated || a.status == "10";
        let columns = if filter.kind == FilterKind::Range { 2 } else { 1 };
        for text in a.rows.iter().flat_map(|row| row.iter().take(columns)).filter_map(text) {
            if !out.values.contains(&text) {
                out.values.push(text);
            }
        }
    }
    sort(&mut out.values, numeric);
    if filter.kind == FilterKind::Range && out.values.len() > 2 {
        out.values.drain(1..out.values.len() - 1);
    }
    // A list cut short still says what it counted of each value in it.
    if let (FilterKind::Values, [whole]) = (filter.kind, answers) {
        out.rows = rows_of(whole);
        if !counted.is_empty() {
            recounted(&mut out, others, counted);
        }
    }
    Ok(out)
}

fn sort(values: &mut [String], numeric: bool) {
    let number = |s: &str| s.parse::<f64>().ok().filter(|_| numeric);
    values.sort_by(|a, b| match (number(a), number(b)) {
        (Some(x), Some(y)) => x.total_cmp(&y),
        _ => a.cmp(b),
    });
}

fn named<'a>(doc: &'a PlayerDoc, id: &str) -> Result<&'a InsightFilter, String> {
    doc.insight.filters.iter().find(|f| f.id == id).ok_or_else(|| format!("The insight has no filter {id}."))
}

/// The bar of `page`: every filter of the insight, in its order; empty for an insight without one.
pub fn markup(doc: &PlayerDoc, session: &Session, page: &Page, offers: &BTreeMap<String, Offered>, w: &Words) -> String {
    doc.insight.filters.iter().map(|f| control(doc, session, page, offers.get(&f.id), f, false, w)).collect()
}

/// A list longer than this has a box to find a value in.
const FIND_OVER: usize = 8;

/// What the page shows its filters with ([`FiltersAt`]): `{"at", "set", "html", "rail", "words"}`. `html` is the bar's
/// controls, or the panel's, where each filter is a section that opens under its name. The panel has `rail` too: what is
/// left of it when it is folded, a button for each filter, lit while it keeps some rows out. `set` counts those.
pub fn shown_as(doc: &PlayerDoc, session: &Session, page: &Page, offers: &BTreeMap<String, Offered>, w: &Words) -> Value {
    let at = doc.insight.filters_at.unwrap_or_default();
    let set = doc.insight.filters.iter().filter(|f| slicer(session, f).is_some()).count();
    let again = stale(doc, session, offers);
    if at == FiltersAt::Bar {
        return json!({ "at": at.name(), "set": set, "again": again, "html": markup(doc, session, page, offers, w) });
    }
    let html: String = doc.insight.filters.iter().map(|f| control(doc, session, page, offers.get(&f.id), f, true, w)).collect();
    let rail: String = doc
        .insight
        .filters
        .iter()
        .map(|f| {
            let set = slicer(session, f);
            let says = format!("{}: {}", f.label, now(session, f, set, w));
            let face = match f.kind {
                FilterKind::Values => format!("<b>{}</b>", escape(&f.label.chars().take(2).collect::<String>())),
                FilterKind::Range => icon("<path d=\"M4 8h9M19 8h1M4 16h1M11 16h9\"/><circle cx=\"16\" cy=\"8\" r=\"2.6\"/><circle cx=\"8\" cy=\"16\" r=\"2.6\"/>"),
                FilterKind::Period => icon("<rect x=\"4\" y=\"5\" width=\"16\" height=\"15\" rx=\"2\"/><path d=\"M4 10h16M8 3v4M16 3v4\"/>"),
            };
            format!(
                "<button type=\"button\" class=\"pr-insight-rail-filter{}\" data-go=\"{}\" title=\"{2}\" aria-label=\"{2}\">{face}</button>",
                if set.is_some() { " pr-insight-set" } else { "" },
                escape(&f.id),
                escape(&says)
            )
        })
        .collect();
    json!({ "at": at.name(), "set": set, "again": again, "html": html, "rail": rail,
        "words": { "title": w.title, "fold": w.fold, "unfold": w.unfold, "clearAll": w.clear_all, "noneLike": w.none_like } })
}

fn icon(paths: &str) -> String {
    format!("<svg viewBox=\"0 0 24 24\" aria-hidden=\"true\">{paths}</svg>")
}

fn slicer<'a>(session: &'a Session, f: &InsightFilter) -> Option<&'a Slicer> {
    session.slicers.iter().find(|s| s.field == f.field)
}

/// The period of the calendar that `f` keeps, when its ends are those of one.
fn during(session: &Session, f: &InsightFilter, set: Option<&Slicer>) -> Option<Span> {
    let s = set.filter(|_| f.kind == FilterKind::Period)?;
    Span::of(shown(s.from.as_ref()?).get(..10)?, shown(s.to.as_ref()?).get(..10)?, &session.now)
}

/// What a filter keeps, in a few words: `All`, its values, how many when they are more than two, its period, or its ends.
fn now(session: &Session, f: &InsightFilter, set: Option<&Slicer>, w: &Words) -> String {
    let Some(s) = set else { return w.all.clone() };
    if let Some(span) = during(session, f, set) {
        return w.span(span).to_string();
    }
    match (&s.from, &s.to) {
        (Some(a), Some(b)) => format!("{} – {}", shown(a), shown(b)),
        (Some(a), None) => format!("≥ {}", shown(a)),
        (None, Some(b)) => format!("≤ {}", shown(b)),
        (None, None) if s.values.len() > 2 => w.chosen.replace("{}", &s.values.len().to_string()),
        (None, None) => s.values.iter().map(shown).collect::<Vec<_>>().join(", "),
    }
}

fn control(doc: &PlayerDoc, session: &Session, page: &Page, offers: Option<&Offered>, f: &InsightFilter, panel: bool, w: &Words) -> String {
    let set = slicer(session, f);
    let kind = f.kind.name();
    let (id, label) = (escape(&f.id), escape(&f.label));
    let nowhere = !crate::cross::queries(page).any(|q| doc.fields.get(q).is_some_and(|x| x.iter().any(|x| x.name == f.field)));
    let mut out = format!(
        "<div class=\"pr-insight-filter{}{}\" data-filter=\"{id}\" data-field=\"{}\" data-kind=\"{kind}\"{}>",
        if set.is_some() { " pr-insight-set" } else { "" },
        if nowhere { " pr-insight-nowhere" } else { "" },
        escape(&f.field),
        if nowhere { format!(" title=\"{}\"", escape(&w.nowhere)) } else { String::new() }
    );
    // A list opens in either place; in the panel a range and a period do too, so every filter there looks alike.
    let opens = panel || f.kind == FilterKind::Values;
    if opens {
        let ticked = || set.map(|s| s.values.iter().map(shown).collect::<Vec<_>>().join(", ")).unwrap_or_else(|| w.all.clone());
        let says = if panel { now(session, f, set, w) } else { ticked() };
        let all = match (panel, f.kind) {
            (true, FilterKind::Values) => ticked(),
            // The name on the panel, the days where the pointer is.
            (true, FilterKind::Period) => set.and_then(|s| Some(format!("{} – {}", shown(s.from.as_ref()?), shown(s.to.as_ref()?)))).unwrap_or_else(|| says.clone()),
            _ => says.clone(),
        };
        out.push_str(&format!(
            "<details><summary data-at=\"{id}\"><b>{label}</b> <span title=\"{}\">{}</span></summary><div class=\"pr-insight-offer\" role=\"group\" aria-label=\"{label}\">",
            escape(&all),
            escape(&says)
        ));
    } else {
        out.push_str(&format!("<b>{label}</b>"));
    }
    if f.kind == FilterKind::Values {
        let rows = offers.and_then(|o| o.counts(&as_asked(&others(session, f))));
        list(&mut out, &id, &label, set, offers, rows, panel, w);
    } else {
        let track = offers.and_then(|o| track(doc, f, o));
        if let (true, Some(t), Some(rows)) = (panel, &track, offers.and_then(|o| o.under.as_ref()?.1.as_ref())) {
            out.push_str(&t.drawn(rows, whole(doc, f)));
        }
        if f.kind == FilterKind::Period {
            periods(&mut out, &id, &label, during(session, f, set), set.is_some(), &session.now, w);
        }
        ends(&mut out, &id, &label, f.kind, set, track.as_ref(), w);
    }
    if opens {
        out.push_str("</div></details>");
    }
    if set.is_some() {
        out.push_str(&format!("<button type=\"button\" data-clear=\"{}\" aria-label=\"{1}\" title=\"{1}\">×</button>", escape(&f.field), escape(&w.clear.replace("{}", &f.label))));
    }
    out.push_str("</div>");
    out
}

/// The values to tick, each with its `rows` where they were counted, and a button that keeps it alone. `id` and `label`
/// are escaped.
#[allow(clippy::too_many_arguments)]
fn list(out: &mut String, id: &str, label: &str, set: Option<&Slicer>, offers: Option<&Offered>, rows: Option<&Counts>, panel: bool, w: &Words) {
    let ticked: Vec<String> = set.map(|s| s.values.iter().map(shown).collect()).unwrap_or_default();
    // What is ticked stays in the list whatever the Backend offers, so it can be unticked.
    let mut values = offers.map(|o| o.values.clone()).unwrap_or_default();
    let missing: Vec<String> = ticked.iter().filter(|t| !values.contains(t)).cloned().collect();
    values.splice(0..0, missing);
    if panel && values.len() > FIND_OVER {
        out.push_str(&format!("<input type=\"search\" data-find data-at=\"{id}?\" placeholder=\"{0}\" aria-label=\"{label}: {0}\">", escape(&w.find)));
    }
    for v in &values {
        let text = escape(v);
        // A value the count does not have has no row under the other filters.
        let n = rows.map(|r| r.get(v).copied().unwrap_or(0));
        out.push_str(&format!(
            "<label{}><input type=\"checkbox\" aria-label=\"{text}{}\" value=\"{text}\" data-at=\"{id}={text}\"{}>{text}<button type=\"button\" data-only=\"{text}\" data-at=\"{id}!{text}\" aria-label=\"{}\">{}</button>{}</label>",
            if n == Some(0) { " class=\"pr-none\"" } else { "" },
            n.map(|n| format!(" ({n})")).unwrap_or_default(),
            if ticked.contains(v) { " checked" } else { "" },
            escape(&w.only_this.replacen("{}", v, 1)),
            escape(&w.only),
            n.map(|n| format!("<small data-n>{n}</small>")).unwrap_or_default()
        ));
    }
    let say = match offers {
        None => Some(&w.asking),
        Some(Offered { problem: Some(p), .. }) => Some(p),
        Some(o) if o.cut => Some(&w.more),
        Some(_) if values.is_empty() => Some(&w.no_values),
        Some(_) => None,
    };
    if let Some(s) = say {
        out.push_str(&format!("<p>{}</p>", escape(s)));
    }
}

/// Where a range's knobs go: round numbers around its lowest and its highest, a hundred or fewer steps apart.
struct Track {
    from: f64,
    to: f64,
    step: f64,
    decimals: usize,
    /// What the Backend said.
    lowest: String,
    highest: String,
}

impl Track {
    /// None when there is nothing to choose between: no numbers, or one.
    fn of(o: &Offered, whole: bool) -> Option<Track> {
        let [lowest, highest] = o.values.as_slice() else { return None };
        let number = |s: &str| s.parse::<f64>().ok().filter(|n| n.is_finite());
        let (a, b) = (number(lowest)?, number(highest)?);
        if o.problem.is_some() || b <= a {
            return None;
        }
        // The smallest of 1, 2 and 5 by a power of ten that is a hundredth of the way or more.
        let raw = (b - a) / 100.0;
        let mut exp = raw.log10().floor() as i32;
        let mut lead = [1.0, 2.0, 5.0].into_iter().find(|m| m * 10f64.powi(exp) >= raw * (1.0 - 1e-9)).unwrap_or_else(|| {
            exp += 1;
            1.0
        });
        if whole && exp < 0 {
            (exp, lead) = (0, 1.0);
        }
        let step = lead * 10f64.powi(exp);
        Some(Track { from: (a / step).floor() * step, to: (b / step).ceil() * step, step, decimals: (-exp).max(0) as usize, lowest: lowest.clone(), highest: highest.clone() })
    }

    /// The bars over it: twenty-four of one width, or one for each number where whole numbers are fewer.
    fn bars(&self, whole: bool) -> Bars {
        let steps = ((self.to - self.from) / self.step).round();
        if whole && self.step == 1.0 && steps < f64::from(BARS) {
            return Bars { from: format!("{:.1}", self.from - 0.5), to: format!("{:.1}", self.to + 0.5), count: steps as u8 + 1 };
        }
        Bars { from: self.says(self.from), to: self.says(self.to), count: BARS }
    }

    /// The rows of each bar, drawn twice: gray, and in color where the knobs keep them, which the page's style cuts.
    fn drawn(&self, rows: &Counts, whole: bool) -> String {
        let count = self.bars(whole).count;
        let most = rows.values().max().copied().unwrap_or(0).max(1) as f64;
        let width = 240.0 / f64::from(count);
        let path: String = (0..count)
            .filter_map(|i| Some((f64::from(i) * width, *rows.get(&i.to_string()).filter(|n| **n > 0)?)))
            .map(|(x, n)| format!("M{:.1} 36V{:.1}H{:.1}V36z", x + 0.5, 36.0 - (n as f64 / most * 36.0).max(1.5), x + width - 0.5))
            .collect();
        let svg = format!("<svg viewBox=\"0 0 240 36\" preserveAspectRatio=\"none\" aria-hidden=\"true\"><path d=\"{path}\"/></svg>");
        format!("<div class=\"pr-insight-bars\">{svg}{svg}</div>")
    }

    fn says(&self, n: f64) -> String {
        format!("{n:.*}", self.decimals)
    }

    /// The knobs, at the ends `set` keeps, or at the ends of the track.
    fn markup(&self, id: &str, label: &str, set: Option<&Slicer>, w: &Words) -> String {
        let at = |v: Option<&Literal>, open: f64| v.and_then(|v| shown(v).trim().parse::<f64>().ok()).map_or(open, |n| n.clamp(self.from, self.to));
        let (from, to) = (at(set.and_then(|s| s.from.as_ref()), self.from), at(set.and_then(|s| s.to.as_ref()), self.to));
        let knob = |end: &str, word: &str, now: f64| {
            format!(
                "<input type=\"range\" min=\"{}\" max=\"{}\" step=\"{}\" value=\"{}\" data-knob=\"{end}\" data-at=\"{id}~{end}\" aria-label=\"{label}: {}\">",
                self.says(self.from),
                self.says(self.to),
                self.says(self.step),
                self.says(now),
                escape(word)
            )
        };
        format!("<div class=\"pr-insight-track\"><i></i>{}{}</div>", knob("from", &w.from, from), knob("to", &w.to, to))
    }
}

/// The periods the calendar gives on the day `now` begins with, each with its days: `kept` is the one the filter keeps. All
/// the rows come first; days that are no period are said to be so only while the filter keeps them.
fn periods(out: &mut String, id: &str, label: &str, kept: Option<Span>, set: bool, now: &str, w: &Words) {
    let spans: Vec<(Span, String, String)> = Span::ALL.into_iter().filter_map(|s| s.ends(now).map(|(a, b)| (s, a, b))).collect();
    if spans.is_empty() {
        return; // a host that does not say what day it is
    }
    out.push_str(&format!("<select data-during data-at=\"{id}~during\" aria-label=\"{label}\"><option value=\"\" data-from=\"\" data-to=\"\"{}>{}</option>", if set { "" } else { " selected" }, escape(&w.all)));
    if set && kept.is_none() {
        out.push_str(&format!("<option value=\"dates\" selected>{}</option>", escape(&w.dates)));
    }
    for (s, from, to) in &spans {
        out.push_str(&format!("<option value=\"{}\" data-from=\"{from}\" data-to=\"{to}\"{}>{}</option>", s.name(), if kept == Some(*s) { " selected" } else { "" }, escape(w.span(*s))));
    }
    out.push_str("</select>");
}

/// The two ends of a range or a period.
fn ends(out: &mut String, id: &str, label: &str, kind: FilterKind, set: Option<&Slicer>, track: Option<&Track>, w: &Words) {
    if let Some(t) = track {
        out.push_str(&t.markup(id, label, set, w));
    }
    let input = if kind == FilterKind::Period { "type=\"date\"" } else { "type=\"number\" step=\"any\"" };
    let open = |end: &str| track.map(|t| format!(" placeholder=\"{}\"", escape(if end == "from" { &t.lowest } else { &t.highest }))).unwrap_or_default();
    for (end, word, now) in [("from", &w.from, set.and_then(|s| s.from.as_ref())), ("to", &w.to, set.and_then(|s| s.to.as_ref()))] {
        out.push_str(&format!(
            "<label><span>{0}</span><input {input} data-end=\"{end}\" data-at=\"{id}:{end}\" aria-label=\"{label}: {0}\" value=\"{1}\"{2}></label>",
            escape(word),
            escape(&now.map(shown).unwrap_or_default()),
            open(end)
        ));
    }
}
